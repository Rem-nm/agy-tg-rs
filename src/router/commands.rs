use std::path::PathBuf;

use crate::agy::db::{find_conversation, list_recent_conversations};
use crate::agy::usage::run_native_quota_html;
use crate::i18n::Lang;
use crate::models::{
    find_family_for_model, find_variant_by_model, model_label, resolve_model_for_effort,
    EFFORT_LEVELS, EXEC_MODES,
};
use crate::profiles::{
    append_memory_line, create_template_memory_file, is_minimal_mode, overwrite_memory_file,
    resolve_effective_profile,
};
use crate::router::queue::ChatJob;
use crate::router::BotRuntime;
use crate::telegram::render::escape_html;
use crate::telegram::types::Message;
use crate::ui::keyboards::{
    effort_keyboard, language_keyboard, main_menu_keyboard, main_reply_keyboard,
    main_reply_keyboard_for_mode, memory_menu_keyboard, mode_keyboard, model_families_keyboard,
    model_variants_keyboard, registered_commands, sessions_keyboard,
};
use crate::ui::screens::{help_text, main_menu_text, memory_panel_text, status_text};

pub enum CommandOutcome {
    Handled,
    NotACommand,
}

/// Fast synchronous check for `/stop` / `🛑 Stop` so the polling loop can cancel active work immediately.
pub fn is_stop_command(raw_text: &str) -> bool {
    let trimmed = raw_text.trim();
    if trimmed == "🛑 Stop" {
        return true;
    }
    if !trimmed.starts_with('/') {
        return false;
    }
    let raw_cmd = trimmed.split_whitespace().next().unwrap_or("");
    let cmd = raw_cmd.split('@').next().unwrap_or("").to_ascii_lowercase();
    matches!(cmd.as_str(), "/stop" | "/cancel")
}

/// Fast synchronous check for known built-in commands/shortcuts so the polling loop
/// can spawn them asynchronously without blocking `getUpdates`.
pub fn is_known_command_or_shortcut(raw_text: &str) -> bool {
    let trimmed = raw_text.trim();
    if matches!(trimmed, "✨ New" | "🛑 Stop" | "📊 Quota" | "📋 Menu") {
        return true;
    }
    if !trimmed.starts_with('/') {
        return false;
    }
    let raw_cmd = trimmed.split_whitespace().next().unwrap_or("");
    let cmd = raw_cmd.split('@').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        cmd.as_str(),
        "/start"
            | "/menu"
            | "/help"
            | "/new"
            | "/stop"
            | "/cancel"
            | "/status"
            | "/usage"
            | "/tokens"
            | "/model"
            | "/effort"
            | "/mode"
            | "/minimal"
            | "/memory"
            | "/lang"
            | "/language"
            | "/sandbox"
            | "/workspace"
            | "/session"
            | "/sessions"
            | "/resume"
            | "/continue"
            | "/title"
            | "/quota"
            | "/context"
            | "/compact"
    )
}

