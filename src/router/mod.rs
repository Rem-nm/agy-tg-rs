pub mod auth;
pub mod callbacks;
pub mod commands;
pub mod job;
pub mod queue;
mod updates;

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::config::{BotConfig, DefaultsConfig};
use crate::router::auth::is_authorized;
use crate::router::callbacks::handle_callback;
use crate::router::commands::{
    handle_command_or_shortcut, route_command, send_stop_reply, CommandRoute,
};
use crate::router::queue::{ChatJob, ChatQueueManager};
use crate::router::updates::{Deliveries, Delivery};
use crate::state::StateStore;
use crate::telegram::client::TelegramClient;
use crate::telegram::media::cleanup_stale_temp_files;
use crate::telegram::types::Update;
use crate::ui::keyboards::registered_commands;

#[derive(Clone)]
pub struct BotRuntime {
    pub defaults: Arc<DefaultsConfig>,
    pub bot: BotConfig,
    pub tg: TelegramClient,
    pub state: Arc<StateStore>,
    pub queues: Arc<ChatQueueManager>,
    pub global_sem: Arc<Semaphore>,
}

impl BotRuntime {
    pub fn new(
        defaults: Arc<DefaultsConfig>,
        bot: BotConfig,
        global_sem: Arc<Semaphore>,
    ) -> anyhow::Result<Self> {
        let tg = TelegramClient::new(bot.token.clone())?;
        let state = Arc::new(StateStore::load(&bot.state_file)?);
        let queues = Arc::new(ChatQueueManager::new(defaults.max_queue_size));
        Ok(Self {
            defaults,
            bot,
            tg,
            state,
            queues,
            global_sem,
        })
    }

    pub async fn run_forever(self, shutdown: CancellationToken) {
        let bot_id = self.bot.id.clone();

        match self.tg.get_me().await {
            Ok(me) => {
                tracing::info!(
                    bot = %bot_id,
                    username = ?me.username,
                    "connected to Telegram"
                );
            }
            Err(e) => {
                tracing::error!(bot = %bot_id, error = %e, "getMe failed at startup");
            }
        }

        if let Err(e) = self
            .tg
            .set_my_commands(&registered_commands(self.bot.language))
            .await
        {
            tracing::warn!(bot = %bot_id, error = %e, "setMyCommands failed");
        }

        // Periodic background cleanup of stale downloaded attachments (>24h) in bot.temp_dir
        {
            let temp_dir = self.bot.temp_dir.clone();
            let cleanup_bot_id = bot_id.clone();
            let cleanup_shutdown = shutdown.clone();
            tokio::spawn(async move {
                let max_age = Duration::from_secs(24 * 3600);
                let mut tick = tokio::time::interval(Duration::from_secs(6 * 3600));
                loop {
                    tokio::select! {
                        _ = cleanup_shutdown.cancelled() => break,
                        _ = tick.tick() => {
                            let removed = cleanup_stale_temp_files(&temp_dir, max_age).await;
                            if removed > 0 {
                                tracing::info!(bot = %cleanup_bot_id, removed, "cleaned stale temp media files");
                            }
                        }
                    }
                }
            });
        }

        self.poll_loop(shutdown).await;
    }

