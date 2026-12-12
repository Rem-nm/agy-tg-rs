pub mod auth;
pub mod callbacks;
pub mod commands;
pub mod job;
pub mod queue;

use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::config::{BotConfig, DefaultsConfig};
use crate::router::auth::is_authorized;
use crate::router::callbacks::handle_callback;
use crate::router::commands::{
    handle_command_or_shortcut, is_known_command_or_shortcut, is_stop_command,
};
use crate::router::queue::{ChatJob, ChatQueueManager};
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

        if let Err(e) = self.tg.set_my_commands(&registered_commands(self.bot.language)).await {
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

        let mut backoff_secs = 1u64;
        loop {
            if shutdown.is_cancelled() {
                tracing::info!(bot = %bot_id, "shutting down bot loop, draining workers");
                self.queues.drain_with_timeout(Duration::from_secs(3)).await;
                break;
            }

            let offset = self.state.update_offset().await;
            let poll = tokio::select! {
                _ = shutdown.cancelled() => {
                    tracing::info!(bot = %bot_id, "shutdown received during poll, draining workers");
                    self.queues.drain_with_timeout(Duration::from_secs(3)).await;
                    break;
                }
                res = self.tg.get_updates(offset, 25) => res,
            };

            match poll {
                Ok(updates) => {
                    backoff_secs = 1;
                    for upd in updates {
                        let next_offset = upd.update_id.saturating_add(1);
                        if let Err(e) = self.state.set_update_offset(next_offset).await {
                            tracing::warn!(bot = %bot_id, error = %e, "failed to persist update_offset");
                        }
                        self.dispatch_update(upd).await;
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        bot = %bot_id,
                        retry_in_secs = backoff_secs,
                        error = %e,
                        "getUpdates failed, backing off"
                    );
                    tokio::select! {
                        _ = shutdown.cancelled() => {
                            self.queues.drain_with_timeout(Duration::from_secs(3)).await;
                            break;
                        }
                        _ = tokio::time::sleep(Duration::from_secs(backoff_secs)) => {}
                    }
                    backoff_secs = (backoff_secs * 2).min(30);
                }
            }
        }
    }

    async fn dispatch_update(&self, upd: Update) {
        if let Some(cb) = upd.callback_query {
            let chat_type = cb
                .message
                .as_ref()
                .map(|m| m.chat.chat_type.as_str())
                .unwrap_or("");
            if !is_authorized(&self.bot, cb.from.id, chat_type) {
                self.tg.answer_callback_query(&cb.id, Some("⛔ 无权访问")).await;
                return;
            }
            let rt = self.clone();
            tokio::spawn(async move {
                handle_callback(rt, cb).await;
            });
            return;
        }

        let Some(msg) = upd.message else {
            return;
        };
        let Some(ref from) = msg.from else {
            return;
        };
        if !is_authorized(&self.bot, from.id, &msg.chat.chat_type) {
            tracing::warn!(
                bot = %self.bot.id,
                user_id = from.id,
                chat_type = %msg.chat.chat_type,
                "blocked unauthorized message"
            );
            return;
        }

        // Handle `/stop` instantaneously inline so it can never be delayed by commands or media I/O
        if let Some(text) = msg.text.as_deref() {
            if is_stop_command(text) {
                let (had_active, dropped) = self.queues.stop_chat(msg.chat.id).await;
                let rt = self.clone();
                let chat_id = msg.chat.id;
                let reply_to = msg.message_id;
                tokio::spawn(async move {
                    let lang = rt
                        .state
                        .get_or_init_session(chat_id, &rt.bot)
                        .await
                        .effective_lang(&rt.bot);
                    let reply = if had_active || dropped > 0 {
                        format!(
                            "🛑 {} ({dropped})",
                            lang.pick(
                                "已停止当前任务并清空排队消息",
                                "Stopped active task & cleared queued messages",
                                "実行中のタスクを停止し待機キューをクリアしました",
                                "현재 작업을 중지하고 대기열을 비웠습니다",
                                "Aktive Aufgabe gestoppt & Warteschlange geleert",
                                "Tâche arrêtée et file d'attente vidée",
                                "Tarea detenida y cola vaciada",
                                "Текущая задача остановлена, очередь очищена",
                            )
                        )
                    } else {
                        lang.pick(
                            "ℹ️ 当前没有正在执行的任务。",
                            "ℹ️ No active task is running.",
                            "ℹ️ 実行中のタスクはありません。",
                            "ℹ️ 현재 실행 중인 작업이 없습니다.",
                            "ℹ️ Keine aktive Aufgabe.",
                            "ℹ️ Aucune tâche en cours.",
                            "ℹ️ No hay tareas en ejecución.",
                            "ℹ️ Нет активных задач.",
                        )
                        .to_string()
                    };
                    let _ = rt
                        .tg
                        .send_message(chat_id, &reply, false, Some(reply_to), None)
                        .await;
                });
                return;
            }

            // Spawn built-in commands asynchronously so getUpdates polling is never blocked
            if is_known_command_or_shortcut(text) {
                let rt = self.clone();
                let text_owned = text.to_string();
                tokio::spawn(async move {
                    let _ = handle_command_or_shortcut(&rt, &msg, &text_owned).await;
                });
                return;
            }
        }

        // Ignore completely empty updates (e.g. service messages) before queueing
        let has_content = msg.text.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false)
            || msg.caption.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false)
            || msg.photo.as_ref().map(|p| !p.is_empty()).unwrap_or(false)
            || msg.document.is_some()
            || msg.sticker.is_some();
        if !has_content {
            return;
        }

        // Enqueue in strict FIFO order without performing any network I/O on the poll loop
        let chat_id = msg.chat.id;
        let msg_id = msg.message_id;
        let job = ChatJob::IncomingMessage {
            chat_id,
            msg: Box::new(msg),
        };
        if let Err(reason) = self.queues.enqueue(self.clone(), job).await {
            let tg = self.tg.clone();
            tokio::spawn(async move {
                let _ = tg.send_message(chat_id, &reason, false, Some(msg_id), None).await;
            });
        }
    }
}