pub async fn handle_command_or_shortcut(
    rt: &BotRuntime,
    msg: &Message,
    raw_text: &str,
) -> CommandOutcome {
    let trimmed = raw_text.trim();
    let chat_id = msg.chat.id;

    // 1. Handle persistent bottom 4 English buttons
    match trimmed {
        "✨ New" => {
            cmd_new(rt, chat_id, msg.message_id).await;
            return CommandOutcome::Handled;
        }
        "🛑 Stop" => {
            cmd_stop(rt, chat_id, msg.message_id).await;
            return CommandOutcome::Handled;
        }
        "📊 Quota" => {
            cmd_quota(rt, chat_id, msg.message_id).await;
            return CommandOutcome::Handled;
        }
        "📋 Menu" => {
            cmd_menu(rt, chat_id).await;
            return CommandOutcome::Handled;
        }
        _ => {}
    }

    if !trimmed.starts_with('/') {
        return CommandOutcome::NotACommand;
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let raw_cmd = parts.next().unwrap_or("");
    let arg = parts.next().map(str::trim).unwrap_or("");
    // Strip optional @bot_username suffix
    let cmd = raw_cmd.split('@').next().unwrap_or("").to_ascii_lowercase();

    match cmd.as_str() {
        "/start" | "/menu" => cmd_menu(rt, chat_id).await,
        "/help" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            let kb = main_reply_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .send_message(chat_id, &help_text(&rt.bot, lang), true, None, Some(&kb))
                .await;
        }
        "/new" => cmd_new(rt, chat_id, msg.message_id).await,
        "/stop" | "/cancel" => cmd_stop(rt, chat_id, msg.message_id).await,
        "/status" | "/usage" | "/tokens" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let q = rt.queues.pending_count(chat_id).await;
            let _ = rt
                .tg
                .send_message(
                    chat_id,
                    &status_text(&rt.bot, &rt.defaults, &s, q),
                    true,
                    Some(msg.message_id),
                    None,
                )
                .await;
        }
        "/model" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            if arg.is_empty() {
                let lang = s.effective_lang(&rt.bot);
                let kb = model_families_keyboard(&s.settings.model, lang);
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!(
                            "🤖 <b>{}</b> (1/2)\n{}: <code>{}</code>",
                            lang.pick("选择模型系列", "Select Model Family", "モデル系列を選択", "모델 계열 선택", "Modellfamilie wählen", "Choisir une famille de modèles", "Elegir familia de modelos", "Выберите семейство моделей"),
                            lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuel", "Actual", "Текущая"),
                            escape_html(&model_label(&s.settings.model))
                        ),
                        true,
                        None,
                        Some(&kb),
                    )
                    .await;
            } else {
                let synced_effort = find_variant_by_model(arg).and_then(|(_, v)| v.effort);
                let _ = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.settings.model = arg.to_string();
                        if let Some(eff) = synced_effort {
                            st.settings.effort = eff.to_string();
                        }
                    })
                    .await;
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!("✅ 模型已切换为：<code>{}</code>", escape_html(&model_label(arg))),
                        true,
                        Some(msg.message_id),
                        None,
                    )
                    .await;
            }
        }
        "/effort" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            if arg.is_empty() {
                if let Some(family) = find_family_for_model(&s.settings.model) {
                    let kb = model_variants_keyboard(family, &s.settings.model, lang);
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!(
                                "🧠 <b>{}</b>\n{}: <code>{}</code>",
                                escape_html(family.label),
                                lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuel", "Actual", "Текущая"),
                                escape_html(&model_label(&s.settings.model))
                            ),
                            true,
                            None,
                            Some(&kb),
                        )
                        .await;
                } else {
                    let kb = effort_keyboard(&s.settings.effort, lang);
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!(
                                "🧠 <b>{}</b> (<code>{}</code>)",
                                lang.pick("选择推理深度", "Reasoning Effort", "推論深度", "추론 깊이", "Denktiefe", "Profondeur", "Nivel de esfuerzo", "Глубина анализа"),
                                escape_html(&s.settings.effort)
                            ),
                            true,
                            None,
                            Some(&kb),
                        )
                        .await;
                }
            } else if EFFORT_LEVELS.contains(&arg.to_ascii_lowercase().as_str()) {
                let val = arg.to_ascii_lowercase();
                let updated = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.settings.effort = val.clone();
                        if let Some(mapped) = resolve_model_for_effort(&st.settings.model, &val) {
                            st.settings.model = mapped.to_string();
                        }
                    })
                    .await;
                let label = updated
                    .map(|u| model_label(&u.settings.model))
                    .unwrap_or_else(|_| val.clone());
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!("✅ 推理深度已设为：<code>{val}</code>（{}）", escape_html(&label)),
                        true,
                        Some(msg.message_id),
                        None,
                    )
                    .await;
            } else {
                let _ = rt
                    .tg
                    .send_message(chat_id, "⚠️ 可选值：<code>low</code> / <code>medium</code> / <code>high</code> / <code>xhigh</code>", true, Some(msg.message_id), None)
                    .await;
            }
        }
        "/mode" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            if arg.is_empty() {
                let kb = mode_keyboard(&s.settings.mode, lang);
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!(
                            "⚙️ <b>{}</b> (<code>{}</code>)",
                            lang.pick("选择执行模式", "Execution Mode", "実行モード", "실행 모드", "Ausführungsmodus", "Mode d'exécution", "Modo de ejecución", "Режим выполнения"),
                            escape_html(&s.settings.mode)
                        ),
                        true,
                        None,
                        Some(&kb),
                    )
                    .await;
            } else if EXEC_MODES.contains(&arg.to_ascii_lowercase().as_str()) {
                let val = arg.to_ascii_lowercase();
                let _ = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| st.settings.mode = val.clone())
                    .await;
                let _ = rt
                    .tg
                    .send_message(chat_id, &format!("✅ 执行模式已设为：<code>{val}</code>"), true, Some(msg.message_id), None)
                    .await;
            } else {
                let _ = rt
                    .tg
                    .send_message(chat_id, "⚠️ 可选值：<code>accept-edits</code> / <code>auto</code> / <code>plan</code>", true, Some(msg.message_id), None)
                    .await;
            }
        }
        "/sandbox" => {
            let next = match arg.to_ascii_lowercase().as_str() {
                "on" | "1" | "true" => Some(true),
                "off" | "0" | "false" => Some(false),
                "" => None,
                _ => {
                    let _ = rt
                        .tg
                        .send_message(chat_id, "用法：<code>/sandbox on</code> 或 <code>/sandbox off</code>", true, Some(msg.message_id), None)
                        .await;
                    return CommandOutcome::Handled;
                }
            };
            let updated = rt
                .state
                .mutate_session(chat_id, &rt.bot, |st| {
                    st.settings.sandbox = next.unwrap_or(!st.settings.sandbox);
                })
                .await;
            if let Ok(st) = updated {
                let label = if st.settings.sandbox { "开启 🔒" } else { "关闭 🔓" };
                let _ = rt
                    .tg
                    .send_message(chat_id, &format!("✅ 沙箱状态：<b>{label}</b>"), true, Some(msg.message_id), None)
                    .await;
            }
        }
        "/workspace" => {
            if arg.is_empty() {
                let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
                let ws = s
                    .settings
                    .workspace
                    .unwrap_or_else(|| rt.bot.workspace.display().to_string());
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!("📁 当前工作区：<code>{}</code>\n用法：<code>/workspace /路径</code>", escape_html(&ws)),
                        true,
                        Some(msg.message_id),
                        None,
                    )
                    .await;
            } else {
                let p = PathBuf::from(arg);
                if p.is_dir() {
                    let _ = rt
                        .state
                        .mutate_session(chat_id, &rt.bot, |st| {
                            st.settings.workspace = Some(p.display().to_string());
                        })
                        .await;
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!("✅ 工作区已切换为：<code>{}</code>", escape_html(&p.display().to_string())),
                            true,
                            Some(msg.message_id),
                            None,
                        )
                        .await;
                } else {
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!("❌ 目录不存在：<code>{}</code>", escape_html(arg)),
                            true,
                            Some(msg.message_id),
                            None,
                        )
                        .await;
                }
            }
        }
        "/session" | "/sessions" => cmd_sessions(rt, chat_id).await,
        "/resume" => {
            if rt.bot.pinned_conversation_id.is_some() {
                let _ = rt
                    .tg
                    .send_message(chat_id, "🔒 当前 Bot 已配置固定绑定会话，不支持切换。", false, Some(msg.message_id), None)
                    .await;
                return CommandOutcome::Handled;
            }
            if arg.is_empty() {
                cmd_sessions(rt, chat_id).await;
            } else {
                match find_conversation(&rt.defaults.agy_db_path, arg) {
                    Ok(Some(c)) => {
                        let _ = rt
                            .state
                            .mutate_session(chat_id, &rt.bot, |st| {
                                st.conversation_id = Some(c.conversation_id.clone());
                                st.conversation_title = if c.title.is_empty() { None } else { Some(c.title.clone()) };
                                st.conversation_step_count = Some(c.step_count.max(0) as u64);
                                st.session_epoch = st.session_epoch.wrapping_add(1);
                            })
                            .await;
                        let _ = rt
                            .tg
                            .send_message(
                                chat_id,
                                &format!(
                                    "✅ 已切换至会话：<b>{}</b>\nID：<code>{}</code>",
                                    escape_html(if c.title.is_empty() { "未命名" } else { &c.title }),
                                    escape_html(&c.conversation_id)
                                ),
                                true,
                                Some(msg.message_id),
                                None,
                            )
                            .await;
                    }
                    Ok(None) => {
                        let _ = rt
                            .tg
                            .send_message(chat_id, &format!("❌ 未找到匹配的会话：<code>{}</code>", escape_html(arg)), true, Some(msg.message_id), None)
                            .await;
                    }
                    Err(e) => {
                        let _ = rt
                            .tg
                            .send_message(chat_id, &format!("❌ 读取会话库失败：{e}"), false, Some(msg.message_id), None)
                            .await;
                    }
                }
            }
        }
        "/continue" => {
            if rt.bot.pinned_conversation_id.is_some() {
                let _ = rt
                    .tg
                    .send_message(chat_id, "🔒 当前 Bot 已绑定固定会话，直接发消息即可继续。", false, Some(msg.message_id), None)
                    .await;
                return CommandOutcome::Handled;
            }
            match list_recent_conversations(&rt.defaults.agy_db_path, 1) {
                Ok(list) if !list.is_empty() => {
                    let c = &list[0];
                    let _ = rt
                        .state
                        .mutate_session(chat_id, &rt.bot, |st| {
                            st.conversation_id = Some(c.conversation_id.clone());
                            st.conversation_title = if c.title.is_empty() { None } else { Some(c.title.clone()) };
                            st.session_epoch = st.session_epoch.wrapping_add(1);
                        })
                        .await;
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!(
                                "✅ 已恢复最近会话：<b>{}</b> (<code>{}</code>)",
                                escape_html(if c.title.is_empty() { "未命名" } else { &c.title }),
                                escape_html(&c.conversation_id.chars().take(12).collect::<String>())
                            ),
                            true,
                            Some(msg.message_id),
                            None,
                        )
                        .await;
                }
                _ => {
                    let _ = rt
                        .tg
                        .send_message(chat_id, "未找到可恢复的历史会话。", false, Some(msg.message_id), None)
                        .await;
                }
            }
        }
        "/title" => {
            if arg.is_empty() {
                let _ = rt
                    .tg
                    .send_message(chat_id, "用法：<code>/title 新标题</code>", true, Some(msg.message_id), None)
                    .await;
            } else {
                let _ = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.conversation_title = Some(arg.to_string());
                    })
                    .await;
                let _ = rt
                    .tg
                    .send_message(chat_id, &format!("✅ 会话显示标题已更新为：<b>{}</b>", escape_html(arg)), true, Some(msg.message_id), None)
                    .await;
            }
        }
        "/minimal" => {
            let cur = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let cur_prof = resolve_effective_profile(&rt.defaults.profiles_file, &cur);
            let next_minimal = match arg.to_ascii_lowercase().as_str() {
                "on" | "1" | "true" | "chat" | "极简" => true,
                "off" | "0" | "false" | "normal" | "正常" => false,
                "" => !is_minimal_mode(&rt.bot, &cur, &cur_prof),
                _ => {
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            "用法：<code>/minimal</code>（一键切换）或 <code>/minimal on|off</code>",
                            true,
                            Some(msg.message_id),
                            None,
                        )
                        .await;
                    return CommandOutcome::Handled;
                }
            };
            let _ = rt
                .state
                .mutate_session(chat_id, &rt.bot, |st| {
                    st.settings.minimal_mode = Some(next_minimal);
                })
                .await;
            let lang = cur.effective_lang(&rt.bot);
            let reply_kb = main_reply_keyboard_for_mode(next_minimal, lang);
            let notice = if next_minimal {
                lang.pick(
                    "🍃 已切换为 <b>极简模式（聊天）</b>：隐藏底部键盘、进度卡片与统计卡片。发送 <code>/minimal</code> 或 <code>/menu</code> 可随时切回正常模式。",
                    "🍃 Switched to <b>Minimal Mode</b>: bottom keyboard, progress & telemetry hidden. Send <code>/minimal</code> or <code>/menu</code> to restore.",
                    "🍃 <b>ミニマルモード</b>に切替えました。<code>/minimal</code> または <code>/menu</code> でいつでも戻せます。",
                    "🍃 <b>미니멀 모드</b>로 전환했습니다. <code>/minimal</code> 또는 <code>/menu</code>로 복원할 수 있습니다.",
                    "🍃 <b>Minimalmodus</b> aktiviert. Mit <code>/minimal</code> oder <code>/menu</code> zurückschalten.",
                    "🍃 <b>Mode minimal</b> activé. Envoyez <code>/minimal</code> ou <code>/menu</code> pour restaurer.",
                    "🍃 <b>Modo minimalista</b> activado. Envía <code>/minimal</code> o <code>/menu</code> para restaurar.",
                    "🍃 Включён <b>минимальный режим</b>. Отправьте <code>/minimal</code> или <code>/menu</code> для возврата.",
                )
            } else {
                lang.pick(
                    "📋 已切换为 <b>正常模式</b>：恢复底部快捷按钮、实时进度卡片与统计卡片。",
                    "📋 Switched to <b>Normal Mode</b>: restored bottom buttons, progress & telemetry cards.",
                    "📋 <b>通常モード</b>に切替えました。下部ボタンとカードを表示します。",
                    "📋 <b>일반 모드</b>로 전환했습니다. 하단 버튼과 카드를 다시 표시합니다.",
                    "📋 <b>Normalmodus</b> aktiviert: Tasten und Karten wieder aktiv.",
                    "📋 <b>Mode normal</b> activé : boutons et cartes restaurés.",
                    "📋 <b>Modo normal</b> activado: botones y tarjetas restaurados.",
                    "📋 Включён <b>обычный режим</b>: кнопки и карточки восстановлены.",
                )
            };
            let _ = rt
                .tg
                .send_message(chat_id, notice, true, Some(msg.message_id), Some(&reply_kb))
                .await;
        }
        "/lang" | "/language" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let cur_lang = s.effective_lang(&rt.bot);
            if arg.is_empty() {
                let kb = language_keyboard(cur_lang);
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!(
                            "🌐 <b>{}</b>\n{}: <code>{}</code>",
                            cur_lang.pick("选择界面语言", "Select Interface Language", "表示言語を選択", "인터페이스 언어 선택", "Sprache wählen", "Choisir la langue", "Seleccionar idioma", "Выбрать язык"),
                            cur_lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuelle", "Actual", "Текущий"),
                            cur_lang.native_name()
                        ),
                        true,
                        Some(msg.message_id),
                        Some(&kb),
                    )
                    .await;
            } else if let Some(new_lang) = Lang::parse_loose(arg) {
                let _ = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.settings.language = Some(new_lang);
                    })
                    .await;
                let _ = rt.tg.set_my_commands(&registered_commands(new_lang)).await;
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        &format!("🌐 ✅ {}", new_lang.native_name()),
                        true,
                        Some(msg.message_id),
                        None,
                    )
                    .await;
            } else {
                let _ = rt
                    .tg
                    .send_message(
                        chat_id,
                        "Supported: <code>zh</code> · <code>en</code> · <code>ja</code> · <code>ko</code> · <code>de</code> · <code>fr</code> · <code>es</code> · <code>ru</code>",
                        true,
                        Some(msg.message_id),
                        None,
                    )
                    .await;
            }
        }
        "/memory" => {
            cmd_memory(rt, chat_id, msg.message_id, arg).await;
        }
        "/quota" => cmd_quota(rt, chat_id, msg.message_id).await,
        "/context" => {
            let lang = rt
                .state
                .get_or_init_session(chat_id, &rt.bot)
                .await
                .effective_lang(&rt.bot);
            let loading = lang.pick(
                "📐 正在查询上下文分布…",
                "📐 Inspecting context usage…",
                "📐 コンテキスト使用状況を確認中…",
                "📐 컨텍스트 사용량 조회 중…",
                "📐 Kontextnutzung wird geprüft…",
                "📐 Inspection du contexte…",
                "📐 Consultando uso de contexto…",
                "📐 Проверка использования контекста…",
            );
            enqueue_pty_tool(rt, chat_id, msg.message_id, "/context", loading).await;
        }
        "/compact" => {
            let lang = rt
                .state
                .get_or_init_session(chat_id, &rt.bot)
                .await
                .effective_lang(&rt.bot);
            let loading = lang.pick(
                "🗜 正在压缩当前会话上下文…",
                "🗜 Compacting conversation context…",
                "🗜 会話コンテキストを圧縮中…",
                "🗜 대화 컨텍스트 압축 중…",
                "🗜 Kontext wird komprimiert…",
                "🗜 Compaction du contexte en cours…",
                "🗜 Compactando el contexto…",
                "🗜 Сжатие контекста диалога…",
            );
            enqueue_pty_tool(rt, chat_id, msg.message_id, "/compact", loading).await;
        }
        // Unknown slash command: pass through to AGY as a prompt (e.g. /plan, /grill-me, /rem)
        _ => return CommandOutcome::NotACommand,
    }

    CommandOutcome::Handled
}

