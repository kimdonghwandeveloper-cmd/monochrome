//! 작업 보드 저장. 보드 단계와 실제 실행을 구분하고 버전으로 수정 충돌을 막는다.
use monochrome_shared::{AgentEventBody, Task, TaskExecution, TaskInput, TaskStatus};
use rusqlite::{Connection, params};

/// 입력·상태 충돌을 화면에서 읽을 수 있는 데이터베이스 오류로 바꾼다.
fn invalid(message: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(message.into())
}

/// 저장된 enum 문자열을 Rust 타입으로 읽는다.
fn decode<T: serde::de::DeserializeOwned>(text: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(text))
        .map_err(|_| invalid("알 수 없는 작업 상태입니다"))
}

/// 보드 단계를 SQLite 문자열로 바꾼다.
fn status_text(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Queued => "queued",
        TaskStatus::InProgress => "in_progress",
        TaskStatus::Review => "review",
        TaskStatus::Done => "done",
    }
}

/// 작업 행을 공통 통신 타입으로 변환한다.
fn row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get(0)?,
        input: TaskInput {
            title: row.get(1)?,
            description: row.get(2)?,
            status: decode(row.get(3)?)?,
            assigned_agent_id: row.get(4)?,
        },
        session_id: row.get(5)?,
        execution: decode(row.get(6)?)?,
        revision: row.get(7)?,
        created_at_ms: row.get(8)?,
        updated_at_ms: row.get(9)?,
    })
}

const COLUMNS: &str = "id,title,description,status,assigned_agent_id,session_id,execution_state,revision,created_at,updated_at";

/// 작업을 최신 생성 순서로 읽는다.
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<Task>> {
    conn.prepare(&format!(
        "SELECT {COLUMNS} FROM tasks ORDER BY created_at DESC,id"
    ))?
    .query_map([], row)?
    .collect()
}

/// 식별자로 작업 한 개를 읽는다.
pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Task> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM tasks WHERE id=?1"),
        [id],
        row,
    )
}

/// 제목·본문·담당 에이전트를 검증하며 제목 양쪽 공백을 제거한다.
fn validate(conn: &Connection, input: &mut TaskInput) -> rusqlite::Result<()> {
    input.title = input.title.trim().into();
    if input.title.is_empty() || input.title.chars().count() > 200 {
        return Err(invalid("제목은 1~200자로 입력하세요"));
    }
    if input.description.len() > 64 * 1024 {
        return Err(invalid("작업 설명은 64 KiB 이하여야 합니다"));
    }
    if let Some(id) = &input.assigned_agent_id
        && !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM agents WHERE id=?1 AND enabled=1)",
            [id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(invalid("연결된 담당 에이전트를 선택하세요"));
    }
    Ok(())
}

/// 작업 버전이 최신이며 실행·일시정지 중이 아닌지 검사한다.
fn editable(task: &Task, revision: u32) -> rusqlite::Result<()> {
    if task.revision != revision {
        return Err(invalid(
            "다른 변경이 반영됐습니다. 최신 작업을 확인한 뒤 다시 시도하세요",
        ));
    }
    if task.execution != TaskExecution::Idle {
        return Err(invalid(
            "실행 중이거나 일시정지한 작업은 먼저 에이전트에서 중지하세요",
        ));
    }
    Ok(())
}

/// 검증한 작업을 생성한다. 보드 등록만으로 에이전트를 실행하지 않는다.
pub fn create(conn: &Connection, id: &str, mut input: TaskInput) -> rusqlite::Result<Task> {
    validate(conn, &mut input)?;
    let now = crate::now_ms();
    conn.execute("INSERT INTO tasks(id,title,description,status,assigned_agent_id,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)", params![id,input.title,input.description,status_text(input.status),input.assigned_agent_id,now])?;
    get(conn, id)
}

/// 유휴 작업의 단계·내용·담당을 최신 버전에서만 변경한다.
pub fn update(
    conn: &Connection,
    id: &str,
    revision: u32,
    mut input: TaskInput,
) -> rusqlite::Result<Task> {
    let task = get(conn, id)?;
    editable(&task, revision)?;
    validate(conn, &mut input)?;
    conn.execute("UPDATE tasks SET title=?2,description=?3,status=?4,assigned_agent_id=?5,revision=revision+1,updated_at=?6 WHERE id=?1", params![id,input.title,input.description,status_text(input.status),input.assigned_agent_id,crate::now_ms()])?;
    get(conn, id)
}

/// 유휴 작업만 최신 버전에서 삭제한다.
pub fn delete(conn: &Connection, id: &str, revision: u32) -> rusqlite::Result<()> {
    editable(&get(conn, id)?, revision)?;
    conn.execute("DELETE FROM tasks WHERE id=?1", [id])?;
    Ok(())
}

