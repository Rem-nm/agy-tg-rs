use crate::config::{BotConfig, DefaultsConfig};
use crate::i18n::Lang;
use crate::models::{max_context_window, model_has_embedded_effort, model_label};
use crate::profiles::{is_minimal_mode, list_memory_files, resolve_effective_profile};
use crate::state::ChatSession;
use crate::telegram::render::escape_html;
use crate::ui::cards::{format_token_count, format_with_commas};

pub fn main_menu_text(bot: &BotConfig, defaults: &DefaultsConfig, session: &ChatSession) -> String {
    let lang = session.effective_lang(bot);
    let cid: String = session
        .conversation_id
        .as_deref()
        .map(|s| s.chars().take(12).collect())
        .unwrap_or_else(|| {
            lang.pick(
                "（未绑定，发消息自动创建）",
                "(unbound, auto-created on first message)",
                "（未接続・最初の送信で自動作成）",
                "(미연결, 첫 메시지 시 자동 생성)",
                "(ungebunden, wird automatisch erstellt)",
                "(non liée, créée au premier message)",
                "(sin vincular, se crea al enviar mensaje)",
                "(не привязан, создаётся при первом сообщении)",
            )
            .to_string()
        });
    let title = session
        .conversation_title
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| lang.pick("未命名", "Untitled", "無題", "제목 없음", "Ohne Titel", "Sans titre", "Sin título", "Без названия"));
    let ws = session
        .settings
        .workspace
        .as_deref()
        .unwrap_or_else(|| bot.workspace.to_str().unwrap_or(""));
    let profile = resolve_effective_profile(&defaults.profiles_file, session);
    let mem_status = if profile.memory_text.is_empty() {
        lang.pick(
            "未加载（点下方「📝 专属记忆」一键挂载）",
            "Not loaded (tap 📝 Memory below)",
            "未設定（下の「📝 メモリ」から設定）",
            "미연결 (아래 📝 메모리 버튼으로 설정)",
            "Nicht geladen (unten auf 📝 Speicher tippen)",
            "Non chargée (touchez 📝 Mémoire ci-dessous)",
            "Sin cargar (pulsa 📝 Memoria abajo)",
            "Не загружена (нажмите 📝 Память ниже)",
        )
        .to_string()
    } else {
        let fname = profile
            .memory_source
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("memory");
        format!(
            "{} (<code>{}</code>)",
            lang.pick("已热加载 ✅", "Active ✅", "読込済 ✅", "활성화 ✅", "Aktiv ✅", "Active ✅", "Activa ✅", "Активна ✅"),
            escape_html(fname)
        )
    };
    let ui_mode = if is_minimal_mode(bot, session, &profile) {
        lang.pick("🍃 极简模式（聊天）", "🍃 Minimal (Chat)", "🍃 ミニマル（チャット）", "🍃 미니멀 (채팅)", "🍃 Minimal (Chat)", "🍃 Minimal (Chat)", "🍃 Minimalista (Chat)", "🍃 Минимальный (Чат)")
    } else {
        lang.pick("📋 正常模式", "📋 Normal", "📋 通常モード", "📋 일반 모드", "📋 Normal", "📋 Normal", "📋 Normal", "📋 Обычный")
    };
    let pinned = if bot.pinned_conversation_id.is_some() {
        lang.pick("（固定绑定）", " (pinned)", "（固定）", " (고정)", " (fixiert)", " (épinglée)", " (fijada)", " (закреплён)")
    } else {
        ""
    };
    let model_line = if model_has_embedded_effort(&session.settings.model) {
        format!("<code>{}</code>", escape_html(&model_label(&session.settings.model)))
    } else {
        format!(
            "<code>{}</code> ({}: <code>{}</code>)",
            escape_html(&model_label(&session.settings.model)),
            lang.pick("深度", "effort", "深度", "깊이", "Tiefe", "effort", "esfuerzo", "глубина"),
            escape_html(&session.settings.effort)
        )
    };
    let sb = if defaults.sandbox_enabled(session.settings.sandbox) {
        lang.pick("开启", "ON", "ON", "ON", "AN", "ON", "SÍ", "ВКЛ")
    } else {
        lang.pick("关闭", "OFF", "OFF", "OFF", "AUS", "OFF", "NO", "ВЫКЛ")
    };

    format!(
        "📋 <b>{} — {}</b>\n\n\
         • <b>{}：</b>{} <code>{}</code>{}\n\
         • <b>{}：</b>{}\n\
         • <b>{}：</b><code>{}</code> ｜ <b>{}：</b>{}\n\
         • <b>{}：</b>{} ｜ <b>{}：</b>{}\n\
         • <b>{}：</b>{}\n\
         • <b>{}：</b><code>{}</code>",
        lang.pick("AGY 控制面板", "AGY Control Panel", "AGY コントロールパネル", "AGY 제어 패널", "AGY-Steuerung", "Panneau AGY", "Panel AGY", "Панель AGY"),
        escape_html(&bot.name),
        lang.pick("当前会话", "Session", "現在の会話", "현재 대화", "Sitzung", "Session", "Sesión", "Диалог"),
        escape_html(title),
        escape_html(&cid),
        pinned,
        lang.pick("模型", "Model", "モデル", "모델", "Modell", "Modèle", "Modelo", "Модель"),
        model_line,
        lang.pick("执行模式", "Exec Mode", "実行モード", "실행 모드", "Ausführung", "Exécution", "Ejecución", "Режим"),
        escape_html(&session.settings.mode),
        lang.pick("沙箱", "Sandbox", "サンドボックス", "샌드박스", "Sandbox", "Sandbox", "Sandbox", "Песочница"),
        sb,
        lang.pick("界面模式", "UI Mode", "画面モード", "화면 모드", "Oberfläche", "Interface", "Interfaz", "Интерфейс"),
        ui_mode,
        lang.pick("语言", "Language", "言語", "언어", "Sprache", "Langue", "Idioma", "Язык"),
        lang.native_name(),
        lang.pick("专属记忆", "Memory", "専用メモリ", "전용 메모리", "Speicher", "Mémoire", "Memoria", "Память"),
        mem_status,
        lang.pick("工作区", "Workspace", "作業ディレクトリ", "작업 디렉터리", "Arbeitsordner", "Espace", "Carpeta", "Каталог"),
        escape_html(ws),
    )
}