pub async fn cmd_menu(rt: &BotRuntime, chat_id: i64) {
    let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
    let text = main_menu_text(&rt.bot, &rt.defaults, &s);
    let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
    if let Ok(sent) = rt.tg.send_message(chat_id, &text, true, None, Some(&kb)).await {
        let _ = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| {
                st.last_menu_message_id = Some(sent.message_id);
            })
            .await;
    }
}

pub async fn cmd_memory(rt: &BotRuntime, chat_id: i64, reply_to: i64, arg: &str) {
    let trimmed = arg.trim();
    if trimmed.is_empty() {
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
        let kb = memory_menu_keyboard(!prof.memory_text.is_empty(), lang);
        let _ = rt
            .tg
            .send_message(chat_id, &memory_panel_text(&rt.defaults, &s, lang), true, Some(reply_to), Some(&kb))
            .await;
        return;
    }

    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let sub = parts.next().unwrap_or("").to_ascii_lowercase();
    let rest = parts.next().map(str::trim).unwrap_or("");

    match sub.as_str() {
        "show" | "view" => {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
            let text = if prof.memory_text.is_empty() {
                "当前未加载专属记忆。发送 <code>/memory</code> 打开面板可一键挂载或新建。".to_string()
            } else {
                let body: String = prof.memory_text.chars().take(3400).collect();
                format!("📝 <b>当前专属记忆内容</b>\n<pre>{}</pre>", escape_html(&body))
            };
            let _ = rt.tg.send_message(chat_id, &text, true, Some(reply_to), None).await;
        }
        "off" | "detach" | "disable" => {
            let _ = rt
                .state
                .mutate_session(chat_id, &rt.bot, |st| {
                    st.settings.memory_file = None;
                    st.settings.memory_disabled = true;
                })
                .await;
            let _ = rt
                .tg
                .send_message(chat_id, "🚫 已卸下当前会话的专属记忆（原文件保留在磁盘中）。", false, Some(reply_to), None)
                .await;
        }
        "add" | "append" => {
            if rest.is_empty() {
                let _ = rt
                    .tg
                    .send_message(chat_id, "用法：<code>/memory add 记住我偏好简洁中文回复</code>", true, Some(reply_to), None)
                    .await;
                return;
            }
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
            let target_path = match prof.memory_source {
                Some(p) => Ok(p),
                None => {
                    let stem = s
                        .conversation_id
                        .clone()
                        .unwrap_or_else(|| format!("chat_{}_{}", rt.bot.id, chat_id));
                    create_template_memory_file(
                        &rt.defaults.profiles_file,
                        &stem,
                        s.conversation_title.as_deref(),
                        lang,
                    )
                }
            };
            match target_path.and_then(|p| append_memory_line(&p, rest).map(|_| p)) {
                Ok(p) => {
                    let path_str = p.display().to_string();
                    let _ = rt
                        .state
                        .mutate_session(chat_id, &rt.bot, |st| {
                            st.settings.memory_file = Some(path_str.clone());
                            st.settings.memory_disabled = false;
                        })
                        .await;
                    let fname = p.file_name().and_then(|x| x.to_str()).unwrap_or("memory.md");
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!(
                                "✅ {} (<code>{}</code>):\n• {}",
                                lang.pick("已写入专属记忆（下轮生效）", "Saved to memory (active next turn)", "メモリに追記しました", "메모리에 추가했습니다", "Im Speicher gesichert", "Ajouté à la mémoire", "Añadido a la memoria", "Добавлено в память"),
                                escape_html(fname),
                                escape_html(rest)
                            ),
                            true,
                            Some(reply_to),
                            None,
                        )
                        .await;
                }
                Err(e) => {
                    let _ = rt
                        .tg
                        .send_message(chat_id, &format!("❌ {e}"), false, Some(reply_to), None)
                        .await;
                }
            }
        }
        "set" => {
            if rest.is_empty() {
                let _ = rt
                    .tg
                    .send_message(chat_id, "<code>/memory set ...</code>", true, Some(reply_to), None)
                    .await;
                return;
            }
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
            let target_path = match prof.memory_source {
                Some(p) => Ok(p),
                None => {
                    let stem = s
                        .conversation_id
                        .clone()
                        .unwrap_or_else(|| format!("chat_{}_{}", rt.bot.id, chat_id));
                    create_template_memory_file(
                        &rt.defaults.profiles_file,
                        &stem,
                        s.conversation_title.as_deref(),
                        lang,
                    )
                }
            };
            match target_path.and_then(|p| overwrite_memory_file(&p, rest).map(|_| p)) {
                Ok(p) => {
                    let path_str = p.display().to_string();
                    let _ = rt
                        .state
                        .mutate_session(chat_id, &rt.bot, |st| {
                            st.settings.memory_file = Some(path_str.clone());
                            st.settings.memory_disabled = false;
                        })
                        .await;
                    let fname = p.file_name().and_then(|x| x.to_str()).unwrap_or("memory.md");
                    let _ = rt
                        .tg
                        .send_message(
                            chat_id,
                            &format!(
                                "✅ {} (<code>{}</code>)",
                                lang.pick("已覆盖更新专属记忆", "Updated memory file", "メモリを更新しました", "메모리를 업데이트했습니다", "Speicher aktualisiert", "Mémoire mise à jour", "Memoria actualizada", "Память обновлена"),
                                escape_html(fname)
                            ),
                            true,
                            Some(reply_to),
                            None,
                        )
                        .await;
                }
                Err(e) => {
                    let _ = rt
                        .tg
                        .send_message(chat_id, &format!("❌ {e}"), false, Some(reply_to), None)
                        .await;
                }
            }
        }
        _ => {
            let _ = rt
                .tg
                .send_message(
                    chat_id,
                    "用法：\n• <code>/memory</code> — 打开专属记忆管理面板\n• <code>/memory add 内容</code> — 追加一条记忆\n• <code>/memory set 内容</code> — 覆盖完整记忆\n• <code>/memory show</code> — 查看当前记忆\n• <code>/memory off</code> — 卸下当前记忆",
                    true,
                    Some(reply_to),
                    None,
                )
                .await;
        }
    }
}

