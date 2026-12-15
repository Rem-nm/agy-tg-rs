use std::path::Path;

use crate::agy::db::ConversationSummary;
use crate::config::{BotConfig, DefaultsConfig};
use crate::i18n::{Lang, ALL_LANGS};
use crate::models::{find_variant_by_model, ModelFamily, EFFORT_LEVELS, EXEC_MODES, MODEL_FAMILIES};
use crate::profiles::{is_minimal_mode, resolve_effective_profile, MemoryFileEntry};
use crate::state::ChatSession;
use crate::telegram::types::{
    BotCommand, InlineKeyboardButton, InlineKeyboardMarkup, ReplyKeyboardMarkup,
    ReplyKeyboardRemove, ReplyMarkup,
};

/// Persistent bottom 4 buttons stay in universal English (`✨ New`, `🛑 Stop`, `📊 Quota`, `📋 Menu`).
pub fn main_reply_keyboard_for_mode(minimal: bool, lang: Lang) -> ReplyMarkup {
    if minimal {
        return ReplyMarkup::Remove(ReplyKeyboardRemove {
            remove_keyboard: true,
        });
    }
    let placeholder = lang.pick(
        "向 AGY 发送消息...",
        "Message AGY...",
        "AGY にメッセージを送信...",
        "AGY에 메시지 보내기...",
        "Nachricht an AGY senden...",
        "Envoyer un message à AGY...",
        "Enviar mensaje a AGY...",
        "Написать AGY...",
    );
    ReplyMarkup::Reply(ReplyKeyboardMarkup {
        keyboard: vec![vec![
            "✨ New".to_string(),
            "🛑 Stop".to_string(),
            "📊 Quota".to_string(),
            "📋 Menu".to_string(),
        ]],
        resize_keyboard: true,
        is_persistent: true,
        input_field_placeholder: Some(placeholder.to_string()),
    })
}

pub fn main_reply_keyboard(
    bot: &BotConfig,
    defaults: &DefaultsConfig,
    session: &ChatSession,
) -> ReplyMarkup {
    let profile = resolve_effective_profile(&defaults.profiles_file, session);
    main_reply_keyboard_for_mode(
        is_minimal_mode(bot, session, &profile),
        session.effective_lang(bot),
    )
}

