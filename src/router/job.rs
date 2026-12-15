use chrono::Utc;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::agy::pty_runner::{
    format_compact_result_html, format_context_report_html, run_pty_slash_command,
};
use crate::agy::stream_runner::{run_agy_stream, AgyRunRequest, StreamProgress};
use crate::models::max_context_window;
use crate::profiles::{is_minimal_mode, resolve_effective_profile};
use crate::router::BotRuntime;
use crate::state::LastRunStats;
use crate::telegram::media::{extract_existing_image_paths, resolve_incoming_prompt};
use crate::telegram::render::{escape_html, render_markdown_chunks_for_telegram};
use crate::telegram::types::Message;
use crate::ui::cards::{
    build_progress_card_html, build_telemetry_blockquote_html, format_token_count, TelemetryInput,
};
use crate::ui::keyboards::{main_reply_keyboard_for_mode, progress_cancel_keyboard};

pub async fn execute_incoming_message_job(
    rt: &BotRuntime,
    msg: Message,
    cancel: CancellationToken,
) {
    let chat_id = msg.chat.id;
    let user_msg_id = msg.message_id;

    if cancel.is_cancelled() {
        return;
    }

    // Set 👀 reaction at job start so it is strictly ordered with the final clear
    rt.tg.set_message_reaction(chat_id, user_msg_id, Some("👀")).await;

    let prompt = tokio::select! {
        _ = cancel.cancelled() => {
            rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
            return;
        }
        res = resolve_incoming_prompt(&rt.tg, &rt.bot.temp_dir, &msg) => res,
    };

    let prompt = match prompt {
        Ok(Some(p)) => p,
        Ok(None) => {
            rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
            return;
        }
        Err(e) => {
            tracing::warn!(bot = %rt.bot.id, error = %e, "media resolution failed");
            let _ = rt
                .tg
                .send_message(
                    chat_id,
                    &format!("❌ 无法解析该消息附件：{e}"),
                    false,
                    Some(user_msg_id),
                    None,
                )
                .await;
            rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
            return;
        }
    };

    execute_prompt_job(rt, chat_id, user_msg_id, prompt, cancel).await;
}

pub async fn execute_pty_slash_job(
    rt: &BotRuntime,
    chat_id: i64,
    reply_to: i64,
    slash_cmd: &str,
    cancel: CancellationToken,
) {
    if cancel.is_cancelled() {
        return;
    }

    let _permit = tokio::select! {
        _ = cancel.cancelled() => return,
        p = rt.global_sem.acquire() => match p {
            Ok(permit) => permit,
            Err(_) => return,
        }
    };

    let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
    let lang = s.effective_lang(&rt.bot);
    if slash_cmd.starts_with("/compact") && s.conversation_id.is_none() {
        let _ = rt
            .tg
            .send_message(
                chat_id,
                lang.pick(
                    "ℹ️ 当前是全新会话（尚无历史上下文），无需压缩。",
                    "ℹ️ Brand new session with no history to compact yet.",
                    "ℹ️ 新規会話のため圧縮する履歴がありません。",
                    "ℹ️ 새 대화이므로 압축할 기록이 없습니다.",
                    "ℹ️ Neue Sitzung ohne Verlauf zum Komprimieren.",
                    "ℹ️ Nouvelle session sans historique à compacter.",
                    "ℹ️ Sesión nueva sin historial para compactar.",
                    "ℹ️ Новый диалог — сжимать пока нечего.",
                ),
                false,
                Some(reply_to),
                None,
            )
            .await;
        return;
    }
    let ws = s
        .settings
        .workspace
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| rt.bot.workspace.clone());

    let loading_msg = if slash_cmd == "/context" {
        lang.pick(
            "📐 正在查询上下文分布…",
            "📐 Inspecting context usage…",
            "📐 コンテキスト使用状況を確認中…",
            "📐 컨텍스트 사용량 조회 중…",
            "📐 Kontextnutzung wird geprüft…",
            "📐 Inspection du contexte…",
            "📐 Consultando uso de contexto…",
            "📐 Проверка использования контекста…",
        )
    } else {
        lang.pick(
            "🗜 正在压缩当前会话上下文…",
            "🗜 Compacting conversation context…",
            "🗜 会話コンテキストを圧縮中…",
            "🗜 대화 컨텍스트 압축 중…",
            "🗜 Kontext wird komprimiert…",
            "🗜 Compaction du contexte en cours…",
            "🗜 Compactando el contexto…",
            "🗜 Сжатие контекста диалога…",
        )
    };
    let placeholder = rt
        .tg
        .send_message(chat_id, loading_msg, false, Some(reply_to), None)
        .await
        .ok()
        .map(|m| m.message_id);

    let timeout_secs = if slash_cmd.starts_with("/compact") {
        60
    } else {
        30
    };

    let res = run_pty_slash_command(
        rt.defaults.agy_bin.clone(),
        ws,
        s.conversation_id.clone(),
        slash_cmd.to_string(),
        rt.bot.auto_compact_pct,
        timeout_secs,
        cancel,
    )
    .await;

    let final_html = match res {
        Ok(out) => {
            if slash_cmd.starts_with("/context") {
                format_context_report_html(&out, lang)
            } else if slash_cmd.starts_with("/compact") {
                format_compact_result_html(&out, lang)
            } else {
                format!(
                    "<b>{}</b>\n<pre><code>{}</code></pre>",
                    escape_html(slash_cmd),
                    escape_html(&out)
                )
            }
        }
        Err(e) => format!(
            "❌ <code>{}</code>: <code>{}</code>",
            escape_html(slash_cmd),
            escape_html(&e.to_string())
        ),
    };

    if let Some(pid) = placeholder {
        let _ = rt
            .tg
            .edit_message_text(chat_id, pid, &final_html, true, None)
            .await;
    } else {
        let _ = rt
            .tg
            .send_message(chat_id, &final_html, true, Some(reply_to), None)
            .await;
    }
}