pub async fn cmd_new(rt: &BotRuntime, chat_id: i64, reply_to: i64) {
    let cur_lang = rt
        .state
        .get_or_init_session(chat_id, &rt.bot)
        .await
        .effective_lang(&rt.bot);
    if rt.bot.pinned_conversation_id.is_some() {
        let _ = rt
            .tg
            .send_message(
                chat_id,
                cur_lang.pick(
                    "🔒 当前 Bot 绑定了固定会话，不能新建独立会话。",
                    "🔒 This bot is pinned to a fixed conversation.",
                    "🔒 この Bot は固定会話にバインドされています。",
                    "🔒 이 봇은 고정 대화에 연결되어 있습니다.",
                    "🔒 Dieser Bot ist an eine feste Sitzung gebunden.",
                    "🔒 Ce bot est épinglé à une conversation fixe.",
                    "🔒 Este bot está fijado a una conversación.",
                    "🔒 Этот бот закреплён за постоянным диалогом.",
                ),
                false,
                Some(reply_to),
                None,
            )
            .await;
        return;
    }
    let updated = rt
        .state
        .mutate_session(chat_id, &rt.bot, |st| {
            st.conversation_id = None;
            st.conversation_title = None;
            st.conversation_step_count = None;
            st.active_input_tokens = None;
            st.context_tokens = None;
            st.context_percentage = None;
            st.settings.memory_file = None;
            st.settings.memory_disabled = false;
            st.session_epoch = st.session_epoch.wrapping_add(1);
        })
        .await;
    let s = updated.unwrap_or_default();
    let kb = main_reply_keyboard(&rt.bot, &rt.defaults, &s);
    let _ = rt
        .tg
        .send_message(
            chat_id,
            cur_lang.pick(
                "✨ 已开启全新会话，直接发送消息即可开始。",
                "✨ Started a fresh conversation. Send any message to begin.",
                "✨ 新しい会話を開始しました。メッセージを送ってください。",
                "✨ 새 대화를 시작했습니다. 메시지를 보내 시작하세요.",
                "✨ Neue Sitzung gestartet. Sende einfach eine Nachricht.",
                "✨ Nouvelle conversation démarrée. Envoyez un message.",
                "✨ Nueva conversación iniciada. Envía cualquier mensaje.",
                "✨ Начат новый диалог. Отправьте любое сообщение.",
            ),
            true,
            Some(reply_to),
            Some(&kb),
        )
        .await;
}

