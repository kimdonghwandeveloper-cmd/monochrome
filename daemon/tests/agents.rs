//! 실제 모델을 호출하지 않고 사용자 정의 프로세스와 데몬 저장 경로를 검증한다.
use monochrome_daemon::{agents::Manager, db};
use monochrome_shared::*;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{broadcast, watch};

/// 테스트 산출물을 이 워크트리의 target 아래에만 만든다
fn temp_dir(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// 프롬프트를 코드로 해석하지 않는 테스트용 명령 파일을 만든다
fn command(root: &std::path::Path, sleep: bool) -> Vec<String> {
    if cfg!(windows) {
        let path = root.join("echo.ps1");
        let script = if sleep {
            "param([string]$value)\n[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n[Console]::WriteLine($value)\nStart-Sleep -Seconds 30"
        } else {
            "param([string]$value)\n[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n[Console]::WriteLine($value)"
        };
        std::fs::write(&path, script).unwrap();
        vec![
            "powershell.exe".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
            "-ExecutionPolicy".into(),
            "Bypass".into(),
            "-File".into(),
            path.display().to_string(),
            "{prompt}".into(),
        ]
    } else {
        let path = root.join("echo.sh");
        std::fs::write(
            &path,
            if sleep {
                "printf '%s\\n' \"$1\"\nsleep 30"
            } else {
                "printf '%s\\n' \"$1\""
            },
        )
        .unwrap();
        vec!["sh".into(), path.display().to_string(), "{prompt}".into()]
    }
}

/// 새 DB와 런타임에 사용자 정의 연결을 등록한다
async fn setup(name: &str, sleep: bool) -> (Manager, Agent, watch::Sender<bool>) {
    let root = temp_dir(name);
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    db::migrate(&mut conn).unwrap();
    let (tx, rx) = watch::channel(false);
    let manager = Manager::new(Arc::new(Mutex::new(conn)), root.clone(), rx);
    let config = AgentConfig {
        kind: AgentKind::Custom,
        name: "echo".into(),
        settings: AgentSettings {
            cwd: root.display().to_string(),
            ..Default::default()
        },
        command: command(&root, sleep),
    };
    let ResponseBody::Agent { agent } =
        manager.request(Request::AddAgent { config }).await.unwrap()
    else {
        panic!("등록 응답 누락")
    };
    (manager, agent, tx)
}

/// 시간 제한 안에 조건에 맞는 세션 이벤트를 찾는다
async fn until(
    rx: &mut broadcast::Receiver<DaemonEvent>,
    pred: impl Fn(&AgentEventBody) -> bool,
) -> AgentEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let DaemonEvent::AgentEvent { event, .. } = rx.recv().await.unwrap()
                && pred(&event.body)
            {
                return event;
            }
        }
    })
    .await
    .expect("프로세스 이벤트 시간 초과")
}

/// 따옴표·셸 메타문자·한글이 인자 그대로 전달되며 종료 결과가 DB에 남는지 확인한다
#[tokio::test]
async fn custom_prompt_is_an_argument_and_history_is_persisted() {
    let (manager, agent, shutdown) = setup("custom-argument", false).await;
    let mut rx = manager.events.subscribe();
    let prompt = "한글 \" & echo SHOULD_NOT_RUN > injected.txt".to_string();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: prompt.clone(),
        })
        .await
        .unwrap();
    let event = until(
        &mut rx,
        |body| matches!(body,AgentEventBody::Message{role,..} if role=="assistant"),
    )
    .await;
    assert!(matches!(event.body,AgentEventBody::Message{text,..} if text.trim()==prompt));
    until(&mut rx, |body| {
        matches!(body, AgentEventBody::TurnCompleted { .. })
    })
    .await;
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
    assert!(!temp_dir("custom-argument").join("injected.txt").exists());
    // 종료 후에도 DB는 직접 열어 둔 테스트 런타임에서 읽을 수 있다.
    let _ = shutdown.send(false);
    let ResponseBody::History { events, .. } = manager
        .request(Request::AgentHistory { agent_id: agent.id })
        .await
        .unwrap()
    else {
        panic!("기록 응답 누락")
    };
    assert!(
        events
            .iter()
            .any(|e| matches!(&e.body, AgentEventBody::TurnCompleted { failed: false, .. }))
    );
}

