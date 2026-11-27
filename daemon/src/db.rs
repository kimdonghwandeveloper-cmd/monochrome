//! SQLite 저장소: 연결을 열고 스키마를 최신 버전으로 맞춘다.
//!
//! 스키마 버전은 SQLite의 `user_version`에 기록한다. 새 버전이 필요하면
//! [`MIGRATIONS`] 끝에 SQL을 추가한다 (이미 있는 항목은 고치지 않는다).
//! 시각은 모두 Unix 밀리초(INTEGER)로 저장한다.

use std::path::Path;

use monochrome_shared::{AgentKind, AgentSummary};
use rusqlite::Connection;

/// 버전별 스키마 변경. `MIGRATIONS[0]`을 적용하면 버전 1이 된다.
const MIGRATIONS: &[&str] = &[
    // 버전 1: 기본 테이블
    r#"
    -- 등록된 에이전트 (Claude Code, Codex, 사용자 정의 등)
    CREATE TABLE agents (
        id               TEXT PRIMARY KEY,
        kind             TEXT NOT NULL CHECK (kind IN ('claude', 'codex', 'gemini', 'ollama', 'custom')),
        name             TEXT NOT NULL,
        icon_path        TEXT,
        command_template TEXT,                       -- 사용자 정의 에이전트의 실행 명령 ({prompt} 치환)
        settings_json    TEXT NOT NULL DEFAULT '{}', -- 고급 설정 (역할, 권한, 사용 도구, 작업 폴더, 사용량 출처)
        enabled          INTEGER NOT NULL DEFAULT 1,
        created_at       INTEGER NOT NULL,
        updated_at       INTEGER NOT NULL
    );

    -- 에이전트 실행 단위 (CLI의 세션/스레드 하나)
    CREATE TABLE sessions (
        id                  TEXT PRIMARY KEY,
        agent_id            TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
        external_session_id TEXT,                    -- CLI가 준 세션 id (claude session_id, codex thread_id)
        status              TEXT NOT NULL CHECK (status IN ('starting', 'running', 'idle', 'waiting', 'stopped', 'failed')),
        cwd                 TEXT,
        started_at          INTEGER NOT NULL,
        ended_at            INTEGER
    );
    CREATE INDEX sessions_agent ON sessions(agent_id, started_at);

    -- 작업 보드의 작업
    CREATE TABLE tasks (
        id                TEXT PRIMARY KEY,
        title             TEXT NOT NULL,
        description       TEXT NOT NULL DEFAULT '',
        status            TEXT NOT NULL CHECK (status IN ('queued', 'in_progress', 'review', 'done')),
        assigned_agent_id TEXT REFERENCES agents(id) ON DELETE SET NULL,
        session_id        TEXT REFERENCES sessions(id) ON DELETE SET NULL,
        handoff_note      TEXT,                      -- 인계 노트 (5-4)
        created_at        INTEGER NOT NULL,
        updated_at        INTEGER NOT NULL
    );
    CREATE INDEX tasks_status ON tasks(status);

    -- 에이전트 간 메시지 (5-2). sender/recipient는 에이전트 id 또는 'user'
    CREATE TABLE messages (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        task_id    TEXT REFERENCES tasks(id) ON DELETE SET NULL,
        sender     TEXT NOT NULL,
        recipient  TEXT NOT NULL,
        body       TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        read_at    INTEGER
    );
    CREATE INDEX messages_inbox ON messages(recipient, read_at);

    -- 알림 (7-1의 4종류)
    CREATE TABLE notifications (
        id           INTEGER PRIMARY KEY AUTOINCREMENT,
        kind         TEXT NOT NULL CHECK (kind IN ('approval', 'input', 'done', 'error')),
        agent_id     TEXT REFERENCES agents(id) ON DELETE SET NULL,
        session_id   TEXT REFERENCES sessions(id) ON DELETE SET NULL,
        title        TEXT NOT NULL,
        body         TEXT NOT NULL DEFAULT '',
        payload_json TEXT NOT NULL DEFAULT '{}',    -- 승인 요청 내용 등
        created_at   INTEGER NOT NULL,
        read_at      INTEGER,
        resolved_at  INTEGER                        -- 승인·거부·답변을 처리한 시각
    );
    CREATE INDEX notifications_unread ON notifications(read_at);

    -- 사용량 기록 (6-1). 창 구성은 계정마다 다르므로 창 길이를 함께 저장한다
    CREATE TABLE usage_snapshots (
        id             INTEGER PRIMARY KEY AUTOINCREMENT,
        agent_id       TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
        window_label   TEXT NOT NULL,               -- 'five_hour', 'seven_day', 'primary' 등 출처의 이름
        window_minutes INTEGER,
        used_percent   REAL NOT NULL,
        resets_at      INTEGER,
        source         TEXT NOT NULL,               -- 'claude_stream', 'codex_app_server', 'codex_rollout' 등
        captured_at    INTEGER NOT NULL
    );
    CREATE INDEX usage_agent_time ON usage_snapshots(agent_id, captured_at);

    -- 화면에서 바꾸는 사용자 설정 (키-값)
    CREATE TABLE settings (
        key        TEXT PRIMARY KEY,
        value_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
    "#,
    // 버전 2: 에이전트 실행 이벤트 (승인·토큰·결과를 같은 세션에 보존)
    r#"
    CREATE TABLE agent_events (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        session_id TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
        event_json TEXT NOT NULL
    );
    CREATE INDEX events_session ON agent_events(session_id, id);
    UPDATE sessions SET status = 'stopped', ended_at = started_at
        WHERE status IN ('starting', 'running', 'waiting');
    "#,
    // 버전 3: 보드 상태와 실행 상태를 분리하고 수정 충돌·중복 배정을 막는다.
    r#"
    ALTER TABLE tasks ADD COLUMN execution_state TEXT NOT NULL DEFAULT 'idle'
        CHECK (execution_state IN ('idle', 'running', 'paused'));
    ALTER TABLE tasks ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;
    CREATE INDEX tasks_session ON tasks(session_id);
    CREATE UNIQUE INDEX tasks_one_active_per_agent ON tasks(assigned_agent_id)
        WHERE execution_state IN ('running','paused');
    "#,
];

/// 최신 스키마 버전
pub fn latest_version() -> u32 {
    MIGRATIONS.len() as u32
}

/// 데이터베이스 파일을 열고 스키마를 최신으로 맞춘다
pub fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// 현재 스키마 버전을 읽는다
pub fn schema_version(conn: &Connection) -> rusqlite::Result<u32> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

/// 적용되지 않은 스키마 변경을 순서대로 적용한다.
/// 데이터베이스가 이 데몬보다 새 버전이면 오류를 돌려준다 (구버전 데몬이 덮어쓰지 않도록).
pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let current = schema_version(conn)?;
    let latest = latest_version();
    if current > latest {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "데이터베이스 스키마 버전({current})이 데몬이 아는 버전({latest})보다 높다"
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (index + 1) as u32)?;
        tx.commit()?;
    }
    Ok(())
}

