use anyhow::{anyhow, Context, Result};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::config::DefaultsConfig;
use crate::models::model_has_embedded_effort;
use crate::state::{SessionSettings, UsageTotals};

#[derive(Debug, Clone)]
pub enum StreamProgress {
    SessionBound(String),
    StepText(String),
    ToolCallCount(u64),
}

#[derive(Debug, Clone)]
pub struct AgyRunResult {
    pub text: String,
    pub intermediate_text: Option<String>,
    pub conversation_id: Option<String>,
    pub model: Option<String>,
    pub usage: Option<UsageTotals>,
    pub active_input_tokens: Option<u64>,
    pub duration_ms: u64,
    pub session_duration_ms: Option<u64>,
    pub num_turns: Option<u64>,
    pub tool_calls: u64,
    pub status: Option<String>,
    pub exec_error: Option<String>,
    pub has_assistant_text: bool,
}

pub struct AgyRunRequest {
    pub prompt: String,
    pub conversation_id: Option<String>,
    pub settings: SessionSettings,
    pub workspace: PathBuf,
    pub auto_compact_pct: Option<u8>,
}

pub async fn run_agy_stream(
    defaults: &DefaultsConfig,
    req: &AgyRunRequest,
    progress_tx: Option<mpsc::UnboundedSender<StreamProgress>>,
    cancel: CancellationToken,
) -> Result<AgyRunResult> {
    let args_with_effort = build_cli_args(defaults, req, false);
    let args_no_effort = build_cli_args(defaults, req, true);
    let can_retry_no_effort = args_no_effort.len() < args_with_effort.len();

    match run_once(
        defaults,
        &req.workspace,
        &args_with_effort,
        req.auto_compact_pct,
        progress_tx.clone(),
        cancel.clone(),
    )
    .await
    {
        Ok(res) => Ok(res),
        Err(e) if can_retry_no_effort && !cancel.is_cancelled() && is_effort_conflict(&e.to_string()) => {
            tracing::info!("agy rejected --effort flag for model, retrying without --effort");
            run_once(
                defaults,
                &req.workspace,
                &args_no_effort,
                req.auto_compact_pct,
                progress_tx,
                cancel,
            )
            .await
        }
        Err(e) => Err(e),
    }
}

fn is_effort_conflict(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("effort") && (lower.contains("conflict") || lower.contains("invalid") || lower.contains("not supported"))
}

/// Stay safely below Linux `MAX_ARG_STRLEN` (128 KiB) for a single argv element.
const MAX_CLI_PROMPT_BYTES: usize = 115_000;
const MAX_STDERR_BYTES: usize = 64 * 1024;
const MAX_SINGLE_LINE_BYTES: usize = 4 * 1024 * 1024;

#[cfg(unix)]
fn kill_process_group(pid: Option<u32>) {
    if let Some(p) = pid {
        if p > 1 {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &format!("-{p}")])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

#[cfg(not(unix))]
fn kill_process_group(_pid: Option<u32>) {}

/// Reads one `\n`-terminated line of raw bytes with a hard memory cap per line.
/// Avoids both `InvalidData` abort on non-UTF8 output and unbounded single-line buffering.
async fn read_line_lossy_bounded<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    max_line_bytes: usize,
) -> std::io::Result<Option<(String, usize)>> {
    let mut raw = Vec::new();
    let mut total_consumed = 0usize;
    loop {
        let buf = reader.fill_buf().await?;
        if buf.is_empty() {
            if total_consumed == 0 {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let take = pos + 1;
            let keep = raw.len().min(max_line_bytes);
            if keep < max_line_bytes {
                let copy_len = pos.min(max_line_bytes - keep);
                raw.extend_from_slice(&buf[..copy_len]);
            }
            reader.consume(take);
            total_consumed = total_consumed.saturating_add(take);
            break;
        } else {
            let len = buf.len();
            if raw.len() < max_line_bytes {
                let copy_len = len.min(max_line_bytes - raw.len());
                raw.extend_from_slice(&buf[..copy_len]);
            }
            reader.consume(len);
            total_consumed = total_consumed.saturating_add(len);
        }
    }
    if raw.last() == Some(&b'\r') {
        raw.pop();
    }
    Ok(Some((String::from_utf8_lossy(&raw).into_owned(), total_consumed)))
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[注：输入超出单次命令行参数长度上限，已自动截断]",
        &s[..end]
    )
}

