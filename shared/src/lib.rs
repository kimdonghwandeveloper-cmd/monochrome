//! 데몬과 앱(화면)이 주고받는 메시지 형식.
//!
//! 여기의 타입이 통신 형식의 기준이다. `cargo test`를 실행하면 ts-rs가 같은 형식의
//! TypeScript 타입을 `app/src/shared/`에 만든다. 그 파일은 직접 고치지 않는다.
//!
//! 연결 방식:
//! 1. 앱이 데몬을 실행하면 데몬은 준비가 끝난 뒤 stdout에 [`DaemonStdout::Ready`]를 한 줄로 쓴다.
//! 2. 앱(화면)은 그 포트와 토큰으로 `ws://127.0.0.1:<port>/ws?token=<token>`에 연결한다.
//! 3. 화면은 [`ClientMessage`]를 보내고, 데몬은 [`ServerMessage`]로 답하거나 알린다.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

mod agents;
pub use agents::*;
mod tasks;
pub use tasks::*;

/// 데몬이 stdout에 한 줄 JSON으로 쓰는 알림
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "event", rename_all = "snake_case")]
#[ts(export)]
pub enum DaemonStdout {
    /// 서버가 열려 연결을 받을 수 있음
    Ready {
        /// 데몬이 연 로컬 포트 (127.0.0.1)
        port: u16,
        /// WebSocket 연결에 필요한 토큰 (데몬을 실행할 때마다 새로 만든다)
        token: String,
        /// 데몬 버전
        version: String,
    },
}

/// 화면이 데몬에 보내는 메시지
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClientMessage {
    /// 요청 번호. 응답의 `id`에 같은 값이 돌아온다
    pub id: u32,
    /// 요청 내용
    pub request: Request,
}

/// 데몬에 보낼 수 있는 요청
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "method", rename_all = "snake_case")]
#[ts(export)]
pub enum Request {
    /// 연결 확인
    Ping,
    /// 데몬 정보 조회
    DaemonInfo,
    /// 등록된 에이전트 목록 조회
    ListAgents,
    /// 설치·버전·로그인과 로컬 모델을 확인한다
    DetectAgents,
    /// 설정을 포함한 연결 목록
    ListIntegrations,
    /// 에이전트 등록
    AddAgent { config: AgentConfig },
    /// 에이전트 설정 변경 (실행 중에는 거부)
    UpdateAgent {
        agent_id: String,
        config: AgentConfig,
    },
    /// 연결과 소속 기록 삭제 (실행 중에는 거부)
    DeleteAgent { agent_id: String },
    /// 지시 전송 또는 마지막 세션 재개
    SendPrompt { agent_id: String, prompt: String },
    /// 출력 화면의 입력창에서 텍스트와 이미지를 함께 전송한다.
    SendMessage {
        agent_id: String,
        prompt: String,
        images: Vec<ImageInput>,
    },
    /// 마지막 세션의 최근 출력 200건과 저장 순서를 읽는다.
    TerminalHistory { agent_id: String },
    /// 현재 턴 중지
    StopAgent { agent_id: String },
    /// 현재 턴을 중단하고 재개 가능한 일시정지 기록을 남긴다
    PauseAgent { agent_id: String },
    /// 일시정지한 마지막 지시를 같은 세션에서 이어 실행한다
    ResumeAgent { agent_id: String },
    /// 대기 중인 승인에 응답
    ResolveApproval {
        agent_id: String,
        request_id: String,
        allow: bool,
    },
    /// 마지막 세션의 이벤트·사용량 읽기
    AgentHistory { agent_id: String },
    /// 모든 세션의 최근 활동 최대 200건을 읽는다
    ActivityHistory,
    /// 모든 에이전트의 미처리 승인 요청을 저장 순서로 읽는다.
    PendingApprovals,
    /// 저장 알림 id가 일치하는 요청에만 응답한다.
    ResolveQueuedApproval {
        #[ts(type = "number")]
        approval_id: i64,
        decision: ApprovalDecision,
    },
    /// 작업 보드 조회
    ListTasks,
    /// 작업 생성
    CreateTask { input: TaskInput },
    /// 마지막으로 확인한 버전이 같을 때만 작업 변경
    UpdateTask {
        task_id: String,
        expected_revision: u32,
        input: TaskInput,
    },
    /// 실행하지 않는 작업 삭제
    DeleteTask {
        task_id: String,
        expected_revision: u32,
    },
    /// 담당 에이전트에 작업 지시 전송
    StartTask {
        task_id: String,
        expected_revision: u32,
    },
    /// PNG·JPEG·WebP 아이콘 업로드 (최대 2 MiB)
    SetAgentIcon {
        agent_id: String,
        data_base64: Option<String>,
    },
}

