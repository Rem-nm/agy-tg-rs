use anyhow::{anyhow, Context, Result};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use regex::Regex;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

use crate::i18n::Lang;
use crate::telegram::render::escape_html;

fn ansi_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[@-Z\\-_]")
            .expect("valid ansi regex")
    })
}

pub fn strip_ansi(input: &str) -> String {
    ansi_re()
        .replace_all(input, "")
        .replace('\r', "")
        .to_string()
}

/// Extract only the portion of cleaned PTY text produced AFTER the typed command echo,
/// preventing completion heuristics from matching the echoed command itself.
pub fn extract_after_command_echo<'a>(post_send_clean: &'a str, slash_command: &str) -> &'a str {
    let trimmed_cmd = slash_command.trim();
    if let Some(pos) = post_send_clean.find(trimmed_cmd) {
        let after = &post_send_clean[pos + trimmed_cmd.len()..];
        after.trim_start_matches(['\n', ' ', '\t'])
    } else {
        post_send_clean
    }
}

/// Filter out TUI status-bar, autocomplete chrome, Braille spinners, and startup notice noise lines.
pub fn is_tui_chrome_line(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return true;
    }
    if t.chars()
        .any(|c| ('\u{2800}'..='\u{28FF}').contains(&c))
    {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if lower.contains("compacting conversation")
        || lower.contains("esc to cancel")
        || lower.contains("generating...")
        || lower.contains("compact the conversation now")
        || lower.contains("antigravity cli")
    {
        return true;
    }
    // Partial cursor-reposition fragments from TUI spinner redraws (e.g. "conve", "Compactin", "esc t")
    if t.len() <= 16
        && t.is_ascii()
        && ("compacting conversation... (0s · esc to cancel)".contains(&lower)
            || "generating...".contains(&lower))
    {
        return true;
    }
    t.starts_with("───")
        || t.starts_with("╭")
        || t.starts_with("╰")
        || t.starts_with("┃")
        || t.starts_with("⎿")
        || t.contains("▄▀▀")
        || t.contains("▀▀▀")
        || t == "❯"
        || t == ">"
        || t == "/exit"
        || t == "/compact"
        || t == "> /compact"
        || t == "No matches"
        || t.contains("↑/↓ Navigate")
        || t.contains("│ Ctx [")
        || t.contains("│ 5h [")
        || t.contains("5h [")
        || t.contains("? for shortcuts")
        || t.contains("Press Shift+Tab")
        || t.contains("esc to dismiss")
        || t.contains("Auto is now the default agent mode")
        || t.contains("⚠ Warning")
        || t.contains("Invalid \"unsandboxed\" permission rules")
        || t.contains("settings.json:")
        || t.contains("unsandboxed(*)")
        || t.contains("Fix: replace \"unsandboxed\"")
        || t.contains("or use /permissions")
}

/// Extract clean human-readable output for `/compact` or `/context`, anchoring on the final
/// result marker at the bottom of the PTY transcript so replayed history and spinners are dropped.
pub fn format_pty_result(slash_command: &str, after_echo: &str) -> Option<String> {
    let lower = after_echo.to_ascii_lowercase();

    if slash_command.starts_with("/compact") {
        if let Some(pos) = lower.rfind("conversation compacted") {
            let tail = &after_echo[pos..];
            let lines = collect_clean_lines(tail);
            if !lines.is_empty() {
                return Some(format!("COMPACT_OK\n{}", lines.join("\n")));
            }
            return Some("COMPACT_OK".to_string());
        }
        if lower.contains("nothing to compact") {
            return Some("COMPACT_EMPTY".to_string());
        }
        for marker in ["compaction failed", "compaction cancelled", "unknown command"] {
            if let Some(pos) = lower.rfind(marker) {
                let lines = collect_clean_lines(&after_echo[pos..]);
                if !lines.is_empty() {
                    return Some(lines.join("\n"));
                }
            }
        }
    }

    if slash_command.starts_with("/context") {
        if let Some(pos) = lower.rfind("context usage") {
            let lines = collect_clean_lines(&after_echo[pos..]);
            if !lines.is_empty() {
                return Some(tail_chars(&lines.join("\n"), 3200));
            }
        }
    }

    let lines = collect_clean_lines(after_echo);
    if lines.is_empty() {
        None
    } else {
        Some(tail_chars(&lines.join("\n"), 3200))
    }
}