pub fn registered_commands(lang: Lang) -> Vec<BotCommand> {
    let pairs = [
        ("menu", lang.pick("打开控制面板", "Open control panel", "コントロールパネルを開く", "제어 패널 열기", "Steuerungsmenü öffnen", "Ouvrir le panneau", "Abrir panel de control", "Открыть панель управления")),
        ("new", lang.pick("开启新会话", "Start a new session", "新しい会話を開始", "새 대화 시작", "Neue Sitzung starten", "Nouvelle session", "Iniciar nueva sesión", "Начать новый диалог")),
        ("stop", lang.pick("停止当前正在运行的任务", "Stop active task", "実行中のタスクを停止", "실행 중인 작업 중지", "Aktive Aufgabe stoppen", "Arrêter la tâche", "Detener tarea activa", "Остановить текущую задачу")),
        ("status", lang.pick("查看当前会话与运行状态", "Session status & stats", "状態と統計を表示", "현재 상태 및 통계", "Status & Statistiken", "Statut et statistiques", "Estado y estadísticas", "Статус и статистика")),
        ("session", lang.pick("浏览与切换历史会话", "Browse & switch sessions", "履歴セッション一覧", "이전 대화 목록", "Sitzungen wechseln", "Changer de session", "Cambiar de sesión", "Список диалогов")),
        ("resume", lang.pick("按 ID 或关键词恢复会话", "Resume session by ID/keyword", "ID/キーワードで再開", "ID/키워드로 대화 재개", "Sitzung fortsetzen", "Reprendre une session", "Reanudar sesión", "Возобновить диалог")),
        ("continue", lang.pick("继续最近一次会话", "Continue latest session", "最新の会話を続行", "최근 대화 이어하기", "Letzte Sitzung fortsetzen", "Continuer la dernière session", "Continuar última sesión", "Продолжить последний диалог")),
        ("model", lang.pick("选择模型与推理深度", "Choose model & effort", "モデルと推論深度を選択", "모델 및 추론 깊이 선택", "Modell & Denktiefe wählen", "Modèle et profondeur", "Elegir modelo y esfuerzo", "Выбрать модель и глубину")),
        ("effort", lang.pick("快捷切换推理深度", "Switch reasoning effort", "推論深度を切替", "추론 깊이 전환", "Denktiefe ändern", "Changer la profondeur", "Cambiar nivel de esfuerzo", "Изменить глубину анализа")),
        ("mode", lang.pick("切换执行模式", "Switch execution mode", "実行モードを切替", "실행 모드 전환", "Ausführungsmodus ändern", "Mode d'exécution", "Modo de ejecución", "Режим выполнения")),
        ("minimal", lang.pick("切换极简模式(聊天)与正常模式", "Toggle minimal/normal mode", "ミニマル/通常モード切替", "미니멀/일반 모드 전환", "Minimal-/Normalmodus umschalten", "Basculer mode minimal/normal", "Alternar modo minimalista/normal", "Минимальный / обычный режим")),
        ("memory", lang.pick("查看、挂载或编辑当前会话专属记忆", "Manage conversation memory", "専用メモリを管理", "전용 메모리 관리", "Konversationsspeicher verwalten", "Gérer la mémoire", "Gestionar memoria", "Управление памятью")),
        ("lang", lang.pick("切换界面语言 (8种语言)", "Switch UI language (8 langs)", "言語を切替 (8言語)", "언어 전환 (8개 언어)", "Sprache wechseln (8 Sprachen)", "Changer de langue (8 langues)", "Cambiar idioma (8 idiomas)", "Сменить язык (8 языков)")),
        ("sandbox", lang.pick("开关沙箱限制", "Toggle sandbox", "サンドボックス切替", "샌드박스 전환", "Sandbox umschalten", "Activer/désactiver sandbox", "Alternar sandbox", "Переключить песочницу")),
        ("workspace", lang.pick("查看或切换工作目录", "View/switch workspace", "作業ディレクトリ確認/変更", "작업 디렉터리 확인/변경", "Arbeitsverzeichnis anzeigen/ändern", "Espace de travail", "Ver/cambiar espacio de trabajo", "Рабочая директория")),
        ("title", lang.pick("修改当前会话本地显示标题", "Rename session display title", "会話の表示タイトル変更", "대화 표시 제목 변경", "Sitzungstitel umbenennen", "Renommer la session", "Renombrar sesión", "Переименовать диалог")),
        ("quota", lang.pick("查询当前账号模型配额", "Check account model quota", "残クォータを確認", "계정 모델 할당량 조회", "Kontingent prüfen", "Vérifier le quota", "Consultar cuota", "Проверить квоту")),
        ("context", lang.pick("查询当前上下文占用明细", "Inspect context usage", "コンテキスト使用状況", "컨텍스트 사용량 상세", "Kontextnutzung anzeigen", "Utilisation du contexte", "Uso de contexto", "Использование контекста")),
        ("compact", lang.pick("压缩当前会话上下文", "Compact session context", "会話コンテキストを圧縮", "대화 컨텍스트 압축", "Kontext komprimieren", "Compacter le contexte", "Compactar contexto", "Сжать контекст")),
        ("usage", lang.pick("查看本 Bot 累计 Token 统计", "Cumulative token usage", "累計トークン統計", "누적 토큰 통계", "Token-Gesamtverbrauch", "Consommation totale de tokens", "Uso total de tokens", "Суммарный расход токенов")),
        ("help", lang.pick("查看帮助与可用命令", "Show help & commands", "ヘルプを表示", "도움말 보기", "Hilfe & Befehle anzeigen", "Afficher l'aide", "Mostrar ayuda", "Показать справку")),
    ];
    pairs
        .into_iter()
        .map(|(c, d)| BotCommand {
            command: c.to_string(),
            description: d.to_string(),
        })
        .collect()
}

fn btn(text: impl Into<String>, data: impl Into<String>) -> InlineKeyboardButton {
    InlineKeyboardButton {
        text: text.into(),
        callback_data: data.into(),
    }
}

pub fn progress_cancel_keyboard(lang: Lang) -> ReplyMarkup {
    let label = lang.pick(
        "🛑 停止当前任务",
        "🛑 Stop task",
        "🛑 タスクを停止",
        "🛑 작업 중지",
        "🛑 Stoppen",
        "🛑 Arrêter",
        "🛑 Detener",
        "🛑 Остановить",
    );
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: vec![vec![btn(label, "act:stop")]],
    })
}

