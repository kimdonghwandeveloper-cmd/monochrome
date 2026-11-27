//! 모델을 실행하지 않는 프로토콜·저장·입력 경계 회귀 테스트.
use super::*;

/// Phase 1 실제 출력에서 필요한 필드만 남긴 JSONL을 읽는다
fn fixture(source: &str) -> Vec<Value> {
    source
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

/// 텍스트를 수정하지 않고 Claude·Codex 이미지 입력을 생성하며 첫 턴의 첨부만 보존한다.
#[test]
fn image_messages_preserve_text_and_codex_initialization() {
    let image = ImageInput {
        name: "사진.png".into(),
        mime: "image/png".into(),
        data_base64: "aGVsbG8=".into(),
    };
    let text = "  한글\n`$() ";
    let mut claude = Claude::new();
    let output = claude
        .message_images(text, std::slice::from_ref(&image))
        .unwrap();
    assert_eq!(output[0]["message"]["content"][0]["text"], text);
    assert_eq!(
        output[0]["message"]["content"][1]["source"]["data"],
        image.data_base64
    );
    let mut codex = Codex::new(AgentSettings::default(), None);
    let initialize = codex.initialize();
    assert!(codex.message_images(text, &[image]).unwrap().is_empty());
    let (_, next) = codex
        .receive(&json!({"id":initialize[0]["id"],"result":{}}))
        .unwrap();
    let (_, next) = codex
        .receive(&json!({"id":next[1]["id"],"result":{"thread":{"id":"thread"}}}))
        .unwrap();
    assert_eq!(next[0]["params"]["input"][0]["text"], text);
    assert_eq!(
        next[0]["params"]["input"][1],
        json!({"type":"image","url":"data:image/png;base64,aGVsbG8="})
    );
    assert_eq!(
        codex.message_images("next", &[]).unwrap()[0]["params"]["input"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// 최근 200건 출력 제한과 표시 상태·이미지 재개 기록의 독립성을 검증한다.
#[test]
fn terminal_history_is_bounded_and_keeps_paused_attachments() {
    let root = crate::test_support::temp_dir("terminal-history");
    let conn = crate::db::open(&root.join("test.db")).unwrap();
    let agent = repository::save(
        &conn,
        "terminal",
        &AgentConfig {
            kind: AgentKind::Claude,
            name: "terminal".into(),
            command: vec![],
            settings: AgentSettings {
                cwd: root.display().to_string(),
                ..Default::default()
            },
        },
        true,
    )
    .unwrap();
    let session = repository::session(&conn, &agent).unwrap().0;
    let images = vec![StoredImage {
        id: "a".repeat(64),
        name: "이미지.png".into(),
        mime: "image/png".into(),
    }];
    let mut bodies = vec![
        AgentEventBody::State {
            status: "running".into(),
        },
        AgentEventBody::Message {
            role: "user".into(),
            text: "원본 지시".into(),
        },
        AgentEventBody::Attachments {
            images: images.clone(),
        },
    ];
    bodies.extend((0..205).map(|n| AgentEventBody::Tool {
        name: "Read".into(),
        detail: format!("{n} 한글\u{1b}[2J"),
    }));
    for body in bodies {
        repository::record(
            &conn,
            &AgentEvent {
                agent_id: agent.id.clone(),
                session_id: session.clone(),
                at_ms: 1,
                body,
            },
        )
        .unwrap();
    }
    let output = repository::terminal_history(&conn, &agent.id).unwrap();
    assert_eq!(output.len(), 200);
    assert!(output.windows(2).all(|pair| pair[0].id < pair[1].id));
    assert_eq!(
        repository::terminal_status(&conn, &agent.id).unwrap(),
        "running"
    );
    repository::record(
        &conn,
        &AgentEvent {
            agent_id: agent.id.clone(),
            session_id: session.clone(),
            at_ms: 2,
            body: AgentEventBody::Paused,
        },
    )
    .unwrap();
    assert_eq!(
        repository::terminal_status(&conn, &agent.id).unwrap(),
        "paused"
    );
    assert_eq!(repository::last_images(&conn, &agent.id).unwrap(), images);
    assert_eq!(
        repository::paused_prompt(&conn, &agent.id)
            .unwrap()
            .as_deref(),
        Some("원본 지시")
    );
}

/// 항상 허용이 세션에만 적용되고 입력·원래 RPC id·제공된 결정 목록을 보존한다.
#[test]
fn scoped_permissions_use_native_session_decisions() {
    let mut claude = Claude::new();
    let request = json!({"type":"control_request","request_id":"session","request":{"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"라면.txt","content":"국물"}}});
    claude.receive(&request).unwrap();
    let answer = claude
        .approval_scoped("session", ApprovalDecision::AllowSession)
        .unwrap();
    assert_eq!(
        answer["response"]["response"]["updatedInput"],
        request["request"]["input"]
    );
    assert_eq!(
        answer["response"]["response"]["updatedPermissions"],
        json!([{"type":"addRules","rules":[{"toolName":"Write"}],"behavior":"allow","destination":"session"}])
    );
    assert!(
        claude
            .approval_scoped("session", ApprovalDecision::AllowSession)
            .is_err()
    );
    for tool in [
        "item/commandExecution/requestApproval",
        "item/fileChange/requestApproval",
    ] {
        let mut codex = Codex::new(AgentSettings::default(), None);
        codex
            .receive(&json!({"id":0,"method":tool,"params":{}}))
            .unwrap();
        let answer = codex
            .approval_scoped("0", ApprovalDecision::AllowSession)
            .unwrap();
        assert_eq!(
            answer,
            json!({"id":0,"result":{"decision":"acceptForSession"}})
        );
        codex.receive(&json!({"id":"limited","method":tool,"params":{"availableDecisions":["accept","decline"]}})).unwrap();
        assert!(
            codex
                .approval_scoped("\"limited\"", ApprovalDecision::AllowSession)
                .is_err()
        );
        assert_eq!(
            codex
                .approval_scoped("\"limited\"", ApprovalDecision::Deny)
                .unwrap()["result"]["decision"],
            "decline"
        );
        codex
            .receive(
                &json!({"id":7,"method":tool,"params":{"availableDecisions":["accept","cancel"]}}),
            )
            .unwrap();
        assert_eq!(
            codex.approval_scoped("7", ApprovalDecision::Deny).unwrap()["result"]["decision"],
            "cancel"
        );
    }
}

/// 실제 HTTP 훅 대기와 대기열의 응답을 연결하고 중복 응답을 막는다.
#[tokio::test]
async fn queued_hook_decisions_and_stale_requests() {
    let root = crate::test_support::temp_dir("queued-hook-decisions");
    let conn = crate::db::open(&root.join("test.db")).unwrap();
    let agent = repository::save(
        &conn,
        "hook",
        &AgentConfig {
            kind: AgentKind::Claude,
            name: "훅".into(),
            command: vec![],
            settings: AgentSettings {
                cwd: root.display().to_string(),
                claude_hook: true,
                ..Default::default()
            },
        },
        true,
    )
    .unwrap();
    let (session, _) = repository::session(&conn, &agent).unwrap();
    repository::record(
        &conn,
        &AgentEvent {
            agent_id: agent.id.clone(),
            session_id: session,
            at_ms: 1,
            body: AgentEventBody::Session {
                external_id: "external".into(),
            },
        },
    )
    .unwrap();
    let (shutdown, rx) = watch::channel(false);
    let manager = Arc::new(Manager::new(
        Arc::new(std::sync::Mutex::new(conn)),
        root,
        rx,
    ));
    let (tx, _controls) = mpsc::channel(4);
    manager.running.lock().await.insert(
        agent.id.clone(),
        Running {
            tx,
            busy: Arc::new(AtomicBool::new(true)),
            task: tokio::spawn(async {}),
        },
    );
    for decision in [
        ApprovalDecision::Allow,
        ApprovalDecision::Deny,
        ApprovalDecision::AllowSession,
    ] {
        let mut events = manager.events.subscribe();
        let service = manager.clone();
        let hook = tokio::spawn(async move {
            service.permission_hook("hook".into(), json!({"hook_event_name":"PermissionRequest","session_id":"external","tool_name":"Write","tool_input":{"file_path":"test.txt","content":"라면"}})).await.unwrap()
        });
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if matches!(
                    events.recv().await.unwrap(),
                    DaemonEvent::AgentEvent {
                        event: AgentEvent {
                            body: AgentEventBody::Approval { .. },
                            ..
                        },
                        ..
                    }
                ) {
                    break;
                }
            }
        })
        .await
        .unwrap();
        let ResponseBody::Approvals { approvals } =
            manager.request(Request::PendingApprovals).await.unwrap()
        else {
            panic!("승인 목록 누락")
        };
        assert_eq!(approvals.len(), 1);
        let approval_id = approvals[0].id;
        manager
            .request(Request::ResolveQueuedApproval {
                approval_id,
                decision,
            })
            .await
            .unwrap();
        let response = hook.await.unwrap();
        assert_eq!(
            response["hookSpecificOutput"]["decision"]["behavior"],
            if decision.allowed() { "allow" } else { "deny" }
        );
        assert_eq!(
            response["hookSpecificOutput"]["decision"]["updatedPermissions"].is_array(),
            decision == ApprovalDecision::AllowSession
        );
        assert!(
            manager
                .request(Request::ResolveQueuedApproval {
                    approval_id,
                    decision
                })
                .await
                .is_err()
        );
    }
    shutdown.send(true).unwrap();
}

/// Claude의 도구·승인·세션·한도·토큰 사용량이 보존되는지 확인한다
#[test]
fn claude_real_output_and_permissions() {
    let mut a = Claude::new();
    let mut events = vec![];
    let mut approval = None;
    for v in fixture(include_str!("../../tests/fixtures/claude.jsonl")) {
        let (mut items, _) = a.receive(&v).unwrap();
        if let Some(id) = v["request_id"].as_str() {
            let response = a.approval(id, true).unwrap();
            assert_eq!(
                response["response"]["response"]["updatedInput"],
                v["request"]["input"]
            );
            assert!(a.approval(id, false).is_err());
            approval = Some(response);
        }
        events.append(&mut items);
    }
    assert!(approval.is_some());
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, AgentEventBody::Session { .. }))
            .count(),
        1
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e,AgentEventBody::Tool{name,..} if name=="Write"))
    );
    assert!(events.iter().any(|e|matches!(e,AgentEventBody::Usage{windows} if windows.len()==2 && windows[0].used_percent==1. && windows[0].resets_at_ms==Some(1795669800000))));
    assert!(events.iter().any(|e|matches!(e,AgentEventBody::TurnCompleted{failed:false,usage_json} if usage_json.contains("input_tokens"))));
    a.receive(&json!({"type":"control_request","request_id":"deny","request":{"subtype":"can_use_tool","input":{}}})).unwrap();
    assert_eq!(
        a.approval("deny", false).unwrap()["response"]["response"]["behavior"],
        "deny"
    );
}

