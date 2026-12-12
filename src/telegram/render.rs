use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Convert Markdown to Telegram-safe HTML.
/// Telegram HTML supports: <b>, <i>, <s>, <u>, <code>, <pre>, <a href="">, <blockquote>.
pub fn markdown_to_telegram_html(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(md, opts);
    let mut out = String::with_capacity(md.len() + 64);
    let mut in_code_block = false;
    let mut list_stack: Vec<Option<u64>> = Vec::new();
    let mut in_table_cell = false;
    let mut first_cell_in_row = true;

    for event in parser {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {}
                Tag::Heading { .. } => out.push_str("\n<b>"),
                Tag::BlockQuote(_) => out.push_str("\n<blockquote>"),
                Tag::CodeBlock(kind) => {
                    in_code_block = true;
                    match kind {
                        CodeBlockKind::Fenced(lang) if !lang.trim().is_empty() => {
                            let token = lang.split_whitespace().next().unwrap_or("");
                            let l = escape_html(token).replace('"', "&quot;");
                            if l.is_empty() {
                                out.push_str("\n<pre><code>");
                            } else {
                                out.push_str(&format!("\n<pre><code class=\"language-{l}\">"));
                            }
                        }
                        _ => out.push_str("\n<pre><code>"),
                    }
                }
                Tag::List(start) => {
                    list_stack.push(start);
                }
                Tag::Item => {
                    let indent = "  ".repeat(list_stack.len().saturating_sub(1));
                    match list_stack.last_mut() {
                        Some(Some(num)) => {
                            out.push_str(&format!("{indent}{num}. "));
                            *num += 1;
                        }
                        _ => out.push_str(&format!("{indent}• ")),
                    }
                }
                Tag::Emphasis => out.push_str("<i>"),
                Tag::Strong => out.push_str("<b>"),
                Tag::Strikethrough => out.push_str("<s>"),
                Tag::Link { dest_url, .. } => {
                    let safe_url = escape_html(&dest_url).replace('"', "&quot;");
                    out.push_str(&format!("<a href=\"{safe_url}\">"));
                }
                Tag::Table(_) => out.push('\n'),
                Tag::TableHead | Tag::TableRow => {
                    first_cell_in_row = true;
                }
                Tag::TableCell => {
                    if !first_cell_in_row {
                        out.push_str(" | ");
                    }
                    first_cell_in_row = false;
                    in_table_cell = true;
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph => out.push_str("\n\n"),
                TagEnd::Heading(_) => out.push_str("</b>\n\n"),
                TagEnd::BlockQuote(_) => {
                    while out.ends_with('\n') {
                        out.pop();
                    }
                    out.push_str("</blockquote>\n\n");
                }
                TagEnd::CodeBlock => {
                    in_code_block = false;
                    out.push_str("</code></pre>\n\n");
                }
                TagEnd::List(_) => {
                    list_stack.pop();
                    if list_stack.is_empty() {
                        out.push('\n');
                    }
                }
                TagEnd::Item => {
                    if !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                TagEnd::Emphasis => out.push_str("</i>"),
                TagEnd::Strong => out.push_str("</b>"),
                TagEnd::Strikethrough => out.push_str("</s>"),
                TagEnd::Link => out.push_str("</a>"),
                TagEnd::TableHead | TagEnd::TableRow => out.push('\n'),
                TagEnd::TableCell => {
                    in_table_cell = false;
                }
                TagEnd::Table => out.push('\n'),
                _ => {}
            },
            Event::Text(text) => {
                out.push_str(&escape_html(&text));
            }
            Event::Code(code) => {
                out.push_str("<code>");
                out.push_str(&escape_html(&code));
                out.push_str("</code>");
            }
            Event::SoftBreak => {
                if in_table_cell {
                    out.push(' ');
                } else {
                    out.push('\n');
                }
            }
            Event::HardBreak => out.push('\n'),
            Event::Rule => {
                if !in_code_block {
                    out.push_str("\n──────────\n\n");
                }
            }
            Event::TaskListMarker(checked) => {
                out.push_str(if checked { "☑ " } else { "☐ " });
            }
            Event::Html(raw) | Event::InlineHtml(raw) => {
                out.push_str(&escape_html(&raw));
            }
            _ => {}
        }
    }

    // Collapse excessive blank lines
    let mut cleaned = out.trim().to_string();
    while cleaned.contains("\n\n\n") {
        cleaned = cleaned.replace("\n\n\n", "\n\n");
    }
    cleaned
}

