use std::collections::BTreeMap;
use std::future::Future;
use std::io::ErrorKind;
use tokio::sync::oneshot;

use crate::state::{write_atomic, StateStore};
use crate::telegram::types::Update;

pub(super) enum Delivery {
    Done,
    Running {
        queue: Option<i64>,
        receipt: oneshot::Receiver<()>,
    },
    Retry(Option<i64>),
}

impl Delivery {
    pub fn spawn(task: impl Future<Output = ()> + Send + 'static) -> Self {
        let (done, receipt) = oneshot::channel();
        tokio::spawn(async move {
            task.await;
            let _ = done.send(());
        });
        Self::Running {
            queue: None,
            receipt,
        }
    }
}

const MAX_TRACKED: usize = 1000;
const MAX_PENDING_BYTES: usize = 32 * 1024 * 1024;

struct Tracked {
    // Running jobs also need their original update if the worker exits early.
    update: Option<Box<Update>>,
    delivery: Delivery,
}

#[derive(Default)]
pub(super) struct Deliveries {
    tracked: BTreeMap<i64, Tracked>,
    poll_offset: i64,
    checkpoint_offset: i64,
    dirty: bool,
    pending_dirty: bool,
    pending_on_disk: bool,
}

impl Deliveries {
    pub async fn load(state: &StateStore) -> anyhow::Result<Self> {
        let checkpoint_offset = state.update_offset().await;
        let mut deliveries = Self {
            poll_offset: checkpoint_offset,
            checkpoint_offset,
            ..Self::default()
        };
        let pending_path = state.pending_path();
        let data = match tokio::fs::read(&pending_path).await {
            Ok(data) => data,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Ok(deliveries);
            }
            Err(e) => return Err(e.into()),
        };
        let parsed: anyhow::Result<BTreeMap<i64, Option<Box<Update>>>> = if data.len()
            > MAX_PENDING_BYTES
        {
            Err(anyhow::anyhow!(
                "pending file exceeds {} bytes ({} bytes)",
                MAX_PENDING_BYTES,
                data.len()
            ))
        } else {
            serde_json::from_slice::<BTreeMap<i64, Option<Box<Update>>>>(&data)
                .map_err(anyhow::Error::from)
                .and_then(|saved| {
                    anyhow::ensure!(
                        saved.len() <= MAX_TRACKED,
                        "pending file exceeds {} entries",
                        MAX_TRACKED
                    );
                    for (&id, upd) in &saved {
                        if let Some(u) = upd {
                            anyhow::ensure!(u.update_id == id, "pending update ID mismatch");
                        }
                    }
                    Ok(saved)
                })
        };
        let saved = match parsed {
            Ok(saved) => saved,
            Err(e) => {
                let mut backup = pending_path.as_os_str().to_owned();
                backup.push(format!(".corrupt.{}", chrono::Utc::now().timestamp()));
                let backup_path = std::path::PathBuf::from(backup);
                if let Err(rename_err) = tokio::fs::rename(&pending_path, &backup_path).await {
                    tracing::error!(
                        path = %pending_path.display(),
                        error = %rename_err,
                        parse_error = %e,
                        "failed to quarantine corrupt pending file"
                    );
                    return Err(rename_err.into());
                }
                tracing::error!(
                    path = %pending_path.display(),
                    backup = %backup_path.display(),
                    error = %e,
                    "quarantined corrupt pending file and continuing from saved update_offset"
                );
                return Ok(deliveries);
            }
        };
        for (id, update) in saved {
            // A crash between checkpoint and pending-file replacement can leave
            // an older snapshot. Never run its committed prefix again.
            if id < checkpoint_offset {
                continue;
            }
            let delivery = match &update {
                Some(_) => Delivery::Retry(None),
                None => Delivery::Done,
            };
            deliveries.tracked.insert(id, Tracked { update, delivery });
            deliveries.poll_offset = id.saturating_add(1);
        }
        deliveries.pending_on_disk = true;
        deliveries.pending_dirty = true;
        Ok(deliveries)
    }

    pub fn poll_offset(&self) -> i64 {
        self.poll_offset
    }

    pub fn checkpoint_offset(&self) -> i64 {
        self.checkpoint_offset
    }

    pub fn poll_limit(&self) -> usize {
        MAX_TRACKED.saturating_sub(self.tracked.len()).min(100)
    }

    pub fn poll_timeout(&self) -> u64 {
        // Revisit local retries and failed writes even when Telegram is quiet.
        if self.tracked.is_empty() && !self.dirty && !self.pending_dirty {
            25
        } else {
            1
        }
    }

    pub fn receive(&mut self, mut updates: Vec<Update>) {
        updates.sort_by_key(|upd| upd.update_id);
        for update in updates {
            let id = update.update_id;
            if id < self.poll_offset || self.tracked.contains_key(&id) {
                continue;
            }
            if self.poll_limit() == 0 {
                break;
            }
            self.tracked.insert(
                id,
                Tracked {
                    update: Some(Box::new(update)),
                    delivery: Delivery::Retry(None),
                },
            );
            self.poll_offset = id.saturating_add(1);
            self.pending_dirty = true;
        }
    }

    pub fn retries(&self) -> Vec<i64> {
        self.tracked
            .iter()
            .filter_map(|(&id, entry)| matches!(entry.delivery, Delivery::Retry(_)).then_some(id))
            .collect()
    }

    pub fn retry(&self, id: i64) -> Option<Update> {
        let entry = self.tracked.get(&id)?;
        match entry.delivery {
            Delivery::Retry(Some(chat)) if self.blocked(id, chat) => None,
            Delivery::Retry(_) => entry.update.as_deref().cloned(),
            _ => None,
        }
    }

    pub fn record(&mut self, id: i64, delivery: Delivery) {
        let entry = self
            .tracked
            .get_mut(&id)
            .expect("update admitted before dispatch");
        if matches!(delivery, Delivery::Done) {
            entry.update = None;
            self.pending_dirty = true;
        }
        entry.delivery = delivery;
    }

    pub fn blocked(&self, id: i64, chat: i64) -> bool {
        self.tracked
            .range(..id)
            .any(|(_, entry)| matches!(entry.delivery, Delivery::Retry(Some(c)) if c == chat))
    }

    // A user stop deliberately discards work. Shutdown must leave it replayable.
    pub fn stop(&mut self, chat: i64) -> usize {
        let mut deferred = 0;
        for entry in self.tracked.values_mut() {
            match entry.delivery {
                Delivery::Retry(Some(c)) if c == chat => deferred += 1,
                Delivery::Running { queue: Some(c), .. } if c == chat => {}
                _ => continue,
            }
            entry.delivery = Delivery::Done;
            entry.update = None;
            self.pending_dirty = true;
        }
        deferred
    }

    pub fn collect_receipts(&mut self) {
        for entry in self.tracked.values_mut() {
            if let Delivery::Running { queue, receipt } = &mut entry.delivery {
                match receipt.try_recv() {
                    Ok(()) => {
                        entry.delivery = Delivery::Done;
                        entry.update = None;
                        self.pending_dirty = true;
                    }
                    Err(oneshot::error::TryRecvError::Closed) => {
                        entry.delivery = Delivery::Retry(*queue)
                    }
                    Err(oneshot::error::TryRecvError::Empty) => {}
                }
            }
        }
    }

    pub async fn checkpoint(&mut self, state: &StateStore) -> anyhow::Result<()> {
        self.collect_receipts();
        // IDs may have gaps. Collapse only the completed prefix, even if a
        // previous write failed. A dirty checkpoint costs one scalar, not a slot.
        while let Some((&id, entry)) = self.tracked.first_key_value() {
            if !matches!(entry.delivery, Delivery::Done) {
                break;
            }
            self.checkpoint_offset = id.saturating_add(1);
            self.dirty = true;
            self.tracked.pop_first();
        }
        if self.dirty {
            state.set_update_offset(self.checkpoint_offset).await?;
            self.dirty = false;
            self.pending_dirty = true;
        }
        Ok(())
    }

    // getUpdates(offset) confirms every smaller ID on the server. Keep unfinished
    // payloads locally before the next request. Null entries preserve completed
    // IDs behind a gap without retaining their message bodies.
    pub async fn save_pending(&mut self, state: &StateStore) -> anyhow::Result<()> {
        if !self.pending_dirty {
            return Ok(());
        }
        let path = state.pending_path();
        if self.tracked.is_empty() && !self.dirty {
            if self.pending_on_disk {
                match tokio::fs::remove_file(path).await {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(e.into()),
                }
                self.pending_on_disk = false;
            }
        } else {
            let mut saved: BTreeMap<_, _> = self
                .tracked
                .iter()
                .map(|(&id, entry)| (id, entry.update.as_deref()))
                .collect();
            if self.dirty {
                saved.insert(self.checkpoint_offset - 1, None);
            }
            write_atomic(&path, &serde_json::to_vec(&saved)?).await?;
            self.pending_on_disk = true;
        }
        self.pending_dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(update_id: i64) -> Update {
        Update {
            update_id,
            message: None,
            callback_query: None,
        }
    }

    #[tokio::test]
    async fn poll_crosses_telegram_windows_but_checkpoint_waits_for_head() {
        let dir = std::env::temp_dir().join(format!("agy-window-{}", std::process::id()));
        let path = dir.join("state.json");
        let state = StateStore::load(&path).unwrap();
        state.set_update_offset(10).await.unwrap();
        let mut deliveries = Deliveries::load(&state).await.unwrap();
        let (first, receipt) = oneshot::channel();
        deliveries.receive(vec![update(10)]);
        deliveries.record(
            10,
            Delivery::Running {
                queue: Some(1),
                receipt,
            },
        );
        for start in (11..911).step_by(100) {
            assert_eq!(deliveries.poll_offset(), start);
            assert_eq!(deliveries.poll_limit(), 100);
            deliveries.receive((start..start + 100).rev().map(update).collect());
            for id in start..start + 100 {
                deliveries.record(id, Delivery::Done);
            }
            deliveries.checkpoint(&state).await.unwrap();
            assert_eq!(state.update_offset().await, 10);
        }
        assert_eq!(deliveries.poll_limit(), 99);
        deliveries.receive((911..=1010).map(update).collect());
        assert_eq!(deliveries.poll_limit(), 0);
        assert_eq!(deliveries.poll_offset(), 1010);
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 10);
        first.send(()).unwrap();
        deliveries.checkpoint(&state).await.unwrap();
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 911);
        assert_eq!(deliveries.poll_limit(), 100);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn dirty_prefix_releases_capacity_and_survives_restart() {
        let dir = std::env::temp_dir().join(format!("agy-dirty-{}", std::process::id()));
        let path = dir.join("state.json");
        let state = StateStore::load(&path).unwrap();
        state.set_update_offset(1).await.unwrap();
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        let mut deliveries = Deliveries::load(&state).await.unwrap();
        for start in (1..=1101).step_by(100) {
            assert_eq!(deliveries.poll_limit(), 100);
            deliveries.receive((start..start + 100).map(update).collect());
            for id in start..start + 100 {
                deliveries.record(id, Delivery::Done);
            }
            assert!(deliveries.checkpoint(&state).await.is_err());
            assert_eq!(deliveries.checkpoint_offset(), start + 100);
        }
        deliveries.receive(vec![update(1201), update(1202)]);
        deliveries.record(1202, Delivery::Done);
        deliveries.save_pending(&state).await.unwrap();
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 1);
        std::fs::remove_dir(tmp).unwrap();

        let mut replay = Deliveries::load(&state).await.unwrap();
        assert_eq!(replay.poll_offset(), 1203);
        assert_eq!(replay.retries(), vec![1201]);
        replay.checkpoint(&state).await.unwrap();
        assert_eq!(state.update_offset().await, 1201);
        replay.record(1201, Delivery::Done);
        replay.checkpoint(&state).await.unwrap();
        // Simulate exit between the successful checkpoint and pending-file cleanup.
        let restarted = StateStore::load(&path).unwrap();
        assert_eq!(restarted.update_offset().await, 1203);
        assert!(Deliveries::load(&restarted)
            .await
            .unwrap()
            .retries()
            .is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stop_discards_only_queued_and_deferred_work_for_its_chat() {
        let mut deliveries = Deliveries::default();
        deliveries.receive((1..=4).map(update).collect());
        let (sender, receipt) = oneshot::channel();
        deliveries.record(
            1,
            Delivery::Running {
                queue: Some(10),
                receipt,
            },
        );
        deliveries.record(2, Delivery::Retry(Some(10)));
        deliveries.record(3, Delivery::Retry(Some(20)));
        deliveries.record(4, Delivery::Retry(None));
        assert_eq!(deliveries.stop(10), 1);
        assert!(sender.is_closed());
        assert_eq!(deliveries.retries(), vec![3, 4]);
        assert!(!deliveries.blocked(5, 10));
        assert!(deliveries.blocked(5, 20));
    }

    #[tokio::test]
    async fn checkpoints_only_completed_prefix_and_retries_closed_receipts() {
        let dir = std::env::temp_dir().join(format!("agy-deliveries-{}", std::process::id()));
        let path = dir.join("state.json");
        let state = StateStore::load(&path).unwrap();
        let mut deliveries = Deliveries::default();
        deliveries.receive([10, 12, 15, 19, 20].into_iter().map(update).collect());
        let (first, receipt) = oneshot::channel();
        deliveries.record(10, Delivery::Done);
        deliveries.record(
            12,
            Delivery::Running {
                queue: Some(1),
                receipt,
            },
        );
        deliveries.record(15, Delivery::Done);
        deliveries.record(19, Delivery::Retry(Some(2)));
        deliveries.record(20, Delivery::Done);
        deliveries.checkpoint(&state).await.unwrap();
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 11);
        assert_eq!(deliveries.retries(), vec![19]);
        assert!(deliveries.blocked(21, 2));
        assert!(!deliveries.blocked(21, 1));

        first.send(()).unwrap();
        deliveries.checkpoint(&state).await.unwrap();
        assert_eq!(state.update_offset().await, 16);

        let (sender, receipt) = oneshot::channel();
        deliveries.record(
            19,
            Delivery::Running {
                queue: Some(2),
                receipt,
            },
        );
        drop(sender);
        deliveries.checkpoint(&state).await.unwrap();
        assert_eq!(deliveries.retries(), vec![19]);
        assert_eq!(state.update_offset().await, 16);

        let (sender, receipt) = oneshot::channel();
        deliveries.record(
            19,
            Delivery::Running {
                queue: Some(2),
                receipt,
            },
        );
        sender.send(()).unwrap();
        deliveries.checkpoint(&state).await.unwrap();
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 21);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn quarantines_corrupt_pending_file_instead_of_blocking_startup() {
        let dir = std::env::temp_dir().join(format!("agy-corrupt-pending-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("state.json");
        let state = StateStore::load(&path).unwrap();
        state.set_update_offset(42).await.unwrap();
        std::fs::write(state.pending_path(), b"{broken-json").unwrap();

        let deliveries = Deliveries::load(&state).await.unwrap();
        assert_eq!(deliveries.poll_offset(), 42);
        assert_eq!(deliveries.checkpoint_offset(), 42);
        assert!(!state.pending_path().exists());
        let has_corrupt_backup = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains(".pending.corrupt."));
        assert!(has_corrupt_backup);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