/// Strip the left-hand dot-grid (`◉ □ ⛁ ⊠`) column that `agy /context` draws in wide terminals.
fn strip_context_grid_prefix(line: &str) -> &str {
    let trimmed = line.trim();
    // Look for a 2+ space gap after grid glyphs (◉ □ ⛁ ⊠)
    let mut last_grid_end = 0usize;
    let mut saw_grid = false;
    for (idx, ch) in trimmed.char_indices() {
        if matches!(ch, '◉' | '□' | '⛁' | '⊠' | ' ' | '\t') {
            if matches!(ch, '◉' | '□' | '⛁' | '⊠') {
                saw_grid = true;
                last_grid_end = idx + ch.len_utf8();
            }
        } else {
            break;
        }
    }
    if saw_grid {
        let rest = trimmed[last_grid_end..].trim();
        // If there's a category bullet right after the grid (`◉ User messages:` / `⛁ Rules:` / `□ Free space:`),
        // keep only the clean label text.
        if rest.is_empty() {
            return "";
        }
        return rest;
    }
    trimmed
}

fn translate_context_category(raw_key: &str, lang: Lang) -> Option<(&'static str, &'static str)> {
    let clean = raw_key
        .trim_start_matches(['◉', '□', '⛁', '⊠', '•', ' '])
        .trim()
        .to_ascii_lowercase();
    match clean.as_str() {
        "user messages" => Some(("👤", lang.pick("用户消息", "User messages", "ユーザー発言", "사용자 메시지", "Nutzernachrichten", "Messages utilisateur", "Mensajes de usuario", "Сообщения пользователя"))),
        "agent responses" => Some(("🤖", lang.pick("模型回复", "Agent replies", "モデル応答", "모델 응답", "Modellantworten", "Réponses du modèle", "Respuestas del modelo", "Ответы модели"))),
        "tool calls" => Some(("🛠", lang.pick("工具调用", "Tool calls", "ツール呼び出し", "도구 호출", "Tool-Aufrufe", "Appels d'outils", "Llamadas a herramientas", "Вызовы инструментов"))),
        "system prompt" => Some(("📌", lang.pick("系统提示词", "System prompt", "システムプロンプト", "시스템 프롬프트", "System-Prompt", "Prompt système", "Prompt del sistema", "Системный промпт"))),
        "system tools" => Some(("🧰", lang.pick("内置工具", "System tools", "内蔵ツール", "내장 도구", "System-Tools", "Outils système", "Herramientas sistema", "Встроенные инструменты"))),
        "rules" => Some(("📏", lang.pick("规则 Rules", "Rules", "ルール", "규칙 Rules", "Regeln", "Règles", "Reglas", "Правила"))),
        "skills" => Some(("🧩", lang.pick("技能 Skills", "Skills", "スキル", "스킬 Skills", "Skills", "Compétences", "Habilidades", "Навыки"))),
        "subagents" => Some(("🤝", lang.pick("子代理", "Subagents", "サブエージェント", "서브에이전트", "Subagenten", "Sous-agents", "Subagentes", "Субагенты"))),
        "mcp tools" => Some(("🔌", lang.pick("MCP 工具", "MCP tools", "MCP ツール", "MCP 도구", "MCP-Tools", "Outils MCP", "Herramientas MCP", "MCP-инструменты"))),
        "free space" => Some(("🟢", lang.pick("剩余可用", "Free space", "空き容量", "남은 공간", "Freier Platz", "Espace libre", "Espacio libre", "Свободно"))),
        "checkpoint buffer" => Some(("💾", lang.pick("检查点缓冲", "Checkpoint buffer", "チェックポイント", "체크포인트 버퍼", "Checkpoint-Puffer", "Tampon checkpoint", "Búfer checkpoint", "Буфер чекпоинтов"))),
        _ => None,
    }
}