/// 등록된 에이전트 목록을 이름 순으로 읽는다 (모르는 종류는 건너뛴다)
pub fn list_agents(conn: &Connection) -> rusqlite::Result<Vec<AgentSummary>> {
    let mut stmt = conn.prepare("SELECT id, kind, name, enabled FROM agents ORDER BY name, id")?;
    let rows = stmt.query_map([], |row| {
        let kind: String = row.get(1)?;
        let Some(kind) = AgentKind::parse(&kind) else {
            return Ok(None);
        };
        Ok(Some(AgentSummary {
            id: row.get(0)?,
            kind,
            name: row.get(2)?,
            enabled: row.get(3)?,
        }))
    })?;
    rows.filter_map(Result::transpose).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 테스트용 데이터베이스 파일을 새로 연다
    fn fresh_db(name: &str) -> Connection {
        let dir = crate::test_support::temp_dir(name);
        open(&dir.join("test.db")).unwrap()
    }

    /// 새 데이터베이스가 최신 버전이 되고 7개 테이블이 모두 생기는지 확인한다
    #[test]
    fn fresh_database_has_all_tables() {
        let conn = fresh_db("db-fresh");
        assert_eq!(schema_version(&conn).unwrap(), latest_version());

        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        let tables: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            tables,
            [
                "agent_events",
                "agents",
                "messages",
                "notifications",
                "sessions",
                "settings",
                "tasks",
                "usage_snapshots"
            ]
        );
    }

    /// 두 번 열어도 스키마 변경을 다시 적용하지 않는지 확인한다
    #[test]
    fn reopening_is_idempotent() {
        let dir = crate::test_support::temp_dir("db-reopen");
        let path = dir.join("test.db");
        drop(open(&path).unwrap());
        let conn = open(&path).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), latest_version());
    }

    /// 버전 2의 기존 작업·담당·설명을 유지하며 실행 상태와 수정 버전을 추가한다.
    #[test]
    fn version_two_tasks_survive_upgrade() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        for sql in MIGRATIONS.iter().take(2) {
            conn.execute_batch(sql).unwrap();
        }
        conn.pragma_update(None, "user_version", 2).unwrap();
        conn.execute("INSERT INTO agents(id,kind,name,created_at,updated_at) VALUES('a','custom','agent',1,1)", []).unwrap();
        conn.execute("INSERT INTO tasks(id,title,description,status,assigned_agent_id,created_at,updated_at) VALUES('old','기존 작업','설명','review','a',1,2)", []).unwrap();
        migrate(&mut conn).unwrap();
        let task = crate::tasks::get(&conn, "old").unwrap();
        assert_eq!(task.input.title, "기존 작업");
        assert_eq!(task.input.description, "설명");
        assert_eq!(task.input.assigned_agent_id.as_deref(), Some("a"));
        assert_eq!(task.input.status, monochrome_shared::TaskStatus::Review);
        assert_eq!(task.execution, monochrome_shared::TaskExecution::Idle);
        assert_eq!(task.revision, 0);
    }

    /// 데몬보다 새 버전의 데이터베이스는 열지 않는지 확인한다
    #[test]
    fn newer_schema_is_rejected() {
        let dir = crate::test_support::temp_dir("db-newer");
        let path = dir.join("test.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", latest_version() + 1)
                .unwrap();
        }
        assert!(open(&path).is_err());
    }

    /// 에이전트를 넣으면 목록에 나오고, 모르는 종류는 CHECK 제약으로 막히는지 확인한다
    #[test]
    fn agents_round_trip_and_kind_check() {
        let conn = fresh_db("db-agents");
        conn.execute(
            "INSERT INTO agents (id, kind, name, created_at, updated_at) VALUES ('c1', 'claude', 'Claude', 0, 0)",
            [],
        )
        .unwrap();
        assert_eq!(
            list_agents(&conn).unwrap(),
            [AgentSummary {
                id: "c1".into(),
                kind: AgentKind::Claude,
                name: "Claude".into(),
                enabled: true,
            }]
        );
        assert!(
            conn.execute(
                "INSERT INTO agents (id, kind, name, created_at, updated_at) VALUES ('x', 'robot', 'X', 0, 0)",
                [],
            )
            .is_err()
        );
    }

    /// 외래 키가 켜져 있어 없는 에이전트를 가리키는 세션은 저장되지 않는지 확인한다
    #[test]
    fn foreign_keys_are_enforced() {
        let conn = fresh_db("db-fk");
        assert!(
            conn.execute(
                "INSERT INTO sessions (id, agent_id, status, started_at) VALUES ('s1', 'missing', 'running', 0)",
                [],
            )
            .is_err()
        );
    }
}