pub fn main_menu_keyboard(
    bot: &BotConfig,
    defaults: &DefaultsConfig,
    session: &ChatSession,
) -> ReplyMarkup {
    let lang = session.effective_lang(bot);
    let sb = if defaults.sandbox_enabled(session.settings.sandbox) {
        lang.pick("🔒 沙箱：开", "🔒 Sandbox: ON", "🔒 サンドボックス: ON", "🔒 샌드박스: ON", "🔒 Sandbox: AN", "🔒 Sandbox : ON", "🔒 Sandbox: SÍ", "🔒 Песочница: ВКЛ")
    } else {
        lang.pick("🔓 沙箱：关", "🔓 Sandbox: OFF", "🔓 サンドボックス: OFF", "🔓 샌드박스: OFF", "🔓 Sandbox: AUS", "🔓 Sandbox : OFF", "🔓 Sandbox: NO", "🔓 Песочница: ВЫКЛ")
    };
    let profile = resolve_effective_profile(&defaults.profiles_file, session);
    let minimal_btn = if is_minimal_mode(bot, session, &profile) {
        lang.pick("🍃 模式：极简(聊天)", "🍃 UI: Minimal", "🍃 表示: ミニマル", "🍃 모드: 미니멀", "🍃 Modus: Minimal", "🍃 Mode : Minimal", "🍃 Modo: Mínimo", "🍃 Режим: Миним.")
    } else {
        lang.pick("📋 模式：正常", "📋 UI: Normal", "📋 表示: 通常", "📋 모드: 일반", "📋 Modus: Normal", "📋 Mode : Normal", "📋 Modo: Normal", "📋 Режим: Обычный")
    };
    let mem_btn = if profile.memory_text.is_empty() {
        lang.pick("📝 专属记忆 (未加载)", "📝 Memory (Off)", "📝 メモリ (未設定)", "📝 메모리 (없음)", "📝 Speicher (Aus)", "📝 Mémoire (Off)", "📝 Memoria (Off)", "📝 Память (выкл.)")
    } else {
        lang.pick("📝 专属记忆 ✅", "📝 Memory ✅", "📝 メモリ ✅", "📝 메모리 ✅", "📝 Speicher ✅", "📝 Mémoire ✅", "📝 Memoria ✅", "📝 Память ✅")
    };
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: vec![
            vec![
                btn(lang.pick("🤖 模型与深度", "🤖 Model & Effort", "🤖 モデル・深度", "🤖 모델 및 깊이", "🤖 Modell & Tiefe", "🤖 Modèle & Effort", "🤖 Modelo y nivel", "🤖 Модель и глубина"), "menu:models"),
                btn(lang.pick("⚙️ 执行模式", "⚙️ Exec Mode", "⚙️ 実行モード", "⚙️ 실행 모드", "⚙️ Modus", "⚙️ Exécution", "⚙️ Ejecución", "⚙️ Режим работы"), "menu:mode"),
            ],
            vec![btn(minimal_btn, "act:toggle_minimal"), btn(mem_btn, "menu:memory")],
            vec![
                btn(sb, "act:toggle_sandbox"),
                btn(lang.pick("💬 历史会话", "💬 Sessions", "💬 会話履歴", "💬 대화 목록", "💬 Sitzungen", "💬 Sessions", "💬 Sesiones", "💬 Диалоги"), "menu:sessions"),
            ],
            vec![
                btn(lang.pick("✨ 新建会话", "✨ New Chat", "✨ 新規会話", "✨ 새 대화", "✨ Neu", "✨ Nouveau", "✨ Nuevo", "✨ Новый чат"), "act:new"),
                btn(lang.pick("📊 查额度", "📊 Quota", "📊 クォータ", "📊 할당량", "📊 Kontingent", "📊 Quota", "📊 Cuota", "📊 Квота"), "act:quota"),
            ],
            vec![
                btn(lang.pick("🗜 压缩上下文", "🗜 Compact", "🗜 圧縮", "🗜 컨텍스트 압축", "🗜 Komprimieren", "🗜 Compacter", "🗜 Compactar", "🗜 Сжать"), "act:compact"),
                btn(lang.pick("📈 状态与统计", "📈 Status", "📈 状態・統計", "📈 상태 및 통계", "📈 Status", "📈 Statut", "📈 Estado", "📈 Статус"), "act:status"),
            ],
            vec![
                btn(format!("🌐 {}", lang.native_name()), "menu:lang"),
                btn(lang.pick("❌ 关闭菜单", "❌ Close", "❌ 閉じる", "❌ 닫기", "❌ Schließen", "❌ Fermer", "❌ Cerrar", "❌ Закрыть"), "act:close"),
            ],
        ],
    })
}