fn render_pct_bar(pct: f64) -> String {
    let clamped = pct.clamp(0.0, 100.0);
    let filled = ((clamped / 10.0).round() as usize).min(10);
    let mut bar = String::with_capacity(30);
    for i in 0..10 {
        bar.push(if i < filled { '█' } else { '░' });
    }
    bar
}

/// Convert raw `/context` PTY text into a clean, mobile-friendly localized Telegram HTML card.
pub fn format_context_report_html(raw_context: &str, lang: Lang) -> String {
    let mut header_model: Option<String> = None;
    let mut header_usage: Option<String> = None;
    let mut pct_num: Option<f64> = None;
    let mut auto_compact_info: Option<String> = None;
    let mut estimated_note = false;
    let mut breakdown: Vec<String> = Vec::new();
    let mut free_line: Option<String> = None;
    let mut buffer_line: Option<String> = None;
    let mut checkpoints: Vec<String> = Vec::new();
    let mut sys_files: Vec<String> = Vec::new();
    let mut in_sys_files = false;

    for raw_line in raw_context.lines() {
        let stripped = strip_context_grid_prefix(raw_line);
        if stripped.is_empty() {
            continue;
        }
        let lower = stripped.to_ascii_lowercase();
        if lower == "context usage"
            || lower.starts_with("to override, set agy_cli_auto_compact_override")
            || lower.starts_with("800k, 80%)")
            || lower.starts_with("related:")
            || lower.starts_with("scroll ·")
        {
            continue;
        }

        if lower.starts_with("system files") {
            in_sys_files = true;
            continue;
        }
        if lower.starts_with("checkpoints") {
            in_sys_files = false;
            continue;
        }

        if stripped.starts_with('└') || stripped.starts_with("└") {
            let item = stripped.trim_start_matches(['└', ' ']).trim();
            if item.to_ascii_lowercase().starts_with("checkpoint") {
                checkpoints.push(item.to_string());
            } else if in_sys_files && !item.is_empty() {
                sys_files.push(item.to_string());
            }
            continue;
        }

        if header_model.is_none() && stripped.contains("tokens") && stripped.contains('·') {
            let mut parts = stripped.splitn(2, '·');
            let m = parts.next().unwrap_or("").trim();
            let u = parts.next().unwrap_or("").trim();
            header_model = Some(m.to_string());
            header_usage = Some(u.to_string());
            if let (Some(lp), Some(rp)) = (u.rfind('('), u.rfind("%)")) {
                if lp < rp {
                    pct_num = u[lp + 1..rp].trim().parse::<f64>().ok();
                }
            }
            continue;
        }

        if lower.starts_with("auto-compact at ") {
            let default_lbl = lang.pick("（默认阈值）", " (default)", "（デフォルト）", " (기본값)", " (Standard)", " (par défaut)", " (por defecto)", " (по умолч.)");
            let override_lbl = lang.pick("（自定义阈值）", " (override)", "（カスタム）", " (사용자 설정)", " (benutzerdefiniert)", " (personnalisé)", " (personalizado)", " (польз.)");
            let val = stripped["Auto-compact at ".len()..]
                .replace("(server default)", default_lbl)
                .replace("(override)", override_lbl);
            auto_compact_info = Some(val);
            continue;
        }

        if lower.starts_with("estimated after compaction") {
            estimated_note = true;
            continue;
        }

        if let Some((k, v)) = stripped.split_once(':') {
            if let Some((icon, cn_label)) = translate_context_category(k, lang) {
                let not_counted = lang.pick("（不计入占用）", " (not counted)", "（使用量対象外）", " (사용량 미포함)", " (nicht gezählt)", " (non compté)", " (no contabilizado)", " (не учитывается)");
                let val = v
                    .trim()
                    .replace("(not counted in usage)", not_counted);
                let clean_key = k
                    .trim_start_matches(['◉', '□', '⛁', '⊠', '•', ' '])
                    .trim()
                    .to_ascii_lowercase();
                if clean_key == "free space" {
                    free_line = Some(format!("{icon} <b>{cn_label}：</b><code>{}</code>", escape_html(&val)));
                } else if clean_key == "checkpoint buffer" {
                    buffer_line = Some(format!("{icon} <b>{cn_label}：</b><code>{}</code>", escape_html(&val)));
                } else {
                    breakdown.push(format!("{icon} {cn_label}：<code>{}</code>", escape_html(&val)));
                }
                continue;
            }
        }
    }

    let title = lang.pick("当前上下文占用", "Context Usage", "コンテキスト使用状況", "현재 컨텍스트 사용량", "Kontextnutzung", "Utilisation du contexte", "Uso de contexto", "Использование контекста");
    // If parsing didn't match the structured panel, fall back cleanly to escaped pre block.
    if header_model.is_none() && breakdown.is_empty() {
        return format!(
            "📐 <b>{title}</b>\n<pre><code>{}</code></pre>",
            escape_html(raw_context)
        );
    }

    let mut out = vec![format!("📐 <b>{title}</b>")];
    if let Some(m) = header_model {
        out.push(format!(
            "• <b>{}：</b><code>{}</code>",
            lang.pick("模型", "Model", "モデル", "모델", "Modell", "Modèle", "Modelo", "Модель"),
            escape_html(&m)
        ));
    }
    if let Some(u) = header_usage {
        let bar_part = pct_num
            .map(|p| format!("<code>{}</code> ", render_pct_bar(p)))
            .unwrap_or_default();
        out.push(format!(
            "• <b>{}：</b>{bar_part}<code>{}</code>",
            lang.pick("总占用", "Used", "使用量", "사용량", "Belegt", "Utilisé", "Usado", "Занято"),
            escape_html(&u)
        ));
    }
    if let Some(ac) = auto_compact_info {
        out.push(format!(
            "• <b>{}：</b><code>{}</code>",
            lang.pick("自动压缩", "Auto-compact", "自動圧縮", "자동 압축", "Auto-Compact", "Auto-compaction", "Autocompactación", "Автосжатие"),
            escape_html(&ac)
        ));
    }
    if let Some(fl) = free_line {
        out.push(format!("• {fl}"));
    }
    if estimated_note {
        out.push(format!(
            "• <i>{}</i>",
            lang.pick(
                "注：压缩后估算值，下轮对话后刷新",
                "Note: Estimated after compaction · updates next turn",
                "注：圧縮後の推定値（次のターンで更新）",
                "참고: 압축 후 추정치 (다음 턴에 갱신)",
                "Hinweis: Schätzwert nach Komprimierung · wird im nächsten Zug aktualisiert",
                "Note : Estimation après compaction · mise à jour au tour suivant",
                "Nota: Estimado tras compactar · se actualiza en el próximo turno",
                "Прим.: Оценка после сжатия · обновится на следующем шаге",
            )
        ));
    }

    if !breakdown.is_empty() {
        out.push(format!(
            "\n<b>{}</b>",
            lang.pick("构成明细", "Breakdown", "内訳", "구성 내역", "Aufschlüsselung", "Détails", "Desglose", "Детализация")
        ));
        for line in breakdown {
            out.push(line);
        }
        if let Some(bl) = buffer_line {
            out.push(bl);
        }
    }

    if !checkpoints.is_empty() || !sys_files.is_empty() {
        let mut extra = Vec::new();
        if !checkpoints.is_empty() {
            extra.push(format!(
                "🔖 <b>{} ({}):</b>",
                lang.pick("检查点", "Checkpoints", "チェックポイント", "체크포인트", "Checkpoints", "Points de contrôle", "Puntos de control", "Чекпоинты"),
                checkpoints.len()
            ));
            for cp in checkpoints.iter().take(5) {
                extra.push(format!("• <code>{}</code>", escape_html(cp)));
            }
        }
        if !sys_files.is_empty() {
            extra.push(format!(
                "📂 <b>{}：</b><code>{}</code>",
                lang.pick("自动加载目录", "Auto-loaded", "自動読込", "자동 로드", "Automatisch geladen", "Chargé automatiquement", "Cargado automáticamente", "Автозагрузка"),
                escape_html(&sys_files.join(" · "))
            ));
        }
        out.push(format!(
            "\n<blockquote expandable>{}</blockquote>",
            extra.join("\n")
        ));
    }

    out.join("\n")
}

