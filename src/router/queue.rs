use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{oneshot, Notify};
use tokio_util::sync::CancellationToken;

use crate::router::job::{execute_incoming_message_job, execute_pty_slash_job};
use crate::router::BotRuntime;
use crate::telegram::types::Message;

#[derive(Debug, Clone)]
pub enum ChatJob {
    IncomingMessage {
        chat_id: i64,
        msg: Box<Message>,
    },
    PtySlash {
        chat_id: i64,
        reply_to: i64,
        slash_cmd: &'static str,
    },
}

impl ChatJob {
    pub fn chat_id(&self) -> i64 {
        match self {
            ChatJob::IncomingMessage { chat_id, .. } => *chat_id,
            ChatJob::PtySlash { chat_id, .. } => *chat_id,
        }
    }
}

struct ChatQueueState {
    running: bool,
    active_cancel: Option<CancellationToken>,
    pending: VecDeque<(ChatJob, oneshot::Sender<()>)>,
}

pub struct ChatQueueManager {
    max_queue_size: usize,
    chats: Mutex<HashMap<i64, ChatQueueState>>,
    active_workers: AtomicUsize,
    idle_notify: Notify,
}

struct WorkerGuard {
    queues: Arc<ChatQueueManager>,
    chat_id: i64,
    finished: bool,
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        // An idle worker already released its slot under the queue lock.
        // On panic, close the pending receipts so the poller can retry them.
        if !self.finished {
            let mut chats = self.queues.chats.lock().unwrap_or_else(|e| e.into_inner());
            chats.remove(&self.chat_id);
        }
        if self.queues.active_workers.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.queues.idle_notify.notify_waiters();
        }
    }
}

impl ChatQueueManager {
    pub fn new(max_queue_size: usize) -> Self {
        Self {
            max_queue_size: max_queue_size.max(1),
            chats: Mutex::new(HashMap::new()),
            active_workers: AtomicUsize::new(0),
            idle_notify: Notify::new(),
        }
    }

    pub async fn pending_count(&self, chat_id: i64) -> usize {
        let guard = self.chats.lock().unwrap_or_else(|e| e.into_inner());
        guard.get(&chat_id).map(|s| s.pending.len()).unwrap_or(0)
    }

    /// None means full. Only a completed worker sends the receipt.
    pub fn enqueue(&self, rt: BotRuntime, job: ChatJob) -> Option<oneshot::Receiver<()>> {
        let (done, receipt) = oneshot::channel();
        let chat_id = job.chat_id();
        let should_spawn = {
            let mut guard = self.chats.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard.entry(chat_id).or_insert_with(|| ChatQueueState {
                running: false,
                active_cancel: None,
                pending: VecDeque::new(),
            });
            if entry.pending.len() >= self.max_queue_size {
                return None;
            }
            entry.pending.push_back((job, done));
            if !entry.running {
                entry.running = true;
                true
            } else {
                false
            }
        };

        if should_spawn {
            rt.queues.active_workers.fetch_add(1, Ordering::SeqCst);
            let guard = WorkerGuard {
                queues: rt.queues.clone(),
                chat_id,
                finished: false,
            };
            tokio::spawn(run_chat_worker(rt, guard));
        }
        Some(receipt)
    }

    /// Cancels the active job for `chat_id` and drops any queued tasks.
    pub async fn stop_chat(&self, chat_id: i64) -> (bool, usize) {
        let mut guard = self.chats.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = guard.get_mut(&chat_id) {
            let dropped = entry.pending.len();
            entry.pending.clear();
            let had_active = if let Some(ref token) = entry.active_cancel {
                token.cancel();
                true
            } else {
                false
            };
            (had_active, dropped)
        } else {
            (false, 0)
        }
    }

    pub async fn cancel_all(&self) {
        let mut guard = self.chats.lock().unwrap_or_else(|e| e.into_inner());
        for entry in guard.values_mut() {
            entry.pending.clear();
            if let Some(ref token) = entry.active_cancel {
                token.cancel();
            }
        }
    }

    /// Cancel all queued/running jobs and wait up to `max_wait` for active workers
    /// (including blocking PTY cleanup) to finish exiting cleanly before process shutdown.
    pub async fn drain_with_timeout(&self, max_wait: Duration) {
        self.cancel_all().await;
        if self.active_workers.load(Ordering::SeqCst) == 0 {
            return;
        }
        let _ = tokio::time::timeout(max_wait, async {
            while self.active_workers.load(Ordering::SeqCst) > 0 {
                let notified = self.idle_notify.notified();
                if self.active_workers.load(Ordering::SeqCst) == 0 {
                    break;
                }
                notified.await;
            }
        })
        .await;
    }
}

async fn run_chat_worker(rt: BotRuntime, mut worker: WorkerGuard) {
    let chat_id = worker.chat_id;
    loop {
        let ((next_job, done), cancel) = {
            let mut guard = rt.queues.chats.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&chat_id) else {
                break;
            };
            if let Some(job) = entry.pending.pop_front() {
                let token = CancellationToken::new();
                entry.active_cancel = Some(token.clone());
                (job, token)
            } else {
                worker.finished = true;
                entry.running = false;
                entry.active_cancel = None;
                break;
            }
        };

        match next_job {
            ChatJob::IncomingMessage { msg, .. } => {
                execute_incoming_message_job(&rt, *msg, cancel.clone()).await;
            }
            ChatJob::PtySlash {
                chat_id,
                reply_to,
                slash_cmd,
            } => {
                execute_pty_slash_job(&rt, chat_id, reply_to, slash_cmd, cancel.clone()).await;
            }
        }
        if !cancel.is_cancelled() {
            let _ = done.send(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn drain_returns_immediately_when_idle() {
        let mgr = ChatQueueManager::new(4);
        let started = std::time::Instant::now();
        mgr.drain_with_timeout(Duration::from_secs(2)).await;
        assert!(started.elapsed() < Duration::from_millis(200));
    }
}