/// 데몬이 화면에 보내는 메시지
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ServerMessage {
    /// 요청에 대한 응답
    Response {
        /// 요청의 `id`
        id: u32,
        /// 응답 내용
        body: ResponseBody,
    },
    /// 요청을 처리하지 못함 (`id`가 없으면 요청을 읽지 못한 경우)
    Error {
        /// 요청의 `id` (읽지 못했으면 없음)
        id: Option<u32>,
        /// 오류 종류
        code: ErrorCode,
        /// 사람이 읽을 설명
        message: String,
    },
    /// 요청과 상관없이 데몬이 먼저 보내는 알림
    Event {
        /// 알림 내용
        event: DaemonEvent,
    },
}

/// 요청별 응답 내용
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum ResponseBody {
    /// `ping`의 응답
    Pong,
    /// `daemon_info`의 응답
    DaemonInfo(DaemonInfo),
    /// `list_agents`의 응답: 등록된 에이전트
    Agents { agents: Vec<AgentSummary> },
    /// 설치 확인 결과
    Detection { results: Vec<Detection> },
    /// 등록된 연결과 설정
    Integrations { agents: Vec<Agent> },
    /// 등록·변경 결과
    Agent { agent: Agent },
    /// 실행 요청 수락
    Session { session_id: String },
    /// 마지막 세션 기록
    History {
        events: Vec<AgentEvent>,
        usage: Vec<UsageWindow>,
    },
    /// 저장 순서 내림차순의 최근 활동
    Activity { entries: Vec<ActivityEntry> },
    /// 작업 보드 목록
    Tasks { tasks: Vec<Task> },
    /// 저장한 작업
    Task { task: Task },
    /// 최신 승인 대기열.
    Approvals { approvals: Vec<PendingApproval> },
    /// 터미널 출력 복원.
    Terminal {
        entries: Vec<TerminalEntry>,
        status: String,
    },
    /// 삭제·중지·승인 응답
    Ok,
}

/// 오류 종류
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ErrorCode {
    /// 메시지 형식이 맞지 않음
    BadRequest,
    /// 데몬 내부 오류
    Internal,
}

/// 데몬이 먼저 보내는 알림
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum DaemonEvent {
    /// 연결 직후 한 번 보냄
    Connected {
        /// 데몬 버전
        version: String,
    },
    /// 실행 중 받은 공통 이벤트 (DB에 기록된 뒤 전달)
    AgentEvent {
        event: AgentEvent,
        // agent_events의 저장 순서. 같은 시각의 이벤트도 구분한다.
        #[ts(type = "number")]
        record_id: i64,
    },
    /// 연결 목록이 바뀜
    AgentsChanged,
    /// 작업 생성·수정·삭제·실행 배정 알림
    TasksChanged,
}

/// 데몬 정보
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DaemonInfo {
    /// 데몬 버전
    pub version: String,
    /// 데이터 폴더 (설정, 데이터베이스, 로그)
    pub data_dir: String,
    /// 데이터베이스 스키마 버전
    pub schema_version: u32,
    /// 데몬이 시작한 시각 (Unix 밀리초)
    #[ts(type = "number")]
    pub started_at_ms: i64,
}

/// 에이전트 종류
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AgentKind {
    /// Claude Code CLI
    Claude,
    /// Codex CLI
    Codex,
    /// Gemini CLI
    Gemini,
    /// Ollama (로컬 HTTP API)
    Ollama,
    /// 사용자 정의 명령
    Custom,
}

