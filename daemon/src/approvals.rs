//! 승인 알림 조회와 CLI별 반복 승인 범위. 영구 사용자 설정은 변경하지 않는다.
use crate::repository;
use monochrome_shared::*;
use rusqlite::{Connection, params};
use serde_json::Value;
use std::collections::HashMap;

/// 현재 설정과 요청이 지원하는 세션 승인 범위만 화면에 제공한다.
pub fn session_scope(agent: &Agent, tool: &str, input: &str) -> Option<String> {
    if agent.config.settings.permission == PermissionMode::ReadOnly {
        return None;
    }
    match agent.config.kind {
        AgentKind::Claude if !tool.is_empty() => Some(format!(
            "현재 Claude 실행 세션에서 {tool} 도구의 모든 호출. 일시정지·프로세스 재시작 후에는 다시 확인합니다."
        )),
        AgentKind::Codex if !agent.config.settings.codex_exec => {
            let value: Value = serde_json::from_str(input).ok()?;
            // CLI가 선택지를 명시했는데 세션 승인이 없으면 반복 승인을 노출하지 않는다.
            if crate::agents::protocol::codex_offers(&value, "acceptForSession") == Some(false) {
                return None;
            }
            match tool {
                "item/commandExecution/requestApproval" => Some("현재 Codex 세션에서 CLI가 정한 같은 명령의 승인 범위. 샌드박스 설정은 유지됩니다.".into()),
                "item/fileChange/requestApproval" => Some("현재 Codex 세션에서 CLI가 정한 파일 변경 승인 범위. 샌드박스 설정은 유지됩니다.".into()),
                _ => None,
            }
        }
        _ => None,
    }
}

