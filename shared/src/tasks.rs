//! 작업 보드의 상태와 수정 입력.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 사용자가 관리하는 작업 보드 단계.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaskStatus {
    Queued,
    InProgress,
    Review,
    Done,
}

/// 작업에 연결된 실제 실행 상태.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaskExecution {
    Idle,
    Running,
    Paused,
}

/// 작업 생성·수정 시 명시적으로 저장하는 값.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TaskInput {
    pub title: String,
    pub description: String,
    pub status: TaskStatus,
    pub assigned_agent_id: Option<String>,
}

/// 저장된 작업과 동시 수정 방지용 버전.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Task {
    pub id: String,
    pub input: TaskInput,
    pub execution: TaskExecution,
    pub session_id: Option<String>,
    pub revision: u32,
    #[ts(type = "number")]
    pub created_at_ms: i64,
    #[ts(type = "number")]
    pub updated_at_ms: i64,
}