fn build_cli_args(defaults: &DefaultsConfig, req: &AgyRunRequest, omit_effort: bool) -> Vec<String> {
    let mut args = vec![
        "--output-format".to_string(),
        "stream-json".to_string(),
    ];

    if let Some(cid) = req.conversation_id.as_deref().filter(|s| !s.trim().is_empty()) {
        args.push("--conversation".to_string());
        args.push(cid.to_string());
    }

    if !req.settings.model.trim().is_empty() {
        args.push("--model".to_string());
        args.push(req.settings.model.trim().to_string());
    }

    if !omit_effort
        && !req.settings.effort.trim().is_empty()
        && !model_has_embedded_effort(&req.settings.model)
    {
        args.push("--effort".to_string());
        args.push(req.settings.effort.trim().to_string());
    }

    if !req.settings.mode.trim().is_empty() {
        args.push("--mode".to_string());
        args.push(req.settings.mode.trim().to_string());
    }

    if defaults.sandbox_enabled(req.settings.sandbox) {
        args.push("--sandbox".to_string());
    } else if defaults.allow_dangerously_skip_permissions {
        args.push("--dangerously-skip-permissions".to_string());
    }

    for dir in &req.settings.add_dirs {
        if !dir.trim().is_empty() {
            args.push("--add-dir".to_string());
            args.push(dir.trim().to_string());
        }
    }

    // Attach prompt via `--print=<prompt>` so leading `-` / `--` text is never parsed as CLI flags
    // and `--print` cannot accidentally swallow `--output-format`.
    let safe_prompt = truncate_utf8_bytes(&req.prompt, MAX_CLI_PROMPT_BYTES);
    args.push(format!("--print={safe_prompt}"));
    args
}

