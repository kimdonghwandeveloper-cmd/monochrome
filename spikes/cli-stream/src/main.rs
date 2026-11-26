//! Phase 1-1 / 1-2 스파이크: Claude Code와 Codex CLI를 Rust(tokio)에서 실행하고
//! 표준 출력의 JSON Lines 이벤트를 한 줄씩 읽어 요약한다.
//!
//! 사용법: `cargo run -- claude "<프롬프트>" [세션 id]`
//!         `cargo run -- codex "<프롬프트>" [세션 id]`

use std::process::Stdio;

use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

/// 한 번의 실행에서 뽑아낸 핵심 정보
#[derive(Debug, Default)]
struct RunSummary {
    session_id: Option<String>,
    final_text: Option<String>,
    tool_calls: Vec<String>,
    usage_percent: Option<f64>,
    resets_at: Option<i64>,
    event_count: usize,
}

/// 에이전트 종류에 맞는 실행 명령을 만든다 (세션 id가 있으면 이어서 실행)
fn build_command(agent: &str, prompt: &str, session: Option<&str>) -> Command {
    let mut cmd;
    if agent == "claude" {
        cmd = Command::new("claude");
        cmd.args(["-p", prompt, "--output-format", "stream-json", "--verbose"]);
        cmd.args(["--model", "haiku"]);
        if let Some(id) = session {
            cmd.args(["--resume", id]);
        }
    } else {
        cmd = Command::new("codex");
        cmd.arg("exec");
        if let Some(id) = session {
            cmd.args(["resume", id]);
        }
        cmd.args(["--json", "--skip-git-repo-check", prompt]);
    }
    // stdin을 닫아 두지 않으면 두 CLI 모두 입력을 기다린다
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    cmd
}

/// Claude Code의 stream-json 이벤트 한 건을 요약에 반영한다
fn apply_claude_event(event: &Value, summary: &mut RunSummary) {
    if let Some(id) = event["session_id"].as_str() {
        summary.session_id = Some(id.to_string());
    }
    match event["type"].as_str() {
        Some("assistant") => {
            for block in event["message"]["content"].as_array().into_iter().flatten() {
                if block["type"] == "tool_use" {
                    summary
                        .tool_calls
                        .push(block["name"].as_str().unwrap_or("?").to_string());
                }
            }
        }
        Some("rate_limit_event") => {
            let window = &event["rate_limit_info"]["unifiedWindows"]["five_hour"];
            summary.usage_percent = window["utilization"].as_f64().map(|u| u * 100.0);
            summary.resets_at = window["resetsAt"].as_i64();
        }
        Some("result") => {
            summary.final_text = event["result"].as_str().map(str::to_string);
        }
        _ => {}
    }
}

/// Codex `exec --json` 이벤트 한 건을 요약에 반영한다
fn apply_codex_event(event: &Value, summary: &mut RunSummary) {
    match event["type"].as_str() {
        Some("thread.started") => {
            summary.session_id = event["thread_id"].as_str().map(str::to_string);
        }
        Some("item.completed") => {
            let item = &event["item"];
            match item["type"].as_str() {
                Some("agent_message") => {
                    summary.final_text = item["text"].as_str().map(str::to_string);
                }
                Some("command_execution") => {
                    summary
                        .tool_calls
                        .push(item["command"].as_str().unwrap_or("?").to_string());
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// CLI를 실행하고 종료될 때까지 이벤트를 읽어 요약을 돌려준다
async fn run_agent(
    agent: &str,
    prompt: &str,
    session: Option<&str>,
) -> std::io::Result<(RunSummary, i32)> {
    let mut child = build_command(agent, prompt, session).spawn()?;
    let stdout = child.stdout.take().expect("stdout은 piped로 설정되어 있다");
    let mut lines = BufReader::new(stdout).lines();
    let mut summary = RunSummary::default();

    while let Some(line) = lines.next_line().await? {
        // JSON이 아닌 줄(경고 등)은 건너뛴다
        let Ok(event) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        summary.event_count += 1;
        println!("  event: {}", describe_event(&event));
        if agent == "claude" {
            apply_claude_event(&event, &mut summary);
        } else {
            apply_codex_event(&event, &mut summary);
        }
    }

    let status = child.wait().await?;
    Ok((summary, status.code().unwrap_or(-1)))
}

/// 이벤트의 종류를 로그 한 줄로 표현한다 (type, 있으면 subtype 또는 item.type)
fn describe_event(event: &Value) -> String {
    let kind = event["type"].as_str().unwrap_or("?");
    let detail = event["subtype"]
        .as_str()
        .or_else(|| event["item"]["type"].as_str());
    match detail {
        Some(d) => format!("{kind}/{d}"),
        None => kind.to_string(),
    }
}

/// 인자를 읽어 에이전트를 한 번 실행하고 요약을 출력한다
#[tokio::main]
async fn main() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("사용법: cli-stream-spike <claude|codex> <프롬프트> [세션 id]");
        std::process::exit(2);
    }
    let (summary, code) = run_agent(&args[1], &args[2], args.get(3).map(String::as_str)).await?;
    println!("exit code: {code}");
    println!("{summary:#?}");
    Ok(())
}