pub async fn cmd_stop(rt: &BotRuntime, chat_id: i64, reply_to: i64) {
    let (had_active, dropped) = rt.queues.stop_chat(chat_id).await;
    let lang = rt
        .state
        .get_or_init_session(chat_id, &rt.bot)
        .await
        .effective_lang(&rt.bot);
    let msg = if had_active || dropped > 0 {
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
        .send_message(chat_id, &msg, false, Some(reply_to), None)
        .await;
}

pub async fn cmd_sessions(rt: &BotRuntime, chat_id: i64) {
    let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
    let lang = s.effective_lang(&rt.bot);
    match list_recent_conversations(&rt.defaults.agy_db_path, 8) {
        Ok(list) if !list.is_empty() => {
            let kb = sessions_keyboard(&list, s.conversation_id.as_deref(), lang);
            let _ = rt
                .tg
                .send_message(
                    chat_id,
                    &format!(
                        "💬 <b>{}</b>:",
                        lang.pick("最近会话列表（点击切换）", "Recent Sessions (tap to switch)", "最近の会話（タップで切替）", "최근 대화 목록 (탭하여 전환)", "Letzte Sitzungen (tippen zum Wechseln)", "Sessions récentes (touchez pour changer)", "Sesiones recientes (pulsa para cambiar)", "Недавние диалоги (нажмите для выбора)")
                    ),
                    true,
                    None,
                    Some(&kb),
                )
                .await;
        }
        Ok(_) => {
            let _ = rt.tg.send_message(chat_id, "暂无历史会话记录。", false, None, None).await;
        }
        Err(e) => {
            let _ = rt
                .tg
                .send_message(chat_id, &format!("❌ 读取历史会话失败：{e}"), false, None, None)
                .await;
        }
    }
}

pub async fn cmd_quota(rt: &BotRuntime, chat_id: i64, reply_to: i64) {
    let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
    let lang = s.effective_lang(&rt.bot);
    let ws = s
        .settings
        .workspace
        .as_deref()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(|| rt.bot.workspace.clone());

    let placeholder = rt
        .tg
        .send_message(
            chat_id,
            lang.pick("📊 正在查询账号配额…", "📊 Checking account quota…", "📊 クォータを確認中…", "📊 할당량 조회 중…", "📊 Kontingent wird geprüft…", "📊 Vérification du quota…", "📊 Consultando cuota…", "📊 Проверка квоты…"),
            false,
            Some(reply_to),
            None,
        )
        .await
        .ok()
        .map(|m| m.message_id);

    let final_html = match run_native_quota_html(&rt.defaults.agy_bin, &ws, 20, lang).await {
        Ok(html) => html,
        Err(e) => format!(
            "❌ {}: <code>{}</code>",
            lang.pick("查询配额失败", "Quota query failed", "クォータ取得失敗", "할당량 조회 실패", "Kontingentabfrage fehlgeschlagen", "Échec de vérification du quota", "Error al consultar la cuota", "Ошибка запроса квоты"),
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

pub async fn enqueue_pty_tool(
    rt: &BotRuntime,
    chat_id: i64,
    reply_to: i64,
    slash_cmd: &str,
    loading_msg: &str,
) {
    let job = ChatJob::PtySlash {
        chat_id,
        reply_to,
        slash_cmd: slash_cmd.to_string(),
        loading_msg: loading_msg.to_string(),
    };
    if let Err(reason) = rt.queues.enqueue(rt.clone(), job).await {
        let _ = rt
            .tg
            .send_message(chat_id, &reason, false, Some(reply_to), None)
            .await;
    }
}