async fn run_once(
    defaults: &DefaultsConfig,
    workspace: &Path,
    args: &[String],
    auto_compact_pct: Option<u8>,
    progress_tx: Option<mpsc::UnboundedSender<StreamProgress>>,
    cancel: CancellationToken,
) -> Result<AgyRunResult> {
    if cancel.is_cancelled() {
        return Err(anyhow!("任务已取消"));
    }

    let started = Instant::now();
    let mut cmd = Command::new(&defaults.agy_bin);
    cmd.args(args)
        .current_dir(workspace)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    {
        // Put child in its own process group so cancel/timeout cleanly reaps grandchild tools.
        cmd.process_group(0);
    }
    if let Some(pct) = auto_compact_pct {
        cmd.env("AGY_CLI_AUTO_COMPACT_OVERRIDE", format!("{pct}%"));
    }

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn {}", defaults.agy_bin.display()))?;
    let child_pid = child.id();

    let stdout = child.stdout.take().ok_or_else(|| anyhow!("missing stdout"))?;
    let mut stderr = child.stderr.take().ok_or_else(|| anyhow!("missing stderr"))?;

    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        let mut truncated = false;
        while let Ok(n) = stderr.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            if buf.len() < MAX_STDERR_BYTES {
                let take = n.min(MAX_STDERR_BYTES - buf.len());
                buf.extend_from_slice(&chunk[..take]);
                if take < n {
                    truncated = true;
                }
            } else {
                truncated = true;
            }
        }
        let mut s = String::from_utf8_lossy(&buf).to_string();
        if truncated {
            s.push_str("\n[stderr truncated at 64 KiB]");
        }
        s
    });

    let mut reader = BufReader::new(stdout);
    let mut raw_lines: Vec<String> = Vec::new();
    let mut total_bytes: usize = 0;
    let mut live_tool_calls: u64 = 0;
    let mut seen_live_tool_steps: HashSet<i64> = HashSet::new();
    let mut bound_cid: Option<String> = None;

    let timeout = tokio::time::sleep(Duration::from_secs(defaults.timeout_secs));
    tokio::pin!(timeout);

    let mut cancelled = false;
    let mut timed_out = false;
    let line_cap = defaults.max_output_bytes.clamp(64 * 1024, MAX_SINGLE_LINE_BYTES);

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                cancelled = true;
                kill_process_group(child_pid);
                let _ = child.kill().await;
                break;
            }
            _ = &mut timeout => {
                timed_out = true;
                kill_process_group(child_pid);
                let _ = child.kill().await;
                break;
            }
            line_res = read_line_lossy_bounded(&mut reader, line_cap) => {
                match line_res {
                    Ok(Some((line, consumed_bytes))) => {
                        total_bytes = total_bytes.saturating_add(consumed_bytes);
                        let within_budget = total_bytes <= defaults.max_output_bytes;
                        let mut force_keep = false;

                        if let Ok(val) = serde_json::from_str::<Value>(&line) {
                            let ev = val.get("event").and_then(Value::as_str).unwrap_or("");
                            if ev == "result" || ev == "init" {
                                force_keep = true;
                            }
                            if bound_cid.is_none() {
                                if let Some(cid) = extract_conversation_id(&val) {
                                    bound_cid = Some(cid.clone());
                                    if let Some(ref tx) = progress_tx {
                                        let _ = tx.send(StreamProgress::SessionBound(cid));
                                    }
                                }
                            }
                            if ev == "step_update" {
                                if let Some(step) = val.get("step_update") {
                                    let is_tool = step.get("tool_info").is_some()
                                        || step.get("subagent_info").is_some();
                                    if is_tool {
                                        let step_idx = step
                                            .get("step_index")
                                            .and_then(Value::as_i64);
                                        let counted = match step_idx {
                                            Some(idx) => seen_live_tool_steps.insert(idx),
                                            None => true,
                                        };
                                        if counted {
                                            live_tool_calls = live_tool_calls.saturating_add(1);
                                            if let Some(ref tx) = progress_tx {
                                                let _ = tx.send(StreamProgress::ToolCallCount(live_tool_calls));
                                            }
                                        }
                                    }
                                    if let Some(status_text) = format_step_update(step) {
                                        if let Some(ref tx) = progress_tx {
                                            let _ = tx.send(StreamProgress::StepText(status_text));
                                        }
                                    }
                                }
                            }
                        }

                        if within_budget || force_keep {
                            raw_lines.push(line);
                        }
                    }
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!("error reading agy stdout: {e}");
                        break;
                    }
                }
            }
        }
    }

    // Explicitly close stdout read end before waiting so child can never block on pipe write.
    drop(reader);

    if cancelled || timed_out {
        stderr_task.abort();
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        if cancelled {
            return Err(anyhow!("任务已被手动停止"));
        }
        return Err(anyhow!("执行超时（超过 {} 秒）", defaults.timeout_secs));
    }

    let status = match tokio::time::timeout(Duration::from_secs(10), child.wait()).await {
        Ok(res) => res?,
        Err(_) => {
            kill_process_group(child_pid);
            let _ = child.kill().await;
            child.wait().await?
        }
    };
    let stderr_str = match tokio::time::timeout(Duration::from_secs(2), stderr_task).await {
        Ok(Ok(s)) => s,
        _ => String::new(),
    };

    let elapsed_ms = started.elapsed().as_millis() as u64;
    let joined = raw_lines.join("\n");
    let mut parsed = parse_stream_output(&joined, elapsed_ms);

    if !status.success() && !parsed.has_assistant_text {
        let err_snippet = parsed
            .exec_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| stderr_str.trim());
        let detail = if err_snippet.is_empty() {
            format!("agy 退出码 {:?}", status.code())
        } else {
            err_snippet.chars().take(600).collect()
        };
        return Err(anyhow!(detail));
    }

    if parsed.conversation_id.is_none() {
        parsed.conversation_id = bound_cid;
    }
    Ok(parsed)
}

