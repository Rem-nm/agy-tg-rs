use crate::agy::db::{find_conversation, list_recent_conversations};
use crate::i18n::Lang;
use crate::models::{
    find_family, find_family_for_model, find_variant_by_model, model_label,
    resolve_model_for_effort,
};
use crate::profiles::{
    create_template_memory_file, is_minimal_mode, list_memory_files, resolve_effective_profile,
};
use crate::router::commands::{cmd_new, cmd_quota, cmd_stop, enqueue_pty_tool};
use crate::router::BotRuntime;
use crate::telegram::render::escape_html;
use crate::telegram::types::CallbackQuery;
use crate::ui::keyboards::{
    effort_keyboard, language_keyboard, main_menu_keyboard, main_reply_keyboard_for_mode,
    memory_files_keyboard, memory_menu_keyboard, mode_keyboard, model_families_keyboard,
    model_variants_keyboard, registered_commands, sessions_keyboard,
};
use crate::ui::screens::{main_menu_text, memory_panel_text, status_text};

pub async fn handle_callback(rt: BotRuntime, cb: CallbackQuery) {
    let data = cb.data.as_deref().unwrap_or("");
    let Some(ref msg) = cb.message else {
        rt.tg.answer_callback_query(&cb.id, None).await;
        return;
    };
    let chat_id = msg.chat.id;
    let msg_id = msg.message_id;

    if data == "act:stop" {
        rt.tg.answer_callback_query(&cb.id, Some("🛑")).await;
        cmd_stop(&rt, chat_id, msg_id).await;
        return;
    }

    if data == "act:close" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        rt.tg.delete_message(chat_id, msg_id).await;
        return;
    }

    if data == "act:new" {
        rt.tg.answer_callback_query(&cb.id, Some("✨")).await;
        cmd_new(&rt, chat_id, msg_id).await;
        return;
    }

    if data == "act:quota" {
        rt.tg.answer_callback_query(&cb.id, Some("📊")).await;
        cmd_quota(&rt, chat_id, msg_id).await;
        return;
    }

    if data == "act:compact" {
        let lang = rt
            .state
            .get_or_init_session(chat_id, &rt.bot)
            .await
            .effective_lang(&rt.bot);
        rt.tg.answer_callback_query(&cb.id, Some("🗜")).await;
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
        enqueue_pty_tool(&rt, chat_id, msg_id, "/compact", loading).await;
        return;
    }

    if data == "act:status" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let q = rt.queues.pending_count(chat_id).await;
        let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
        let _ = rt
            .tg
            .edit_message_text(chat_id, msg_id, &status_text(&rt.bot, &rt.defaults, &s, q), true, Some(&kb))
            .await;
        return;
    }

    if data == "act:toggle_sandbox" {
        let updated = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| st.settings.sandbox = !st.settings.sandbox)
            .await;
        if let Ok(s) = updated {
            let toast = if s.settings.sandbox { "🔒 Sandbox ON" } else { "🔓 Sandbox OFF" };
            rt.tg.answer_callback_query(&cb.id, Some(toast)).await;
            let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                .await;
        }
        return;
    }

    if data == "act:toggle_minimal" {
        let cur = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let cur_prof = resolve_effective_profile(&rt.defaults.profiles_file, &cur);
        let next_minimal = !is_minimal_mode(&rt.bot, &cur, &cur_prof);
        if let Ok(s) = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| {
                st.settings.minimal_mode = Some(next_minimal);
            })
            .await
        {
            let lang = s.effective_lang(&rt.bot);
            let toast = if next_minimal {
                lang.pick("已切换：极简模式(聊天)", "Switched: Minimal", "切替：ミニマル", "전환: 미니멀", "Minimalmodus aktiv", "Mode minimal", "Modo minimalista", "Минимальный режим")
            } else {
                lang.pick("已切换：正常模式", "Switched: Normal", "切替：通常", "전환: 일반", "Normalmodus aktiv", "Mode normal", "Modo normal", "Обычный режим")
            };
            rt.tg.answer_callback_query(&cb.id, Some(toast)).await;
            let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                .await;
            let reply_kb = main_reply_keyboard_for_mode(next_minimal, lang);
            let notice = if next_minimal {
                lang.pick(
                    "🍃 已切换为 <b>极简模式（聊天）</b>：隐藏底部键盘、进度卡片与统计卡片。发 <code>/minimal</code> 或 <code>/menu</code> 可随时切回正常模式。",
                    "🍃 Switched to <b>Minimal Mode</b>: bottom keyboard, progress & telemetry hidden. Send <code>/minimal</code> or <code>/menu</code> to restore.",
                    "🍃 <b>ミニマルモード</b>に切替えました。<code>/minimal</code> または <code>/menu</code> でいつでも戻せます。",
                    "🍃 <b>미니멀 모드</b>로 전환했습니다. <code>/minimal</code> 또는 <code>/menu</code>로 언제든 복원할 수 있습니다.",
                    "🍃 <b>Minimalmodus</b> aktiviert. Mit <code>/minimal</code> oder <code>/menu</code> jederzeit zurückschalten.",
                    "🍃 <b>Mode minimal</b> activé. Envoyez <code>/minimal</code> ou <code>/menu</code> pour revenir au mode normal.",
                    "🍃 <b>Modo minimalista</b> activado. Envía <code>/minimal</code> o <code>/menu</code> para volver al modo normal.",
                    "🍃 Включён <b>минимальный режим</b>. Отправьте <code>/minimal</code> или <code>/menu</code> для возврата.",
                )
            } else {
                lang.pick(
                    "📋 已切换为 <b>正常模式</b>：恢复底部快捷按钮、实时进度卡片与统计卡片。",
                    "📋 Switched to <b>Normal Mode</b>: restored bottom buttons, progress & telemetry cards.",
                    "📋 <b>通常モード</b>に切替えました。下部ボタンとカードを表示します。",
                    "📋 <b>일반 모드</b>로 전환했습니다. 하단 버튼과 카드를 다시 표시합니다.",
                    "📋 <b>Normalmodus</b> aktiviert: Tasten und Fortschritts-/Statistik-Karten wieder aktiv.",
                    "📋 <b>Mode normal</b> activé : boutons et cartes restaurés.",
                    "📋 <b>Modo normal</b> activado: botones y tarjetas restaurados.",
                    "📋 Включён <b>обычный режим</b>: кнопки и карточки восстановлены.",
                )
            };
            let _ = rt
                .tg
                .send_message(chat_id, notice, true, None, Some(&reply_kb))
                .await;
        }
        return;
    }

    if data == "menu:lang" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let kb = language_keyboard(lang);
        let _ = rt
            .tg
            .edit_message_text(
                chat_id,
                msg_id,
                &format!(
                    "🌐 <b>{}</b>\n{}: <code>{}</code>",
                    lang.pick("选择界面语言", "Select Interface Language", "表示言語を選択", "인터페이스 언어 선택", "Sprache wählen", "Choisir la langue", "Seleccionar idioma", "Выбрать язык"),
                    lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuelle", "Actual", "Текущий"),
                    lang.native_name()
                ),
                true,
                Some(&kb),
            )
            .await;
        return;
    }

    if let Some(code) = data.strip_prefix("set:lang:") {
        if let Some(new_lang) = Lang::parse_loose(code) {
            if let Ok(s) = rt
                .state
                .mutate_session(chat_id, &rt.bot, |st| {
                    st.settings.language = Some(new_lang);
                })
                .await
            {
                rt.tg
                    .answer_callback_query(&cb.id, Some(&format!("🌐 {}", new_lang.native_name())))
                    .await;
                let _ = rt.tg.set_my_commands(&registered_commands(new_lang)).await;
                let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
                let _ = rt
                    .tg
                    .edit_message_text(
                        chat_id,
                        msg_id,
                        &main_menu_text(&rt.bot, &rt.defaults, &s),
                        true,
                        Some(&kb),
                    )
                    .await;
            }
        }
        return;
    }

    if data == "menu:memory" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
        let kb = memory_menu_keyboard(!prof.memory_text.is_empty(), lang);
        let _ = rt
            .tg
            .edit_message_text(chat_id, msg_id, &memory_panel_text(&rt.defaults, &s, lang), true, Some(&kb))
            .await;
        return;
    }

    if data == "menu:memory_list" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
        let files = list_memory_files(&rt.defaults.profiles_file);
        let kb = memory_files_keyboard(&files, prof.memory_source.as_deref(), lang);
        let body = if files.is_empty() {
            lang.pick(
                "📂 <b>暂无已有记忆文件</b>\n\n点击下方「✨ 新建本会话记忆」即可一键创建并绑定，或直接发送 <code>/memory add 内容</code>。",
                "📂 <b>No memory files yet</b>\n\nTap <b>✨ Create New</b> below or send <code>/memory add your note</code>.",
                "📂 <b>保存済みメモリがありません</b>\n\n下の「✨ 新規作成」または <code>/memory add 内容</code> で作成できます。",
                "📂 <b>저장된 메모리 파일이 없습니다</b>\n\n아래 <b>✨ 새 메모리 생성</b> 또는 <code>/memory add 내용</code>을 사용하세요.",
                "📂 <b>Noch keine Speicherdateien</b>\n\nTippe auf <b>✨ Neu erstellen</b> oder sende <code>/memory add Notiz</code>.",
                "📂 <b>Aucun fichier mémoire</b>\n\nTouchez <b>✨ Créer</b> ou envoyez <code>/memory add note</code>.",
                "📂 <b>Sin archivos de memoria</b>\n\nPulsa <b>✨ Crear nueva</b> o envía <code>/memory add nota</code>.",
                "📂 <b>Файлов памяти пока нет</b>\n\nНажмите <b>✨ Создать</b> или отправьте <code>/memory add текст</code>.",
            )
            .to_string()
        } else {
            format!(
                "📂 <b>{}</b> ({}):",
                lang.pick(
                    "选择要挂载的专属记忆文件",
                    "Select a memory file to mount",
                    "マウントするメモリファイルを選択",
                    "연결할 메모리 파일 선택",
                    "Speicherdatei zum Laden auswählen",
                    "Sélectionner un fichier mémoire",
                    "Selecciona un archivo de memoria",
                    "Выберите файл памяти",
                ),
                files.len()
            )
        };
        let _ = rt
            .tg
            .edit_message_text(chat_id, msg_id, &body, true, Some(&kb))
            .await;
        return;
    }

    if let Some(idx_str) = data.strip_prefix("set:memory_idx:") {
        if let Ok(idx) = idx_str.parse::<usize>() {
            let files = list_memory_files(&rt.defaults.profiles_file);
            if let Some(chosen) = files.get(idx) {
                let path_str = chosen.path.display().to_string();
                if let Ok(s) = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.settings.memory_file = Some(path_str.clone());
                        st.settings.memory_disabled = false;
                    })
                    .await
                {
                    let lang = s.effective_lang(&rt.bot);
                    rt.tg
                        .answer_callback_query(&cb.id, Some(&format!("✅ {}", chosen.label)))
                        .await;
                    let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
                    let kb = memory_menu_keyboard(!prof.memory_text.is_empty(), lang);
                    let _ = rt
                        .tg
                        .edit_message_text(chat_id, msg_id, &memory_panel_text(&rt.defaults, &s, lang), true, Some(&kb))
                        .await;
                }
                return;
            }
        }
        rt.tg.answer_callback_query(&cb.id, Some("List updated, please retry")).await;
        return;
    }

    if data == "act:memory_create" {
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let stem = s
            .conversation_id
            .clone()
            .unwrap_or_else(|| format!("chat_{}_{}", rt.bot.id, chat_id));
        match create_template_memory_file(
            &rt.defaults.profiles_file,
            &stem,
            s.conversation_title.as_deref(),
            lang,
        ) {
            Ok(path) => {
                let path_str = path.display().to_string();
                if let Ok(updated) = rt
                    .state
                    .mutate_session(chat_id, &rt.bot, |st| {
                        st.settings.memory_file = Some(path_str.clone());
                        st.settings.memory_disabled = false;
                    })
                    .await
                {
                    let lang = updated.effective_lang(&rt.bot);
                    rt.tg.answer_callback_query(&cb.id, Some("✅")).await;
                    let prof = resolve_effective_profile(&rt.defaults.profiles_file, &updated);
                    let kb = memory_menu_keyboard(!prof.memory_text.is_empty(), lang);
                    let _ = rt
                        .tg
                        .edit_message_text(
                            chat_id,
                            msg_id,
                            &memory_panel_text(&rt.defaults, &updated, lang),
                            true,
                            Some(&kb),
                        )
                        .await;
                }
            }
            Err(e) => {
                rt.tg
                    .answer_callback_query(&cb.id, Some(&format!("Error: {e}")))
                    .await;
            }
        }
        return;
    }

    if data == "act:memory_view" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let prof = resolve_effective_profile(&rt.defaults.profiles_file, &s);
        let text = if prof.memory_text.is_empty() {
            lang.pick("当前未加载任何专属记忆。", "No memory loaded.", "メモリ未設定です。", "연결된 메모리가 없습니다.", "Kein Speicher geladen.", "Aucune mémoire chargée.", "Sin memoria cargada.", "Память не загружена.")
                .to_string()
        } else {
            let body: String = prof.memory_text.chars().take(3400).collect();
            format!(
                "📝 <b>{}</b>\n<pre>{}</pre>",
                lang.pick("当前专属记忆完整内容", "Full Conversation Memory", "専用メモリ全文", "전용 메모리 전체 내용", "Vollständiger Speicher", "Mémoire complète", "Memoria completa", "Полное содержимое памяти"),
                escape_html(&body)
            )
        };
        let _ = rt.tg.send_message(chat_id, &text, true, None, None).await;
        return;
    }

    if data == "act:memory_detach" {
        if let Ok(s) = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| {
                st.settings.memory_file = None;
                st.settings.memory_disabled = true;
            })
            .await
        {
            let lang = s.effective_lang(&rt.bot);
            rt.tg.answer_callback_query(&cb.id, Some("🚫")).await;
            let kb = memory_menu_keyboard(false, lang);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &memory_panel_text(&rt.defaults, &s, lang), true, Some(&kb))
                .await;
        }
        return;
    }

    if data == "menu:main" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
        let _ = rt
            .tg
            .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
            .await;
        return;
    }

    if data == "menu:models" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let kb = model_families_keyboard(&s.settings.model, lang);
        let _ = rt
            .tg
            .edit_message_text(
                chat_id,
                msg_id,
                &format!(
                    "🤖 <b>{}</b> (1/2)\n{}: <code>{}</code>",
                    lang.pick("选择模型系列", "Select Model Family", "モデル系列を選択", "모델 계열 선택", "Modellfamilie wählen", "Choisir une famille de modèles", "Elegir familia de modelos", "Выберите семейство моделей"),
                    lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuel", "Actual", "Текущая"),
                    escape_html(&model_label(&s.settings.model))
                ),
                true,
                Some(&kb),
            )
            .await;
        return;
    }

    if let Some(fam_key) = data.strip_prefix("menu:model_family:") {
        rt.tg.answer_callback_query(&cb.id, None).await;
        if let Some(family) = find_family(fam_key) {
            let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
            let lang = s.effective_lang(&rt.bot);
            let kb = model_variants_keyboard(family, &s.settings.model, lang);
            let _ = rt
                .tg
                .edit_message_text(
                    chat_id,
                    msg_id,
                    &format!(
                        "<b>{}</b> — {} (2/2)\n{}: <code>{}</code>",
                        escape_html(family.label),
                        lang.pick("请选择推理深度 / 版本", "Choose Effort / Variant", "推論深度・バージョンを選択", "추론 깊이 / 버전 선택", "Denktiefe / Variante wählen", "Choisir effort / variante", "Elegir esfuerzo / variante", "Выберите глубину / вариант"),
                        lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuel", "Actual", "Текущая"),
                        escape_html(&model_label(&s.settings.model))
                    ),
                    true,
                    Some(&kb),
                )
                .await;
        }
        return;
    }

    if data == "menu:effort" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        if let Some(family) = find_family_for_model(&s.settings.model) {
            let kb = model_variants_keyboard(family, &s.settings.model, lang);
            let _ = rt
                .tg
                .edit_message_text(
                    chat_id,
                    msg_id,
                    &format!(
                        "🧠 <b>{}</b>\n{}: <code>{}</code>",
                        escape_html(family.label),
                        lang.pick("当前", "Current", "現在", "현재", "Aktuell", "Actuel", "Actual", "Текущая"),
                        escape_html(&model_label(&s.settings.model))
                    ),
                    true,
                    Some(&kb),
                )
                .await;
        } else {
            let kb = effort_keyboard(&s.settings.effort, lang);
            let _ = rt
                .tg
                .edit_message_text(
                    chat_id,
                    msg_id,
                    &format!(
                        "🧠 <b>{}</b> (<code>{}</code>)",
                        lang.pick("选择推理深度", "Reasoning Effort", "推論深度", "추론 깊이", "Denktiefe", "Profondeur", "Nivel de esfuerzo", "Глубина анализа"),
                        escape_html(&s.settings.effort)
                    ),
                    true,
                    Some(&kb),
                )
                .await;
        }
        return;
    }

    if data == "menu:mode" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let kb = mode_keyboard(&s.settings.mode, lang);
        let _ = rt
            .tg
            .edit_message_text(
                chat_id,
                msg_id,
                &format!(
                    "⚙️ <b>{}</b> (<code>{}</code>)",
                    lang.pick("选择执行模式", "Execution Mode", "実行モード", "실행 모드", "Ausführungsmodus", "Mode d'exécution", "Modo de ejecución", "Режим выполнения"),
                    escape_html(&s.settings.mode)
                ),
                true,
                Some(&kb),
            )
            .await;
        return;
    }

    if data == "menu:sessions" {
        rt.tg.answer_callback_query(&cb.id, None).await;
        let s = rt.state.get_or_init_session(chat_id, &rt.bot).await;
        let lang = s.effective_lang(&rt.bot);
        let list = list_recent_conversations(&rt.defaults.agy_db_path, 8).unwrap_or_default();
        let kb = sessions_keyboard(&list, s.conversation_id.as_deref(), lang);
        let _ = rt
            .tg
            .edit_message_text(
                chat_id,
                msg_id,
                &format!(
                    "💬 <b>{}</b>:",
                    lang.pick("最近会话列表（点击切换）", "Recent Sessions (tap to switch)", "最近の会話（タップで切替）", "최근 대화 목록 (탭하여 전환)", "Letzte Sitzungen (tippen zum Wechseln)", "Sessions récentes (touchez pour changer)", "Sesiones recientes (pulsa para cambiar)", "Недавние диалоги (нажмите для выбора)")
                ),
                true,
                Some(&kb),
            )
            .await;
        return;
    }

    if let Some(model_id) = data.strip_prefix("set:model:") {
        let synced_effort = find_variant_by_model(model_id).and_then(|(_, v)| v.effort);
        if let Ok(s) = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| {
                st.settings.model = model_id.to_string();
                if let Some(eff) = synced_effort {
                    st.settings.effort = eff.to_string();
                }
            })
            .await
        {
            rt.tg
                .answer_callback_query(&cb.id, Some(&format!("✅ {}", model_label(model_id))))
                .await;
            let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                .await;
        }
        return;
    }

    if let Some(effort) = data.strip_prefix("set:effort:") {
        if let Ok(s) = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| {
                st.settings.effort = effort.to_string();
                if let Some(mapped) = resolve_model_for_effort(&st.settings.model, effort) {
                    st.settings.model = mapped.to_string();
                }
            })
            .await
        {
            rt.tg
                .answer_callback_query(&cb.id, Some(&format!("🧠 {effort}")))
                .await;
            let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                .await;
        }
        return;
    }

    if let Some(mode) = data.strip_prefix("set:mode:") {
        if let Ok(s) = rt
            .state
            .mutate_session(chat_id, &rt.bot, |st| st.settings.mode = mode.to_string())
            .await
        {
            rt.tg
                .answer_callback_query(&cb.id, Some(&format!("⚙️ {mode}")))
                .await;
            let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
            let _ = rt
                .tg
                .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                .await;
        }
        return;
    }

    if let Some(prefix) = data.strip_prefix("set:session:") {
        if rt.bot.pinned_conversation_id.is_some() {
            rt.tg
                .answer_callback_query(&cb.id, Some("🔒"))
                .await;
            return;
        }
        if let Ok(Some(c)) = find_conversation(&rt.defaults.agy_db_path, prefix) {
            if let Ok(s) = rt
                .state
                .mutate_session(chat_id, &rt.bot, |st| {
                    st.conversation_id = Some(c.conversation_id.clone());
                    st.conversation_title = if c.title.is_empty() { None } else { Some(c.title.clone()) };
                    st.session_epoch = st.session_epoch.wrapping_add(1);
                })
                .await
            {
                rt.tg.answer_callback_query(&cb.id, Some("💬 ✅")).await;
                let kb = main_menu_keyboard(&rt.bot, &rt.defaults, &s);
                let _ = rt
                    .tg
                    .edit_message_text(chat_id, msg_id, &main_menu_text(&rt.bot, &rt.defaults, &s), true, Some(&kb))
                    .await;
            }
            return;
        }
    }

    rt.tg.answer_callback_query(&cb.id, None).await;
}
