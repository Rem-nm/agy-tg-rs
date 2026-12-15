use anyhow::{bail, Context, Result};
use std::collections::HashSet;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::config::{AppConfig, ResolvedConfig};
use crate::i18n::Lang;
use crate::telegram::client::TelegramClient;

#[derive(Clone)]
pub struct InitBotSpec {
    pub id: String,
    pub name: String,
    pub token_env: String,
    pub token: String,
    pub allowed_user_ids: Vec<i64>,
    pub minimal_default: bool,
    pub default_model: String,
    pub default_effort: String,
    pub auto_compact_pct: Option<u8>,
    pub pinned_conversation_id: Option<String>,
}

impl std::fmt::Debug for InitBotSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InitBotSpec")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("token_env", &self.token_env)
            .field("token", &"<REDACTED>")
            .field("allowed_user_ids", &self.allowed_user_ids)
            .field("minimal_default", &self.minimal_default)
            .field("default_model", &self.default_model)
            .field("default_effort", &self.default_effort)
            .field("auto_compact_pct", &self.auto_compact_pct)
            .field("pinned_conversation_id", &self.pinned_conversation_id)
            .finish()
    }
}

struct EchoGuard {
    active: bool,
}

impl EchoGuard {
    fn suppress_if_tty() -> Self {
        if io::stdin().is_terminal() {
            let ok = Command::new("stty")
                .arg("-echo")
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            Self { active: ok }
        } else {
            Self { active: false }
        }
    }
}

impl Drop for EchoGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = Command::new("stty").arg("echo").status();
        }
    }
}

fn prompt_line(label: &str, default: Option<&str>, lang: Lang) -> Result<String> {
    if let Some(def) = default {
        let def_word = lang.pick("默认", "default", "デフォルト", "기본값", "Standard", "défaut", "por defecto", "по умолч.");
        print!("{label} [{def_word}: {def}]: ");
    } else {
        print!("{label}: ");
    }
    io::stdout().flush()?;
    let mut buf = String::new();
    let n = io::stdin().read_line(&mut buf)?;
    if n == 0 {
        bail!(
            "{}",
            lang.pick(
                "标准输入已关闭，初始化已中断",
                "stdin closed; setup aborted",
                "標準入力が閉じられたため初期化を中断しました",
                "표준 입력이 닫혀 초기화를 중단했습니다",
                "stdin geschlossen; Einrichtung abgebrochen",
                "stdin fermé ; initialisation annulée",
                "stdin cerrado; instalación cancelada",
                "stdin закрыт; инициализация прервана",
            )
        );
    }
    let trimmed = buf.trim();
    if trimmed.is_empty() {
        Ok(default.unwrap_or("").to_string())
    } else {
        Ok(trimmed.to_string())
    }
}

fn prompt_secret(label: &str, lang: Lang) -> Result<String> {
    let hint = lang.pick(
        "输入内容不回显",
        "hidden input",
        "入力は非表示",
        "입력 숨김",
        "verdeckte Eingabe",
        "saisie masquée",
        "entrada oculta",
        "скрытый ввод",
    );
    print!("{label} ({hint}): ");
    io::stdout().flush()?;
    let guard = EchoGuard::suppress_if_tty();
    let mut buf = String::new();
    let read_res = io::stdin().read_line(&mut buf);
    drop(guard);
    if io::stdin().is_terminal() {
        println!();
    }
    let n = read_res?;
    if n == 0 {
        bail!("stdin closed; setup aborted");
    }
    Ok(buf.trim().to_string())
}

fn prompt_yes_no(label: &str, default_yes: bool, lang: Lang) -> Result<bool> {
    let hint = if default_yes { "Y/n" } else { "y/N" };
    let ans = prompt_line(&format!("{label} ({hint})"), None, lang)?;
    let lower = ans.to_ascii_lowercase();
    if lower.is_empty() {
        Ok(default_yes)
    } else {
        Ok(matches!(
            lower.as_str(),
            "y" | "yes" | "1" | "是" | "はい" | "예" | "j" | "ja" | "o" | "oui" | "s" | "si" | "sí" | "д" | "да"
        ))
    }
}

fn prompt_language() -> Result<Lang> {
    println!("============================================================");
    println!("  🌐 Select Language / 选择语言 / Sprache / Langue / Язык");
    println!("============================================================");
    println!("  1) 简体中文 (zh)  [Default]");
    println!("  2) English  (en)");
    println!("  3) 日本語   (ja)");
    println!("  4) 한국어   (ko)");
    println!("  5) Deutsch  (de)");
    println!("  6) Français (fr)");
    println!("  7) Español  (es)");
    println!("  8) Русский  (ru)");
    print!("Choice [1-8, default 1]: ");
    io::stdout().flush()?;
    let mut buf = String::new();
    let n = io::stdin().read_line(&mut buf)?;
    if n == 0 {
        return Ok(Lang::Zh);
    }
    let trimmed = buf.trim();
    if trimmed.is_empty() {
        return Ok(Lang::Zh);
    }
    Ok(Lang::parse_loose(trimmed).unwrap_or(Lang::Zh))
}

fn detect_agy_bin() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());
    let candidates = [
        PathBuf::from(format!("{home}/.local/bin/agy")),
        PathBuf::from("/root/.local/bin/agy"),
        PathBuf::from("/usr/local/bin/agy"),
    ];
    for c in &candidates {
        if c.is_file() {
            return c.clone();
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join("agy");
            if p.is_file() {
                return p;
            }
        }
    }
    candidates[0].clone()
}

fn write_owner_only(path: &Path, content: &str) -> Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("failed opening {} with mode 0600", path.display()))?;
    f.write_all(content.as_bytes())
        .with_context(|| format!("failed writing {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("failed chmod 0600 on {}", path.display()))?;
    }
    Ok(())
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn parse_user_ids(raw: &str) -> Vec<i64> {
    raw.split([',', ' ', ';', '，'])
        .filter_map(|s| {
            let t = s.trim();
            if t.is_empty() {
                None
            } else {
                t.parse::<i64>().ok().filter(|&id| id > 0)
            }
        })
        .collect()
}

fn sanitize_bot_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_string()).to_string()
}