pub fn parse_stream_output(stdout: &str, fallback_duration_ms: u64) -> AgyRunResult {
    let mut conversation_id: Option<String> = None;
    let mut model: Option<String> = None;
    let mut response = String::new();
    let mut streamed_response = String::new();
    let mut current_step_index: Option<i64> = None;
    let mut current_turn_text = String::new();
    let mut agent_steps: Vec<String> = Vec::new();
    let mut has_encountered_tool_call = false;
    let mut usage: Option<UsageTotals> = None;
    let mut last_step_usage: Option<UsageTotals> = None;
    let mut step_duration_ms: Option<u64> = None;
    let mut session_duration_ms: Option<u64> = None;
    let mut num_turns: Option<u64> = None;
    let mut tool_calls: u64 = 0;
    let mut seen_tool_steps: HashSet<i64> = HashSet::new();
    let mut final_status: Option<String> = None;
    let mut exec_error = String::new();

    let flush = |cur: &mut String, steps: &mut Vec<String>| {
        let trimmed = cur.trim();
        if !trimmed.is_empty() {
            steps.push(trimmed.to_string());
        }
        cur.clear();
    };

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(event) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };

        if conversation_id.is_none() {
            conversation_id = extract_conversation_id(&event);
        }

        let ev_type = event.get("event").and_then(Value::as_str).unwrap_or("");
        match ev_type {
            "init" => {
                if model.is_none() {
                    model = str_field(event.get("init"), "model")
                        .or_else(|| str_field(Some(&event), "model"));
                }
            }
            "step_update" => {
                let step = event.get("step_update");
                if model.is_none() {
                    model = str_field(Some(&event), "model").or_else(|| str_field(step, "model"));
                }
                let step_type = str_field(step, "step_type").unwrap_or_default();
                let is_tool = step.and_then(|s| s.get("tool_info")).is_some()
                    || step.and_then(|s| s.get("subagent_info")).is_some()
                    || is_tool_step(&step_type);
                let step_idx = step.and_then(|s| s.get("step_index")).and_then(Value::as_i64);

                if is_tool {
                    let counted = match step_idx {
                        Some(idx) => seen_tool_steps.insert(idx),
                        None => true,
                    };
                    if counted {
                        tool_calls += 1;
                    }
                    has_encountered_tool_call = true;
                    flush(&mut current_turn_text, &mut agent_steps);
                    current_step_index = None;
                } else if !step_type.is_empty()
                    && step_type != "agent_response"
                    && step_type != "model"
                {
                    flush(&mut current_turn_text, &mut agent_steps);
                    current_step_index = None;
                } else if let Some(idx) = step_idx {
                    if current_step_index.is_some() && current_step_index != Some(idx) {
                        flush(&mut current_turn_text, &mut agent_steps);
                    }
                    current_step_index = Some(idx);
                }

                if let Some(secs) = step
                    .and_then(|s| s.get("duration_seconds"))
                    .and_then(Value::as_f64)
                {
                    if secs >= 0.0 {
                        step_duration_ms = Some((secs * 1000.0) as u64);
                    }
                }

                if let Some(u) = normalize_usage(step.and_then(|s| s.get("usage"))) {
                    if u.input_tokens > 0 {
                        last_step_usage = Some(u.clone());
                    }
                    usage = Some(u);
                }

                if let Some(delta) =
                    str_field(step, "text_delta").or_else(|| str_field(step, "text"))
                {
                    current_turn_text.push_str(&delta);
                    streamed_response.push_str(&delta);
                }

                if exec_error.is_empty() {
                    if let Some(err) = pick_error(step) {
                        exec_error = err;
                    }
                }
            }
            "result" => {
                flush(&mut current_turn_text, &mut agent_steps);
                let result = event.get("result");
                if model.is_none() {
                    model = str_field(result, "model");
                }
                if let Some(txt) = pick_text(result) {
                    response = txt;
                }
                if let Some(u) = normalize_usage(result.and_then(|r| r.get("usage"))) {
                    usage = Some(u);
                }
                if let Some(secs) = result
                    .and_then(|r| r.get("duration_seconds"))
                    .and_then(Value::as_f64)
                {
                    if secs >= 0.0 {
                        // In `agy --output-format stream-json`, `result.duration_seconds` is the
                        // cumulative lifetime duration of the conversation (can be days on resumed chats),
                        // NOT the single-turn duration. Keep it strictly as `session_duration_ms`.
                        session_duration_ms = Some((secs * 1000.0) as u64);
                    }
                }
                num_turns = result.and_then(|r| r.get("num_turns")).and_then(Value::as_u64);
                if let Some(tc) = result.and_then(|r| r.get("tool_calls")).and_then(Value::as_u64) {
                    tool_calls = tc;
                }
                final_status = str_field(result, "status");
                if exec_error.is_empty() {
                    if let Some(err) = pick_error(result) {
                        exec_error = err;
                    }
                }
            }
            _ => {
                if response.is_empty() {
                    if let Some(txt) = pick_text(Some(&event)) {
                        response = txt;
                    }
                }
            }
        }
    }

    flush(&mut current_turn_text, &mut agent_steps);

    let intermediate_turns: Vec<&str> = if has_encountered_tool_call && agent_steps.len() > 1 {
        agent_steps[..agent_steps.len() - 1]
            .iter()
            .map(String::as_str)
            .collect()
    } else {
        Vec::new()
    };
    let last_turn = agent_steps.last().map(String::as_str).unwrap_or("");

    let mut final_clean = response.trim().to_string();
    let trimmed_inter = intermediate_turns.join("\n\n").trim().to_string();
    if has_encountered_tool_call && !trimmed_inter.is_empty() {
        let mut stripped = final_clean.clone();
        for t in &intermediate_turns {
            let tt = t.trim();
            if !tt.is_empty() && stripped.starts_with(tt) {
                stripped = stripped[tt.len()..].trim_start().to_string();
            }
        }
        if !stripped.is_empty() && stripped != final_clean {
            final_clean = stripped;
        } else if !last_turn.is_empty() {
            final_clean = last_turn.to_string();
        }
    }

    let has_assistant_text = !final_clean.is_empty()
        || (has_encountered_tool_call && !last_turn.is_empty())
        || !streamed_response.trim().is_empty();

    let resolved_text = if !final_clean.is_empty() {
        final_clean
    } else if has_encountered_tool_call && !last_turn.is_empty() {
        last_turn.to_string()
    } else if !streamed_response.trim().is_empty() {
        streamed_response.trim().to_string()
    } else if !exec_error.is_empty() {
        format!("AGY 无法完成该请求：\n\n{exec_error}")
    } else {
        "AGY 未返回输出。".to_string()
    };

    let intermediate_text =
        if has_encountered_tool_call && !trimmed_inter.is_empty() && trimmed_inter != resolved_text
        {
            Some(trimmed_inter)
        } else {
            None
        };

    let active_input_tokens = last_step_usage
        .as_ref()
        .map(|u| u.input_tokens)
        .or_else(|| usage.as_ref().map(|u| u.input_tokens));

    AgyRunResult {
        text: resolved_text,
        intermediate_text,
        conversation_id,
        model,
        usage,
        active_input_tokens,
        // Use measured wall-clock turn duration (`fallback_duration_ms`) when non-zero,
        // falling back to step duration or session duration only in synthetic/unit-test calls.
        duration_ms: if fallback_duration_ms > 0 {
            fallback_duration_ms
        } else {
            step_duration_ms.or(session_duration_ms).unwrap_or(0)
        },
        session_duration_ms,
        num_turns,
        tool_calls,
        status: final_status,
        exec_error: if exec_error.is_empty() {
            None
        } else {
            Some(exec_error)
        },
        has_assistant_text,
    }
}

