//! Phase 3 연결 설정과 CLI 공통 이벤트. 사용자 설정 파일의 내용은 포함하지 않는다.
use crate::AgentKind;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// CLI 권한 정책. 자동 우회는 제공하지 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PermissionMode {
    #[default]
    Manual,
    ReadOnly,
}

/// Codex 파일 시스템 격리 수준
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum Sandbox {
    #[default]
    ReadOnly,
    WorkspaceWrite,
}

/// 세션에만 적용하는 고급 설정
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct AgentSettings {
    pub role: String,
    pub permission: PermissionMode,
    pub tools: Vec<String>,
    pub cwd: String,
    pub sandbox: Sandbox,
    pub model: String,
    /// Codex app-server가 맞지 않을 때 사용자가 선택하는 단순 실행 대안
    pub codex_exec: bool,
    /// stdio 승인 방식이 맞지 않을 때 인증된 HTTP PermissionRequest 훅 사용
    pub claude_hook: bool,
}

impl Default for AgentSettings {
    /// Claude 기본 도구 6개와 보수적인 실행 권한을 준비한다
    fn default() -> Self {
        Self {
            role: String::new(),
            permission: PermissionMode::Manual,
            tools: ["Bash", "Read", "Edit", "Write", "Glob", "Grep"]
                .map(String::from)
                .to_vec(),
            cwd: String::new(),
            sandbox: Sandbox::ReadOnly,
            model: String::new(),
            codex_exec: false,
            claude_hook: false,
        }
    }
}

/// 등록·변경 입력. 명령은 실행 파일 + 인자 배열로만 받는다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentConfig {
    pub kind: AgentKind,
    pub name: String,
    pub settings: AgentSettings,
    pub command: Vec<String>,
}

/// 등록된 에이전트 전체 설정
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Agent {
    pub id: String,
    pub config: AgentConfig,
    /// 인증된 WebSocket에서만 전달하는 이미지 data URL
    pub icon: Option<String>,
    pub project_settings: bool,
}

/// 설치 확인 결과. 로그인 실패 이유와 공식 CLI 명령만 안내한다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Detection {
    pub kind: AgentKind,
    pub path: Option<String>,
    pub version: Option<String>,
    pub logged_in: bool,
    pub detail: String,
    pub models: Vec<String>,
}

/// 제공자가 보고한 한도 창. 미확인 값은 0으로 만들지 않는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct UsageWindow {
    pub label: String,
    pub window_minutes: Option<u32>,
    pub used_percent: f64,
    #[ts(type = "number | null")]
    pub resets_at_ms: Option<i64>,
    pub source: String,
}

/// CLI 종류와 무관한 이벤트 본문
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum AgentEventBody {
    /// 사용자 메시지에 함께 전달한 이미지의 저장 메타데이터.
    Attachments {
        images: Vec<StoredImage>,
    },
    Session {
        external_id: String,
    },
    State {
        status: String,
    },
    /// 실행 프로세스가 정리됐으며 사용자의 재개를 기다린다
    Paused,
    Message {
        role: String,
        text: String,
    },
    Tool {
        name: String,
        detail: String,
    },
    Approval {
        request_id: String,
        tool: String,
        input_json: String,
    },
    ApprovalResolved {
        request_id: String,
        allow: bool,
    },
    Usage {
        windows: Vec<UsageWindow>,
    },
    TurnCompleted {
        failed: bool,
        usage_json: String,
    },
    Error {
        message: String,
    },
}

/// 세션 기록과 화면 알림에 함께 사용하는 이벤트
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentEvent {
    pub agent_id: String,
    pub session_id: String,
    #[ts(type = "number")]
    pub at_ms: i64,
    pub body: AgentEventBody,
}

/// 활동 로그의 저장 순서와 표시용 이벤트. 긴 본문은 로그 응답에서만 제한한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ActivityEntry {
    #[ts(type = "number")]
    pub id: i64,
    pub event: AgentEvent,
    pub truncated: bool,
}

/// 한 번 승인·거부 또는 현재 CLI 세션에 한정한 반복 승인.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ApprovalDecision {
    Allow,
    Deny,
    AllowSession,
}

impl ApprovalDecision {
    /// 세션 승인도 현재 요청에는 허용 응답을 전달한다.
    pub fn allowed(self) -> bool {
        self != Self::Deny
    }
}

/// 아직 처리하지 않은 승인 알림. 알림 id로 이전 요청의 재사용을 막는다.
/// session_scope가 None이면 한 번 승인·거부만 제공한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct PendingApproval {
    #[ts(type = "number")]
    pub id: i64,
    pub agent_id: String,
    pub session_id: String,
    pub request_id: String,
    pub tool: String,
    pub input_json: String,
    #[ts(type = "number")]
    pub created_at_ms: i64,
    pub session_scope: Option<String>,
}

/// 화면에서 선택한 이미지. 요청 크기는 데몬에서 다시 검증한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ImageInput {
    pub name: String,
    pub mime: String,
    pub data_base64: String,
}

/// 이미지 파일은 데몬 데이터 폴더에 보관하고 이벤트에는 메타데이터만 남긴다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct StoredImage {
    pub id: String,
    pub name: String,
    pub mime: String,
}

/// 터미널 복원에 사용하는 저장 순서와 표시용 이벤트.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TerminalEntry {
    #[ts(type = "number")]
    pub id: i64,
    pub event: AgentEvent,
}
