//! 연동 설정·세션·이벤트의 SQLite 저장. 파일 경로는 데몬이 정한 것만 저장한다.
use base64::{Engine, engine::general_purpose::STANDARD};
use monochrome_shared::*;
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::{Arc, Mutex};

pub type Database = Arc<Mutex<Connection>>;

/// `agent_row`가 읽는 열 순서. 목록·단건 조회가 같은 순서를 쓴다.
const AGENT_COLUMNS: &str = "id,kind,name,settings_json,command_template,icon_path";

/// 에이전트(?1)의 가장 최근 세션 id를 고르는 하위 질의.
const LATEST_SESSION: &str =
    "SELECT id FROM sessions WHERE agent_id=?1 ORDER BY started_at DESC,rowid DESC LIMIT 1";

/// SQLite 작업을 런타임을 막지 않는 스레드에서 직렬 실행한다
pub async fn access<T, F>(db: &Database, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
{
    let db = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db
            .lock()
            .map_err(|_| "데이터베이스 잠금 실패".to_string())?;
        work(&conn).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 설정을 역직렬화하고 저장된 아이콘을 화면용 데이터로 읽는다
fn agent_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Agent> {
    let kind: String = row.get(1)?;
    let settings: String = row.get(3)?;
    let command: Option<String> = row.get(4)?;
    let icon_path: Option<String> = row.get(5)?;
    let settings: AgentSettings = serde_json::from_str(&settings).map_err(json_error)?;
    // settings를 Agent로 옮기기 전에 프로젝트 설정 폴더 유무를 확인한다.
    let project_settings = std::path::Path::new(&settings.cwd).join(".claude").exists();
    let icon = icon_path.and_then(|p| {
        let bytes = std::fs::read(p).ok()?;
        let mime = icon_format(&bytes)?;
        Some(format!("data:{mime};base64,{}", STANDARD.encode(bytes)))
    });
    Ok(Agent {
        id: row.get(0)?,
        config: AgentConfig {
            kind: AgentKind::parse(&kind).ok_or(rusqlite::Error::InvalidQuery)?,
            name: row.get(2)?,
            settings,
            command: command
                .map(|s| serde_json::from_str(&s).map_err(json_error))
                .transpose()?
                .unwrap_or_default(),
        },
        icon,
        project_settings,
    })
}

/// JSON 오류를 데이터베이스 변환 오류로 바꾼다
fn json_error(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

/// 등록된 연결을 이름 순서로 읽는다
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<Agent>> {
    conn.prepare(&format!(
        "SELECT {AGENT_COLUMNS} FROM agents WHERE enabled=1 ORDER BY name,id"
    ))?
    .query_map([], agent_row)?
    .collect()
}

/// 식별자로 연결 한 개를 찾는다
pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Agent> {
    conn.query_row(
        &format!("SELECT {AGENT_COLUMNS} FROM agents WHERE id=?1"),
        [id],
        agent_row,
    )
}

/// 새 연결을 등록하거나 기존 연결을 같은 종류로 갱신한다
pub fn save(
    conn: &Connection,
    id: &str,
    config: &AgentConfig,
    create: bool,
) -> rusqlite::Result<Agent> {
    let settings = serde_json::to_string(&config.settings).map_err(json_error)?;
    let command = serde_json::to_string(&config.command).map_err(json_error)?;
    if create {
        conn.execute("INSERT INTO agents(id,kind,name,settings_json,command_template,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)",
            params![id,config.kind.as_str(),config.name,settings,command,crate::now_ms()])?;
    } else {
        let old = get(conn, id)?;
        if old.config.kind != config.kind {
            return Err(rusqlite::Error::InvalidQuery);
        }
        conn.execute("UPDATE agents SET name=?2,settings_json=?3,command_template=?4,updated_at=?5 WHERE id=?1",
            params![id,config.name,settings,command,crate::now_ms()])?;
    }
    get(conn, id)
}

/// 마지막 세션을 읽고, 작업 폴더가 바뀌었거나 기록이 없으면 새로 만든다
pub fn session(conn: &Connection, agent: &Agent) -> rusqlite::Result<(String, Option<String>)> {
    let prior = conn
        .query_row(
            "SELECT id,external_session_id,cwd FROM sessions WHERE agent_id=?1 \
             ORDER BY started_at DESC,rowid DESC LIMIT 1",
            [&agent.id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()?;
    if let Some((id, external, cwd)) = prior
        && cwd.as_deref() == Some(&agent.config.settings.cwd)
    {
        return Ok((id, external));
    }
    let id = crate::server::new_token().map_err(|_| rusqlite::Error::InvalidQuery)?;
    conn.execute(
        "INSERT INTO sessions(id,agent_id,status,cwd,started_at) VALUES(?1,?2,'starting',?3,?4)",
        params![id, agent.id, agent.config.settings.cwd, crate::now_ms()],
    )?;
    Ok((id, None))
}

/// 이벤트와 상태·사용량·승인 알림을 한 트랜잭션으로 저장한다
pub fn record(conn: &Connection, event: &AgentEvent) -> rusqlite::Result<i64> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO agent_events(session_id,event_json) VALUES(?1,?2)",
        params![
            event.session_id,
            serde_json::to_string(event).map_err(json_error)?
        ],
    )?;
    let record_id = tx.last_insert_rowid();
    match &event.body {
        AgentEventBody::Session { external_id } => {
            tx.execute(
                "UPDATE sessions SET external_session_id=?2 WHERE id=?1",
                params![event.session_id, external_id],
            )?;
        }
        AgentEventBody::State { status } => {
            tx.execute("UPDATE sessions SET status=?2,ended_at=CASE WHEN ?2 IN ('stopped','failed') THEN ?3 ELSE NULL END WHERE id=?1",params![event.session_id,status,event.at_ms])?;
        }
        AgentEventBody::Paused => {
            // sessions.status는 프로세스 상태다. 재개 의도는 Paused 이벤트로 별도 보존한다.
            tx.execute(
                "UPDATE sessions SET status='stopped',ended_at=?2 WHERE id=?1",
                params![event.session_id, event.at_ms],
            )?;
        }
        AgentEventBody::Approval {
            request_id,
            tool,
            input_json,
        } => {
            tx.execute(
                "UPDATE sessions SET status='waiting' WHERE id=?1",
                [&event.session_id],
            )?;
            tx.execute("INSERT INTO notifications(kind,agent_id,session_id,title,body,payload_json,created_at) VALUES('approval',?1,?2,?3,?4,?5,?6)",
                params![event.agent_id,event.session_id,tool,input_json,serde_json::json!({"request_id":request_id}).to_string(),event.at_ms])?;
        }
        AgentEventBody::ApprovalResolved { request_id, .. } => {
            tx.execute("UPDATE notifications SET resolved_at=?3 WHERE session_id=?1 AND json_extract(payload_json,'$.request_id')=?2 AND resolved_at IS NULL",params![event.session_id,request_id,event.at_ms])?;
            tx.execute(
                "UPDATE sessions SET status=CASE WHEN EXISTS(SELECT 1 FROM notifications WHERE session_id=?1 AND kind='approval' AND resolved_at IS NULL) THEN 'waiting' ELSE 'running' END WHERE id=?1",
                [&event.session_id],
            )?;
        }
        AgentEventBody::Usage { windows } => {
            for w in windows {
                tx.execute("INSERT INTO usage_snapshots(agent_id,window_label,window_minutes,used_percent,resets_at,source,captured_at) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![event.agent_id,w.label,w.window_minutes,w.used_percent,w.resets_at_ms,w.source,event.at_ms])?;
            }
        }
        AgentEventBody::TurnCompleted { failed, .. } => {
            tx.execute(
                "UPDATE sessions SET status=?2 WHERE id=?1",
                params![event.session_id, if *failed { "failed" } else { "idle" }],
            )?;
        }
        _ => {}
    }
    // 턴이 끝나거나 실행이 멈추면 남은 승인 요청에는 더 응답할 수 없으므로 함께 닫는다.
    let turn_ended = match &event.body {
        AgentEventBody::State { status } => status == "stopped" || status == "failed",
        AgentEventBody::TurnCompleted { .. } | AgentEventBody::Paused => true,
        _ => false,
    };
    if turn_ended {
        tx.execute(
            "UPDATE notifications SET resolved_at=?2 \
             WHERE session_id=?1 AND kind='approval' AND resolved_at IS NULL",
            params![event.session_id, event.at_ms],
        )?;
    }
    crate::tasks::record(&tx, &event.session_id, event.at_ms, &event.body)?;
    tx.commit()?;
    Ok(record_id)
}

/// 활동에 해당하는 이벤트만 표시 크기를 제한해 반환한다. 원본 DB 기록은 유지한다.
pub fn activity_entry(id: i64, mut event: AgentEvent) -> Option<ActivityEntry> {
    let mut truncated = false;
    match &mut event.body {
        AgentEventBody::Tool { name, detail } => {
            truncated |= limit_activity_text(name, 256);
            truncated |= limit_activity_text(detail, 8192);
        }
        AgentEventBody::Approval {
            tool, input_json, ..
        } => {
            truncated |= limit_activity_text(tool, 256);
            truncated |= limit_activity_text(input_json, 8192);
        }
        AgentEventBody::Error { message } => truncated |= limit_activity_text(message, 8192),
        AgentEventBody::TurnCompleted { usage_json, .. } => {
            truncated |= limit_activity_text(usage_json, 8192)
        }
        AgentEventBody::State { .. }
        | AgentEventBody::Paused
        | AgentEventBody::ApprovalResolved { .. } => {}
        _ => return None,
    }
    Some(ActivityEntry {
        id,
        event,
        truncated,
    })
}

/// UTF-8 문자의 중간을 자르지 않고 활동 표시 문자열의 바이트 수를 제한한다.
fn limit_activity_text(text: &mut String, limit: usize) -> bool {
    if text.len() <= limit {
        return false;
    }
    let mut boundary = limit;
    while !text.is_char_boundary(boundary) {
        boundary -= 1;
    }
    text.truncate(boundary);
    true
}

/// 에이전트의 모든 세션에서 최근 활동 200건을 저장 순서로 읽는다.
pub fn activity(conn: &Connection) -> rusqlite::Result<Vec<ActivityEntry>> {
    conn.prepare("SELECT id,event_json FROM agent_events WHERE json_extract(event_json,'$.body.type') IN ('tool','approval','approval_resolved','error','state','paused','turn_completed') ORDER BY id DESC LIMIT 200")?
        .query_map([], |row| {
            let event: String = row.get(1)?;
            let event = serde_json::from_str(&event).map_err(json_error)?;
            activity_entry(row.get(0)?, event).ok_or(rusqlite::Error::InvalidQuery)
        })?.collect()
}

/// 마지막 세션이 일시정지 중일 때만 재개할 사용자 지시를 돌려준다.
pub fn paused_prompt(conn: &Connection, id: &str) -> rusqlite::Result<Option<String>> {
    let events = session_events(conn, id)?;
    let mut paused = false;
    let mut prompt = None;
    for event in events {
        match event.body {
            AgentEventBody::Paused => paused = true,
            AgentEventBody::State { .. } | AgentEventBody::TurnCompleted { .. } => paused = false,
            AgentEventBody::Message { role, text } if role == "user" => {
                prompt = Some(text);
                paused = false;
            }
            _ => {}
        }
    }
    Ok(if paused { prompt } else { None })
}

/// 비정상 종료된 실행을 이벤트와 상태 모두에서 중단으로 복구한다
pub fn recover(conn: &Connection) -> rusqlite::Result<()> {
    let rows = conn
        .prepare(
            "SELECT id,agent_id FROM sessions WHERE status IN ('starting','running','waiting')",
        )?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (session_id, agent_id) in rows {
        record(
            conn,
            &AgentEvent {
                agent_id,
                session_id,
                at_ms: crate::now_ms(),
                body: AgentEventBody::State {
                    status: "stopped".into(),
                },
            },
        )?;
    }
    // 예약 후 프로세스 시작 전에 중단된 경우 세션이 idle이어도 실행 예약을 해제한다.
    crate::tasks::release_all_running(conn)
}

/// 자동 감지한 CLI 버전과 경로를 호환성 확인용 설정 기록으로 보존한다
pub fn detections(conn: &Connection, results: &[Detection]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for d in results {
        tx.execute("INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3) ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
        params![format!("cli_detection/{}",d.kind.as_str()),serde_json::to_string(d).map_err(json_error)?,crate::now_ms()])?;
    }
    tx.commit()
}

/// 마지막 세션 이벤트와 한도 창별 최신 사용량을 읽는다
pub fn history(
    conn: &Connection,
    id: &str,
) -> rusqlite::Result<(Vec<AgentEvent>, Vec<UsageWindow>)> {
    let events = session_events(conn, id)?;
    // 한도 창(이름·출처)마다 가장 마지막에 수집한 값만 고른다.
    let usage = conn
        .prepare(
            "SELECT window_label,window_minutes,used_percent,resets_at,source \
             FROM usage_snapshots WHERE agent_id=?1 AND id IN \
             (SELECT MAX(id) FROM usage_snapshots WHERE agent_id=?1 GROUP BY window_label,source) \
             ORDER BY id",
        )?
        .query_map([id], |r| {
            Ok(UsageWindow {
                label: r.get(0)?,
                window_minutes: r.get(1)?,
                used_percent: r.get(2)?,
                resets_at_ms: r.get(3)?,
                source: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok((events, usage))
}

/// 없는 에이전트는 오류로 알리고, 마지막 세션의 이벤트 전체를 저장 순서로 읽는다.
/// 사용량이 필요 없는 호출(일시정지 지시·첨부 조회)이 한도 질의를 건너뛰게 한다.
fn session_events(conn: &Connection, id: &str) -> rusqlite::Result<Vec<AgentEvent>> {
    get(conn, id)?;
    conn.prepare(&format!(
        "SELECT event_json FROM agent_events WHERE session_id=({LATEST_SESSION}) ORDER BY id"
    ))?
    .query_map([id], |r| {
        let text: String = r.get(0)?;
        serde_json::from_str(&text).map_err(json_error)
    })?
    .collect()
}

/// 마지막 세션의 최근 200건만 저장 순서대로 반환한다.
pub fn terminal_history(conn: &Connection, id: &str) -> rusqlite::Result<Vec<TerminalEntry>> {
    get(conn, id)?;
    // 최신 200건을 고르기 위해 역순으로 읽은 뒤 표시 순서로 되돌린다.
    let mut entries = conn
        .prepare(&format!(
            "SELECT id,event_json FROM agent_events WHERE session_id=({LATEST_SESSION}) \
             ORDER BY id DESC LIMIT 200"
        ))?
        .query_map([id], |row| {
            let text: String = row.get(1)?;
            Ok(TerminalEntry {
                id: row.get(0)?,
                event: serde_json::from_str(&text).map_err(json_error)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    entries.reverse();
    Ok(entries)
}

/// 마지막 사용자 메시지 뒤에 기록한 첨부를 읽어 일시정지 재개에 사용한다.
pub fn last_images(conn: &Connection, id: &str) -> rusqlite::Result<Vec<StoredImage>> {
    let events = session_events(conn, id)?;
    let mut images = vec![];
    for event in events {
        match event.body {
            AgentEventBody::Message { role, .. } if role == "user" => images.clear(),
            AgentEventBody::Attachments { images: incoming } => images = incoming,
            _ => {}
        }
    }
    Ok(images)
}

/// 연결 삭제 전에 해당 에이전트의 모든 세션에서 참조한 첨부를 모은다.
pub fn image_refs(conn: &Connection, id: &str) -> rusqlite::Result<Vec<StoredImage>> {
    let events = conn.prepare("SELECT e.event_json FROM agent_events e JOIN sessions s ON s.id=e.session_id WHERE s.agent_id=?1 AND json_extract(e.event_json,'$.body.type')='attachments'")?
        .query_map([id], |row| { let text: String = row.get(0)?; serde_json::from_str::<AgentEvent>(&text).map_err(json_error) })?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(events
        .into_iter()
        .flat_map(|event| match event.body {
            AgentEventBody::Attachments { images } => images,
            _ => vec![],
        })
        .collect())
}

/// 표시 이력이 잘려도 DB의 실제 세션 상태와 일시정지 의도를 유지한다.
pub fn terminal_status(conn: &Connection, id: &str) -> rusqlite::Result<String> {
    let row = conn
        .query_row(
            "SELECT id,status FROM sessions WHERE agent_id=?1 \
             ORDER BY started_at DESC,rowid DESC LIMIT 1",
            [id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    let Some((session, status)) = row else {
        return Ok("idle".into());
    };
    let last: Option<String> = conn
        .query_row(
            "SELECT json_extract(event_json,'$.body.type') FROM agent_events \
             WHERE session_id=?1 ORDER BY id DESC LIMIT 1",
            [&session],
            |row| row.get(0),
        )
        .optional()?;
    Ok(
        if status == "stopped" && last.as_deref() == Some("paused") {
            "paused".into()
        } else {
            status
        },
    )
}

/// 허용한 래스터 이미지만 서명과 크기로 구별한다 (SVG는 받지 않는다)
pub fn icon_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() > 2 * 1024 * 1024 {
        return None;
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else {
        None
    }
}