/// Preserves the custom Chinese progress labels from the user's agy-telegram deployment.
pub fn format_step_update(step: &Value) -> Option<String> {
    if let Some(tool) = step.get("tool_info").and_then(Value::as_object) {
        let tool_name = tool
            .get("name")
            .or_else(|| tool.get("tool_name"))
            .or_else(|| tool.get("tool"))
            .and_then(Value::as_str)
            .unwrap_or("tool");
        let args = tool
            .get("parameters")
            .or_else(|| tool.get("args"))
            .or_else(|| tool.get("input"))
            .and_then(Value::as_object);
        let summary = tool
            .get("toolSummary")
            .or_else(|| tool.get("toolAction"))
            .and_then(Value::as_str)
            .unwrap_or("");

        return Some(match tool_name {
            "invoke_subagent" => {
                let role = args
                    .and_then(|a| a.get("Role").or_else(|| a.get("role")))
                    .and_then(Value::as_str)
                    .unwrap_or(summary);
                if role.is_empty() {
                    "🧑‍🤝‍🧑 正在摇个分身来帮忙…".to_string()
                } else {
                    format!("🧑‍🤝‍🧑 摇人干活：{}", truncate_chars(role, 40))
                }
            }
            "run_command" | "bash" | "terminal" | "execute_command" => {
                let cmd = if !summary.is_empty() {
                    summary
                } else {
                    args.and_then(|a| {
                        a.get("CommandLine")
                            .or_else(|| a.get("command"))
                            .or_else(|| a.get("cmd"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or("")
                };
                if cmd.is_empty() {
                    "💻 正在疯狂敲键盘跑命令…".to_string()
                } else {
                    format!("💻 敲命令：{}", truncate_chars(cmd, 48))
                }
            }
            "view_file" | "read_file" | "read_text_file" | "read_resource" => {
                let f = args
                    .and_then(|a| {
                        a.get("Path")
                            .or_else(|| a.get("AbsolutePath"))
                            .or_else(|| a.get("TargetFile"))
                            .or_else(|| a.get("path"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or(summary);
                let base = Path::new(f)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(f);
                if base.is_empty() {
                    "👀 正在翻箱倒柜看文件…".to_string()
                } else {
                    format!("👀 偷瞄文件：{base}")
                }
            }
            "replace_file_content" | "write_to_file" | "edit_file" | "write_file" => {
                let f = args
                    .and_then(|a| {
                        a.get("Path")
                            .or_else(|| a.get("TargetFile"))
                            .or_else(|| a.get("path"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or(summary);
                let base = Path::new(f)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(f);
                if base.is_empty() {
                    "✏️ 正在挥毫改代码…".to_string()
                } else {
                    format!("✏️ 动刀修改：{base}")
                }
            }
            "search_web" | "web_search" => {
                let q = args
                    .and_then(|a| a.get("query").or_else(|| a.get("Query")))
                    .and_then(Value::as_str)
                    .unwrap_or(summary);
                if q.is_empty() {
                    "🕵️ 正在全网查资料…".to_string()
                } else {
                    format!("🕵️ 网上冲浪查：「{}」", truncate_chars(q, 38))
                }
            }
            "read_url_content" | "fetch" | "browse" => {
                let u = args
                    .and_then(|a| a.get("Url").or_else(|| a.get("url")))
                    .and_then(Value::as_str)
                    .unwrap_or(summary);
                if u.is_empty() {
                    "🕸️ 正在顺着网线抓网页…".to_string()
                } else {
                    format!("🕸️ 顺网线去抓：{}", truncate_chars(u, 40))
                }
            }
            "list_dir" | "list_directory" | "find_by_name" | "grep_search" => {
                let t = if !summary.is_empty() {
                    summary
                } else {
                    args.and_then(|a| {
                        a.get("Pattern")
                            .or_else(|| a.get("Query"))
                            .or_else(|| a.get("DirectoryPath"))
                    })
                    .and_then(Value::as_str)
                    .unwrap_or("")
                };
                if t.is_empty() {
                    "🔦 正在翻箱倒柜找文件…".to_string()
                } else {
                    format!("🔦 打手电找：{}", truncate_chars(t, 40))
                }
            }
            _ => {
                if !summary.is_empty() {
                    format!("🔧 {}", truncate_chars(summary, 48))
                } else {
                    format!("🔧 掏出法宝：{tool_name}")
                }
            }
        });
    }

    if let Some(sub) = step.get("subagent_info").and_then(Value::as_object) {
        let role = sub
            .get("role")
            .or_else(|| sub.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        return Some(if role.is_empty() {
            "🧑‍🤝‍🧑 分身正在前线冲锋…".to_string()
        } else {
            format!("🧑‍🤝‍🧑 分身干活中：{role}")
        });
    }

    let step_type = step.get("step_type").and_then(Value::as_str).unwrap_or("");
    match step_type {
        "agent_response" => Some("✍️ 灵感来了，正在疯狂码字回复…".to_string()),
        "checkpoint" => Some("💾 赶紧存个档，防失忆…".to_string()),
        "thinking" => Some("🧠 脑子高速运转中，别催别催…".to_string()),
        "system_message" => Some("📚 翻一下小抄，对对上下文暗号…".to_string()),
        "error_message" | "error" => Some("🩹 出了点小岔子，正在自己缝补重试…".to_string()),
        "" | "user_input" | "unknown" => {
            if step.get("thought").and_then(Value::as_str).is_some() {
                Some("🧠 脑子高速运转中，别催别催…".to_string())
            } else {
                None
            }
        }
        other => Some(format!("🔹 步骤：{other}")),
    }
}

fn is_tool_step(step_type: &str) -> bool {
    let l = step_type.to_ascii_lowercase();
    l.contains("tool") || l.contains("command") || l.contains("subagent") || l.contains("mcp")
}

fn extract_conversation_id(val: &Value) -> Option<String> {
    for key in ["conversation_id", "conversationId"] {
        if let Some(s) = val.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
            return Some(s.to_string());
        }
    }
    for nested in ["init", "result", "step_update"] {
        if let Some(obj) = val.get(nested) {
            for key in ["conversation_id", "conversationId"] {
                if let Some(s) = obj.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()) {
                    return Some(s.to_string());
                }
            }
        }
    }
    None
}

fn str_field(obj: Option<&Value>, key: &str) -> Option<String> {
    obj.and_then(|o| o.get(key))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
}

fn pick_text(obj: Option<&Value>) -> Option<String> {
    for key in ["response", "text", "output", "message", "content"] {
        if let Some(s) = str_field(obj, key) {
            return Some(s);
        }
    }
    None
}

fn pick_error(obj: Option<&Value>) -> Option<String> {
    for key in ["error", "error_message", "errorMessage"] {
        if let Some(s) = str_field(obj, key) {
            return Some(s);
        }
    }
    None
}

fn normalize_usage(val: Option<&Value>) -> Option<UsageTotals> {
    let obj = val?.as_object()?;
    let mut u = UsageTotals::default();
    let mut any = false;
    for (k, field) in [
        ("input_tokens", &mut u.input_tokens),
        ("output_tokens", &mut u.output_tokens),
        ("thinking_tokens", &mut u.thinking_tokens),
        ("cache_read_tokens", &mut u.cache_read_tokens),
        ("total_tokens", &mut u.total_tokens),
    ] {
        if let Some(n) = obj.get(k).and_then(Value::as_u64) {
            *field = n;
            any = true;
        }
    }
    if any && u.total_tokens == 0 {
        u.total_tokens = u.input_tokens + u.output_tokens + u.thinking_tokens;
    }
    if any { Some(u) } else { None }
}

fn truncate_chars(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stream_json_events_accurately() {
        let ndjson = concat!(
            r#"{"event":"init","init":{"conversation_id":"abc-123","model":"gemini-4-neon-medium"}}"#, "\n",
            r#"{"event":"step_update","step_update":{"step_index":1,"step_type":"tool_call","tool_info":{"name":"run_command","parameters":{"CommandLine":"uptime"}}}}"#, "\n",
            r#"{"event":"step_update","step_update":{"step_index":2,"step_type":"agent_response","text_delta":"系统运行正常！","usage":{"input_tokens":1200,"output_tokens":40,"thinking_tokens":100,"cache_read_tokens":1000}}}"#, "\n",
            r#"{"event":"result","result":{"response":"系统运行正常！","duration_seconds":1.8,"num_turns":2,"tool_calls":1,"status":"SUCCESS","usage":{"input_tokens":1200,"output_tokens":40,"thinking_tokens":100,"cache_read_tokens":1000,"total_tokens":1340}}}"#
        );
        let res = parse_stream_output(ndjson, 0);
        assert_eq!(res.conversation_id.as_deref(), Some("abc-123"));
        assert_eq!(res.model.as_deref(), Some("gemini-4-neon-medium"));
        assert_eq!(res.text, "系统运行正常！");
        assert_eq!(res.tool_calls, 1);
        assert_eq!(res.duration_ms, 1800);
        assert_eq!(res.session_duration_ms, Some(1800));
        assert_eq!(res.active_input_tokens, Some(1200));
    }

    #[test]
    fn deduplicates_tool_calls_and_uses_wall_clock_turn_duration() {
        let ndjson = concat!(
            r#"{"event":"step_update","step_update":{"step_index":1,"state":"ACTIVE","step_type":"tool_call","tool_info":{"name":"run_command"},"duration_seconds":0.2}}"#, "\n",
            r#"{"event":"step_update","step_update":{"step_index":1,"state":"DONE","step_type":"tool_call","tool_info":{"name":"run_command"},"duration_seconds":0.5}}"#, "\n",
            r#"{"event":"result","result":{"response":"ok","duration_seconds":841423.7,"status":"SUCCESS"}}"#
        );
        // On a 9-day-old resumed conversation, `result.duration_seconds` is session age,
        // while `duration_ms` must report the actual single-turn wall-clock duration (3400ms).
        let res = parse_stream_output(ndjson, 3400);
        assert_eq!(res.tool_calls, 1);
        assert_eq!(res.duration_ms, 3400);
        assert_eq!(res.session_duration_ms, Some(841_423_700));
    }

    #[test]
    fn sandbox_policy_covers_legacy_sessions_and_explicit_opt_in() {
        for (disable, skip, requested, sandbox, bypass) in [
            (false, false, false, true, false),
            (false, true, false, true, false),
            (true, false, false, false, false),
            (true, true, false, false, true),
            (true, true, true, true, false),
        ] {
            let defaults: DefaultsConfig = toml::from_str(&format!(
                "allow_sandbox_disable = {disable}\nallow_dangerously_skip_permissions = {skip}"
            ))
            .unwrap();
            let req = AgyRunRequest {
                settings: SessionSettings {
                    sandbox: requested,
                    ..Default::default()
                },
                workspace: PathBuf::new(),
                conversation_id: None,
                prompt: String::new(),
                auto_compact_pct: None,
            };
            for retry in [false, true] {
                let args = build_cli_args(&defaults, &req, retry);
                assert_eq!(args.iter().any(|a| a == "--sandbox"), sandbox);
                assert_eq!(
                    args.iter().any(|a| a == "--dangerously-skip-permissions"),
                    bypass
                );
            }
        }
    }

    #[test]
    fn attaches_dash_prompt_safely_with_print_equals() {
        let defaults = DefaultsConfig {
            agy_bin: PathBuf::from("/root/.local/bin/agy"),
            workspace: PathBuf::from("/root"),
            projects_root: PathBuf::from("/root"),
            agy_db_path: PathBuf::from("/tmp/none.db"),
            profiles_file: PathBuf::from("/tmp/none.json"),
            lock_file: PathBuf::from("/tmp/none.lock"),
            timeout_secs: 60,
            max_output_bytes: 1_000_000,
            max_message_chars: 3900,
            max_queue_size: 8,
            global_max_concurrency: 2,
            allow_dangerously_skip_permissions: false,
            allow_sandbox_disable: false,
            language: crate::i18n::Lang::Zh,
        };
        let req = AgyRunRequest {
            workspace: PathBuf::from("/root"),
            conversation_id: None,
            settings: SessionSettings::default(),
            prompt: "- 买菜\n--help".to_string(),
            auto_compact_pct: Some(65),
        };
        let args = build_cli_args(&defaults, &req, false);
        assert_eq!(args[0], "--output-format");
        assert_eq!(args[1], "stream-json");
        assert_eq!(args.last().unwrap(), "--print=- 买菜\n--help");
    }
}