pub fn language_keyboard(current: Lang) -> ReplyMarkup {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for &l in ALL_LANGS {
        let mark = if l == current { "✅ " } else { "" };
        row.push(btn(
            format!("{mark}{}", l.native_name()),
            format!("set:lang:{}", l.code()),
        ));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![btn(
        current.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"),
        "menu:main",
    )]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

pub fn memory_menu_keyboard(has_loaded: bool, lang: Lang) -> ReplyMarkup {
    let mut rows = vec![vec![
        btn(lang.pick("📂 挂载已有记忆", "📂 Load Existing", "📂 既存メモリ選択", "📂 기존 메모리 불러오기", "📂 Vorhandene laden", "📂 Charger existant", "📂 Cargar existente", "📂 Выбрать файл"), "menu:memory_list"),
        btn(lang.pick("✨ 新建本会话记忆", "✨ Create New", "✨ 新規作成", "✨ 새 메모리 생성", "✨ Neu erstellen", "✨ Créer nouveau", "✨ Crear nueva", "✨ Создать новую"), "act:memory_create"),
    ]];
    if has_loaded {
        rows.push(vec![
            btn(lang.pick("👁 查看完整内容", "👁 View Full", "👁 全文表示", "👁 전체 보기", "👁 Vollständig", "👁 Voir tout", "👁 Ver todo", "👁 Показать всё"), "act:memory_view"),
            btn(lang.pick("🚫 卸下当前记忆", "🚫 Detach", "🚫 解除", "🚫 연결 해제", "🚫 Trennen", "🚫 Détacher", "🚫 Desvincular", "🚫 Отключить"), "act:memory_detach"),
        ]);
    }
    rows.push(vec![btn(
        lang.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"),
        "menu:main",
    )]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

pub fn memory_files_keyboard(
    files: &[MemoryFileEntry],
    active_source: Option<&Path>,
    lang: Lang,
) -> ReplyMarkup {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for (idx, f) in files.iter().take(10).enumerate() {
        let is_active = active_source == Some(f.path.as_path());
        let mark = if is_active { "✅ " } else { "📄 " };
        let short_label: String = f.label.chars().take(28).collect();
        let kb_size = f.size_bytes.div_ceil(1024);
        rows.push(vec![btn(
            format!("{mark}{short_label} ({kb_size}KB)"),
            format!("set:memory_idx:{idx}"),
        )]);
    }
    rows.push(vec![
        btn(lang.pick("✨ 新建本会话记忆", "✨ Create New", "✨ 新規作成", "✨ 새 메모리 생성", "✨ Neu erstellen", "✨ Créer", "✨ Crear nueva", "✨ Создать"), "act:memory_create"),
        btn(lang.pick("⬅️ 返回记忆面板", "⬅️ Back", "⬅️ 戻る", "⬅️ 뒤로", "⬅️ Zurück", "⬅️ Retour", "⬅️ Volver", "⬅️ Назад"), "menu:memory"),
    ]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

/// Level 1 model selector: pick one of the 6 base model families cleanly.
pub fn model_families_keyboard(current_model: &str, lang: Lang) -> ReplyMarkup {
    let active_family = find_variant_by_model(current_model).map(|(f, _)| f.key);
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for f in MODEL_FAMILIES.iter() {
        let mark = if active_family == Some(f.key) { "✅ " } else { "" };
        row.push(btn(
            format!("{mark}{}", f.label),
            format!("menu:model_family:{}", f.key),
        ));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![btn(
        lang.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"),
        "menu:main",
    )]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

/// Level 2 model selector: pick the reasoning effort / variant within a chosen model family.
pub fn model_variants_keyboard(family: &ModelFamily, current_model: &str, lang: Lang) -> ReplyMarkup {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for v in family.variants {
        let mark = if v.id.eq_ignore_ascii_case(current_model) { "✅ " } else { "" };
        let vlabel = match v.effort {
            Some("low") => lang.pick("Low（快速）", "Low (Fast)", "Low（高速）", "Low (빠름)", "Low (Schnell)", "Low (Rapide)", "Low (Rápido)", "Low (Быстро)"),
            Some("medium") => lang.pick("Medium（均衡）", "Medium (Balanced)", "Medium（標準）", "Medium (균형)", "Medium (Ausgewogen)", "Medium (Équilibré)", "Medium (Equilibrado)", "Medium (Баланс)"),
            Some("high") => lang.pick("High（深度）", "High (Deep)", "High（深い推論）", "High (깊음)", "High (Tief)", "High (Approfondi)", "High (Profundo)", "High (Глубоко)"),
            Some("xhigh") => lang.pick("XHigh（极深）", "XHigh (Max)", "XHigh（最大）", "XHigh (최대)", "XHigh (Max)", "XHigh (Max)", "XHigh (Máx)", "XHigh (Макс)"),
            _ => v.short_label,
        };
        row.push(btn(format!("{mark}{vlabel}"), format!("set:model:{}", v.id)));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![
        btn(lang.pick("⬅️ 重选模型", "⬅️ Models", "⬅️ モデル一覧", "⬅️ 모델 목록", "⬅️ Modelle", "⬅️ Modèles", "⬅️ Modelos", "⬅️ Модели"), "menu:models"),
        btn(lang.pick("🏠 主菜单", "🏠 Home", "🏠 ホーム", "🏠 메인", "🏠 Menü", "🏠 Accueil", "🏠 Inicio", "🏠 Меню"), "menu:main"),
    ]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

pub fn effort_keyboard(current_effort: &str, lang: Lang) -> ReplyMarkup {
    let row: Vec<InlineKeyboardButton> = EFFORT_LEVELS
        .iter()
        .map(|e| {
            let mark = if e.eq_ignore_ascii_case(current_effort) { "✅ " } else { "" };
            btn(format!("{mark}{e}"), format!("set:effort:{e}"))
        })
        .collect();
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: vec![
            row,
            vec![btn(
                lang.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"),
                "menu:main",
            )],
        ],
    })
}

pub fn mode_keyboard(current_mode: &str, lang: Lang) -> ReplyMarkup {
    let row: Vec<InlineKeyboardButton> = EXEC_MODES
        .iter()
        .map(|m| {
            let mark = if m.eq_ignore_ascii_case(current_mode) { "✅ " } else { "" };
            btn(format!("{mark}{m}"), format!("set:mode:{m}"))
        })
        .collect();
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: vec![
            row,
            vec![btn(
                lang.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"),
                "menu:main",
            )],
        ],
    })
}

pub fn sessions_keyboard(
    list: &[ConversationSummary],
    current_cid: Option<&str>,
    lang: Lang,
) -> ReplyMarkup {
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let step_unit = lang.pick("步", " steps", "件", "단계", " Schr.", " étapes", " pasos", " шаг.");
    for item in list.iter().take(8) {
        let mark = if current_cid == Some(item.conversation_id.as_str()) {
            "✅ "
        } else {
            "💬 "
        };
        let fallback_id: String = item.conversation_id.chars().take(8).collect();
        let raw_title = if !item.title.trim().is_empty() {
            item.title.trim()
        } else if !item.preview.trim().is_empty() {
            item.preview.trim()
        } else {
            &fallback_id
        };
        let short: String = raw_title.chars().take(26).collect();
        let short_id: String = item.conversation_id.chars().take(12).collect();
        rows.push(vec![btn(
            format!("{mark}{short} ({}{step_unit})", item.step_count),
            format!("set:session:{short_id}"),
        )]);
    }
    rows.push(vec![
        btn(lang.pick("✨ 新建会话", "✨ New Chat", "✨ 新規会話", "✨ 새 대화", "✨ Neu", "✨ Nouveau", "✨ Nuevo", "✨ Новый чат"), "act:new"),
        btn(lang.pick("⬅️ 返回主菜单", "⬅️ Main Menu", "⬅️ メインメニュー", "⬅️ 메인 메뉴", "⬅️ Hauptmenü", "⬅️ Menu principal", "⬅️ Menú principal", "⬅️ Главное меню"), "menu:main"),
    ]);
    ReplyMarkup::Inline(InlineKeyboardMarkup {
        inline_keyboard: rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_level_model_menu_covers_all_families_and_variants() {
        let kb = model_families_keyboard("gemini-4-neon-medium", Lang::De);
        let ReplyMarkup::Inline(markup) = kb else {
            panic!("expected inline keyboard");
        };
        let fam_count: usize = markup
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| b.callback_data.starts_with("menu:model_family:"))
            .count();
        assert_eq!(fam_count, MODEL_FAMILIES.len());

        let mut total_variants = 0usize;
        for f in MODEL_FAMILIES {
            let vkb = model_variants_keyboard(f, "gemini-4-neon-medium", Lang::Ru);
            let ReplyMarkup::Inline(vm) = vkb else {
                panic!("expected variant keyboard");
            };
            let cnt = vm
                .inline_keyboard
                .iter()
                .flatten()
                .filter(|b| b.callback_data.starts_with("set:model:"))
                .count();
            assert_eq!(cnt, f.variants.len());
            total_variants += cnt;
        }
        assert_eq!(total_variants, 20);

        let lkb = language_keyboard(Lang::Fr);
        let ReplyMarkup::Inline(lm) = lkb else {
            panic!("expected language keyboard");
        };
        let lang_btns: usize = lm
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| b.callback_data.starts_with("set:lang:"))
            .count();
        assert_eq!(lang_btns, 8);
    }
}