impl AgentKind {
    /// 데이터베이스에 저장하는 문자열로 바꾼다
    pub fn as_str(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Gemini => "gemini",
            AgentKind::Ollama => "ollama",
            AgentKind::Custom => "custom",
        }
    }

    /// 데이터베이스에 저장된 문자열을 읽는다 (모르는 값이면 `None`)
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "claude" => Some(AgentKind::Claude),
            "codex" => Some(AgentKind::Codex),
            "gemini" => Some(AgentKind::Gemini),
            "ollama" => Some(AgentKind::Ollama),
            "custom" => Some(AgentKind::Custom),
            _ => None,
        }
    }
}

/// 목록에 보여줄 에이전트 요약
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AgentSummary {
    /// 에이전트 id
    pub id: String,
    /// 에이전트 종류
    pub kind: AgentKind,
    /// 표시 이름
    pub name: String,
    /// 사용 여부
    pub enabled: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 값을 JSON으로 바꿨을 때 기대한 모양인지, 다시 읽으면 같은 값인지 확인한다
    fn assert_wire<T>(value: &T, expected: serde_json::Value)
    where
        T: Serialize + for<'de> Deserialize<'de> + PartialEq + std::fmt::Debug,
    {
        let actual = serde_json::to_value(value).expect("직렬화 실패");
        assert_eq!(actual, expected);
        let back: T = serde_json::from_value(actual).expect("역직렬화 실패");
        assert_eq!(&back, value);
    }

    /// 준비 완료 줄의 형식을 고정한다
    #[test]
    fn ready_line_format() {
        assert_wire(
            &DaemonStdout::Ready {
                port: 50123,
                token: "abc".into(),
                version: "0.1.0".into(),
            },
            json!({"event": "ready", "port": 50123, "token": "abc", "version": "0.1.0"}),
        );
    }

    /// 요청 형식을 고정한다
    #[test]
    fn client_message_format() {
        assert_wire(
            &ClientMessage {
                id: 7,
                request: Request::Ping,
            },
            json!({"id": 7, "request": {"method": "ping"}}),
        );
        assert_wire(
            &ClientMessage {
                id: 8,
                request: Request::ListAgents,
            },
            json!({"id": 8, "request": {"method": "list_agents"}}),
        );
    }

    /// 응답·오류·알림 형식을 고정한다
    #[test]
    fn server_message_format() {
        assert_wire(
            &ServerMessage::Response {
                id: 7,
                body: ResponseBody::Pong,
            },
            json!({"type": "response", "id": 7, "body": {"kind": "pong"}}),
        );
        assert_wire(
            &ServerMessage::Response {
                id: 9,
                body: ResponseBody::DaemonInfo(DaemonInfo {
                    version: "0.1.0".into(),
                    data_dir: "D:/data".into(),
                    schema_version: 1,
                    started_at_ms: 1_700_000_000_000,
                }),
            },
            json!({"type": "response", "id": 9, "body": {
                "kind": "daemon_info", "version": "0.1.0", "data_dir": "D:/data",
                "schema_version": 1, "started_at_ms": 1_700_000_000_000_i64}}),
        );
        assert_wire(
            &ServerMessage::Error {
                id: None,
                code: ErrorCode::BadRequest,
                message: "x".into(),
            },
            json!({"type": "error", "id": null, "code": "bad_request", "message": "x"}),
        );
        assert_wire(
            &ServerMessage::Event {
                event: DaemonEvent::Connected {
                    version: "0.1.0".into(),
                },
            },
            json!({"type": "event", "event": {"kind": "connected", "version": "0.1.0"}}),
        );
    }

    /// 에이전트 종류 문자열이 양방향으로 일치하는지 확인한다
    #[test]
    fn agent_kind_round_trip() {
        for kind in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Gemini,
            AgentKind::Ollama,
            AgentKind::Custom,
        ] {
            assert_eq!(AgentKind::parse(kind.as_str()), Some(kind));
            assert_eq!(
                serde_json::to_value(kind).unwrap(),
                json!(kind.as_str()),
                "serde 이름과 DB 문자열이 같아야 한다"
            );
        }
        assert_eq!(AgentKind::parse("unknown"), None);
    }
}