/// app-server의 초기화·재개·사용량·승인 id 0·턴 중단을 확인한다
#[test]
fn codex_real_output_and_handshake() {
    let mut a = Codex::new(AgentSettings::default(), Some("saved-thread".into()));
    assert_eq!(a.initialize()[0]["method"], "initialize");
    assert!(a.message("queued").unwrap().is_empty());
    let (_, send) = a.receive(&json!({"id":1,"result":{}})).unwrap();
    assert_eq!(send[0]["method"], "initialized");
    assert_eq!(send[1]["method"], "thread/resume");
    assert_eq!(send[1]["params"]["threadId"], "saved-thread");
    let values = fixture(include_str!("../../tests/fixtures/codex.jsonl"));
    let mut events = vec![];
    for mut v in values {
        if v["result"].get("thread").is_some() {
            v["id"] = send[1]["id"].clone();
        }
        if v["result"].get("rateLimits").is_some() {
            v["id"] = send[2]["id"].clone();
        }
        let (mut items, follow) = a.receive(&v).unwrap();
        if v["result"].get("thread").is_some() {
            assert_eq!(follow[0]["method"], "turn/start");
            assert_eq!(follow[0]["params"]["input"][0]["text"], "queued");
        }
        if v["method"] == "item/commandExecution/requestApproval" {
            let response = a.approval(&v["id"].to_string(), false).unwrap();
            assert_eq!(response["id"], 0);
            assert_eq!(response["result"]["decision"], "decline");
        }
        events.append(&mut items);
    }
    assert!(events.iter().any(|e|matches!(e,AgentEventBody::Usage{windows} if windows.len()==1 && windows[0].window_minutes==Some(10080))));
    assert!(
        events.iter().any(
            |e| matches!(e,AgentEventBody::Tool{detail,..} if detail.contains("원문 복원 불가"))
        )
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEventBody::TurnCompleted { failed: false, .. }))
    );
    a.receive(&json!({"method":"turn/started","params":{"turn":{"id":"t"}}}))
        .unwrap();
    assert_eq!(a.interrupt().unwrap()["params"]["turnId"], "t");
    let (_, reply) = a
        .receive(&json!({"id":99,"method":"tool/requestUserInput","params":{}}))
        .unwrap();
    assert_eq!(reply[0]["error"]["code"], -32601);
}