/// Format `/compact` result cleanly as a localized Telegram HTML card.
pub fn format_compact_result_html(raw_compact: &str, lang: Lang) -> String {
    let trimmed = raw_compact.trim();
    if trimmed == "COMPACT_EMPTY" {
        return format!(
            "ℹ️ <b>{}</b>",
            lang.pick(
                "当前会话上下文较短，暂无可压缩内容。",
                "Context is already short; nothing to compact.",
                "会話が短いため圧縮する内容がありません。",
                "대화가 짧아 압축할 내용이 없습니다.",
                "Kontext ist bereits kurz; nichts zu komprimieren.",
                "Le contexte est déjà court ; rien à compacter.",
                "El contexto ya es corto; nada que compactar.",
                "Контекст уже короткий — сжимать нечего.",
            )
        );
    }
    if let Some(rest) = trimmed.strip_prefix("COMPACT_OK") {
        let title = lang.pick(
            "✅ 会话上下文压缩完成",
            "✅ Conversation compacted",
            "✅ 会話コンテキストを圧縮しました",
            "✅ 대화 컨텍스트 압축 완료",
            "✅ Konversation komprimiert",
            "✅ Conversation compactée",
            "✅ Conversación compactada",
            "✅ Контекст диалога сжат",
        );
        let detail = rest.trim();
        if detail.is_empty() {
            return format!("<b>{title}</b>");
        }
        return format!("<b>{title}</b>\n<code>{}</code>", escape_html(detail));
    }
    format!(
        "🗜 <b>{}</b>\n<pre><code>{}</code></pre>",
        lang.pick("上下文压缩结果", "Compaction Result", "圧縮結果", "압축 결과", "Komprimierungsergebnis", "Résultat de compaction", "Resultado de compactación", "Результат сжатия"),
        escape_html(trimmed)
    )
}