/// Split plain Markdown into safe chunks before rendering to Telegram HTML,
/// avoiding cutting inside fenced code blocks whenever possible.
pub fn split_markdown_chunks(md: &str, max_chars: usize) -> Vec<String> {
    let limit = max_chars.max(200);
    if md.chars().count() <= limit {
        return vec![md.to_string()];
    }

    let mut chunks = Vec::new();
    let mut current = String::new();
    let mut open_fence: Option<String> = None;

    for line in md.lines() {
        let trimmed = line.trim_start();
        let line_is_fence = trimmed.starts_with("```");

        // Reserve room to close a fence if needed
        let extra = if open_fence.is_some() { 5 } else { 0 };
        if !current.is_empty() && current.chars().count() + line.chars().count() + 1 + extra > limit
        {
            if open_fence.is_some() {
                current.push_str("\n```");
            }
            chunks.push(current.trim().to_string());
            current = String::new();
            if let Some(ref fence) = open_fence {
                current.push_str(fence);
                current.push('\n');
            }
        }

        // Handle ultra-long single line (preserve fenced code block boundaries)
        let max_line_piece = limit.saturating_sub(40).max(120);
        if line.chars().count() > limit.saturating_sub(20).max(150) {
            let mut buf = String::new();
            let mut buf_chars = 0usize;
            for ch in line.chars() {
                buf.push(ch);
                buf_chars += 1;
                if buf_chars >= max_line_piece {
                    if !current.is_empty() && !current.ends_with('\n') {
                        current.push('\n');
                    }
                    current.push_str(&buf);
                    if open_fence.is_some() {
                        current.push_str("\n```");
                    }
                    chunks.push(current.trim().to_string());
                    current = String::new();
                    if let Some(ref fence) = open_fence {
                        current.push_str(fence);
                        current.push('\n');
                    }
                    buf.clear();
                    buf_chars = 0;
                }
            }
            if !buf.is_empty() {
                if !current.is_empty() && !current.ends_with('\n') {
                    current.push('\n');
                }
                current.push_str(&buf);
            }
        } else {
            if !current.is_empty() {
                current.push('\n');
            }
            current.push_str(line);
        }

        if line_is_fence {
            if open_fence.is_some() {
                open_fence = None;
            } else {
                open_fence = Some(trimmed.to_string());
            }
        }
    }

    if !current.trim().is_empty() {
        if open_fence.is_some() {
            current.push_str("\n```");
        }
        chunks.push(current.trim().to_string());
    }

    if chunks.is_empty() {
        chunks.push(String::new());
    }
    chunks
}

/// Telegram's hard limit for `sendMessage` text length is 4096 UTF-16/Unicode code points.
const TELEGRAM_HTML_HARD_LIMIT: usize = 4096;

/// Render Markdown into Telegram-ready chunks `(text, is_html)`, guaranteeing every chunk
/// stays strictly within `min(max_chars, 4096)` characters even after HTML escaping & tags.
pub fn render_markdown_chunks_for_telegram(md: &str, max_chars: usize) -> Vec<(String, bool)> {
    let hard_limit = max_chars.clamp(500, TELEGRAM_HTML_HARD_LIMIT);
    let initial_md_limit = hard_limit.saturating_sub(450).max(500);
    let mut out = Vec::new();
    for piece in split_markdown_chunks(md, initial_md_limit) {
        push_rendered_within_limit(&piece, initial_md_limit, hard_limit, &mut out);
    }
    if out.is_empty() {
        out.push((String::new(), false));
    }
    out
}