/// exec 대안에서도 스레드와 최종 메시지를 복원한다
#[test]
fn codex_exec_real_output() {
    let mut a = CodexExec;
    let mut events = vec![];
    for v in fixture(include_str!("../../tests/fixtures/codex-exec.jsonl")) {
        events.extend(a.receive(&v).unwrap().0);
    }
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEventBody::Session { .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEventBody::TurnCompleted { .. }))
    );
    assert!(a.approval("0", true).is_err());
}

/// 승인·사용량이 세션과 함께 저장되고 폴더 변경 시 다른 세션을 만드는지 확인한다
#[test]
fn persistence_resume_usage_and_approval() {
    let root = crate::test_support::temp_dir("agent-persistence");
    let conn = crate::db::open(&root.join("test.db")).unwrap();
    let config = AgentConfig {
        kind: AgentKind::Claude,
        name: "test".into(),
        command: vec![],
        settings: AgentSettings {
            cwd: root.display().to_string(),
            ..Default::default()
        },
    };
    let mut agent = repository::save(&conn, "agent", &config, true).unwrap();
    let (session, _) = repository::session(&conn, &agent).unwrap();
    for body in [
        AgentEventBody::Session {
            external_id: "cli-session".into(),
        },
        AgentEventBody::Approval {
            request_id: "r".into(),
            tool: "Write".into(),
            input_json: "{}".into(),
        },
        AgentEventBody::Usage {
            windows: vec![UsageWindow {
                label: "weekly".into(),
                window_minutes: Some(10080),
                used_percent: 15.,
                resets_at_ms: Some(100000),
                source: "test".into(),
            }],
        },
    ] {
        repository::record(
            &conn,
            &AgentEvent {
                agent_id: "agent".into(),
                session_id: session.clone(),
                at_ms: 10,
                body,
            },
        )
        .unwrap();
    }
    assert_eq!(
        repository::session(&conn, &agent).unwrap().1.as_deref(),
        Some("cli-session")
    );
    assert_eq!(
        conn.query_row("SELECT status FROM sessions", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "waiting"
    );
    repository::record(
        &conn,
        &AgentEvent {
            agent_id: "agent".into(),
            session_id: session.clone(),
            at_ms: 20,
            body: AgentEventBody::State {
                status: "stopped".into(),
            },
        },
    )
    .unwrap();
    assert_eq!(
        conn.query_row("SELECT resolved_at FROM notifications", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        20
    );
    let (events, usage) = repository::history(&conn, "agent").unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(usage[0].used_percent, 15.);
    conn.execute(
        "UPDATE sessions SET status='running' WHERE id=?1",
        [&session],
    )
    .unwrap();
    repository::recover(&conn).unwrap();
    assert!(
        matches!(&repository::history(&conn,"agent").unwrap().0.last().unwrap().body,AgentEventBody::State{status} if status=="stopped")
    );
    agent.config.settings.cwd.push_str("/other");
    assert_ne!(repository::session(&conn, &agent).unwrap().0, session);
    conn.execute("DELETE FROM agents WHERE id='agent'", [])
        .unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM agent_events", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

/// 임의 세션 경로·빈 지시·잘못된 명령 템플릿·SVG 아이콘을 거부한다
#[test]
fn config_and_icon_boundaries() {
    let mut config = AgentConfig {
        kind: AgentKind::Custom,
        name: "custom".into(),
        command: vec!["tool.exe".into(), "{prompt}".into()],
        settings: AgentSettings::default(),
    };
    assert!(validate(&mut config).is_err());
    config.settings.cwd = crate::test_support::temp_dir("config-boundary")
        .display()
        .to_string();
    assert!(validate(&mut config).is_ok());
    config.command[0] = "tool.cmd".into();
    assert!(validate(&mut config).is_err());
    assert!(repository::icon_format(b"<svg></svg>").is_none());
    assert!(repository::icon_format(&vec![0; 2 * 1024 * 1024 + 1]).is_none());
}

/// 일시정지 기록은 재시작 복구 후에도 남고 기존 승인과 외부 세션 id를 정리·보존한다.
#[test]
fn paused_history_survives_recovery_and_resolves_approvals() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    crate::db::migrate(&mut conn).unwrap();
    let root = crate::test_support::temp_dir("paused-recovery");
    let config = AgentConfig {
        kind: AgentKind::Claude,
        name: "paused".into(),
        command: vec![],
        settings: AgentSettings {
            cwd: root.display().to_string(),
            ..Default::default()
        },
    };
    let agent = repository::save(&conn, "paused", &config, true).unwrap();
    let (session, _) = repository::session(&conn, &agent).unwrap();
    for body in [
        AgentEventBody::Session {
            external_id: "external-id".into(),
        },
        AgentEventBody::Message {
            role: "user".into(),
            text: "original task".into(),
        },
        AgentEventBody::Approval {
            request_id: "approval".into(),
            tool: "Write".into(),
            input_json: "{}".into(),
        },
        AgentEventBody::Paused,
    ] {
        repository::record(
            &conn,
            &AgentEvent {
                agent_id: agent.id.clone(),
                session_id: session.clone(),
                at_ms: 100,
                body,
            },
        )
        .unwrap();
    }
    repository::recover(&conn).unwrap();
    assert_eq!(
        repository::paused_prompt(&conn, &agent.id)
            .unwrap()
            .as_deref(),
        Some("original task")
    );
    assert_eq!(
        repository::session(&conn, &agent).unwrap(),
        (session.clone(), Some("external-id".into()))
    );
    assert_eq!(
        conn.query_row("SELECT resolved_at FROM notifications", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        100
    );
    repository::record(
        &conn,
        &AgentEvent {
            agent_id: agent.id.clone(),
            session_id: session,
            at_ms: 200,
            body: AgentEventBody::State {
                status: "running".into(),
            },
        },
    )
    .unwrap();
    assert_eq!(repository::paused_prompt(&conn, &agent.id).unwrap(), None);
}

/// 모든 세션의 저장 순서·200건 제한·한글 잘림과 원본 보존을 확인한다.
#[test]
fn activity_history_is_bounded_ordered_and_preserves_original() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    crate::db::migrate(&mut conn).unwrap();
    let config = AgentConfig {
        kind: AgentKind::Claude,
        name: "activity".into(),
        command: vec![],
        settings: AgentSettings {
            cwd: crate::test_support::temp_dir("activity-history")
                .display()
                .to_string(),
            ..Default::default()
        },
    };
    let a = repository::save(&conn, "a", &config, true).unwrap();
    let b = repository::save(&conn, "b", &config, true).unwrap();
    let session_a = repository::session(&conn, &a).unwrap().0;
    let session_b = repository::session(&conn, &b).unwrap().0;
    let mut last_id = 0;
    for index in 0..210 {
        let agent = if index % 2 == 0 { &a } else { &b };
        let session = if index % 2 == 0 {
            &session_a
        } else {
            &session_b
        };
        last_id = repository::record(
            &conn,
            &AgentEvent {
                agent_id: agent.id.clone(),
                session_id: session.clone(),
                at_ms: 1000,
                body: AgentEventBody::Tool {
                    name: "Write".into(),
                    detail: "한글".repeat(5000),
                },
            },
        )
        .unwrap();
    }
    // 로그 대상이 아닌 본문을 뒤에 넣어도 최근 활동 순서는 유지돼야 한다.
    repository::record(
        &conn,
        &AgentEvent {
            agent_id: a.id.clone(),
            session_id: session_a,
            at_ms: 1000,
            body: AgentEventBody::Message {
                role: "assistant".into(),
                text: "본문".into(),
            },
        },
    )
    .unwrap();
    let entries = repository::activity(&conn).unwrap();
    assert_eq!(entries.len(), 200);
    assert_eq!(entries[0].id, last_id);
    assert!(entries.windows(2).all(|pair| pair[0].id > pair[1].id));
    assert!(entries.iter().all(|entry| entry.truncated));
    let AgentEventBody::Tool { detail, .. } = &entries[0].event.body else {
        panic!("도구 이벤트 누락")
    };
    assert!(detail.len() <= 8192);
    assert!(!detail.contains('\u{fffd}'));
    let raw: String = conn
        .query_row(
            "SELECT event_json FROM agent_events WHERE id=?1",
            [last_id],
            |r| r.get(0),
        )
        .unwrap();
    let raw: AgentEvent = serde_json::from_str(&raw).unwrap();
    assert!(
        matches!(raw.body, AgentEventBody::Tool { detail, .. } if detail == "한글".repeat(5000))
    );
    conn.execute("DELETE FROM agents WHERE id='b'", []).unwrap();
    assert!(
        repository::activity(&conn)
            .unwrap()
            .iter()
            .all(|entry| entry.event.agent_id == "a")
    );
}