fn collect_clean_lines(text: &str) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    text.lines()
        .map(str::trim_end)
        .filter(|l| !is_tui_chrome_line(l))
        .filter(|l| seen.insert(l.trim().to_string()))
        .collect()
}

fn tail_chars(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars {
        s.to_string()
    } else {
        s.chars().skip(total - max_chars).collect()
    }
}

fn has_meaningful_body(text: &str) -> bool {
    text.lines().any(|l| !is_tui_chrome_line(l))
}

fn is_tui_prompt_ready(cleaned: &str) -> bool {
    let lower = cleaned.to_ascii_lowercase();
    if lower.contains("for shortcuts")
        || lower.contains("type a command")
        || lower.contains("ask anything")
        || cleaned.contains("│ Ctx [")
        || cleaned.contains("5h [")
    {
        return true;
    }
    cleaned.lines().any(|l| {
        let t = l.trim();
        t == "❯" || t == ">" || t.starts_with("❯ ") || t.starts_with("> ")
    })
}

/// Isolated PTY fallback runner for interactive-only `agy` slash commands
/// (currently `/context` and `/compact`; `/quota` uses native `agy usage --json`).
pub async fn run_pty_slash_command(
    agy_bin: PathBuf,
    workspace: PathBuf,
    conversation_id: Option<String>,
    slash_command: String,
    auto_compact_pct: Option<u8>,
    timeout_secs: u64,
    cancel: CancellationToken,
) -> Result<String> {
    if cancel.is_cancelled() {
        return Err(anyhow!("任务已被手动停止"));
    }
    tokio::task::spawn_blocking(move || {
        run_pty_blocking(
            &agy_bin,
            &workspace,
            conversation_id.as_deref(),
            &slash_command,
            auto_compact_pct,
            Duration::from_secs(timeout_secs.max(10)),
            cancel,
        )
    })
    .await
    .context("PTY task join error")?
}