pub fn memory_panel_text(defaults: &DefaultsConfig, session: &ChatSession, lang: Lang) -> String {
    let profile = resolve_effective_profile(&defaults.profiles_file, session);
    let avail = list_memory_files(&defaults.profiles_file);

    if !profile.memory_text.is_empty() {
        let source_name = profile
            .memory_source
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("memory");
        let char_count = profile.memory_text.chars().count();
        let preview: String = if char_count > 300 {
            let s: String = profile.memory_text.chars().take(297).collect();
            format!("{s}…")
        } else {
            profile.memory_text.clone()
        };
        format!(
            "📝 <b>{}</b>\n\n\
             • <b>{}：</b>{}\n\
             • <b>{}：</b><code>{}</code> ({} chars)\n\
             • <b>{}：</b>{}\n\n\
             <b>{}：</b>\n<pre>{}</pre>\n\n\
             💡 <code>/memory add ...</code> · <code>/memory set ...</code> · <code>/memory off</code>",
            lang.pick("专属记忆管理", "Conversation Memory", "専用メモリ管理", "전용 메모리 관리", "Konversationsspeicher", "Mémoire de conversation", "Memoria de conversación", "Память диалога"),
            lang.pick("当前状态", "Status", "状態", "상태", "Status", "Statut", "Estado", "Статус"),
            lang.pick("已热加载 ✅", "Active (hot-reloaded) ✅", "読込済 ✅", "활성화 ✅", "Aktiv (Hot-Reload) ✅", "Active (à chaud) ✅", "Activa (en caliente) ✅", "Активна ✅"),
            lang.pick("记忆文件", "File", "ファイル", "파일", "Datei", "Fichier", "Archivo", "Файл"),
            escape_html(source_name),
            char_count,
            lang.pick("可用记忆库", "Library files", "保存済み件数", "저장된 파일", "Verfügbare Dateien", "Fichiers disponibles", "Archivos disponibles", "Файлов в библиотеке"),
            avail.len(),
            lang.pick("内容预览", "Preview", "プレビュー", "미리보기", "Vorschau", "Aperçu", "Vista previa", "Предпросмотр"),
            escape_html(&preview),
        )
    } else {
        format!(
            "📝 <b>{}</b>\n\n\
             • <b>{}：</b>{}\n\
             • <b>{}：</b>{}\n\n\
             {}\n\n\
             💡 <code>/memory add ...</code>",
            lang.pick("专属记忆管理", "Conversation Memory", "専用メモリ管理", "전용 메모리 관리", "Konversationsspeicher", "Mémoire de conversation", "Memoria de conversación", "Память диалога"),
            lang.pick("当前状态", "Status", "状態", "상태", "Status", "Statut", "Estado", "Статус"),
            lang.pick("未加载", "Not loaded", "未設定", "미연결", "Nicht geladen", "Non chargée", "Sin cargar", "Не загружена"),
            lang.pick("可用记忆库", "Available files", "利用可能ファイル", "사용 가능한 파일", "Verfügbare Dateien", "Fichiers disponibles", "Archivos disponibles", "Доступные файлы"),
            avail.len(),
            lang.pick(
                "专属记忆会在每轮对话前热加载注入人设或长期偏好：\n1️⃣ 点「📂 挂载已有记忆」直接选择\n2️⃣ 点「✨ 新建本会话记忆」一键建模板\n3️⃣ 发送 <code>/memory add &lt;内容&gt;</code> 自动建档并追加",
                "Hot-reloaded Markdown memory injected before every turn:\n1️⃣ Tap 📂 Load Existing to mount a file\n2️⃣ Tap ✨ Create New for a starter template\n3️⃣ Send <code>/memory add &lt;note&gt;</code> to create &amp; append",
                "毎ターン前に自動読込される専用メモリです：\n1️⃣「📂 既存メモリ選択」でマウント\n2️⃣「✨ 新規作成」でテンプレート作成\n3️⃣ <code>/memory add &lt;内容&gt;</code> で自動作成＆追記",
                "매 턴마다 자동 반영되는 전용 메모리입니다:\n1️⃣ 📂 기존 메모리 불러오기\n2️⃣ ✨ 새 메모리 생성\n3️⃣ <code>/memory add &lt;내용&gt;</code> 으로 자동 생성 및 추가",
                "Markdown-Speicher, der vor jeder Antwort geladen wird:\n1️⃣ 📂 Vorhandene laden wählen\n2️⃣ ✨ Neu erstellen für eine Vorlage\n3️⃣ <code>/memory add &lt;Notiz&gt;</code> zum Anlegen &amp; Hinzufügen",
                "Mémoire Markdown rechargée avant chaque tour :\n1️⃣ Touchez 📂 Charger existant\n2️⃣ Touchez ✨ Créer nouveau\n3️⃣ Envoyez <code>/memory add &lt;note&gt;</code> pour créer et ajouter",
                "Memoria Markdown recargada antes de cada turno:\n1️⃣ Pulsa 📂 Cargar existente\n2️⃣ Pulsa ✨ Crear nueva\n3️⃣ Envía <code>/memory add &lt;nota&gt;</code> para crear y añadir",
                "Markdown-память, загружаемая перед каждым ответом:\n1️⃣ Нажмите 📂 Выбрать файл\n2️⃣ Нажмите ✨ Создать новую\n3️⃣ Отправьте <code>/memory add &lt;текст&gt;</code> для записи",
            ),
        )
    }
}