/// 중복 지시·실행 중 삭제를 막고 중지 후 프로세스와 대기 상태를 정리한다
#[tokio::test]
async fn stop_rejects_concurrent_turn_and_allows_delete() {
    let (manager, agent, _shutdown) = setup("custom-stop", true).await;
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "STARTED".into(),
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |b| matches!(b,AgentEventBody::Message{role,..} if role=="assistant"),
    )
    .await;
    assert!(
        manager
            .request(Request::SendPrompt {
                agent_id: agent.id.clone(),
                prompt: "duplicate".into()
            })
            .await
            .is_err()
    );
    assert!(
        manager
            .request(Request::DeleteAgent {
                agent_id: agent.id.clone()
            })
            .await
            .is_err()
    );
    manager
        .request(Request::StopAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |b| matches!(b,AgentEventBody::State{status} if status=="stopped"),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(5), manager.wait_stopped())
        .await
        .unwrap();
    manager
        .request(Request::DeleteAgent { agent_id: agent.id })
        .await
        .unwrap();
    let ResponseBody::Integrations { agents } =
        manager.request(Request::ListIntegrations).await.unwrap()
    else {
        panic!("목록 응답 누락")
    };
    assert!(agents.is_empty());
}

/// 아이콘을 데이터 폴더에 저장·조회·초기화하고 잘못된 형식은 거부한다
#[tokio::test]
async fn icon_upload_round_trip() {
    let (manager, agent, _shutdown) = setup("icon-round-trip", false).await;
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j0WQAAAAASUVORK5CYII=";
    let response = manager
        .request(Request::SetAgentIcon {
            agent_id: agent.id.clone(),
            data_base64: Some(png.into()),
        })
        .await
        .unwrap();
    let ResponseBody::Agent { agent: with_icon } = response else {
        panic!("아이콘 응답 누락")
    };
    assert!(
        with_icon
            .icon
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    assert_eq!(
        std::fs::read_dir(temp_dir("icon-round-trip").join("icons"))
            .unwrap()
            .count(),
        1
    );
    assert!(
        manager
            .request(Request::SetAgentIcon {
                agent_id: agent.id.clone(),
                data_base64: Some("PHN2Zy8+".into())
            })
            .await
            .is_err()
    );
    let ResponseBody::Agent { agent } = manager
        .request(Request::SetAgentIcon {
            agent_id: agent.id,
            data_base64: None,
        })
        .await
        .unwrap()
    else {
        panic!("아이콘 초기화 응답 누락")
    };
    assert!(agent.icon.is_none());
    assert_eq!(
        std::fs::read_dir(temp_dir("icon-round-trip").join("icons"))
            .unwrap()
            .count(),
        0
    );
}

/// 일시정지는 프로세스를 정리하고 같은 지시·세션으로 한 번만 재개한다.
#[tokio::test]
async fn pause_resume_preserves_session_and_rejects_duplicate_resume() {
    let (manager, agent, shutdown) = setup("custom-pause-resume", true).await;
    let mut rx = manager.events.subscribe();
    let ResponseBody::Session { session_id } = manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "PAUSE_RESUME_CHECK".into(),
        })
        .await
        .unwrap()
    else {
        panic!("세션 응답 누락")
    };
    until(
        &mut rx,
        |b| matches!(b, AgentEventBody::Message {role, ..} if role == "assistant"),
    )
    .await;
    manager
        .request(Request::PauseAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    assert!(
        manager
            .request(Request::UpdateAgent {
                agent_id: agent.id.clone(),
                config: agent.config.clone()
            })
            .await
            .is_err()
    );
    let ResponseBody::History { events, .. } = manager
        .request(Request::AgentHistory {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("기록 응답 누락")
    };
    assert!(matches!(
        events.last().unwrap().body,
        AgentEventBody::Paused
    ));
    assert!(
        manager
            .request(Request::PauseAgent {
                agent_id: agent.id.clone()
            })
            .await
            .is_err()
    );
    let (first, duplicate) = tokio::join!(
        manager.request(Request::ResumeAgent {
            agent_id: agent.id.clone()
        }),
        manager.request(Request::ResumeAgent {
            agent_id: agent.id.clone()
        }),
    );
    assert!(first.is_ok());
    assert!(duplicate.is_err());
    assert!(matches!(first.unwrap(), ResponseBody::Session { session_id: id } if id == session_id));
    let resumed = until(&mut rx, |b| matches!(b, AgentEventBody::Message {role, text} if role == "assistant" && text.trim() == "PAUSE_RESUME_CHECK")).await;
    assert_eq!(resumed.session_id, session_id);
    manager
        .request(Request::StopAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    assert!(
        manager
            .request(Request::ResumeAgent {
                agent_id: agent.id.clone()
            })
            .await
            .is_err()
    );
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// 실행 전 제어는 거부하고 일시정지에서 중지하면 재개 대기를 해제한다.
#[tokio::test]
async fn stop_paused_task_clears_resume_intent() {
    let (manager, agent, shutdown) = setup("custom-pause-stop", true).await;
    for request in [
        Request::PauseAgent {
            agent_id: agent.id.clone(),
        },
        Request::ResumeAgent {
            agent_id: agent.id.clone(),
        },
        Request::StopAgent {
            agent_id: agent.id.clone(),
        },
    ] {
        assert!(manager.request(request).await.is_err());
    }
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "PAUSED".into(),
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |b| matches!(b, AgentEventBody::Message {role, ..} if role == "assistant"),
    )
    .await;
    manager
        .request(Request::PauseAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    manager
        .request(Request::StopAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    assert!(
        manager
            .request(Request::ResumeAgent {
                agent_id: agent.id.clone()
            })
            .await
            .is_err()
    );
    let ResponseBody::History { events, .. } = manager
        .request(Request::AgentHistory {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!("기록 응답 누락")
    };
    assert!(
        matches!(&events.last().unwrap().body, AgentEventBody::State { status } if status == "stopped")
    );
    // 중지로 세션 기록을 지우지 않으며 새 지시는 정상적으로 받을 수 있다.
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id,
            prompt: "NEW_TASK".into(),
        })
        .await
        .unwrap();
    until(&mut rx, |b| matches!(b, AgentEventBody::Message {role, text} if role == "assistant" && text.trim() == "NEW_TASK")).await;
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// Windows 일시정지 응답 전에 CLI가 실행한 하위 프로세스까지 종료됐는지 확인한다.
#[cfg(windows)]
#[tokio::test]
async fn pause_waits_for_child_process_cleanup() {
    let (manager, agent, shutdown) = setup("custom-pause-child", true).await;
    let root = temp_dir("custom-pause-child");
    std::fs::write(root.join("child.ps1"), "Start-Sleep -Seconds 30").unwrap();
    std::fs::write(root.join("echo.ps1"), r#"param([string]$value)
$childPath = Join-Path $PSScriptRoot 'child.ps1'
$child = Start-Process -FilePath powershell.exe -WindowStyle Hidden -PassThru -ArgumentList @('-NoProfile', '-NonInteractive', '-File', ('"' + $childPath + '"'))
[Console]::WriteLine($child.Id)
Start-Sleep -Seconds 30
"#).unwrap();
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "child".into(),
        })
        .await
        .unwrap();
    let child = until(
        &mut rx,
        |body| matches!(body, AgentEventBody::Message { role, .. } if role == "assistant"),
    )
    .await;
    let AgentEventBody::Message { text, .. } = child.body else {
        unreachable!()
    };
    let pid: u32 = text.trim().parse().unwrap();
    manager
        .request(Request::PauseAgent { agent_id: agent.id })
        .await
        .unwrap();
    let status = tokio::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ exit 1 }} else {{ exit 0 }}")])
        .creation_flags(0x08000000)
        .status().await.unwrap();
    assert!(
        status.success(),
        "일시정지 응답 뒤에도 하위 프로세스가 남았습니다"
    );
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// 실시간 이벤트의 저장 id로 기록 조회와 중복 없이 짝지을 수 있는지 확인한다.
#[tokio::test]
async fn activity_snapshot_matches_live_record_id() {
    let (manager, agent, shutdown) = setup("custom-activity-live", true).await;
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "ACTIVITY".into(),
        })
        .await
        .unwrap();
    let (id, live) = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let DaemonEvent::AgentEvent { event, record_id } = rx.recv().await.unwrap()
                && matches!(&event.body, AgentEventBody::State { status } if status == "running")
            {
                break (record_id, event);
            }
        }
    })
    .await
    .unwrap();
    let ResponseBody::Activity { entries } =
        manager.request(Request::ActivityHistory).await.unwrap()
    else {
        panic!("활동 응답 누락")
    };
    assert!(
        entries
            .iter()
            .any(|entry| entry.id == id && entry.event == live)
    );
    manager
        .request(Request::StopAgent { agent_id: agent.id })
        .await
        .unwrap();
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// 테스트 런타임의 작업 목록에서 식별자 하나를 읽는다.
async fn task(manager: &Manager, id: &str) -> Task {
    let ResponseBody::Tasks { tasks } = manager.request(Request::ListTasks).await.unwrap() else {
        panic!("작업 목록 응답 누락")
    };
    tasks.into_iter().find(|task| task.id == id).unwrap()
}