fn systemd_quote(s: &str) -> String {
    let escaped = s
        .replace('%', "%%")
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

pub fn render_config_toml(
    install_dir: &Path,
    agy_bin: &Path,
    workspace: &Path,
    agy_db_path: &Path,
    language: Lang,
    bots: &[InitBotSpec],
) -> String {
    let data_dir = install_dir.join("data");
    let profiles_file = data_dir.join("conversation-profiles.json");
    let lock_file = data_dir.join("agy-tg-rs.lock");
    let projects_root = workspace.parent().unwrap_or(workspace);

    let mut out = format!(
        "# agy-tg-rs configuration (generated by `agy-tg-rs init`)\n\
         # Security rule: NEVER put plaintext Bot Tokens here; inject via chmod 600 secrets.env.\n\n\
         [defaults]\n\
         language = {}\n\
         agy_bin = {}\n\
         workspace = {}\n\
         projects_root = {}\n\
         agy_db_path = {}\n\
         profiles_file = {}\n\
         lock_file = {}\n\
         timeout_secs = 1800\n\
         max_output_bytes = 20000000\n\
         max_message_chars = 3900\n\
         max_queue_size = 8\n\
         global_max_concurrency = 2\n\
         # WARNING: enabling both flags skips permission checks in unsandboxed sessions.\n\
         allow_dangerously_skip_permissions = false\n\
         allow_sandbox_disable = false\n",
        toml_string(language.code()),
        toml_string(&agy_bin.display().to_string()),
        toml_string(&workspace.display().to_string()),
        toml_string(&projects_root.display().to_string()),
        toml_string(&agy_db_path.display().to_string()),
        toml_string(&profiles_file.display().to_string()),
        toml_string(&lock_file.display().to_string()),
    );

    for b in bots {
        out.push_str(&render_bot_toml_block(install_dir, b));
    }

    out
}

pub fn render_bot_toml_block(install_dir: &Path, b: &InitBotSpec) -> String {
    let data_dir = install_dir.join("data");
    let state_file = data_dir.join(format!("state-{}.json", b.id));
    let temp_dir = install_dir.join("tmp").join(&b.id);
    let ids: Vec<String> = b.allowed_user_ids.iter().map(ToString::to_string).collect();
    let mut out = format!(
        "\n[[bots]]\n\
         id = {}\n\
         name = {}\n\
         token_env = {}\n\
         allowed_user_ids = [{}]\n\
         private_only = true\n\
         state_file = {}\n\
         temp_dir = {}\n\
         hide_main_keyboard = {}\n\
         telemetry_post_prompt = {}\n\
         default_model = {}\n\
         default_effort = {}\n\
         default_mode = \"accept-edits\"\n\
         default_sandbox = true\n",
        toml_string(&b.id),
        toml_string(&b.name),
        toml_string(&b.token_env),
        ids.join(", "),
        toml_string(&state_file.display().to_string()),
        toml_string(&temp_dir.display().to_string()),
        b.minimal_default,
        !b.minimal_default,
        toml_string(&b.default_model),
        toml_string(&b.default_effort),
    );
    if let Some(pct) = b.auto_compact_pct {
        out.push_str(&format!("auto_compact_pct = {pct}\n"));
    }
    if let Some(ref cid) = b.pinned_conversation_id {
        out.push_str(&format!("pinned_conversation_id = {}\n", toml_string(cid)));
    }
    out
}

pub fn render_secrets_env(bots: &[InitBotSpec]) -> String {
    let mut out = String::from("# agy-tg-rs secrets (chmod 600 — NEVER commit to Git or share)\n");
    for b in bots {
        out.push_str(&format!("{}={}\n", b.token_env, b.token));
    }
    out
}

pub fn render_systemd_unit(bin_path: &Path, install_dir: &Path) -> String {
    let user = std::env::var("USER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "root".to_string());
    let home = std::env::var("HOME").unwrap_or_else(|_| {
        if user == "root" {
            "/root".to_string()
        } else {
            format!("/home/{user}")
        }
    });
    let config_path = install_dir.join("config.toml");
    let env_path = install_dir.join("secrets.env");
    let path_val = format!("{home}/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin");
    format!(
        "[Unit]\n\
         Description=Antigravity CLI Multi-Bot Telegram Bridge (agy-tg-rs)\n\
         After=network-online.target\n\
         Wants=network-online.target\n\n\
         [Service]\n\
         Type=simple\n\
         User={user}\n\
         WorkingDirectory={}\n\
         Environment={}\n\
         Environment={}\n\
         Environment=RUST_LOG=info\n\
         ExecStart={} --config {} --env-file {}\n\
         Restart=always\n\
         RestartSec=3\n\
         TimeoutStopSec=10\n\n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        install_dir.display().to_string().replace('%', "%%"),
        systemd_quote(&format!("HOME={home}")),
        systemd_quote(&format!("PATH={path_val}")),
        systemd_quote(&bin_path.display().to_string()),
        systemd_quote(&config_path.display().to_string()),
        systemd_quote(&env_path.display().to_string()),
    )
}

pub async fn run_init_wizard(install_dir: PathBuf) -> Result<()> {
    let lang = prompt_language()?;
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".to_string());

    println!();
    println!("============================================================");
    println!(
        "  🤖 {}",
        lang.pick(
            "agy-tg-rs 首次安装与初始化引导向导",
            "agy-tg-rs Interactive Setup Wizard",
            "agy-tg-rs 初回セットアップウィザード",
            "agy-tg-rs 초기 설치 안내 마법사",
            "agy-tg-rs Interaktiver Einrichtungsassistent",
            "Assistant de configuration agy-tg-rs",
            "Asistente interactivo de instalación agy-tg-rs",
            "Мастер первоначальной настройки agy-tg-rs",
        )
    );
    println!("============================================================");
    println!(
        "{}",
        lang.pick(
            "本向导将帮你完成 4 步配置（支持单 Bot 或多 Bot 合并单进程）：\n  1) 探测本机 agy CLI 与工作区路径\n  2) 引导添加 Telegram Bot Token（实时联网验真）与白名单 User ID\n  3) 自动生成 chmod 600 的 secrets.env 与 config.toml（零明文泄露）\n  4) 执行 --check 自检并可选安装 systemd 服务\n",
            "This wizard guides you through 4 steps (single or multi-bot in one process):\n  1) Detect local `agy` CLI & workspace paths\n  2) Add Telegram Bot Token(s) (with live getMe check) & whitelist User ID\n  3) Generate chmod 600 `secrets.env` & token-free `config.toml`\n  4) Run `--check` validation & optionally install a systemd service\n",
            "4 ステップで初期設定を完了します（単一プロセスで複数 Bot に対応）：\n  1) ローカルの `agy` CLI と作業ディレクトリを検出\n  2) Telegram Bot Token（getMe 検証付き）とホワイトリスト User ID を登録\n  3) chmod 600 の `secrets.env` と `config.toml` を自動生成\n  4) `--check` 検証と systemd サービス生成（任意）\n",
            "4단계로 초기 설정을 완료합니다 (단일 프로세스로 다중 Bot 지원):\n  1) 로컬 `agy` CLI 및 작업 디렉터리 감지\n  2) Telegram Bot Token(실시간 getMe 검증) 및 허용 User ID 등록\n  3) chmod 600 `secrets.env` 및 토큰 없는 `config.toml` 생성\n  4) `--check` 검증 및 systemd 서비스 설치(선택)\n",
            "Dieser Assistent führt in 4 Schritten durch die Einrichtung (1 Prozess, mehrere Bots):\n  1) Lokales `agy`-CLI & Arbeitsverzeichnis erkennen\n  2) Telegram-Bot-Token (mit getMe-Prüfung) & Whitelist-User-ID hinzufügen\n  3) `secrets.env` (chmod 600) & tokenfreie `config.toml` erzeugen\n  4) `--check` ausführen & optional systemd-Dienst installieren\n",
            "Cet assistant vous guide en 4 étapes (un ou plusieurs bots dans un seul processus) :\n  1) Détecter le CLI local `agy` et l'espace de travail\n  2) Ajouter le(s) Token(s) Telegram (vérification getMe) et votre User ID\n  3) Générer `secrets.env` (chmod 600) et `config.toml` sans token\n  4) Lancer `--check` et installer un service systemd (optionnel)\n",
            "Este asistente te guía en 4 pasos (uno o varios bots en un solo proceso):\n  1) Detectar el CLI local `agy` y el directorio de trabajo\n  2) Añadir Token(s) de Telegram (con verificación getMe) y tu User ID\n  3) Generar `secrets.env` (chmod 600) y `config.toml` sin tokens\n  4) Ejecutar `--check` e instalar servicio systemd (opcional)\n",
            "Мастер проведёт настройку за 4 шага (один или несколько ботов в одном процессе):\n  1) Найти локальный `agy` CLI и рабочую папку\n  2) Добавить Bot Token (с проверкой getMe) и ваш User ID\n  3) Создать `secrets.env` (chmod 600) и `config.toml` без токенов\n  4) Проверить `--check` и установить systemd-сервис (по желанию)\n",
        )
    );

    let dir_str = prompt_line(
        lang.pick(
            "📁 配置与数据存放目录",
            "📁 Config & data directory",
            "📁 設定・データ保存先ディレクトリ",
            "📁 설정 및 데이터 저장 디렉터리",
            "📁 Konfigurations- & Datenverzeichnis",
            "📁 Répertoire de configuration et données",
            "📁 Directorio de configuración y datos",
            "📁 Каталог конфигурации и данных",
        ),
        Some(&install_dir.display().to_string()),
        lang,
    )?;
    let install_dir = PathBuf::from(dir_str);

    // Step 1
    println!(
        "\n--- {} ---",
        lang.pick(
            "步骤 1/4：本机 agy 环境探测",
            "Step 1/4: Local agy Environment",
            "ステップ 1/4：ローカル agy 環境の検出",
            "단계 1/4: 로컬 agy 환경 확인",
            "Schritt 1/4: Lokale agy-Umgebung",
            "Étape 1/4 : Environnement agy local",
            "Paso 1/4: Entorno agy local",
            "Шаг 1/4: Локальное окружение agy",
        )
    );
    let detected_agy = detect_agy_bin();
    let agy_bin = loop {
        let input = prompt_line(
            lang.pick(
                "🔧 agy 可执行文件路径",
                "🔧 Path to `agy` binary",
                "🔧 `agy` 実行ファイルのパス",
                "🔧 `agy` 실행 파일 경로",
                "🔧 Pfad zur `agy`-Binärdatei",
                "🔧 Chemin du binaire `agy`",
                "🔧 Ruta al binario `agy`",
                "🔧 Путь к исполняемому файлу `agy`",
            ),
            Some(&detected_agy.display().to_string()),
            lang,
        )?;
        let p = PathBuf::from(&input);
        if is_executable_file(&p) {
            println!(
                "   ✅ {}: {}",
                lang.pick("已检测到 agy", "Found agy", "agy を検出しました", "agy 감지됨", "agy gefunden", "agy détecté", "agy detectado", "Найден agy"),
                p.display()
            );
            break p;
        }
        println!(
            "   ❌ {}: {}",
            lang.pick(
                "文件不存在，请先安装 Antigravity CLI 或输入正确路径",
                "File not found. Please install Antigravity CLI first or enter a valid path",
                "ファイルが見つかりません。Antigravity CLI をインストールするか正しいパスを入力してください",
                "파일을 찾을 수 없습니다. Antigravity CLI를 먼저 설치하거나 올바른 경로를 입력하세요",
                "Datei nicht gefunden. Bitte Antigravity CLI installieren oder gültigen Pfad eingeben",
                "Fichier introuvable. Installez Antigravity CLI ou indiquez un chemin valide",
                "Archivo no encontrado. Instala Antigravity CLI o introduce una ruta válida",
                "Файл не найден. Установите Antigravity CLI или укажите верный путь",
            ),
            p.display()
        );
    };

    let ws_fallback = std::env::current_dir().unwrap_or_else(|_| PathBuf::from(&home));
    let workspace = PathBuf::from(prompt_line(
        lang.pick(
            "📂 默认工作区目录",
            "📂 Default workspace directory",
            "📂 デフォルト作業ディレクトリ",
            "📂 기본 작업 디렉터리",
            "📂 Standard-Arbeitsverzeichnis",
            "📂 Espace de travail par défaut",
            "📂 Directorio de trabajo predeterminado",
            "📂 Рабочая директория по умолчанию",
        ),
        Some(&ws_fallback.display().to_string()),
        lang,
    )?);
    let default_db = PathBuf::from(format!("{home}/.gemini/antigravity-cli/conversation_summaries.db"));
    let agy_db_path = PathBuf::from(prompt_line(
        lang.pick(
            "🗄️  agy 会话数据库路径",
            "🗄️  agy conversation DB path",
            "🗄️  agy 会話データベースパス",
            "🗄️  agy 대화 DB 경로",
            "🗄️  Pfad zur agy-Konversations-DB",
            "🗄️  Chemin de la base de conversations agy",
            "🗄️  Ruta de la BD de conversaciones agy",
            "🗄️  Путь к БД диалогов agy",
        ),
        Some(&default_db.display().to_string()),
        lang,
    )?);

    // Step 2
    println!(
        "\n--- {} ---",
        lang.pick(
            "步骤 2/4：配置 Telegram Bot 与 Token",
            "Step 2/4: Telegram Bot & Token Setup",
            "ステップ 2/4：Telegram Bot と Token の設定",
            "단계 2/4: Telegram Bot 및 토큰 설정",
            "Schritt 2/4: Telegram-Bot & Token",
            "Étape 2/4 : Configuration du Bot Telegram et Token",
            "Paso 2/4: Configuración del Bot de Telegram y Token",
            "Шаг 2/4: Настройка Telegram-бота и токена",
        )
    );
    println!(
        "{}",
        lang.pick(
            "💡 新手教程：\n   • 获取 Bot Token：在 Telegram 搜索 @BotFather → 发送 /newbot → 复制 123456:ABC... 格式的 Token\n   • 获取你的 User ID：在 Telegram 搜索 @userinfobot → 发送任意消息即可看到纯数字 ID\n",
            "💡 Quick Guide:\n   • Get Bot Token: Open @BotFather in Telegram → send /newbot → copy the 123456:ABC... token\n   • Get your User ID: Open @userinfobot in Telegram → send any message to get your numeric ID\n",
            "💡 クイックガイド：\n   • Bot Token の取得：Telegram で @BotFather を開き /newbot を送信 → 123456:ABC... をコピー\n   • User ID の確認：Telegram で @userinfobot に何か送信すると数字 ID が表示されます\n",
            "💡 빠른 안내:\n   • Bot 토큰 발급: Telegram에서 @BotFather 검색 → /newbot 전송 → 123456:ABC... 토큰 복사\n   • User ID 확인: Telegram에서 @userinfobot 에 아무 메시지나 보내면 숫자 ID가 표시됩니다\n",
            "💡 Kurzanleitung:\n   • Bot-Token: In Telegram @BotFather öffnen → /newbot senden → Token (123456:ABC...) kopieren\n   • User-ID: In Telegram @userinfobot öffnen → beliebige Nachricht senden\n",
            "💡 Guide rapide :\n   • Token du Bot : Ouvrez @BotFather sur Telegram → /newbot → copiez le token 123456:ABC...\n   • Votre User ID : Ouvrez @userinfobot sur Telegram → envoyez un message quelconque\n",
            "💡 Guía rápida:\n   • Token del Bot: Abre @BotFather en Telegram → envía /newbot → copia el token 123456:ABC...\n   • Tu User ID: Abre @userinfobot en Telegram → envía cualquier mensaje para ver tu ID numérico\n",
            "💡 Краткая инструкция:\n   • Токен бота: откройте @BotFather в Telegram → /newbot → скопируйте токен 123456:ABC...\n   • Ваш User ID: откройте @userinfobot в Telegram → отправьте любое сообщение\n",
        )
    );

    let mut bots: Vec<InitBotSpec> = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut used_token_envs: HashSet<String> = HashSet::new();

    loop {
        let idx = bots.len() + 1;
        let prev_users = bots.first().map(|b| {
            b.allowed_user_ids
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(",")
        });
        let spec =
            prompt_single_bot(lang, idx, &used_ids, &used_token_envs, prev_users.as_deref()).await?;
        used_ids.insert(spec.id.clone());
        used_token_envs.insert(spec.token_env.clone());
        bots.push(spec);

        println!();
        if !prompt_yes_no(
            lang.pick(
                "➕ 是否继续添加下一个 Bot 到同一进程？",
                "➕ Add another bot to the same process?",
                "➕ 同じプロセスにもう 1 つ Bot を追加しますか？",
                "➕ 같은 프로세스에 다른 Bot을 추가할까요?",
                "➕ Weiteren Bot zum selben Prozess hinzufügen?",
                "➕ Ajouter un autre bot dans le même processus ?",
                "➕ ¿Añadir otro bot al mismo proceso?",
                "➕ Добавить ещё одного бота в этот же процесс?",
            ),
            false,
            lang,
        )? {
            break;
        }
        println!();
    }

    // Step 3
    println!(
        "\n--- {} ---",
        lang.pick(
            "步骤 3/4：写入配置文件与凭据",
            "Step 3/4: Writing Config & Secrets",
            "ステップ 3/4：設定と認証情報の書き込み",
            "단계 3/4: 설정 및 비밀키 파일 저장",
            "Schritt 3/4: Konfiguration & Zugangsdaten schreiben",
            "Étape 3/4 : Écriture de la configuration et des secrets",
            "Paso 3/4: Guardando configuración y credenciales",
            "Шаг 3/4: Запись конфигурации и секретов",
        )
    );
    let data_dir = install_dir.join("data");
    let memories_dir = data_dir.join("memories");
    std::fs::create_dir_all(&memories_dir)?;
    for b in &bots {
        std::fs::create_dir_all(install_dir.join("tmp").join(&b.id))?;
    }

    let config_path = install_dir.join("config.toml");
    let env_path = install_dir.join("secrets.env");
    if config_path.exists()
        && !prompt_yes_no(
            &format!(
                "⚠️ {} {}",
                config_path.display(),
                lang.pick("已存在，是否覆盖？", "already exists. Overwrite?", "は既に存在します。上書きしますか？", "파일이 이미 있습니다. 덮어쓸까요?", "existiert bereits. Überschreiben?", "existe déjà. Écraser ?", "ya existe. ¿Sobrescribir?", "уже существует. Перезаписать?")
            ),
            false,
            lang,
        )?
    {
        bail!("aborted to avoid overwriting existing config");
    }

    write_owner_only(&env_path, &render_secrets_env(&bots))?;
    write_owner_only(
        &config_path,
        &render_config_toml(&install_dir, &agy_bin, &workspace, &agy_db_path, lang, &bots),
    )?;

    let profiles_path = data_dir.join("conversation-profiles.json");
    if !profiles_path.exists() {
        write_owner_only(&profiles_path, "{}\n")?;
    }

    println!("  ✅ secrets.env (chmod 600): {}", env_path.display());
    println!("  ✅ config.toml (chmod 600): {}", config_path.display());
    println!(
        "  🔒 {}\n     allow_sandbox_disable = false, allow_dangerously_skip_permissions = false",
        lang.pick(
            "默认强制开启沙箱并保留权限检查。两个开关都改为 true 后，关闭沙箱的会话将跳过权限检查。",
            "Sandbox and permission checks are on by default. Setting both flags to true skips permission checks in unsandboxed sessions.",
            "既定でサンドボックスと権限確認が有効です。両方を true にすると、サンドボックス外では権限確認を省略します。",
            "기본적으로 샌드박스와 권한 검사가 켜집니다. 둘 다 true로 설정하면 샌드박스 밖에서 권한 검사를 건너뜁니다.",
            "Sandbox und Berechtigungsprüfung sind standardmäßig aktiv. Mit beiden Optionen auf true entfällt die Prüfung außerhalb der Sandbox.",
            "Le bac à sable et les contrôles sont actifs par défaut. Avec les deux options à true, les contrôles sont ignorés hors du bac à sable.",
            "El aislamiento y los permisos están activos por defecto. Con ambas opciones en true se omiten los controles fuera del entorno aislado.",
            "Песочница и проверка прав включены по умолчанию. Если обе настройки равны true, вне песочницы проверка прав пропускается.",
        )
    );

    // Step 4
    println!(
        "\n--- {} ---",
        lang.pick(
            "步骤 4/4：配置自检与启动指引",
            "Step 4/4: Validation & Launch",
            "ステップ 4/4：設定検証と起動案内",
            "단계 4/4: 설정 검증 및 실행 안내",
            "Schritt 4/4: Prüfung & Start",
            "Étape 4/4 : Validation et lancement",
            "Paso 4/4: Validación y lanzamiento",
            "Шаг 4/4: Проверка и запуск",
        )
    );
    let resolved = ResolvedConfig::load(&config_path, Some(&env_path))?;
    println!(
        "  ✅ {} ({} bots, lang={})",
        lang.pick("自检通过", "Validation passed", "検証成功", "검증 완료", "Prüfung bestanden", "Validation réussie", "Validación exitosa", "Проверка пройдена"),
        resolved.bots.len(),
        lang.native_name()
    );

    let current_bin =
        std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/usr/local/bin/agy-tg-rs"));
    let mut service_file = None;
    let mut systemd_started = false;
    if prompt_yes_no(
        lang.pick(
            "⚙️  是否生成 systemd 服务模板文件？",
            "⚙️  Generate a systemd service template?",
            "⚙️  systemd サービステンプレートを生成しますか？",
            "⚙️  systemd 서비스 템플릿을 생성할까요?",
            "⚙️  systemd-Dienstvorlage erstellen?",
            "⚙️  Générer un modèle de service systemd ?",
            "⚙️  ¿Generar una plantilla de servicio systemd?",
            "⚙️  Создать шаблон systemd-сервиса?",
        ),
        true,
        lang,
    )? {
        let svc_path = install_dir.join("agy-tg-rs.service");
        std::fs::write(&svc_path, render_systemd_unit(&current_bin, &install_dir))?;
        println!("  ✅ systemd unit: {}", svc_path.display());

        let has_systemctl = Path::new("/run/systemd/system").is_dir();
        if has_systemctl
            && prompt_yes_no(
                lang.pick(
                    "🚀 是否立即安装并启动 systemd 开机自启服务 (agy-tg-rs.service)？",
                    "🚀 Install and start systemd service (agy-tg-rs.service) right now?",
                    "🚀 systemd サービス (agy-tg-rs.service) を今すぐ有効化・起動しますか？",
                    "🚀 지금 systemd 서비스(agy-tg-rs.service)를 설치하고 시작할까요?",
                    "🚀 systemd-Dienst (agy-tg-rs.service) jetzt installieren und starten?",
                    "🚀 Installer et démarrer le service systemd (agy-tg-rs.service) maintenant ?",
                    "🚀 ¿Instalar e iniciar el servicio systemd (agy-tg-rs.service) ahora?",
                    "🚀 Установить и запустить systemd-сервис (agy-tg-rs.service) прямо сейчас?",
                ),
                false,
                lang,
            )?
        {
            let target_unit = Path::new("/etc/systemd/system/agy-tg-rs.service");
            match std::fs::copy(&svc_path, target_unit) {
                Ok(_) => {
                    let reload_ok = Command::new("systemctl")
                        .arg("daemon-reload")
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    let enable_ok = reload_ok
                        && Command::new("systemctl")
                            .args(["enable", "--now", "agy-tg-rs.service"])
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false);
                    if enable_ok {
                        println!("  ✅ systemd service active!");
                        systemd_started = true;
                    } else {
                        println!("  ⚠️ systemctl failed; please run the commands below with sudo.");
                    }
                }
                Err(e) => {
                    println!("  ⚠️ Copy failed ({e}); please run the commands below with sudo.");
                }
            }
        }
        service_file = Some(svc_path);
    }

    println!("\n============================================================");
    println!(
        "  🎉 {}",
        lang.pick(
            "初始化完成！新手上手指南",
            "Setup Complete! Quick Start",
            "セットアップ完了！クイックスタート",
            "초기 설정 완료! 빠른 시작 안내",
            "Einrichtung abgeschlossen! Schnellstart",
            "Configuration terminée ! Démarrage rapide",
            "¡Configuración completada! Inicio rápido",
            "Настройка завершена! Быстрый старт",
        )
    );
    println!("============================================================");
    if !systemd_started {
        println!(
            "  1) {}:",
            lang.pick(
                "前台试运行验证（Ctrl+C 随时停止）",
                "Run in foreground to test (Ctrl+C to stop)",
                "フォアグラウンドでテスト起動（Ctrl+C で停止）",
                "포그라운드 테스트 실행 (Ctrl+C로 중지)",
                "Im Vordergrund testen (Ctrl+C zum Beenden)",
                "Tester au premier plan (Ctrl+C pour arrêter)",
                "Probar en primer plano (Ctrl+C para detener)",
                "Запустить для проверки (Ctrl+C для остановки)",
            )
        );
        println!(
            "     {} --config {} --env-file {}",
            current_bin.display(),
            config_path.display(),
            env_path.display()
        );
        if let Some(svc) = service_file {
            println!(
                "\n  2) {}:",
                lang.pick(
                    "确认无误后安装为开机自启 systemd 服务",
                    "Install as a systemd auto-start service",
                    "systemd 自動起動サービスとして登録",
                    "systemd 자동 시작 서비스로 등록",
                    "Als systemd-Autostartdienst installieren",
                    "Installer en tant que service systemd",
                    "Instalar como servicio systemd",
                    "Установить как systemd-сервис",
                )
            );
            println!("     sudo cp {} /etc/systemd/system/agy-tg-rs.service", svc.display());
            println!("     sudo systemctl daemon-reload && sudo systemctl enable --now agy-tg-rs");
        }
    } else {
        println!("  ✅ journalctl -u agy-tg-rs -f");
    }

    println!(
        "\n{}",
        lang.pick(
            "  📖 打开你的 Telegram Bot 开始体验：\n     • /menu    — 打开交互控制面板（两级模型菜单、极简/正常切换、专属记忆、语言切换）\n     • /quota   — 秒查当前账号剩余配额与重置时间\n     • /memory  — 一键新建或挂载专属记忆（支持 /memory add 直接写入）\n     • /minimal — 一键切换极简聊天模式 / 正常模式\n     • /lang    — 随时切换 8 种界面语言 (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Open your Telegram Bot to get started:\n     • /menu    — Interactive control panel (2-level models, minimal mode, memory, language)\n     • /quota   — Instant account quota check\n     • /memory  — Mount/create conversation memory (`/memory add <note>`)\n     • /minimal — Toggle Minimal chat mode / Normal mode\n     • /lang    — Switch between 8 languages (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Telegram Bot を開いて使ってみましょう：\n     • /menu    — コントロールパネル（2段階モデル選択・ミニマル切替・専用メモリ・言語）\n     • /quota   — アカウント残クォータを即座に確認\n     • /memory  — 専用メモリの作成・マウント（`/memory add 内容`）\n     • /minimal — ミニマルチャット / 通常モード切替\n     • /lang    — 8 言語切替 (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Telegram Bot을 열어 바로 사용해 보세요:\n     • /menu    — 제어 패널 (2단계 모델 선택, 미니멀 전환, 전용 메모리, 언어)\n     • /quota   — 계정 잔여 할당량 즉시 조회\n     • /memory  — 전용 메모리 생성/연결 (`/memory add 내용`)\n     • /minimal — 미니멀 채팅 / 일반 모드 전환\n     • /lang    — 8개 언어 전환 (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Öffne deinen Telegram-Bot:\n     • /menu    — Interaktives Menü (Modelle, Minimalmodus, Speicher, Sprache)\n     • /quota   — Kontingent sofort prüfen\n     • /memory  — Konversationsspeicher verwalten (`/memory add Notiz`)\n     • /minimal — Minimal-/Normalmodus umschalten\n     • /lang    — Zwischen 8 Sprachen wechseln (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Ouvrez votre Bot Telegram :\n     • /menu    — Panneau interactif (modèles, mode minimal, mémoire, langue)\n     • /quota   — Vérifier le quota du compte\n     • /memory  — Gérer la mémoire de conversation (`/memory add note`)\n     • /minimal — Basculer mode minimal / normal\n     • /lang    — Changer parmi 8 langues (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Abre tu Bot de Telegram:\n     • /menu    — Panel interactivo (modelos, modo minimalista, memoria, idioma)\n     • /quota   — Consultar cuota al instante\n     • /memory  — Gestionar memoria de conversación (`/memory add nota`)\n     • /minimal — Alternar modo minimalista / normal\n     • /lang    — Cambiar entre 8 idiomas (zh/en/ja/ko/de/fr/es/ru)\n",
            "  📖 Откройте вашего Telegram-бота:\n     • /menu    — Панель управления (модели, минимальный режим, память, язык)\n     • /quota   — Проверить остаток квоты\n     • /memory  — Управление памятью диалога (`/memory add заметка`)\n     • /minimal — Переключить минимальный / обычный режим\n     • /lang    — Переключить язык из 8 доступных (zh/en/ja/ko/de/fr/es/ru)\n",
        )
    );
    Ok(())
}

async fn prompt_single_bot(
    lang: Lang,
    idx: usize,
    used_ids: &HashSet<String>,
    used_token_envs: &HashSet<String>,
    default_users: Option<&str>,
) -> Result<InitBotSpec> {
    println!(
        "▶ {} #{idx}:",
        lang.pick("正在配置 Bot", "Configuring Bot", "Bot 設定", "Bot 설정", "Bot konfigurieren", "Configuration du Bot", "Configurando Bot", "Настройка бота")
    );
    let default_id = if idx == 1 && !used_ids.contains("main") {
        "main".to_string()
    } else if idx == 2 && !used_ids.contains("chat") {
        "chat".to_string()
    } else {
        let mut n = idx;
        while used_ids.contains(&format!("bot{n}")) {
            n += 1;
        }
        format!("bot{n}")
    };

    let id = loop {
        let raw = prompt_line(
            lang.pick(
                "  Bot 内部标识 ID（英文字母/数字）",
                "  Bot internal ID (letters/digits)",
                "  Bot 内部 ID（英数字）",
                "  Bot 내부 ID (영문/숫자)",
                "  Interne Bot-ID (Buchstaben/Ziffern)",
                "  ID interne du Bot (lettres/chiffres)",
                "  ID interno del Bot (letras/dígitos)",
                "  Внутренний ID бота (латиница/цифры)",
            ),
            Some(&default_id),
            lang,
        )?;
        let clean = sanitize_bot_id(&raw);
        let candidate_env = format!("TG_TOKEN_{}", clean.to_ascii_uppercase().replace('-', "_"));
        if clean.is_empty() {
            println!("  ❌ ID cannot be empty (a-z, 0-9, -, _).");
        } else if used_ids.contains(&clean) {
            println!("  ❌ Duplicate ID: {clean}");
        } else if used_token_envs.contains(&candidate_env) {
            println!("  ❌ ID '{clean}' collides on env var {candidate_env}; please pick another ID.");
        } else {
            break clean;
        }
    };

    let (token, detected_username) = loop {
        let tok = prompt_secret(
            lang.pick(
                "  粘贴 Bot Token",
                "  Paste Bot Token",
                "  Bot Token を貼り付け",
                "  Bot 토큰 붙여넣기",
                "  Bot-Token einfügen",
                "  Coller le Token du Bot",
                "  Pega el Token del Bot",
                "  Вставьте Bot Token",
            ),
            lang,
        )?;
        let valid_chars = tok
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '-'));
        if !tok.contains(':') || tok.len() < 20 || !valid_chars {
            println!(
                "  ❌ {}",
                lang.pick(
                    "Token 格式不对（应包含 ':'，例如 123456789:AAH...），请重输。",
                    "Invalid token format (expected `123456789:AAH...`). Please retry.",
                    "Token の形式が正しくありません（例: 123456789:AAH...）。再入力してください。",
                    "토큰 형식이 올바르지 않습니다 (예: 123456789:AAH...). 다시 입력하세요.",
                    "Ungültiges Token-Format (erwartet: `123456789:AAH...`). Bitte erneut versuchen.",
                    "Format de token invalide (attendu : `123456789:AAH...`). Veuillez réessayer.",
                    "Formato de token no válido (esperado: `123456789:AAH...`). Intenta de nuevo.",
                    "Неверный формат токена (ожидается `123456789:AAH...`). Попробуйте снова.",
                )
            );
            continue;
        }
        if prompt_yes_no(
            lang.pick(
                "  是否立刻联网验证该 Token 是否有效？",
                "  Verify this token online via Telegram getMe now?",
                "  Telegram getMe で Token を今すぐオンライン検証しますか？",
                "  Telegram getMe로 토큰을 지금 온라인 검증할까요?",
                "  Token jetzt online über Telegram getMe prüfen?",
                "  Vérifier ce token en ligne via Telegram getMe ?",
                "  ¿Verificar este token en línea vía Telegram getMe?",
                "  Проверить токен онлайн через Telegram getMe?",
            ),
            true,
            lang,
        )? {
            match TelegramClient::new(tok.clone()) {
                Ok(client) => match client.get_me().await {
                    Ok(me) => {
                        let uname = me
                            .username
                            .map(|u| format!("@{u}"))
                            .unwrap_or_else(|| format!("id={}", me.id));
                        println!(
                            "  ✅ {}: {uname}",
                            lang.pick("Token 验证通过", "Token verified", "Token 検証成功", "토큰 검증 완료", "Token bestätigt", "Token vérifié", "Token verificado", "Токен подтверждён")
                        );
                        break (tok, Some(uname));
                    }
                    Err(e) => {
                        println!("  ❌ Error: {e}");
                        if !prompt_yes_no(
                            lang.pick(
                                "  是否重新输入 Token？（选 N 跳过验真直接保存）",
                                "  Re-enter token? (choose N to save anyway)",
                                "  Token を再入力しますか？（N で検証をスキップして保存）",
                                "  토큰을 다시 입력할까요? (N 선택 시 검증 없이 저장)",
                                "  Token erneut eingeben? (N zum Überspringen)",
                                "  Ressaisir le token ? (N pour ignorer)",
                                "  ¿Volver a introducir el token? (N para guardar igual)",
                                "  Ввести токен заново? (N — сохранить без проверки)",
                            ),
                            true,
                            lang,
                        )? {
                            break (tok, None);
                        }
                    }
                },
                Err(e) => {
                    println!("  ⚠️ HTTP client init error ({e}), skipping online check.");
                    break (tok, None);
                }
            }
        } else {
            break (tok, None);
        }
    };

    let default_name = match detected_username {
        Some(ref u) => format!("{id} ({u})"),
        None => id.clone(),
    };
    let name = prompt_line(
        lang.pick("  Bot 显示名称", "  Bot display name", "  Bot 表示名", "  Bot 표시 이름", "  Anzeigename des Bots", "  Nom d'affichage du Bot", "  Nombre visible del Bot", "  Отображаемое имя бота"),
        Some(&default_name),
        lang,
    )?;

    let allowed_user_ids = loop {
        let raw = prompt_line(
            lang.pick(
                "  允许访问的 Telegram User ID（逗号分隔，必填）",
                "  Allowed Telegram User ID(s) (comma-separated, required)",
                "  許可する Telegram User ID（カンマ区切り・必須）",
                "  허용할 Telegram User ID (쉼표 구분, 필수)",
                "  Erlaubte Telegram User-ID(s) (kommagetrennt, Pflicht)",
                "  User ID(s) Telegram autorisés (séparés par virgule, requis)",
                "  User ID(s) de Telegram permitidos (separados por coma, obligatorio)",
                "  Разрешённые Telegram User ID (через запятую, обязательно)",
            ),
            default_users,
            lang,
        )?;
        let parsed = parse_user_ids(&raw);
        if !parsed.is_empty() {
            break parsed;
        }
        println!(
            "  ❌ {}",
            lang.pick(
                "请至少输入一个纯数字 User ID（可向 @userinfobot 查询）。",
                "Please enter at least one numeric Telegram User ID (via @userinfobot).",
                "数字の User ID を 1 つ以上入力してください（@userinfobot で確認可能）。",
                "숫자 User ID를 1개 이상 입력하세요 (@userinfobot에서 확인 가능).",
                "Bitte mindestens eine numerische User-ID eingeben (über @userinfobot).",
                "Veuillez saisir au moins un User ID numérique (via @userinfobot).",
                "Introduce al menos un User ID numérico (vía @userinfobot).",
                "Введите хотя бы один числовой User ID (можно узнать у @userinfobot).",
            )
        );
    };

    println!(
        "{}",
        lang.pick(
            "  选择默认界面模式：\n    1) 正常模式（显示底部 4 按钮、实时进度卡片与统计卡片）\n    2) 极简模式（静默聊天风格，隐藏键盘与卡片，随时可 /minimal 切换）",
            "  Default UI mode:\n    1) Normal mode (bottom 4 buttons, live progress & telemetry cards)\n    2) Minimal chat mode (clean silent chat, toggle anytime via /minimal)",
            "  デフォルト画面モード：\n    1) 通常モード（下部 4 ボタン・進捗カード・統計カード表示）\n    2) ミニマルモード（静かなチャット表示、/minimal でいつでも切替可）",
            "  기본 인터페이스 모드:\n    1) 일반 모드 (하단 4버튼, 실시간 진행/통계 카드 표시)\n    2) 미니멀 채팅 모드 (깔끔한 채팅 전용, /minimal로 언제든 전환)",
            "  Standard-Oberfläche:\n    1) Normalmodus (4 Tasten unten, Fortschritts- & Statistik-Karten)\n    2) Minimalmodus (ruhiger Chat, jederzeit über /minimal umschaltbar)",
            "  Mode d'interface par défaut :\n    1) Mode normal (4 boutons en bas, cartes de progression et statistiques)\n    2) Mode minimal (chat épuré, basculez à tout moment via /minimal)",
            "  Modo de interfaz predeterminado:\n    1) Modo normal (4 botones inferiores, tarjetas de progreso y estadísticas)\n    2) Modo minimalista (chat limpio, cambia cuando quieras con /minimal)",
            "  Режим интерфейса по умолчанию:\n    1) Обычный режим (4 кнопки внизу, карточки прогресса и статистики)\n    2) Минимальный режим (чистый чат, переключение через /minimal)",
        )
    );
    let ui_choice = prompt_line(
        lang.pick("  界面模式 [1/2]", "  UI mode [1/2]", "  画面モード [1/2]", "  화면 모드 [1/2]", "  Modus [1/2]", "  Mode [1/2]", "  Modo [1/2]", "  Режим [1/2]"),
        Some(if idx == 2 { "2" } else { "1" }),
        lang,
    )?;
    let minimal_default = ui_choice.trim() == "2";

    println!("  {}:", lang.pick("选择默认模型", "Default model", "デフォルトモデル", "기본 모델", "Standardmodell", "Modèle par défaut", "Modelo predeterminado", "Модель по умолчанию"));
    println!("    1) Gemini 4 Neon (Medium)");
    println!("    2) Gemini 4 Neon (Low)");
    println!("    3) Gemini 4 Neon (High)");
    println!("    4) Claude Sonnet 5.5 (Medium)");
    println!("    5) Claude Opus 5.5 (Medium)");
    let model_choice = prompt_line(
        lang.pick("  默认模型 [1-5]", "  Model [1-5]", "  モデル [1-5]", "  모델 [1-5]", "  Modell [1-5]", "  Modèle [1-5]", "  Modelo [1-5]", "  Модель [1-5]"),
        Some(if minimal_default { "2" } else { "1" }),
        lang,
    )?;
    let (default_model, default_effort) = match model_choice.trim() {
        "2" => ("gemini-4-neon-low", "low"),
        "3" => ("gemini-4-neon-high", "high"),
        "4" => ("claude-sonnet-5-5-medium", "medium"),
        "5" => ("claude-opus-5-5-medium", "medium"),
        _ => ("gemini-4-neon-medium", "medium"),
    };

    let compact_raw = prompt_line(
        lang.pick(
            "  自动上下文压缩阈值 %（输入 0 关闭）",
            "  Auto-compact threshold % (0 to disable)",
            "  自動コンテキスト圧縮しきい値 %（0 で無効）",
            "  자동 컨텍스트 압축 임계값 % (0 입력 시 비활성)",
            "  Auto-Compact-Schwelle % (0 = aus)",
            "  Seuil d'auto-compaction % (0 = désactivé)",
            "  Umbral de autocompactación % (0 = desactivar)",
            "  Порог автосжатия контекста % (0 — выкл.)",
        ),
        Some(if minimal_default { "0" } else { "65" }),
        lang,
    )?;
    let auto_compact_pct = compact_raw
        .parse::<u8>()
        .ok()
        .filter(|&v| (10..=95).contains(&v));

    let pinned_raw = prompt_line(
        lang.pick(
            "  绑定固定会话 ID（可选，回车跳过）",
            "  Pinned conversation ID (optional, Enter to skip)",
            "  固定会話 ID（任意・Enter でスキップ）",
            "  고정 대화 ID (선택, Enter로 건너뛰기)",
            "  Fixierte Konversations-ID (optional, Enter zum Überspringen)",
            "  ID de conversation épinglée (optionnel, Entrée pour ignorer)",
            "  ID de conversación fijada (opcional, Enter para omitir)",
            "  Закреплённый ID диалога (необязательно, Enter — пропустить)",
        ),
        Some(""),
        lang,
    )?;
    let pinned_conversation_id = if pinned_raw.trim().is_empty() {
        None
    } else {
        Some(pinned_raw.trim().to_string())
    };

    let token_env = format!("TG_TOKEN_{}", id.to_ascii_uppercase().replace('-', "_"));
    Ok(InitBotSpec {
        id,
        name,
        token_env,
        token,
        allowed_user_ids,
        minimal_default,
        default_model: default_model.to_string(),
        default_effort: default_effort.to_string(),
        auto_compact_pct,
        pinned_conversation_id,
    })
}