/// 종료·일시정지·이미 응답한 요청을 제외하고 모든 에이전트의 승인 목록을 읽는다.
pub fn pending(conn: &Connection) -> rusqlite::Result<Vec<PendingApproval>> {
    let mut approvals = conn
        .prepare(
            "SELECT n.id,n.agent_id,n.session_id,json_extract(n.payload_json,'$.request_id'),\
             n.title,n.body,n.created_at \
             FROM notifications n JOIN sessions s ON s.id=n.session_id \
             WHERE n.kind='approval' AND n.resolved_at IS NULL AND s.status='waiting' \
             ORDER BY n.id",
        )?
        .query_map([], |row| {
            Ok(PendingApproval {
                id: row.get(0)?,
                agent_id: row.get(1)?,
                session_id: row.get(2)?,
                request_id: row.get(3)?,
                tool: row.get(4)?,
                input_json: row.get(5)?,
                created_at_ms: row.get(6)?,
                session_scope: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // 에이전트 조회는 아이콘 파일까지 읽으므로, 같은 에이전트의 요청이 여러 건이어도 한 번만 읽는다.
    let mut agents: HashMap<String, Agent> = HashMap::new();
    for approval in &mut approvals {
        if !agents.contains_key(&approval.agent_id) {
            let agent = repository::get(conn, &approval.agent_id)?;
            agents.insert(approval.agent_id.clone(), agent);
        }
        let agent = &agents[&approval.agent_id];
        approval.session_scope = session_scope(agent, &approval.tool, &approval.input_json);
    }
    Ok(approvals)
}

/// 전송 직전에도 알림의 미처리 상태를 확인해 요청 id 재사용을 막는다.
pub fn get(conn: &Connection, id: i64) -> rusqlite::Result<PendingApproval> {
    pending(conn)?
        .into_iter()
        .find(|item| item.id == id)
        .ok_or(rusqlite::Error::QueryReturnedNoRows)
}

/// 세션 승인 선택도 감사용 알림에 기록한다.
pub fn remember_decision(
    conn: &Connection,
    id: i64,
    decision: ApprovalDecision,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE notifications SET payload_json=json_set(payload_json,'$.decision',?2) WHERE id=?1",
        params![
            id,
            serde_json::to_value(decision).unwrap().as_str().unwrap()
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 에이전트별 독립 세션을 가진 메모리 DB를 만든다.
    fn setup() -> (Connection, Agent, String, Agent, String) {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let config = AgentConfig {
            kind: AgentKind::Claude,
            name: "승인 검증".into(),
            settings: AgentSettings::default(),
            command: vec![],
        };
        let a = repository::save(&conn, "a", &config, true).unwrap();
        let b = repository::save(&conn, "b", &config, true).unwrap();
        let sa = repository::session(&conn, &a).unwrap().0;
        let sb = repository::session(&conn, &b).unwrap().0;
        (conn, a, sa, b, sb)
    }

    /// 테스트 이벤트를 실제 트랜잭션 경로에 저장한다.
    fn record(conn: &Connection, agent: &Agent, session: &str, body: AgentEventBody) {
        repository::record(
            conn,
            &AgentEvent {
                agent_id: agent.id.clone(),
                session_id: session.into(),
                at_ms: 1,
                body,
            },
        )
        .unwrap();
    }

    /// 별도 에이전트의 같은 요청 번호·여러 미처리 요청·오래된 알림을 구별한다.
    #[test]
    fn queue_identity_and_lifecycle() {
        let (conn, a, sa, b, sb) = setup();
        for (agent, session, request_id) in [(&a, &sa, "0"), (&b, &sb, "0"), (&a, &sa, "1")] {
            record(
                &conn,
                agent,
                session,
                AgentEventBody::Approval {
                    request_id: request_id.into(),
                    tool: "Write".into(),
                    input_json: "{\"content\":\"라면\"}".into(),
                },
            );
        }
        let original = pending(&conn).unwrap();
        assert_eq!(original.len(), 3);
        assert!(original.windows(2).all(|pair| pair[0].id < pair[1].id));
        record(
            &conn,
            &a,
            &sa,
            AgentEventBody::ApprovalResolved {
                request_id: "0".into(),
                allow: true,
            },
        );
        assert_eq!(pending(&conn).unwrap().len(), 2);
        assert!(get(&conn, original[0].id).is_err());
        let state: String = conn
            .query_row("SELECT status FROM sessions WHERE id=?1", [&sa], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(state, "waiting");
        record(&conn, &a, &sa, AgentEventBody::Paused);
        assert_eq!(pending(&conn).unwrap()[0].agent_id, "b");
        repository::recover(&conn).unwrap();
        assert!(pending(&conn).unwrap().is_empty());
        record(
            &conn,
            &a,
            &sa,
            AgentEventBody::Approval {
                request_id: "0".into(),
                tool: "Write".into(),
                input_json: "{}".into(),
            },
        );
        let replacement = pending(&conn).unwrap().remove(0);
        assert_ne!(replacement.id, original[0].id);
        assert!(get(&conn, original[0].id).is_err());
        remember_decision(&conn, replacement.id, ApprovalDecision::AllowSession).unwrap();
        let decision: String = conn
            .query_row(
                "SELECT json_extract(payload_json,'$.decision') FROM notifications WHERE id=?1",
                [replacement.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(decision, "allow_session");
        record(
            &conn,
            &a,
            &sa,
            AgentEventBody::TurnCompleted {
                failed: false,
                usage_json: "null".into(),
            },
        );
        assert!(pending(&conn).unwrap().is_empty());
    }

    /// 읽기 전용·단순 exec·제공되지 않은 CLI 결정에는 반복 승인을 노출하지 않는다.
    #[test]
    fn scope_respects_runtime_capabilities() {
        let (_, mut agent, _, _, _) = setup();
        assert!(
            session_scope(&agent, "Write", "{}")
                .unwrap()
                .contains("Write")
        );
        agent.config.settings.permission = PermissionMode::ReadOnly;
        assert!(session_scope(&agent, "Write", "{}").is_none());
        agent.config.settings.permission = PermissionMode::Manual;
        agent.config.kind = AgentKind::Codex;
        let tool = "item/commandExecution/requestApproval";
        assert!(session_scope(&agent, tool, "{}").is_some());
        assert!(
            session_scope(
                &agent,
                tool,
                r#"{"availableDecisions":["accept","decline"]}"#
            )
            .is_none()
        );
        assert!(
            session_scope(
                &agent,
                tool,
                r#"{"availableDecisions":["acceptForSession"]}"#
            )
            .is_some()
        );
        agent.config.settings.codex_exec = true;
        assert!(session_scope(&agent, tool, "{}").is_none());
    }
}