/// 담당 에이전트에게 실행할 보드 작업을 등록한다.
async fn create_task(manager: &Manager, agent: &Agent) -> Task {
    let ResponseBody::Task { task } = manager
        .request(Request::CreateTask {
            input: TaskInput {
                title: "BOARD_TASK".into(),
                description: "".into(),
                status: TaskStatus::Queued,
                assigned_agent_id: Some(agent.id.clone()),
            },
        })
        .await
        .unwrap()
    else {
        panic!("작업 저장 응답 누락")
    };
    task
}

/// 실제 프로세스로 실행한 작업은 검토까지만 이동하고 완료는 사용자 요청으로 지정한다.
#[tokio::test]
async fn board_task_executes_and_waits_for_human_review() {
    let (manager, agent, shutdown) = setup("board-review", false).await;
    let created = create_task(&manager, &agent).await;
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::StartTask {
            task_id: created.id.clone(),
            expected_revision: created.revision,
        })
        .await
        .unwrap();
    until(&mut rx, |body| {
        matches!(body, AgentEventBody::TurnCompleted { failed: false, .. })
    })
    .await;
    let review = task(&manager, &created.id).await;
    assert_eq!(review.input.status, TaskStatus::Review);
    assert_eq!(review.execution, TaskExecution::Idle);
    assert!(review.session_id.is_some());
    let ResponseBody::Task { task: done } = manager
        .request(Request::UpdateTask {
            task_id: review.id.clone(),
            expected_revision: review.revision,
            input: TaskInput {
                status: TaskStatus::Done,
                ..review.input
            },
        })
        .await
        .unwrap()
    else {
        panic!("작업 수정 응답 누락")
    };
    assert_eq!(done.input.status, TaskStatus::Done);
    assert!(
        manager
            .request(Request::UpdateTask {
                task_id: created.id,
                expected_revision: created.revision,
                input: done.input
            })
            .await
            .is_err()
    );
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// 실행·일시정지 중 보드 변경과 중복 실행을 막고 중지하면 대기 상태로 복구한다.
#[tokio::test]
async fn board_task_pause_resume_stop_and_duplicate_start() {
    let (manager, agent, shutdown) = setup("board-controls", true).await;
    let created = create_task(&manager, &agent).await;
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::StartTask {
            task_id: created.id.clone(),
            expected_revision: created.revision,
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |body| matches!(body, AgentEventBody::Message { role, .. } if role == "assistant"),
    )
    .await;
    let running = task(&manager, &created.id).await;
    assert!(
        manager
            .request(Request::StartTask {
                task_id: running.id.clone(),
                expected_revision: running.revision
            })
            .await
            .is_err()
    );
    assert!(
        manager
            .request(Request::DeleteTask {
                task_id: running.id.clone(),
                expected_revision: running.revision
            })
            .await
            .is_err()
    );
    manager
        .request(Request::PauseAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    let paused = task(&manager, &created.id).await;
    assert_eq!(paused.execution, TaskExecution::Paused);
    assert!(
        manager
            .request(Request::UpdateTask {
                task_id: paused.id,
                expected_revision: paused.revision,
                input: paused.input
            })
            .await
            .is_err()
    );
    manager
        .request(Request::ResumeAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |body| matches!(body, AgentEventBody::Message { role, .. } if role == "assistant"),
    )
    .await;
    assert_eq!(
        task(&manager, &created.id).await.execution,
        TaskExecution::Running
    );
    manager
        .request(Request::StopAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    let stopped = task(&manager, &created.id).await;
    assert_eq!(stopped.execution, TaskExecution::Idle);
    assert_eq!(stopped.input.status, TaskStatus::Queued);
    // 일시정지한 작업은 담당을 삭제한 뒤 실행 중으로 남기지 않는다.
    manager
        .request(Request::StartTask {
            task_id: stopped.id.clone(),
            expected_revision: stopped.revision,
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |body| matches!(body, AgentEventBody::Message { role, .. } if role == "assistant"),
    )
    .await;
    manager
        .request(Request::PauseAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    manager
        .request(Request::DeleteAgent { agent_id: agent.id })
        .await
        .unwrap();
    let unassigned = task(&manager, &created.id).await;
    assert_eq!(unassigned.input.assigned_agent_id, None);
    assert_eq!(unassigned.execution, TaskExecution::Idle);
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}

/// 직접 새 지시로 바꾼 일시정지 작업은 이후 턴 이벤트에 다시 연결되지 않는다.
#[tokio::test]
async fn direct_prompt_replaces_paused_board_task() {
    let (manager, agent, shutdown) = setup("board-direct-replacement", true).await;
    let created = create_task(&manager, &agent).await;
    let mut rx = manager.events.subscribe();
    manager
        .request(Request::StartTask {
            task_id: created.id.clone(),
            expected_revision: created.revision,
        })
        .await
        .unwrap();
    until(
        &mut rx,
        |body| matches!(body, AgentEventBody::Message { role, .. } if role == "assistant"),
    )
    .await;
    manager
        .request(Request::PauseAgent {
            agent_id: agent.id.clone(),
        })
        .await
        .unwrap();
    manager
        .request(Request::SendPrompt {
            agent_id: agent.id.clone(),
            prompt: "REPLACEMENT".into(),
        })
        .await
        .unwrap();
    until(&mut rx, |body| matches!(body, AgentEventBody::Message { role, text } if role == "assistant" && text.trim() == "REPLACEMENT")).await;
    let queued = task(&manager, &created.id).await;
    assert_eq!(queued.execution, TaskExecution::Idle);
    assert_eq!(queued.input.status, TaskStatus::Queued);
    manager
        .request(Request::StopAgent { agent_id: agent.id })
        .await
        .unwrap();
    assert_eq!(
        task(&manager, &created.id).await.input.status,
        TaskStatus::Queued
    );
    shutdown.send(true).unwrap();
    manager.wait_stopped().await;
}