fn push_rendered_within_limit(
    md_piece: &str,
    current_md_limit: usize,
    hard_limit: usize,
    out: &mut Vec<(String, bool)>,
) {
    let html = markdown_to_telegram_html(md_piece);
    if html.encode_utf16().count() <= hard_limit {
        out.push((html, true));
        return;
    }

    // Re-split Markdown into smaller chunks if HTML escaping expanded it past hard_limit.
    let piece_chars = md_piece.chars().count();
    let effective_limit = current_md_limit.min(piece_chars);
    if effective_limit > 250 {
        let next_limit = (effective_limit / 2).max(200);
        if next_limit < piece_chars {
            let sub_pieces = split_markdown_chunks(md_piece, next_limit);
            if sub_pieces.len() > 1 {
                for sub in sub_pieces {
                    push_rendered_within_limit(&sub, next_limit, hard_limit, out);
                }
                return;
            }
        }
    }

    // Last-resort safe plain-text split (guaranteed <= hard_limit).
    let mut cur = String::new();
    let mut count = 0usize;
    let plain_limit = hard_limit.saturating_sub(16).max(256);
    for ch in md_piece.chars() {
        cur.push(ch);
        count += 1;
        if count >= plain_limit {
            out.push((std::mem::take(&mut cur), false));
            count = 0;
        }
    }
    if !cur.is_empty() {
        out.push((cur, false));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_markdown_to_telegram_html() {
        let md = "### 标题\n这是 **加粗** 和 `code` 以及 <tag>\n```rust\nfn main() {}\n```";
        let html = markdown_to_telegram_html(md);
        assert!(html.contains("<b>标题</b>"));
        assert!(html.contains("<b>加粗</b>"));
        assert!(html.contains("<code>code</code>"));
        assert!(html.contains("&lt;tag&gt;"));
        assert!(html.contains("<pre><code class=\"language-rust\">fn main() {}\n</code></pre>"));
    }

    #[test]
    fn splits_long_markdown_preserving_code_fence() {
        let mut md = String::from("```python\n");
        for i in 0..80 {
            md.push_str(&format!("print('line number {i:03} with padding text')\n"));
        }
        md.push_str("```");
        let chunks = split_markdown_chunks(&md, 600);
        assert!(chunks.len() >= 3);
        for c in &chunks {
            assert!(c.starts_with("```python"));
            assert!(c.ends_with("```"));
        }
    }

    #[test]
    fn splits_ultra_long_code_line_preserving_fences() {
        let long_line = "x".repeat(1500);
        let md = format!("```rust\n{long_line}\n```");
        let chunks = split_markdown_chunks(&md, 600);
        assert!(chunks.len() >= 3);
        for c in &chunks {
            assert!(c.starts_with("```rust"), "chunk missing opening fence: {c}");
            assert!(c.ends_with("```"), "chunk missing closing fence: {c}");
        }
    }

    #[test]
    fn enforces_telegram_4096_hard_cap_under_html_expansion() {
        // Every `<` becomes `&lt;` (4x expansion), which would blow past 4096 without HTML-aware capping.
        let md = "<tag>&".repeat(1000);
        let rendered = render_markdown_chunks_for_telegram(&md, 4096);
        assert!(rendered.len() >= 2);
        for (chunk, _) in &rendered {
            assert!(
                chunk.chars().count() <= 4096,
                "chunk exceeded 4096 chars: {}",
                chunk.chars().count()
            );
        }

        // High-escape-density short paragraph (~1120 chars expanding to ~4200 HTML chars > 3900)
        // must re-split cleanly while preserving HTML formatting instead of falling back to plain text.
        let short_dense = "<<<&>>>\n".repeat(140);
        let rendered_short = render_markdown_chunks_for_telegram(&short_dense, 3900);
        assert!(rendered_short.len() >= 2);
        for (chunk, is_html) in &rendered_short {
            assert!(*is_html, "short dense chunk unexpectedly fell back to plain text");
            assert!(chunk.chars().count() <= 3900);
        }
    }
}