async fn execute_prompt_job(
    rt: &BotRuntime,
    chat_id: i64,
    user_msg_id: i64,
    prompt: String,
    cancel: CancellationToken,
) {

    let session = rt.state.get_or_init_session(chat_id, &rt.bot).await;
    let lang = session.effective_lang(&rt.bot);
    let start_epoch = session.session_epoch;
    let started_unbound = session.conversation_id.is_none();
    let profile = resolve_effective_profile(&rt.defaults.profiles_file, &session);
    let minimal = is_minimal_mode(&rt.bot, &session, &profile);
    let hide_progress = minimal;
    let hide_telemetry = match session.settings.minimal_mode {
        Some(m) => m,
        None => !rt.bot.telemetry_post_prompt || profile.hide_telemetry,
    };
    let hide_intermediate = match session.settings.minimal_mode {
        Some(m) => m,
        None => rt.bot.hide_main_keyboard || profile.hide_intermediate,
    };

    let effective_prompt = if profile.memory_text.is_empty() {
        prompt
    } else {
        format!(
            "[Conversation Memory]\n{}\n\n[User Message]\n{}",
            profile.memory_text, prompt
        )
    };

    let workspace = session
        .settings
        .workspace
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| rt.bot.workspace.clone());

    let prev_active_tokens = session.active_input_tokens;
    let active_model = session.settings.model.clone();

    // Send progress card (unless minimal/silent mode hides progress)
    let progress_msg_id = if !hide_progress {
        let waking = lang.pick(
            "🚀 正在唤醒 AGY…",
            "🚀 Starting AGY…",
            "🚀 AGY を起動中…",
            "🚀 AGY 시작 중…",
            "🚀 AGY wird gestartet…",
            "🚀 Démarrage d'AGY…",
            "🚀 Iniciando AGY…",
            "🚀 Запуск AGY…",
        );
        let initial_html = build_progress_card_html(lang, &active_model, 0, waking, 0);
        let kb = progress_cancel_keyboard(lang);
        rt.tg
            .send_message(chat_id, &initial_html, true, Some(user_msg_id), Some(&kb))
            .await
            .ok()
            .map(|m| m.message_id)
    } else {
        rt.tg.send_chat_action(chat_id, "typing").await;
        None
    };

    // Acquire global single-account concurrency semaphore
    let _permit = tokio::select! {
        _ = cancel.cancelled() => {
            if let Some(pid) = progress_msg_id {
                rt.tg.delete_message(chat_id, pid).await;
            }
            rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
            return;
        }
        p = rt.global_sem.clone().acquire_owned() => match p {
            Ok(p) => p,
            Err(_) => {
                if let Some(pid) = progress_msg_id {
                    rt.tg.delete_message(chat_id, pid).await;
                }
                rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
                return;
            }
        }
    };

    let (prog_tx, mut prog_rx) = mpsc::unbounded_channel::<StreamProgress>();
    let ui_cancel = CancellationToken::new();
    let ui_cancel_child = ui_cancel.clone();
    let tg_ui = rt.tg.clone();
    let model_ui = active_model.clone();

    let ui_task = tokio::spawn(async move {
        let started = Instant::now();
        let mut last_step = lang
            .pick(
                "🧠 正在思考中…",
                "🧠 Thinking…",
                "🧠 思考中…",
                "🧠 생각하는 중…",
                "🧠 Denkt nach…",
                "🧠 Réflexion…",
                "🧠 Pensando…",
                "🧠 Думает…",
            )
            .to_string();
        let mut tool_calls = 0u64;
        let mut dirty = false;
        let mut tick = tokio::time::interval(Duration::from_millis(2000));
        let kb = progress_cancel_keyboard(lang);

        loop {
            tokio::select! {
                _ = ui_cancel_child.cancelled() => break,
                Some(ev) = prog_rx.recv() => {
                    match ev {
                        StreamProgress::StepText(s) => {
                            if s != last_step {
                                last_step = s;
                                dirty = true;
                            }
                        }
                        StreamProgress::ToolCallCount(n) => {
                            tool_calls = n;
                            dirty = true;
                        }
                        StreamProgress::SessionBound(cid) => {
                            tracing::debug!(conversation_id = %cid, "agy stream bound conversation");
                        }
                    }
                }
                _ = tick.tick() => {
                    if hide_progress {
                        tg_ui.send_chat_action(chat_id, "typing").await;
                    } else if let Some(pid) = progress_msg_id {
                        if dirty || started.elapsed().as_secs().is_multiple_of(4) {
                            let html = build_progress_card_html(
                                lang,
                                &model_ui,
                                started.elapsed().as_secs(),
                                &last_step,
                                tool_calls,
                            );
                            let _ = tg_ui.edit_message_text(chat_id, pid, &html, true, Some(&kb)).await;
                            dirty = false;
                        }
                    }
                }
            }
        }
    });

    let req = AgyRunRequest {
        prompt: effective_prompt,
        conversation_id: session.conversation_id.clone(),
        settings: session.settings.clone(),
        workspace: workspace.clone(),
        auto_compact_pct: rt.bot.auto_compact_pct,
    };

    let run_res = run_agy_stream(&rt.defaults, &req, Some(prog_tx), cancel.clone()).await;

    ui_cancel.cancel();
    let _ = ui_task.await;
    if let Some(pid) = progress_msg_id {
        rt.tg.delete_message(chat_id, pid).await;
    }

    match run_res {
        Ok(result) => {
            let used_model = result
                .model
                .clone()
                .unwrap_or_else(|| session.settings.model.clone());
            let max_ctx = max_context_window(&used_model);
            let ctx_pct = result.active_input_tokens.map(|t| {
                ((t as f64 / max_ctx as f64) * 100.0).round().min(100.0) as u8
            });

            // Persist session stats & conversation_id (guarded by session_epoch against mid-flight /new or /resume)
            let updated_session = rt
                .state
                .mutate_session(chat_id, &rt.bot, |s| {
                    if let Some(ref u) = result.usage {
                        s.usage_totals.add(u);
                    }
                    if s.session_epoch == start_epoch {
                        if started_unbound && s.conversation_id.is_none() {
                            if let Some(ref cid) = result.conversation_id {
                                s.conversation_id = Some(cid.clone());
                            }
                        }
                        if let Some(active) = result.active_input_tokens {
                            s.active_input_tokens = Some(active);
                            s.context_tokens = Some(format_token_count(active));
                        }
                        if let Some(pct) = ctx_pct {
                            s.context_percentage = Some(pct);
                        }
                        s.last_run = Some(LastRunStats {
                            model: Some(used_model.clone()),
                            usage: result.usage.clone(),
                            duration_ms: Some(result.duration_ms),
                            num_turns: result.num_turns,
                            tool_calls: result.tool_calls,
                            status: result.status.clone(),
                            completed_at: Some(Utc::now().to_rfc3339()),
                        });
                    }
                })
                .await
                .unwrap_or(session);

            // Optional intermediate text (escaped plain text inside expandable blockquote:
            // guarantees no nested <blockquote> and strictly <= 3500 chars)
            if !hide_intermediate {
                if let Some(ref inter) = result.intermediate_text {
                    // Truncate *before* HTML escaping so entities like `&amp;` are never split mid-way.
                    let mut safe_body = String::new();
                    let mut budget_utf16 = 0usize;
                    let mut truncated = false;
                    for (idx, ch) in inter.chars().enumerate() {
                        if idx >= 1500 {
                            truncated = true;
                            break;
                        }
                        let piece = match ch {
                            '&' => "&amp;",
                            '<' => "&lt;",
                            '>' => "&gt;",
                            _ => "",
                        };
                        let add_u16 = if piece.is_empty() {
                            ch.len_utf16()
                        } else {
                            piece.len()
                        };
                        if budget_utf16 + add_u16 > 3400 {
                            truncated = true;
                            break;
                        }
                        if piece.is_empty() {
                            safe_body.push(ch);
                        } else {
                            safe_body.push_str(piece);
                        }
                        budget_utf16 += add_u16;
                    }
                    if truncated {
                        safe_body.push('…');
                    }
                    let proc_title = lang.pick(
                        "过程输出",
                        "Intermediate Output",
                        "途中経過",
                        "진행 출력",
                        "Zwischenausgabe",
                        "Sortie intermédiaire",
                        "Salida intermedia",
                        "Промежуточный вывод",
                    );
                    let html = format!(
                        "<blockquote expandable>💭 <b>{proc_title}</b>\n{safe_body}</blockquote>"
                    );
                    let _ = rt.tg.send_message(chat_id, &html, true, None, None).await;
                }
            }

            // Chunk & render final reply
            let max_chars = rt.defaults.max_message_chars;
            let rendered_chunks = render_markdown_chunks_for_telegram(&result.text, max_chars);
            let show_telemetry = !hide_telemetry;
            let telemetry_html = if show_telemetry {
                Some(build_telemetry_blockquote_html(&TelemetryInput {
                    lang,
                    title: lang.pick("运行", "Run", "実行", "실행", "Lauf", "Exéc.", "Ejec.", "Запуск"),
                    model: &used_model,
                    duration_ms: result.duration_ms,
                    tool_calls: result.tool_calls,
                    active_tokens: result.active_input_tokens,
                    prev_active_tokens,
                    turn_usage: result.usage.as_ref(),
                    session_totals: &updated_session.usage_totals,
                    session_turns: result.num_turns,
                    session_duration_ms: result.session_duration_ms,
                }))
            } else {
                None
            };

            let reply_kb = main_reply_keyboard_for_mode(minimal, lang);
            let total_chunks = rendered_chunks.len();
            for (idx, (mut body, is_html)) in rendered_chunks.into_iter().enumerate() {
                let is_last = idx + 1 == total_chunks;
                let mut attached_telemetry = false;
                if is_last && is_html {
                    if let Some(ref tel) = telemetry_html {
                        if body.encode_utf16().count() + tel.encode_utf16().count() + 2 <= 4050 {
                            body.push_str("\n\n");
                            body.push_str(tel);
                            attached_telemetry = true;
                        }
                    }
                }
                let markup = if is_last { Some(&reply_kb) } else { None };
                let reply_to = if idx == 0 { Some(user_msg_id) } else { None };
                if let Err(e) = rt.tg.send_message(chat_id, &body, is_html, reply_to, markup).await {
                    tracing::error!(bot = %rt.bot.id, error = %e, "failed sending reply chunk");
                }
                if is_last && !attached_telemetry {
                    if let Some(ref tel) = telemetry_html {
                        let _ = rt.tg.send_message(chat_id, tel, true, None, None).await;
                    }
                }
            }

            // Auto-send any local generated images mentioned in the response (excluding user temp_dir inputs)
            for img_path in extract_existing_image_paths(&result.text, &rt.bot.temp_dir, 4) {
                let caption = img_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| format!("🖼️ {s}"));
                if let Err(e) = rt
                    .tg
                    .send_photo(chat_id, &img_path, caption.as_deref())
                    .await
                {
                    tracing::warn!(
                        bot = %rt.bot.id,
                        path = %img_path.display(),
                        error = %e,
                        "failed sending generated image"
                    );
                }
            }

            // Auto-compaction is now handled natively inside `agy` via `AGY_CLI_AUTO_COMPACT_OVERRIDE`
            // passed in `AgyRunRequest`, avoiding an extra post-turn PTY spawn.
            let _ = workspace;
        }
        Err(e) => {
            let err_title = lang.pick(
                "执行中断或失败",
                "Execution interrupted or failed",
                "実行が中断または失敗しました",
                "실행 중단 또는 실패",
                "Ausführung abgebrochen oder fehlgeschlagen",
                "Exécution interrompue ou échouée",
                "Ejecución interrumpida o fallida",
                "Выполнение прервано или завершилось ошибкой",
            );
            let msg = format!("❌ <b>{err_title}</b>\n<code>{}</code>", escape_html(&e.to_string()));
            let _ = rt
                .tg
                .send_message(chat_id, &msg, true, Some(user_msg_id), None)
                .await;
        }
    }

    // Always clear 👀 reaction upon completion
    rt.tg.set_message_reaction(chat_id, user_msg_id, None).await;
}