    async fn poll_loop(&self, shutdown: CancellationToken) {
        let bot_id = &self.bot.id;
        let mut deliveries = loop {
            match Deliveries::load(&self.state).await {
                Ok(deliveries) => break deliveries,
                Err(e) => {
                    tracing::error!(bot = %bot_id, error = %e, "cannot restore pending updates, retrying in 5s");
                    tokio::select! {
                        _ = shutdown.cancelled() => return,
                        _ = tokio::time::sleep(Duration::from_secs(5)) => {}
                    }
                }
            }
        };
        let mut backoff_secs = 1u64;
        while !shutdown.is_cancelled() {
            self.dispatch_pending(&mut deliveries).await;
            self.persist_deliveries(&mut deliveries).await;

            let limit = deliveries.poll_limit();
            if limit == 0 {
                // Keep processing receipts and local retries at capacity.
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = tokio::time::sleep(Duration::from_secs(1)) => continue,
                }
            }
            let poll = tokio::select! {
                _ = shutdown.cancelled() => break,
                res = self.tg.get_updates(deliveries.poll_offset(), limit, deliveries.poll_timeout()) => res,
            };

            match poll {
                Ok(batch) => {
                    backoff_secs = 1;
                    deliveries.receive(batch);
                }
                Err(e) => {
                    tracing::warn!(
                        bot = %bot_id,
                        retry_in_secs = backoff_secs,
                        error = %e,
                        "getUpdates failed, backing off"
                    );
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(30);
                }
            }
        }
        tracing::info!(bot = %bot_id, "shutting down bot loop, draining workers");
        self.queues.drain_with_timeout(Duration::from_secs(3)).await;
        self.persist_deliveries(&mut deliveries).await;
    }

    async fn persist_deliveries(&self, deliveries: &mut Deliveries) {
        if let Err(e) = deliveries.checkpoint(&self.state).await {
            tracing::error!(
                bot = %self.bot.id,
                checkpoint_offset = deliveries.checkpoint_offset(),
                error = %e,
                "failed to persist update_offset, polling continues and the latest checkpoint will be retried next cycle"
            );
        }
        if let Err(e) = deliveries.save_pending(&self.state).await {
            tracing::error!(
                bot = %self.bot.id,
                error = %e,
                "cannot save pending updates, polling continues but a crash before storage recovers can lose or repeat work"
            );
        }
    }

    async fn dispatch_pending(&self, deliveries: &mut Deliveries) {
        // A worker might have exited during the poll. Retry its earlier jobs
        // before admitting newer work for the same chat.
        deliveries.collect_receipts();
        for id in deliveries.retries() {
            if let Some(upd) = deliveries.retry(id) {
                let delivery = self.dispatch_update(upd, deliveries).await;
                deliveries.record(id, delivery);
            }
        }
    }

    async fn stop(&self, deliveries: &mut Deliveries, chat_id: i64, reply_to: i64) -> Delivery {
        let (active, dropped) = self.queues.stop_chat(chat_id).await;
        let dropped = dropped + deliveries.stop(chat_id);
        let rt = self.clone();
        tokio::spawn(async move {
            send_stop_reply(&rt, chat_id, reply_to, active, dropped).await;
        });
        Delivery::Done
    }

    fn enqueue(&self, deliveries: &Deliveries, id: i64, job: ChatJob) -> Delivery {
        let chat = job.chat_id();
        if !deliveries.blocked(id, chat) {
            if let Some(receipt) = self.queues.enqueue(self.clone(), job) {
                return Delivery::Running {
                    queue: Some(chat),
                    receipt,
                };
            }
        }
        Delivery::Retry(Some(chat))
    }

    async fn dispatch_update(&self, upd: Update, deliveries: &mut Deliveries) -> Delivery {
        let id = upd.update_id;
        if let Some(cb) = upd.callback_query {
            let chat_type = cb
                .message
                .as_ref()
                .map(|m| m.chat.chat_type.as_str())
                .unwrap_or("");
            if !is_authorized(&self.bot, cb.from.id, chat_type) {
                let tg = self.tg.clone();
                tokio::spawn(async move {
                    tg.answer_callback_query(&cb.id, Some("⛔ 无权访问")).await;
                });
                return Delivery::Done;
            }
            if let (Some(msg), Some(action @ ("act:stop" | "act:compact"))) =
                (&cb.message, cb.data.as_deref())
            {
                let stop = action == "act:stop";
                let delivery = if stop {
                    self.stop(deliveries, msg.chat.id, msg.message_id).await
                } else {
                    self.enqueue(
                        deliveries,
                        id,
                        ChatJob::PtySlash {
                            chat_id: msg.chat.id,
                            reply_to: msg.message_id,
                            slash_cmd: "/compact",
                        },
                    )
                };
                if !matches!(delivery, Delivery::Retry(_)) {
                    let tg = self.tg.clone();
                    tokio::spawn(async move {
                        tg.answer_callback_query(&cb.id, Some(if stop { "🛑" } else { "🗜" }))
                            .await;
                    });
                }
                return delivery;
            }
            return Delivery::spawn(handle_callback(self.clone(), cb));
        }

        let Some(msg) = upd.message else {
            return Delivery::Done;
        };
        let Some(ref from) = msg.from else {
            return Delivery::Done;
        };
        if !is_authorized(&self.bot, from.id, &msg.chat.chat_type) {
            tracing::warn!(
                bot = %self.bot.id,
                user_id = from.id,
                chat_type = %msg.chat.chat_type,
                "blocked unauthorized message"
            );
            return Delivery::Done;
        }

        let chat_id = msg.chat.id;
        match route_command(msg.text.as_deref().unwrap_or_default()) {
            CommandRoute::Stop => return self.stop(deliveries, chat_id, msg.message_id).await,
            CommandRoute::Pty(slash_cmd) => {
                return self.enqueue(
                    deliveries,
                    id,
                    ChatJob::PtySlash {
                        chat_id,
                        reply_to: msg.message_id,
                        slash_cmd,
                    },
                );
            }
            CommandRoute::BuiltIn => {
                let rt = self.clone();
                return Delivery::spawn(async move {
                    if let Some(text) = &msg.text {
                        handle_command_or_shortcut(&rt, &msg, text).await;
                    }
                });
            }
            CommandRoute::Prompt => {}
        }

        // Ignore completely empty updates (e.g. service messages) before queueing
        let has_content = msg
            .text
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
            || msg
                .caption
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
            || msg.photo.as_ref().map(|p| !p.is_empty()).unwrap_or(false)
            || msg.document.is_some()
            || msg.sticker.is_some();
        if !has_content {
            return Delivery::Done;
        }
        self.enqueue(
            deliveries,
            id,
            ChatJob::IncomingMessage {
                chat_id,
                msg: Box::new(msg),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, text: &str) -> Update {
        serde_json::from_value(serde_json::json!({
            "update_id": id,
            "message": {
                "message_id": id,
                "chat": { "id": 1, "type": "private" },
                "from": { "id": 123456789 },
                "text": text
            }
        }))
        .unwrap()
    }

    fn runtime(name: &str) -> BotRuntime {
        let dir = std::env::temp_dir().join(format!("agy-{name}-{}", std::process::id()));
        let mut bot = auth::tests::sample_bot(true);
        bot.state_file = dir.join("state.json");
        let defaults = toml::from_str("max_queue_size = 1").unwrap();
        // Keep the first PTY job waiting on the semaphore so no external I/O runs.
        BotRuntime::new(Arc::new(defaults), bot, Arc::new(Semaphore::new(0))).unwrap()
    }

    struct Poll {
        body: serde_json::Value,
        reply: tokio::sync::oneshot::Sender<Vec<Update>>,
    }

    // Exercise the real HTTP client and router. Hold each long poll until the
    // test has checked its offset and the corresponding on-disk checkpoint.
    async fn serve(rt: &mut BotRuntime) -> tokio::sync::mpsc::Receiver<Poll> {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        rt.tg = TelegramClient::for_test(listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::channel(1);
        tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut stream = BufReader::new(socket);
                    let mut request = String::new();
                    stream.read_line(&mut request).await.unwrap();
                    let mut len = 0;
                    loop {
                        let mut line = String::new();
                        stream.read_line(&mut line).await.unwrap();
                        if line.trim().is_empty() {
                            break;
                        }
                        if let Some(size) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            len = size.trim().parse().unwrap();
                        }
                    }
                    let mut buf = vec![0; len];
                    stream.read_exact(&mut buf).await.unwrap();
                    let result = if request.starts_with("POST /getUpdates ") {
                        let (reply, updates) = tokio::sync::oneshot::channel();
                        tx.send(Poll {
                            body: serde_json::from_slice(&buf).unwrap(),
                            reply,
                        })
                        .await
                        .unwrap();
                        let Ok(batch) = updates.await else { return };
                        serde_json::json!(batch)
                    } else {
                        assert!(request.starts_with("POST /sendMessage "));
                        serde_json::json!(message(999, "ok").message)
                    };
                    let body = serde_json::json!({"ok":true, "result":result}).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.get_mut().write_all(response.as_bytes()).await;
                });
            }
        });
        rx
    }

    async fn next_poll(rx: &mut tokio::sync::mpsc::Receiver<Poll>, offset: i64) -> Poll {
        let poll = tokio::time::timeout(Duration::from_secs(3), rx.recv())
            .await
            .expect("poll loop stalled")
            .unwrap();
        assert_eq!(poll.body["offset"], offset);
        assert_eq!(poll.body["limit"], 100);
        poll
    }

    #[tokio::test]
    async fn other_chat_and_stop_execute_beyond_two_full_windows() {
        let mut rt = runtime("long-poll");
        let mut polls = serve(&mut rt).await;
        let shutdown = CancellationToken::new();
        let worker = rt.clone();
        let token = shutdown.clone();
        let task = tokio::spawn(async move { worker.poll_loop(token).await });
        let mut first = vec![message(1, "")];
        first.extend((2..=100).map(|id| message(id, "/context")));
        next_poll(&mut polls, 0).await.reply.send(first).unwrap();
        next_poll(&mut polls, 101)
            .await
            .reply
            .send((101..=200).map(|id| message(id, "/compact")).collect())
            .unwrap();
        let mut other = message(201, "/new");
        other.message.as_mut().unwrap().chat.id = 2;
        next_poll(&mut polls, 201)
            .await
            .reply
            .send(vec![other])
            .unwrap();
        let poll = next_poll(&mut polls, 202).await;
        tokio::time::timeout(Duration::from_secs(3), async {
            while rt.state.get_or_init_session(2, &rt.bot).await.session_epoch == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let path = &rt.bot.state_file;
        assert_eq!(StateStore::load(path).unwrap().update_offset().await, 2);
        assert_eq!(rt.queues.pending_count(1).await, 1);
        poll.reply.send(vec![message(202, "/stop")]).unwrap();
        let mut poll = next_poll(&mut polls, 203).await;
        assert_eq!(rt.queues.pending_count(1).await, 0);
        // /new may still be awaiting its sendMessage response.
        tokio::time::timeout(Duration::from_secs(3), async {
            while rt.state.update_offset().await != 203 {
                poll.reply.send(vec![]).unwrap();
                poll = next_poll(&mut polls, 203).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(StateStore::load(path).unwrap().update_offset().await, 203);
        assert!(!rt.state.pending_path().exists());
        shutdown.cancel();
        task.await.unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn repeated_checkpoint_failures_allow_stop_then_flush_the_latest_prefix() {
        let mut rt = runtime("dirty-poll");
        let mut polls = serve(&mut rt).await;
        let path = &rt.bot.state_file;
        rt.state.set_update_offset(10).await.unwrap();
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        let shutdown = CancellationToken::new();
        let worker = rt.clone();
        let token = shutdown.clone();
        let task = tokio::spawn(async move { worker.poll_loop(token).await });
        next_poll(&mut polls, 10)
            .await
            .reply
            .send(vec![message(10, "")])
            .unwrap();
        next_poll(&mut polls, 11)
            .await
            .reply
            .send(vec![message(11, ""), message(12, "/context")])
            .unwrap();
        let poll = next_poll(&mut polls, 13).await;
        assert_eq!(StateStore::load(path).unwrap().update_offset().await, 10);
        assert_eq!(
            Deliveries::load(&rt.state).await.unwrap().retries(),
            vec![12]
        );
        poll.reply.send(vec![message(13, "/stop")]).unwrap();
        let poll = next_poll(&mut polls, 14).await;
        assert_eq!(rt.state.update_offset().await, 10);
        assert_eq!(poll.body["timeout"], 1);
        assert!(Deliveries::load(&rt.state)
            .await
            .unwrap()
            .retries()
            .is_empty());
        std::fs::remove_dir(tmp).unwrap();
        poll.reply.send(vec![]).unwrap();
        let _poll = next_poll(&mut polls, 14).await;
        assert_eq!(StateStore::load(path).unwrap().update_offset().await, 14);
        assert!(!rt.state.pending_path().exists());
        shutdown.cancel();
        task.await.unwrap();
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn full_queue_holds_offset_across_polls_and_shutdown() {
        let rt = runtime("replay");
        let mut deliveries = Deliveries::default();
        let mut ignored = message(5, "blocked");
        ignored.message.as_mut().unwrap().from.as_mut().unwrap().id = 999;
        let batch = vec![
            message(1, ""),
            message(2, "/CONTEXT@MyBot"),
            message(3, "pending"),
            message(4, "/compact"),
            ignored,
        ];
        deliveries.receive(batch);
        rt.dispatch_pending(&mut deliveries).await;
        assert_eq!(deliveries.retries(), vec![3, 4]);
        assert_eq!(deliveries.poll_offset(), 6);
        tokio::task::yield_now().await;
        rt.dispatch_pending(&mut deliveries).await;
        assert_eq!(rt.queues.pending_count(1).await, 1);
        assert_eq!(deliveries.retries(), vec![4]);
        rt.persist_deliveries(&mut deliveries).await;
        let restarted = StateStore::load(&rt.bot.state_file).unwrap();
        assert_eq!(restarted.update_offset().await, 2);
        let replay = Deliveries::load(&restarted).await.unwrap();
        assert_eq!(replay.retries(), vec![2, 3, 4]);
        assert_eq!(replay.poll_offset(), 6);
        assert_eq!(
            replay.retry(3).unwrap().message.unwrap().text.as_deref(),
            Some("pending")
        );
        rt.queues.drain_with_timeout(Duration::from_secs(1)).await;
        deliveries.checkpoint(&rt.state).await.unwrap();
        assert_eq!(deliveries.retries(), vec![2, 3, 4]);
        let restarted = StateStore::load(&rt.bot.state_file).unwrap();
        assert_eq!(restarted.update_offset().await, 2);
        std::fs::remove_dir_all(rt.bot.state_file.parent().unwrap()).unwrap();
    }
}