fn run_pty_blocking(
    agy_bin: &Path,
    workspace: &Path,
    conversation_id: Option<&str>,
    slash_command: &str,
    auto_compact_pct: Option<u8>,
    timeout: Duration,
    cancel: CancellationToken,
) -> Result<String> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 40,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .context("failed to open PTY")?;

    let mut cmd = CommandBuilder::new(agy_bin);
    cmd.cwd(workspace);
    if let Some(cid) = conversation_id.filter(|s| !s.trim().is_empty()) {
        cmd.arg("--conversation");
        cmd.arg(cid);
    }
    cmd.env("TERM", "xterm-256color");
    if let Some(pct) = auto_compact_pct {
        cmd.env("AGY_CLI_AUTO_COMPACT_OVERRIDE", format!("{pct}%"));
    }

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .context("failed to spawn agy inside PTY")?;
    let child_pid = child.process_id();
    drop(pair.slave);

    let mut reader = pair.master.try_clone_reader()?;
    let mut writer = pair.master.take_writer()?;

    // Read PTY output in a dedicated OS thread with channel so we enforce strict timeouts.
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            if tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    const MAX_PTY_RAW_BYTES: usize = 2 * 1024 * 1024;
    let start = Instant::now();
    let mut raw_bytes: Vec<u8> = Vec::new();
    let mut dirty = false;
    let mut cached_clean = String::new();
    let mut cached_post_clean = String::new();
    let mut handled_trust = false;
    let mut prompt_first_seen: Option<Instant> = None;
    let mut last_data_at = Instant::now();
    let mut sent_cmd = false;
    let mut sent_at: Option<Instant> = None;
    let mut retried_enter = false;
    let mut raw_offset_at_send: usize = 0;
    let mut cancelled = false;

    while start.elapsed() < timeout {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(chunk) => {
                if raw_bytes.len() < MAX_PTY_RAW_BYTES {
                    let take = chunk.len().min(MAX_PTY_RAW_BYTES - raw_bytes.len());
                    raw_bytes.extend_from_slice(&chunk[..take]);
                }
                dirty = true;
                last_data_at = Instant::now();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }

        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }

        if !sent_cmd {
            if dirty {
                cached_clean = strip_ansi(&String::from_utf8_lossy(&raw_bytes));
                dirty = false;
            }
            let lower_so_far = cached_clean.to_ascii_lowercase();

            if !handled_trust
                && lower_so_far.contains("yes, i trust this folder")
                && lower_so_far.contains("no, exit")
            {
                let _ = writer.write_all(b"\r");
                let _ = writer.flush();
                handled_trust = true;
                prompt_first_seen = None;
                last_data_at = Instant::now();
                continue;
            }

            if is_tui_prompt_ready(&cached_clean) {
                let first = *prompt_first_seen.get_or_insert_with(Instant::now);
                // Wait for TUI prompt & slash-command registry to settle before typing char-by-char
                if (first.elapsed() >= Duration::from_millis(800)
                    && last_data_at.elapsed() >= Duration::from_millis(350))
                    || start.elapsed() >= Duration::from_secs(5)
                {
                    raw_offset_at_send = raw_bytes.len();
                    for byte in slash_command.as_bytes() {
                        let _ = writer.write_all(&[*byte]);
                        let _ = writer.flush();
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    std::thread::sleep(Duration::from_millis(180));
                    let _ = writer.write_all(b"\r");
                    let _ = writer.flush();
                    sent_cmd = true;
                    dirty = true;
                    let now = Instant::now();
                    sent_at = Some(now);
                    last_data_at = now;
                    continue;
                }
            }
            continue;
        }

        if let Some(t) = sent_at {
            if dirty {
                let post_slice = &raw_bytes[raw_offset_at_send.min(raw_bytes.len())..];
                cached_post_clean = strip_ansi(&String::from_utf8_lossy(post_slice));
                dirty = false;
            }
            let after_echo = extract_after_command_echo(&cached_post_clean, slash_command);
            let lower_after = after_echo.to_ascii_lowercase();
            let idle_for = last_data_at.elapsed();
            let body_ready = has_meaningful_body(after_echo);
            let is_compact = slash_command.starts_with("/compact");

            // If TUI autocomplete swallowed the first Enter, press Enter once more cleanly.
            if !retried_enter
                && t.elapsed() >= Duration::from_millis(1800)
                && idle_for >= Duration::from_millis(1200)
                && !lower_after.contains("compacting")
                && !lower_after.contains("compacted")
                && !lower_after.contains("unknown command")
                && !body_ready
            {
                let _ = writer.write_all(b"\r");
                let _ = writer.flush();
                retried_enter = true;
                last_data_at = Instant::now();
                continue;
            }

            let done_compact = is_compact
                && idle_for >= Duration::from_millis(1200)
                && (lower_after.contains("conversation compacted")
                    || after_echo.contains("压缩完成")
                    || lower_after.contains("nothing to compact")
                    || lower_after.contains("cannot compact")
                    || lower_after.contains("already compact")
                    || lower_after.contains("compaction failed")
                    || lower_after.contains("compaction cancelled")
                    || lower_after.contains("unknown command")
                    || lower_after.contains("error:"));

            let done_context = slash_command.starts_with("/context")
                && body_ready
                && (lower_after.contains("tokens") || after_echo.contains('%'))
                && idle_for >= Duration::from_millis(1200)
                && t.elapsed() >= Duration::from_secs(2);

            let done_idle = !is_compact
                && body_ready
                && t.elapsed() >= Duration::from_secs(3)
                && idle_for >= Duration::from_secs(4);

            if done_compact || done_context || done_idle {
                while let Ok(chunk) = rx.recv_timeout(Duration::from_millis(250)) {
                    if raw_bytes.len() < MAX_PTY_RAW_BYTES {
                        let take = chunk.len().min(MAX_PTY_RAW_BYTES - raw_bytes.len());
                        raw_bytes.extend_from_slice(&chunk[..take]);
                    }
                }
                break;
            }
        }
    }

    if cancelled {
        let _ = writer.write_all(b"\x03/exit\r");
        let _ = writer.flush();
        let exit_deadline = Instant::now() + Duration::from_millis(300);
        while Instant::now() < exit_deadline {
            if let Ok(Some(_)) = child.try_wait() {
                return Err(anyhow!("任务已被手动停止"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        kill_pty_process_group(child_pid);
        let _ = child.kill();
        let _ = child.wait();
        return Err(anyhow!("任务已被手动停止"));
    }

    // Request graceful exit first so `/compact` can flush conversation state cleanly before any kill.
    let _ = writer.write_all(b"/exit\r");
    let _ = writer.flush();
    let exit_deadline = Instant::now() + Duration::from_secs(2);
    let mut exited = false;
    while Instant::now() < exit_deadline {
        if let Ok(Some(_)) = child.try_wait() {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !exited {
        kill_pty_process_group(child_pid);
        let _ = child.kill();
        let _ = child.wait();
    }

    let post_slice = &raw_bytes[raw_offset_at_send.min(raw_bytes.len())..];
    let post_clean = strip_ansi(&String::from_utf8_lossy(post_slice));
    let after_echo = extract_after_command_echo(&post_clean, slash_command);

    format_pty_result(slash_command, after_echo)
        .ok_or_else(|| anyhow!("PTY 执行 `{slash_command}` 未捕获到有效输出"))
}

#[cfg(unix)]
fn kill_pty_process_group(pid: Option<u32>) {
    if let Some(p) = pid {
        if p > 1 {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &format!("-{p}")])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

#[cfg(not(unix))]
fn kill_pty_process_group(_pid: Option<u32>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_command_echo_and_strips_tui_chrome() {
        let output = "❯ /context\n4 Neon(M) │ Ctx [░░░░░░░░] 0.0% │ 5h [█████░] 76%\nNo matches\nContext usage: 42.1k tokens (4%)\n❯ ";
        let body = extract_after_command_echo(output, "/context");
        let formatted = format_pty_result("/context", body).unwrap();
        assert_eq!(formatted, "Context usage: 42.1k tokens (4%)");
    }

    #[test]
    fn extracts_clean_compact_summary_dropping_spinner_frames() {
        let noisy = concat!(
            "Compact the conversation now (summarize history to free up the context window)./compact\n",
            "      ▄▀▀▄        Antigravity CLI 1.5.30\n",
            "> /compact\n",
            "⣷  Generating...\n",
            "⣟  Compacting conversation… (0s · esc to cancel)\n",
            " conve\n",
            "⢿  Compacting conversat\n",
            "ersation\n",
            "Conversation compacted (12 steps → 1 summary, 48.2k → 6.4k tokens)\n",
            "4 Neon(M) │ Ctx [░░░░░░░░] 0.6% │ 5h [█████░] 76%\n"
        );
        let formatted = format_pty_result("/compact", noisy).unwrap();
        let html_zh = format_compact_result_html(&formatted, Lang::Zh);
        let html_en = format_compact_result_html(&formatted, Lang::En);
        assert!(html_zh.contains("会话上下文压缩完成"));
        assert!(html_en.contains("Conversation compacted"));
        assert!(html_en.contains("12 steps"));
        assert!(!html_zh.contains("Compacting conversation"));
        assert!(!html_zh.contains("Antigravity CLI"));
    }

    #[test]
    fn beautifies_context_panel_into_chinese_html_card() {
        let sample = concat!(
            "Context Usage\n",
            "◉ ◉ ◉ ◉ □ □ □ □     Gemini 4 Neon (Medium) · 19.2k/512.0k tokens (3.8%)\n",
            "□ □ □ □ □ □ □ □     Auto-compact at 512.0k tokens (server default)\n",
            "□ □ □ □ □ □ □ □     To override, set AGY_CLI_AUTO_COMPACT_OVERRIDE (e.g. 800000,\n",
            "□ □ □ □ □ □ □ □     800K, 80%)\n",
            "□ □ □ □ □ □ □ □     Estimated after compaction · updates next turn\n",
            "□ □ □ □ □ □ □ □     ◉ User messages: 0 tokens (0.0%)\n",
            "□ □ □ □ □ □ □ □     ◉ Agent responses: 850 tokens (0.2%)\n",
            "□ □ □ □ □ □ □ □     ⛁ System prompt: 3.1k tokens (0.6%)\n",
            "□ □ □ □ □ □ □ □     ⛁ System tools: 10.6k tokens (2.1%)\n",
            "□ □ □ □ □ □ □ □     □ Free space: 492.8k (96.2%)\n",
            "□ □ □ □ □ □ □ □     ⊠ Checkpoint buffer: 1.1k tokens (not counted in usage)\n",
            "Checkpoints (1) · /rewind\n",
            "└ Checkpoint 1 (active, in context): steps 0–7\n",
            "System files · auto-loaded\n",
            " └ .agents/skills/\n",
            "Related: /artifact · /skill · /rewind\n",
            "Scroll · pgup/pgdown Page · esc Close\n"
        );
        let html = format_context_report_html(sample, Lang::Zh);
        assert!(html.contains("当前上下文占用"));
        assert!(html.contains("Gemini 4 Neon (Medium)"));
        assert!(html.contains("19.2k/512.0k tokens (3.8%)"));
        assert!(html.contains("内置工具"));
        assert!(html.contains("剩余可用"));
        assert!(html.contains("Checkpoint 1"));
        assert!(!html.contains("◉ ◉ ◉"));
        assert!(!html.contains("pgup/pgdown"));

        let html_en = format_context_report_html(sample, Lang::En);
        assert!(html_en.contains("Context Usage"));
        assert!(html_en.contains("System tools"));
        assert!(html_en.contains("Free space"));
    }

    #[tokio::test]
    async fn respects_cancellation_token_immediately() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = run_pty_slash_command(
            PathBuf::from("/bin/sh"),
            PathBuf::from("/tmp"),
            None,
            "/compact".to_string(),
            Some(65),
            30,
            cancel,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("手动停止"));
    }
}