pub fn status_text(bot: &BotConfig, defaults: &DefaultsConfig, session: &ChatSession, queued: usize) -> String {
    let lang = session.effective_lang(bot);
    let base = main_menu_text(bot, defaults, session);
    let max_ctx = max_context_window(&session.settings.model);
    let active = session.active_input_tokens.unwrap_or(0);
    let pct = session.context_percentage.unwrap_or(0);
    let auto_cmp = bot
        .auto_compact_pct
        .map(|p| format!("{p}%"))
        .unwrap_or_else(|| lang.pick("关闭", "OFF", "OFF", "OFF", "AUS", "OFF", "NO", "ВЫКЛ").to_string());

    format!(
        "{base}\n\n\
         📊 <b>{}</b>\n\
         • <b>{}：</b>{} / {} ({pct}%)\n\
         • <b>{}：</b><code>{auto_cmp}</code>\n\
         • <b>{}：</b><code>{}</code> tokens (in {} · out {} · think {} · cache {})\n\
         • <b>{}：</b><code>{queued}</code>",
        lang.pick("运行统计", "Runtime Stats", "稼働統計", "실행 통계", "Laufzeitstatistik", "Statistiques", "Estadísticas", "Статистика"),
        lang.pick("活跃上下文", "Active Context", "アクティブコンテキスト", "활성 컨텍스트", "Aktiver Kontext", "Contexte actif", "Contexto activo", "Активный контекст"),
        format_with_commas(active),
        format_with_commas(max_ctx),
        lang.pick("自动压缩阈值", "Auto-compact", "自動圧縮しきい値", "자동 압축 임계값", "Auto-Compact", "Auto-compaction", "Autocompactación", "Автосжатие"),
        lang.pick("累计总消耗", "Total Tokens", "累計トークン", "누적 토큰", "Gesamt-Tokens", "Total des tokens", "Total de tokens", "Всего токенов"),
        format_token_count(session.usage_totals.total_tokens),
        format_token_count(session.usage_totals.input_tokens),
        format_token_count(session.usage_totals.output_tokens),
        format_token_count(session.usage_totals.thinking_tokens),
        format_token_count(session.usage_totals.cache_read_tokens),
        lang.pick("当前队列待处理", "Queued Tasks", "待機中タスク", "대기 중인 작업", "Warteschlange", "En file d'attente", "En cola", "В очереди"),
    )
}

