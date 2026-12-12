use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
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
        slash_cmd: String,
        loading_msg: String,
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
    pending: VecDeque<ChatJob>,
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
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.queues.chats.lock() {
            if let Some(entry) = guard.get_mut(&self.chat_id) {
                entry.running = false;
                entry.active_cancel = None;
            }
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

    pub async fn enqueue(&self, rt: BotRuntime, job: ChatJob) -> Result<(), String> {
        let chat_id = job.chat_id();
        let should_spawn = {
            let mut guard = self.chats.lock().unwrap_or_else(|e| e.into_inner());
            let entry = guard.entry(chat_id).or_insert_with(|| ChatQueueState {
                running: false,
                active_cancel: None,
                pending: VecDeque::new(),
            });
            if entry.pending.len() >= self.max_queue_size {
                return Err(format!(
                    "⚠️ 队列已满（最多排队 {} 条），请等待当前任务完成或发送 /stop。",
                    self.max_queue_size
                ));
            }
            entry.pending.push_back(job);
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
            };
            tokio::spawn(async move {
                let _guard = guard;
                run_chat_worker(rt, chat_id).await;
            });
        }
        Ok(())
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

async fn run_chat_worker(rt: BotRuntime, chat_id: i64) {
    loop {
        let (next_job, cancel) = {
            let mut guard = rt.queues.chats.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = guard.get_mut(&chat_id) else {
                break;
            };
            if let Some(job) = entry.pending.pop_front() {
                let token = CancellationToken::new();
                entry.active_cancel = Some(token.clone());
                (job, token)
            } else {
                entry.running = false;
                entry.active_cancel = None;
                break;
            }
        };

        match next_job {
            ChatJob::IncomingMessage { msg, .. } => {
                execute_incoming_message_job(&rt, *msg, cancel).await;
            }
            ChatJob::PtySlash {
                chat_id,
                reply_to,
                slash_cmd,
                loading_msg,
            } => {
                execute_pty_slash_job(&rt, chat_id, reply_to, &slash_cmd, &loading_msg, cancel)
                    .await;
            }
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