/// 담당·버전·중복 실행을 확인하고 작업을 실제 세션에 연결한다.
pub fn begin(
    conn: &Connection,
    id: &str,
    revision: u32,
    agent: &str,
    session: &str,
) -> rusqlite::Result<()> {
    let task = get(conn, id)?;
    editable(&task, revision)?;
    if task.input.status == TaskStatus::Done {
        return Err(invalid(
            "완료 작업은 대기 또는 검토로 옮긴 뒤 다시 실행하세요",
        ));
    }
    if task.input.assigned_agent_id.as_deref() != Some(agent) {
        return Err(invalid("담당 에이전트를 확인하세요"));
    }
    if !conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sessions WHERE id=?1 AND agent_id=?2)",
        params![session, agent],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(invalid("담당 에이전트의 세션이 아닙니다"));
    }
    if conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks WHERE assigned_agent_id=?1 \
         AND execution_state IN ('running','paused'))",
        [agent],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(invalid("담당 에이전트의 다른 작업을 먼저 중지하세요"));
    }
    conn.execute("UPDATE tasks SET session_id=?2,status='in_progress',execution_state='running',revision=revision+1,updated_at=?3 WHERE id=?1", params![id,session,crate::now_ms()])?;
    Ok(())
}

/// 실행을 시작하지 못한 예약을 다시 대기 상태로 돌린다.
pub fn release(conn: &Connection, id: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE tasks SET status='queued',execution_state='idle',revision=revision+1,updated_at=?2 WHERE id=?1 AND execution_state='running'", params![id,crate::now_ms()])?;
    Ok(())
}

/// 데몬이 비정상 종료돼 남은 모든 실행 예약을 대기 상태로 돌린다.
pub fn release_all_running(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE tasks SET status='queued',execution_state='idle',revision=revision+1,updated_at=?1 \
         WHERE execution_state='running'",
        [crate::now_ms()],
    )?;
    Ok(())
}

/// 새 직접 지시로 대체된 일시정지 작업을 실행 대기 상태로 돌린다.
pub fn replace_paused(conn: &Connection, agent: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE tasks SET status='queued',execution_state='idle',revision=revision+1,updated_at=?2 WHERE assigned_agent_id=?1 AND execution_state='paused'", params![agent,crate::now_ms()])?;
    Ok(())
}

/// 세션 이벤트에 맞춰 실제 실행 상태를 갱신한다. 정상 종료는 검토로만 옮긴다.
pub fn record(
    conn: &Connection,
    session: &str,
    at_ms: i64,
    body: &AgentEventBody,
) -> rusqlite::Result<()> {
    let transition = match body {
        AgentEventBody::Paused => Some(("paused", "in_progress")),
        AgentEventBody::TurnCompleted { failed: false, .. } => Some(("idle", "review")),
        AgentEventBody::TurnCompleted { failed: true, .. } => Some(("idle", "queued")),
        AgentEventBody::State { status } if status == "stopped" || status == "failed" => {
            Some(("idle", "queued"))
        }
        AgentEventBody::State { status } if status == "starting" || status == "running" => {
            Some(("running", "in_progress"))
        }
        _ => None,
    };
    if let Some((execution, status)) = transition {
        conn.execute("UPDATE tasks SET execution_state=?2,status=?3,revision=revision+1,updated_at=?4 WHERE session_id=?1 AND execution_state IN ('running','paused') AND (execution_state<>?2 OR status<>?3)", params![session,execution,status,at_ms])?;
    }
    Ok(())
}

