use anyhow::{anyhow, Context, Result};
use chrono::{DateTime, FixedOffset, Utc};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::i18n::Lang;
use crate::telegram::render::escape_html;

const MAX_USAGE_BYTES: usize = 128 * 1024;

/// Native non-interactive quota query via official `agy usage --json`.
/// Returns Telegram HTML ready to send directly.
pub async fn run_native_quota_html(
    agy_bin: &Path,
    workspace: &Path,
    timeout_secs: u64,
    lang: Lang,
) -> Result<String> {
    let mut cmd = Command::new(agy_bin);
    cmd.args(["usage", "--json"])
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn {} usage --json", agy_bin.display()))?;
    let child_pid = child.id();

    let mut stdout = child.stdout.take().ok_or_else(|| anyhow!("missing stdout"))?;
    let mut stderr = child.stderr.take().ok_or_else(|| anyhow!("missing stderr"))?;

    let read_fut = async {
        let (out_buf, err_buf) = tokio::join!(
            drain_bounded(&mut stdout, MAX_USAGE_BYTES),
            drain_bounded(&mut stderr, 16 * 1024),
        );
        let status = child.wait().await?;
        Ok::<_, anyhow::Error>((status, out_buf, err_buf))
    };

    let (status, out_buf, err_buf) =
        match tokio::time::timeout(Duration::from_secs(timeout_secs.max(5)), read_fut).await {
            Ok(res) => res?,
            Err(_) => {
                #[cfg(unix)]
                if let Some(p) = child_pid {
                    if p > 1 {
                        let _ = std::process::Command::new("kill")
                            .args(["-KILL", &format!("-{p}")])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .status();
                    }
                }
                return Err(anyhow!("查询配额超时（超过 {} 秒）", timeout_secs));
            }
        };

    let stdout_str = String::from_utf8_lossy(&out_buf).trim().to_string();
    let stderr_str = String::from_utf8_lossy(&err_buf).trim().to_string();

    if !status.success() && stdout_str.is_empty() {
        let detail = if stderr_str.is_empty() {
            format!("agy usage 退出码 {:?}", status.code())
        } else {
            stderr_str.chars().take(400).collect()
        };
        return Err(anyhow!(detail));
    }

    Ok(format_usage_json_to_html(&stdout_str, lang))
}

async fn drain_bounded<R: tokio::io::AsyncRead + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = reader.read(&mut chunk).await {
        if n == 0 {
            break;
        }
        if buf.len() < max_bytes {
            let take = n.min(max_bytes - buf.len());
            buf.extend_from_slice(&chunk[..take]);
        }
    }
    buf
}

pub fn format_usage_json_to_html(raw: &str, lang: Lang) -> String {
    let title = lang.pick(
        "当前账号配额（原生查询）",
        "Account Model Quota",
        "アカウント残クォータ",
        "계정 모델 할당량",
        "Kontingentübersicht",
        "Quota du compte",
        "Cuota de la cuenta",
        "Квота аккаунта",
    );
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        let fallback: String = raw.chars().take(3200).collect();
        return format!("📊 <b>{title}</b>\n<pre>{}</pre>", escape_html(&fallback));
    };

    if let Some(groups) = val
        .pointer("/command/data/groups")
        .and_then(Value::as_array)
    {
        let mut lines = vec![format!("📊 <b>{title}</b>")];
        for group in groups {
            let gname = group
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Models");
            lines.push(format!("\n<b>{}</b>", escape_html(gname)));

            if let Some(buckets) = group.get("buckets").and_then(Value::as_array) {
                for b in buckets {
                    let window = b.get("window").and_then(Value::as_str).unwrap_or("");
                    let label = match window {
                        "weekly" => lang.pick("每周剩余", "Weekly left", "週間残り", "주간 잔여", "Wöchentlich", "Hebdo restant", "Semanal rest.", "На неделю"),
                        "5h" => lang.pick("5 小时剩余", "5-hour left", "5時間残り", "5시간 잔여", "5-Std.-Limit", "5h restant", "5h restante", "На 5 часов"),
                        _ => b.get("name").and_then(Value::as_str).unwrap_or("Quota"),
                    };
                    let pct = b
                        .get("remaining_fraction")
                        .and_then(Value::as_f64)
                        .map(|f| (f * 100.0).clamp(0.0, 100.0).round() as u8)
                        .unwrap_or(0);
                    let bar = render_bar(pct);
                    let reset_word = lang.pick("重置", "resets", "リセット", "초기화", "Reset", "réinit.", "reinicia", "сброс");
                    let reset_part = b
                        .get("reset_time")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .map(format_reset_time_cst)
                        .map(|t| format!(" · {reset_word} {t}"))
                        .unwrap_or_default();

                    lines.push(format!(
                        "• {}：<code>{bar}</code> <b>{pct}%</b>{}",
                        escape_html(label),
                        escape_html(&reset_part)
                    ));
                }
            }
        }
        return lines.join("\n");
    }

    if let Some(resp) = val.get("response").and_then(Value::as_str) {
        let trimmed: String = resp.trim().chars().take(3200).collect();
        return format!("📊 <b>{title}</b>\n<pre>{}</pre>", escape_html(&trimmed));
    }

    let fallback: String = raw.chars().take(3200).collect();
    format!("📊 <b>{title}</b>\n<pre>{}</pre>", escape_html(&fallback))
}

fn render_bar(pct: u8) -> String {
    let total = 10usize;
    let filled = ((pct as usize) * total + 50) / 100;
    let fill_char = if pct >= 50 {
        '█'
    } else if pct >= 20 {
        '▓'
    } else {
        '▒'
    };
    let mut s = String::with_capacity(total * 3);
    for i in 0..total {
        s.push(if i < filled { fill_char } else { '░' });
    }
    s
}

fn format_reset_time_cst(iso: &str) -> String {
    if let Ok(dt) = DateTime::parse_from_rfc3339(iso) {
        let utc: DateTime<Utc> = dt.with_timezone(&Utc);
        if let Some(cst) = FixedOffset::east_opt(8 * 3600) {
            return utc.with_timezone(&cst).format("%m-%d %H:%M").to_string();
        }
        return utc.format("%m-%d %H:%M UTC").to_string();
    }
    iso.chars().take(19).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_native_agy_usage_json() {
        let sample = r#"{
          "status":"SUCCESS",
          "command":{
            "name":"usage",
            "data":{
              "groups":[
                {
                  "name":"Gemini Models",
                  "buckets":[
                    {"window":"weekly","remaining_fraction":0.823,"reset_time":"2026-12-18T16:29:08Z"},
                    {"window":"5h","remaining_fraction":0.883,"reset_time":"2026-12-12T15:05:03Z"}
                  ]
                }
              ]
            }
          }
        }"#;
        let html = format_usage_json_to_html(sample, Lang::Zh);
        assert!(html.contains("Gemini Models"));
        assert!(html.contains("每周剩余"));
        assert!(html.contains("<b>82%</b>"));
        assert!(html.contains("5 小时剩余"));
        assert!(html.contains("<b>88%</b>"));
        assert!(html.contains("12-19 00:29"));

        let html_en = format_usage_json_to_html(sample, Lang::En);
        assert!(html_en.contains("Weekly left"));
        assert!(html_en.contains("5-hour left"));
    }
}