pub fn help_text(bot: &BotConfig, lang: Lang) -> String {
    format!(
        "🤖 <b>agy-tg-rs — {}</b>\n\n\
         <b>{}</b>\n\
         • <code>/menu</code> — {}\n\
         • <code>/new</code> · <code>/stop</code> — {}\n\
         • <code>/session</code> · <code>/resume</code> · <code>/continue</code> — {}\n\
         • <code>/model</code> · <code>/mode</code> · <code>/sandbox</code> — {}\n\
         • <code>/minimal</code> · <code>/memory</code> · <code>/lang</code> — {}\n\
         • <code>/quota</code> · <code>/context</code> · <code>/compact</code> — {}\n\
         • <code>/status</code> · <code>/usage</code> · <code>/workspace</code> · <code>/title</code>\n\n\
         💡 {}",
        escape_html(&bot.name),
        lang.pick("常用核心命令：", "Core Commands:", "主なコマンド：", "주요 명령어:", "Wichtige Befehle:", "Commandes principales :", "Comandos principales:", "Основные команды:"),
        lang.pick("打开交互式控制面板", "Open interactive control panel", "コントロールパネルを開く", "제어 패널 열기", "Steuerungsmenü öffnen", "Ouvrir le panneau interactif", "Abrir panel interactivo", "Открыть панель управления"),
        lang.pick("新建会话 / 立即停止任务", "New chat / stop active task", "新規会話 / 実行中タスクを停止", "새 대화 / 실행 중 작업 중지", "Neuer Chat / Aufgabe stoppen", "Nouveau chat / arrêter la tâche", "Nuevo chat / detener tarea", "Новый чат / остановить задачу"),
        lang.pick("浏览、恢复或继续历史会话", "Browse, resume, or continue sessions", "履歴セッションの閲覧・再開", "이전 대화 탐색 및 재개", "Sitzungen durchsuchen & fortsetzen", "Parcourir ou reprendre une session", "Explorar o reanudar sesiones", "Просмотр и возобновление диалогов"),
        lang.pick("两级模型与深度 / 执行模式 / 沙箱", "2-level model & effort / mode / sandbox", "2段階モデル・深度 / 実行モード / サンドボックス", "2단계 모델·깊이 / 실행 모드 / 샌드박스", "Modell & Tiefe / Modus / Sandbox", "Modèle & effort / mode / sandbox", "Modelo y nivel / modo / sandbox", "Модель и глубина / режим / песочница"),
        lang.pick("极简模式切换 / 专属记忆 / 8 种语言切换", "Minimal mode / memory / 8 languages", "ミニマル切替 / 専用メモリ / 8言語切替", "미니멀 전환 / 전용 메모리 / 8개 언어", "Minimalmodus / Speicher / 8 Sprachen", "Mode minimal / mémoire / 8 langues", "Modo minimalista / memoria / 8 idiomas", "Миним. режим / память / 8 языков"),
        lang.pick("秒查配额 / 上下文卡片 / 压缩上下文", "Quota / context card / compact", "残クォータ / コンテキスト / 圧縮", "할당량 / 컨텍스트 / 압축", "Kontingent / Kontext / Komprimieren", "Quota / contexte / compacter", "Cuota / contexto / compactar", "Квота / контекст / сжатие"),
        lang.pick(
            "直接发送文字、图片、文件或贴纸即可对话；收到消息会自动回应 👀，回完自动清除。",
            "Send text, photos, documents, or stickers directly; 👀 acknowledges receipt and clears when done.",
            "テキスト・画像・ファイル・スタンプをそのまま送信できます。",
            "텍스트, 이미지, 파일, 스티커를 바로 보내 대화할 수 있습니다.",
            "Sende Text, Fotos, Dateien oder Sticker direkt; 👀 bestätigt den Empfang.",
            "Envoyez texte, photos, fichiers ou stickers directement ; 👀 confirme la réception.",
            "Envía texto, fotos, archivos o stickers directamente; 👀 confirma la recepción.",
            "Отправляйте текст, фото, файлы или стикеры напрямую; 👀 подтверждает получение.",
        ),
    )
}