/// Safely append one or more new bots to an existing `config.toml` + `secrets.env`,
/// creating `.bak` backups and rolling back automatically if validation fails.
pub fn append_bots_to_existing(install_dir: &Path, new_bots: &[InitBotSpec]) -> Result<usize> {
    let config_path = install_dir.join("config.toml");
    let env_path = install_dir.join("secrets.env");
    if !config_path.is_file() {
        bail!(
            "config not found at {} — run `agy-tg-rs init` first",
            config_path.display()
        );
    }

    let orig_cfg = std::fs::read_to_string(&config_path)?;
    let orig_env = if env_path.is_file() {
        std::fs::read_to_string(&env_path)?
    } else {
        String::from("# agy-tg-rs secrets (chmod 600)\n")
    };

    let cfg_bak = install_dir.join("config.toml.bak");
    let env_bak = install_dir.join("secrets.env.bak");
    write_owner_only(&cfg_bak, &orig_cfg)?;
    write_owner_only(&env_bak, &orig_env)?;

    let mut next_cfg = orig_cfg.clone();
    if !next_cfg.ends_with('\n') {
        next_cfg.push('\n');
    }
    let mut next_env = orig_env.clone();
    if !next_env.is_empty() && !next_env.ends_with('\n') {
        next_env.push('\n');
    }

    for b in new_bots {
        std::fs::create_dir_all(install_dir.join("tmp").join(&b.id))?;
        next_cfg.push_str(&render_bot_toml_block(install_dir, b));
        next_env.push_str(&format!("{}={}\n", b.token_env, b.token));
    }

    write_owner_only(&env_path, &next_env)?;
    write_owner_only(&config_path, &next_cfg)?;

    match ResolvedConfig::load(&config_path, Some(&env_path)) {
        Ok(resolved) => Ok(resolved.bots.len()),
        Err(e) => {
            let _ = write_owner_only(&config_path, &orig_cfg);
            let _ = write_owner_only(&env_path, &orig_env);
            Err(e.context("new bot validation failed; rolled back config.toml & secrets.env"))
        }
    }
}

