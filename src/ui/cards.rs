use crate::i18n::Lang;
use crate::models::{max_context_window, model_label};
use crate::state::UsageTotals;
use crate::telegram::render::escape_html;

pub struct TelemetryInput<'a> {
    pub lang: Lang,
    pub title: &'a str,
    pub model: &'a str,
    pub duration_ms: u64,
    pub tool_calls: u64,
    pub active_tokens: Option<u64>,
    pub prev_active_tokens: Option<u64>,
    pub turn_usage: Option<&'a UsageTotals>,
    pub session_totals: &'a UsageTotals,
    pub session_turns: Option<u64>,
    pub session_duration_ms: Option<u64>,
}

pub fn format_token_count(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn build_progress_card_html(
    lang: Lang,
    model: &str,
    elapsed_secs: u64,
    step_text: &str,
    tool_calls: u64,
) -> String {
    let mlabel = escape_html(&model_label(model));
    let step = escape_html(step_text);
    format!(
        "⏳ <b>{}</b>\n\
         • <b>{}：</b><code>{mlabel}</code>\n\
         • <b>{}：</b>{step}\n\
         • <b>{}：</b><code>{elapsed_secs}s</code> · {} <code>{tool_calls}</code>",
        lang.pick("AGY 正在处理中…", "AGY is working…", "AGY 処理中…", "AGY 처리 중…", "AGY arbeitet…", "AGY en cours…", "AGY procesando…", "AGY работает…"),
        lang.pick("模型", "Model", "モデル", "모델", "Modell", "Modèle", "Modelo", "Модель"),
        lang.pick("当前状态", "Status", "状態", "상태", "Status", "Statut", "Estado", "Статус"),
        lang.pick("进度", "Progress", "進捗", "진행", "Fortschritt", "Progression", "Progreso", "Прогресс"),
        lang.pick("工具调用", "tools", "ツール", "도구", "Tools", "outils", "herramientas", "инструм."),
    )
}

/// Renders the localized expandable blockquote telemetry card in Telegram HTML.
pub fn build_telemetry_blockquote_html(input: &TelemetryInput<'_>) -> String {
    let lang = input.lang;
    let duration_sec = format!("{:.1}s", input.duration_ms as f64 / 1000.0);
    let max_ctx = max_context_window(input.model);
    let active = input.active_tokens.unwrap_or(0);
    let ctx_pct = if active > 0 {
        ((active as f64 / max_ctx as f64) * 100.0).round().min(100.0) as u8
    } else {
        0
    };
    let (ctx_comment, ctx_warn) = if active == 0 {
        (lang.pick("未上报", "N/A", "未報告", "미보고", "k. A.", "N/A", "N/D", "н/д"), false)
    } else if ctx_pct > 70 {
        (
            lang.pick(
                "偏高（建议执行 /compact 或 /new）",
                "High (consider /compact or /new)",
                "高め（/compact または /new 推奨）",
                "높음 (/compact 또는 /new 권장)",
                "Hoch (/compact oder /new empfohlen)",
                "Élevé (/compact ou /new conseillé)",
                "Alto (se recomienda /compact o /new)",
                "Высокий (рекомендуется /compact или /new)",
            ),
            true,
        )
    } else if ctx_pct >= 40 {
        (
            lang.pick("注意", "Moderate", "注意", "보통", "Mittel", "Modéré", "Moderado", "Средний"),
            false,
        )
    } else {
        (lang.pick("正常", "Normal", "正常", "정상", "Normal", "Normal", "Normal", "Норма"), false)
    };

    let growth: i64 = match (input.active_tokens, input.prev_active_tokens) {
        (Some(cur), Some(prev)) => cur as i64 - prev as i64,
        (Some(cur), None) => cur as i64,
        _ => 0,
    };
    let ctx_word = lang.pick("上下文", "ctx", "ctx", "컨텍스트", "Kontext", "ctx", "ctx", "конт.");
    let growth_short = if growth > 0 {
        format!("+{} {ctx_word}", format_token_count(growth as u64))
    } else if growth < 0 {
        format!("-{} {ctx_word}", format_token_count(growth.unsigned_abs()))
    } else {
        format!("0 {ctx_word}")
    };
    let growth_detail = if growth >= 0 {
        format!(
            "+{} tokens ({})",
            format_with_commas(growth as u64),
            lang.pick("计入活跃上下文", "active ctx", "アクティブ加算", "활성 컨텍스트", "aktiver Kontext", "contexte actif", "contexto activo", "активный контекст")
        )
    } else {
        format!(
            "-{} tokens ({})",
            format_with_commas(growth.unsigned_abs()),
            lang.pick("已精简/压缩", "compacted", "圧縮済", "압축됨", "komprimiert", "compacté", "compactado", "сжато")
        )
    };

    let tool_unit = lang.pick("工具", "tools", "ツール", "도구", "Tools", "outils", "herr.", "инстр.");
    let (tool_fmt, tool_comment, tool_short) = match input.tool_calls {
        0 => (
            format!("0{}", lang.pick(" 次", "", " 回", "회", "", "", "", "")),
            lang.pick("纯对话回复", "chat only", "会話のみ", "일반 대화", "Nur Chat", "Chat seul", "Solo chat", "Только чат"),
            format!("0 {tool_unit}"),
        ),
        1..=4 => (
            format!("{}{}", input.tool_calls, lang.pick(" 次", "", " 回", "회", "", "", "", "")),
            lang.pick("正常", "normal", "正常", "정상", "normal", "normal", "normal", "норма"),
            format!("{} {tool_unit}", input.tool_calls),
        ),
        5..=10 => (
            format!("{}{}", input.tool_calls, lang.pick(" 次", "", " 回", "회", "", "", "", "")),
            lang.pick("调用较频繁", "busy", "やや多い", "호출 잦음", "häufig", "fréquent", "frecuente", "частые"),
            format!("{} {tool_unit}", input.tool_calls),
        ),
        n => (
            format!("{n}{} ⚠️", lang.pick(" 次", "", " 回", "회", "", "", "", "")),
            lang.pick("工具链较重", "heavy", "高負荷", "호출 많음", "intensiv", "lourd", "intenso", "высокая нагрузка"),
            format!("{n} {tool_unit} ⚠️"),
        ),
    };

    let thinking = input.turn_usage.map(|u| u.thinking_tokens).unwrap_or(0);
    let thinking_comment = match thinking {
        0 => lang.pick("极速/无额外思考", "instant", "即時", "즉시", "sofort", "instantané", "inmediato", "мгновенно"),
        1..=499 => lang.pick("轻量思考", "light", "軽量", "가벼움", "leicht", "léger", "ligero", "лёгкий"),
        500..=2500 => lang.pick("均衡思考", "balanced", "標準", "균형", "ausgewogen", "équilibré", "equilibrado", "баланс"),
        2501..=4000 => lang.pick("较深思考", "deep", "深い", "깊음", "tief", "approfondi", "profundo", "глубокий"),
        _ => lang.pick("深度长思考", "extended", "長時間", "심층", "sehr tief", "étendu", "extenso", "глубокий+"),
    };

    let cache_read = input.turn_usage.map(|u| u.cache_read_tokens).unwrap_or(0);
    let in_tok = input.turn_usage.map(|u| u.input_tokens).unwrap_or(0);
    let cache_tot = cache_read + in_tok;
    let cache_hit = if cache_tot > 0 {
        ((cache_read as f64 / cache_tot as f64) * 100.0).round() as u8
    } else {
        0
    };
    let cache_comment = if cache_hit >= 80 {
        lang.pick("热缓存（极佳）", "hot cache", "高ヒット", "캐시 높음", "Hot-Cache", "Cache chaud", "Caché caliente", "Горячий кэш")
    } else if cache_hit >= 30 {
        lang.pick("中等命中率", "warm cache", "中程度", "중간", "Warm-Cache", "Cache tiède", "Caché media", "Тёплый кэш")
    } else {
        lang.pick("冷缓存 / 未命中", "cold cache", "キャッシュミス", "콜드 캐시", "Cold-Cache", "Cache froid", "Caché fría", "Холодный кэш")
    };

    let ctx_short = format!("{ctx_word} {ctx_pct}%{}", if ctx_warn { " ⚠️" } else { "" });
    let header = format!(
        "⚡ {}: {growth_short} · {tool_short} · {duration_sec} · {ctx_short}",
        escape_html(input.title)
    );
    let mlabel = escape_html(&model_label(input.model));
    let ctx_detail = if active > 0 {
        format!(
            "{} / {} tokens ({ctx_pct}%)",
            format_with_commas(active),
            format_with_commas(max_ctx)
        )
    } else {
        "暂无".to_string()
    };

    let mut history_parts = Vec::new();
    if input.session_totals.total_tokens > 0 {
        history_parts.push(format!(
            "累计 {} tokens",
            format_token_count(input.session_totals.total_tokens)
        ));
    }
    if let Some(turns) = input.session_turns {
        history_parts.push(format!("{turns} 轮"));
    }
    if let Some(ms) = input.session_duration_ms.filter(|&v| v > 0) {
        let secs = ms / 1000;
        let dur = if secs < 60 {
            format!("累计 {:.1}秒", ms as f64 / 1000.0)
        } else {
            format!("累计 {}分{}秒", secs / 60, secs % 60)
        };
        history_parts.push(dur);
    }
    let history_line = if history_parts.is_empty() {
        String::new()
    } else {
        format!("\n• <b>历史总消耗:</b> {}", history_parts.join(" · "))
    };

    format!(
        "<blockquote expandable>{header}\n\n\
         ⏱️ <b>本轮统计</b>\n\
         • <b>上下文增量:</b> {growth_detail}\n\
         • <b>思考消耗:</b> {} tokens — {thinking_comment}\n\
         • <b>工具调用:</b> {tool_fmt} — {tool_comment}\n\
         • <b>模型与耗时:</b> {mlabel} · {duration_sec}\n\n\
         📊 <b>会话总计</b>\n\
         • <b>活跃上下文:</b> {ctx_detail} — {ctx_comment}{history_line}\n\
         • <b>提示缓存:</b> 命中率 {cache_hit}% — {cache_comment}</blockquote>",
        format_with_commas(thinking)
    )
}