/// 에이전트 삭제 전에 담당과 실행 의도를 해제하고 수정 버전을 올린다.
pub fn unassign(conn: &Connection, agent: &str) -> rusqlite::Result<()> {
    conn.execute("UPDATE tasks SET assigned_agent_id=NULL,status=CASE WHEN execution_state='idle' THEN status ELSE 'queued' END,execution_state='idle',revision=revision+1,updated_at=?2 WHERE assigned_agent_id=?1", params![agent,crate::now_ms()])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, repository};
    use monochrome_shared::{AgentConfig, AgentEvent, AgentKind, AgentSettings};

    /// 공통 스키마와 두 에이전트·세션을 준비한다.
    fn setup() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        db::migrate(&mut conn).unwrap();
        for id in ["a", "b"] {
            let agent = repository::save(
                &conn,
                id,
                &AgentConfig {
                    kind: AgentKind::Custom,
                    name: id.into(),
                    command: vec![],
                    settings: AgentSettings::default(),
                },
                true,
            )
            .unwrap();
            let (session, _) = repository::session(&conn, &agent).unwrap();
            conn.execute(
                "UPDATE sessions SET id=?2,status='idle' WHERE id=?1",
                params![session, format!("session-{id}")],
            )
            .unwrap();
        }
        conn
    }

    /// 테스트 작업 입력을 만든다.
    fn input(agent: Option<&str>) -> TaskInput {
        TaskInput {
            title: "작업 제목".into(),
            description: "작업 설명".into(),
            status: TaskStatus::Queued,
            assigned_agent_id: agent.map(String::from),
        }
    }

    /// 실제 이벤트 저장 경로를 통해 작업 실행 상태도 갱신한다.
    fn emit(conn: &Connection, agent: &str, body: AgentEventBody) {
        repository::record(
            conn,
            &AgentEvent {
                agent_id: agent.into(),
                session_id: format!("session-{agent}"),
                at_ms: 1000,
                body,
            },
        )
        .unwrap();
    }

    /// 한글 제목·담당·본문 경계와 최신 버전에서만 수정을 허용하는지 확인한다.
    #[test]
    fn validation_and_revision_conflicts() {
        let conn = setup();
        let mut data = input(None);
        data.title = "  한글 작업  ".into();
        let task = create(&conn, "task", data).unwrap();
        assert_eq!(task.input.title, "한글 작업");
        let mut changed = task.input.clone();
        changed.assigned_agent_id = Some("a".into());
        changed.status = TaskStatus::Review;
        let updated = update(&conn, "task", task.revision, changed.clone()).unwrap();
        assert_eq!(updated.revision, 1);
        assert!(update(&conn, "task", task.revision, changed).is_err());
        assert!(delete(&conn, "task", task.revision).is_err());
        for (id, bad) in [
            (
                "blank",
                TaskInput {
                    title: "  ".into(),
                    ..input(None)
                },
            ),
            ("missing", input(Some("missing"))),
            (
                "long",
                TaskInput {
                    description: "x".repeat(65537),
                    ..input(None)
                },
            ),
            (
                "title",
                TaskInput {
                    title: "가".repeat(201),
                    ..input(None)
                },
            ),
        ] {
            assert!(create(&conn, id, bad).is_err());
        }
        assert!(
            create(
                &conn,
                "unicode",
                TaskInput {
                    title: "가".repeat(200),
                    ..input(None)
                }
            )
            .is_ok()
        );
        delete(&conn, "task", updated.revision).unwrap();
        assert!(get(&conn, "task").is_err());
    }

    /// 실행은 단계와 별개이며 중복 배정·실행 중 변경을 막고 성공은 검토로 보낸다.
    #[test]
    fn execution_lifecycle_and_assignment_guards() {
        let conn = setup();
        create(&conn, "first", input(Some("a"))).unwrap();
        create(&conn, "second", input(Some("a"))).unwrap();
        assert!(begin(&conn, "first", 0, "a", "session-b").is_err());
        begin(&conn, "first", 0, "a", "session-a").unwrap();
        assert!(begin(&conn, "second", 0, "a", "session-a").is_err());
        let running = get(&conn, "first").unwrap();
        assert_eq!(running.execution, TaskExecution::Running);
        assert_eq!(running.input.status, TaskStatus::InProgress);
        assert!(update(&conn, "first", running.revision, input(Some("b"))).is_err());
        assert!(delete(&conn, "first", running.revision).is_err());
        emit(&conn, "a", AgentEventBody::Paused);
        let paused = get(&conn, "first").unwrap();
        assert_eq!(paused.execution, TaskExecution::Paused);
        assert!(update(&conn, "first", paused.revision, input(Some("b"))).is_err());
        emit(
            &conn,
            "a",
            AgentEventBody::State {
                status: "running".into(),
            },
        );
        emit(
            &conn,
            "a",
            AgentEventBody::TurnCompleted {
                failed: false,
                usage_json: "{}".into(),
            },
        );
        let review = get(&conn, "first").unwrap();
        assert_eq!(review.execution, TaskExecution::Idle);
        assert_eq!(review.input.status, TaskStatus::Review);
        let done = update(
            &conn,
            "first",
            review.revision,
            TaskInput {
                status: TaskStatus::Done,
                ..review.input
            },
        )
        .unwrap();
        assert!(begin(&conn, "first", done.revision, "a", "session-a").is_err());
        begin(&conn, "second", 0, "a", "session-a").unwrap();
        emit(
            &conn,
            "a",
            AgentEventBody::State {
                status: "stopped".into(),
            },
        );
        assert_eq!(
            get(&conn, "second").unwrap().input.status,
            TaskStatus::Queued
        );
    }

    /// 예약 직후 비정상 종료와 일시정지 유지·직접 지시 대체·담당 해제를 확인한다.
    #[test]
    fn recovery_replacement_and_unassignment() {
        let conn = setup();
        create(&conn, "a-task", input(Some("a"))).unwrap();
        create(&conn, "b-task", input(Some("b"))).unwrap();
        begin(&conn, "a-task", 0, "a", "session-a").unwrap();
        begin(&conn, "b-task", 0, "b", "session-b").unwrap();
        emit(&conn, "b", AgentEventBody::Paused);
        repository::recover(&conn).unwrap();
        assert_eq!(get(&conn, "a-task").unwrap().execution, TaskExecution::Idle);
        assert_eq!(
            get(&conn, "b-task").unwrap().execution,
            TaskExecution::Paused
        );
        replace_paused(&conn, "b").unwrap();
        let queued = get(&conn, "b-task").unwrap();
        assert_eq!(queued.execution, TaskExecution::Idle);
        begin(&conn, "b-task", queued.revision, "b", "session-b").unwrap();
        unassign(&conn, "b").unwrap();
        let unassigned = get(&conn, "b-task").unwrap();
        assert_eq!(unassigned.input.assigned_agent_id, None);
        assert_eq!(unassigned.input.status, TaskStatus::Queued);
        assert_eq!(unassigned.execution, TaskExecution::Idle);
    }
}