pub async fn run_add_bot_wizard(install_dir: PathBuf) -> Result<()> {
    let config_path = install_dir.join("config.toml");
    if !config_path.is_file() {
        bail!(
            "config not found at {} — please run `agy-tg-rs init --dir {}` first.",
            config_path.display(),
            install_dir.display()
        );
    }

    let raw = std::fs::read_to_string(&config_path)
        .with_context(|| format!("failed reading {}", config_path.display()))?;
    let existing: AppConfig = toml::from_str(&raw)
        .with_context(|| format!("failed parsing {}", config_path.display()))?;
    let lang = existing.defaults.language;

    println!("============================================================");
    println!(
        "  ➕ {}",
        lang.pick(
            "agy-tg-rs 追加新 Telegram Bot 向导",
            "agy-tg-rs Add Telegram Bot Wizard",
            "agy-tg-rs 新規 Bot 追加ウィザード",
            "agy-tg-rs 새 Telegram Bot 추가 마법사",
            "agy-tg-rs Neuen Telegram-Bot hinzufügen",
            "Assistant d'ajout de Bot Telegram agy-tg-rs",
            "Asistente para añadir Bot de Telegram agy-tg-rs",
            "Мастер добавления нового Telegram-бота agy-tg-rs",
        )
    );
    println!("============================================================");
    println!(
        "📁 {}: {}",
        lang.pick("配置目录", "Install dir", "設定ディレクトリ", "설치 디렉터리", "Verzeichnis", "Répertoire", "Directorio", "Каталог"),
        install_dir.display()
    );
    println!(
        "🤖 {} ({}):",
        lang.pick("当前已托管的 Bot", "Existing bots", "既存の Bot", "기존 등록된 Bot", "Vorhandene Bots", "Bots existants", "Bots actuales", "Текущие боты"),
        existing.bots.len()
    );
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut used_token_envs: HashSet<String> = HashSet::new();
    for b in &existing.bots {
        used_ids.insert(b.id.to_ascii_lowercase());
        used_token_envs.insert(b.token_env.clone());
        println!("   • {} — {} (env: {})", b.id, b.name, b.token_env);
    }
    println!(
        "\nℹ️  {}\n",
        lang.pick(
            "合规提示：多 Bot 共享本机单一 agy 登录态与全局并发上限，仅限本人私聊白名单多场景使用。",
            "Compliance note: Multiple bots share your single personal `agy` login & global concurrency cap (private whitelist only).",
            "注意：複数 Bot は個人の単一 `agy` ログインと同時実行上限を共有します（本人専用ホワイトリスト）。",
            "안내: 다중 Bot은 개인 단일 `agy` 로그인과 전역 동시성 제한을 공유합니다 (본인 화이트리스트 전용).",
            "Hinweis: Mehrere Bots teilen dein einzelnes `agy`-Konto & globale Parallelität (nur private Whitelist).",
            "Note : Plusieurs bots partagent votre compte `agy` personnel et la limite globale de concurrence.",
            "Nota: Varios bots comparten tu cuenta personal `agy` y el límite global de concurrencia.",
            "Примечание: все боты используют вашу личную учётку `agy` и общий лимит параллелизма.",
        )
    );

    let default_users = existing.bots.first().map(|b| {
        b.allowed_user_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",")
    });

    let mut added: Vec<InitBotSpec> = Vec::new();
    loop {
        let idx = existing.bots.len() + added.len() + 1;
        let spec = prompt_single_bot(
            lang,
            idx,
            &used_ids,
            &used_token_envs,
            default_users.as_deref(),
        )
        .await?;
        used_ids.insert(spec.id.clone());
        used_token_envs.insert(spec.token_env.clone());
        added.push(spec);

        println!();
        if !prompt_yes_no(
            lang.pick(
                "➕ 是否继续再添加一个 Bot？",
                "➕ Add another bot?",
                "➕ さらにもう 1 つ Bot を追加しますか？",
                "➕ Bot을 하나 더 추가할까요?",
                "➕ Noch einen Bot hinzufügen?",
                "➕ Ajouter un autre bot ?",
                "➕ ¿Añadir otro bot?",
                "➕ Добавить ещё одного бота?",
            ),
            false,
            lang,
        )? {
            break;
        }
        println!();
    }

    let total_bots = append_bots_to_existing(&install_dir, &added)?;
    println!(
        "\n  ✅ {} (+{}, total={} bots)",
        lang.pick(
            "已安全追加并自检通过（已保留 .bak 备份）",
            "Appended & validated OK (.bak backups saved)",
            "追加と検証が完了しました（.bak 保存済）",
            "안전하게 추가 및 검증 완료 (.bak 백업 저장)",
            "Hinzugefügt & erfolgreich geprüft (.bak gesichert)",
            "Ajouté et validé avec succès (sauvegardes .bak créées)",
            "Añadido y validado correctamente (copias .bak guardadas)",
            "Успешно добавлено и проверено (созданы копии .bak)",
        ),
        added.len(),
        total_bots
    );

    let service_active = Command::new("systemctl")
        .args(["is-active", "--quiet", "agy-tg-rs.service"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if service_active {
        if prompt_yes_no(
            lang.pick(
                "🔄 检测到 agy-tg-rs.service 正在运行，是否立即重启以启用新 Bot？",
                "🔄 agy-tg-rs.service is active. Restart now to enable the new bot(s)?",
                "🔄 agy-tg-rs.service が稼働中です。今すぐ再起動しますか？",
                "🔄 agy-tg-rs.service 실행 중입니다. 지금 재시작할까요?",
                "🔄 agy-tg-rs.service läuft. Jetzt neu starten?",
                "🔄 agy-tg-rs.service est actif. Redémarrer maintenant ?",
                "🔄 agy-tg-rs.service está activo. ¿Reiniciar ahora?",
                "🔄 agy-tg-rs.service запущен. Перезапустить сейчас?",
            ),
            true,
            lang,
        )? {
            let ok = Command::new("systemctl")
                .args(["restart", "agy-tg-rs.service"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok {
                println!(
                    "  ✅ {}",
                    lang.pick("服务已重启，新 Bot 已上线！", "Service restarted — new bot(s) online!", "再起動完了・新 Bot がオンラインです！", "서비스 재시작 완료 — 새 Bot 온라인!", "Dienst neu gestartet — neue Bots online!", "Service redémarré — nouveaux bots en ligne !", "¡Servicio reiniciado — nuevos bots en línea!", "Сервис перезапущен — новые боты в сети!")
                );
            } else {
                println!("  ⚠️ Restart failed; run: sudo systemctl restart agy-tg-rs");
            }
        }
    } else {
        println!(
            "  ℹ️  {}: sudo systemctl restart agy-tg-rs",
            lang.pick("重启服务即可生效", "Restart service to apply", "反映するには再起動", "적용하려면 재시작", "Zum Übernehmen neu starten", "Redémarrez pour appliquer", "Reinicia el servicio para aplicar", "Перезапустите сервис для применения")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_init_config_has_no_plaintext_tokens_and_passes_load_check() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-init-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("data")).unwrap();

        let bots = vec![
            InitBotSpec {
                id: "main".to_string(),
                name: "Main Bot".to_string(),
                token_env: "TG_TOKEN_INIT_TEST_MAIN".to_string(),
                token: "111111:SECRET_INIT_TOKEN_1".to_string(),
                allowed_user_ids: vec![123456789],
                minimal_default: false,
                default_model: "gemini-4-neon-medium".to_string(),
                default_effort: "medium".to_string(),
                auto_compact_pct: Some(65),
                pinned_conversation_id: None,
            },
            InitBotSpec {
                id: "chat".to_string(),
                name: "Chat Bot".to_string(),
                token_env: "TG_TOKEN_INIT_TEST_CHAT".to_string(),
                token: "222222:SECRET_INIT_TOKEN_2".to_string(),
                allowed_user_ids: vec![123456789],
                minimal_default: true,
                default_model: "gemini-4-neon-low".to_string(),
                default_effort: "low".to_string(),
                auto_compact_pct: None,
                pinned_conversation_id: Some("00000000-0000-0000-0000-000000000001".to_string()),
            },
        ];

        let toml_str = render_config_toml(
            &dir,
            Path::new("/bin/sh"),
            Path::new("/tmp"),
            Path::new("/tmp/none.db"),
            Lang::De,
            &bots,
        );
        assert!(toml_str.contains("language = \"de\""));
        assert!(!toml_str.contains("SECRET_INIT_TOKEN_1"));
        assert!(!toml_str.contains("SECRET_INIT_TOKEN_2"));

        let env_str = render_secrets_env(&bots);
        let cfg_path = dir.join("config.toml");
        let env_path = dir.join("secrets.env");
        std::fs::write(&cfg_path, toml_str).unwrap();
        std::fs::write(&env_path, env_str).unwrap();

        let resolved = ResolvedConfig::load(&cfg_path, Some(&env_path)).unwrap();
        assert_eq!(resolved.defaults.language, Lang::De);
        assert!(!resolved.defaults.allow_sandbox_disable);
        assert!(!resolved.defaults.allow_dangerously_skip_permissions);
        assert!(resolved.bots.iter().all(|bot| bot.default_sandbox));
        assert_eq!(resolved.bots.len(), 2);
        assert_eq!(resolved.bots[0].language, Lang::De);
        assert_eq!(resolved.bots[0].auto_compact_pct, Some(65));
        assert!(resolved.bots[1].hide_main_keyboard);

        let unit = render_systemd_unit(Path::new("/usr/local/bin/agy-tg-rs"), &dir);
        assert!(unit.contains(&format!("WorkingDirectory={}", dir.display())));
        assert!(unit.contains("ExecStart=\"/usr/local/bin/agy-tg-rs\""));
        let dbg_str = format!("{:?}", bots[0]);
        assert!(!dbg_str.contains("SECRET_INIT_TOKEN_1"));
        assert!(dbg_str.contains("<REDACTED>"));

        let extra = vec![InitBotSpec {
            id: "ops".to_string(),
            name: "Ops Bot".to_string(),
            token_env: "TG_TOKEN_INIT_TEST_OPS".to_string(),
            token: "333333:SECRET_INIT_TOKEN_3".to_string(),
            allowed_user_ids: vec![123456789],
            minimal_default: false,
            default_model: "gemini-4-neon-high".to_string(),
            default_effort: "high".to_string(),
            auto_compact_pct: Some(70),
            pinned_conversation_id: None,
        }];
        let total = append_bots_to_existing(&dir, &extra).unwrap();
        assert_eq!(total, 3);
        let updated_toml = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(!updated_toml.contains("SECRET_INIT_TOKEN_3"));
        assert!(dir.join("config.toml.bak").is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
