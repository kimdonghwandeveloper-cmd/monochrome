//! 로컬 서버 (127.0.0.1): 화면과 주고받는 WebSocket(`/ws`)과 상태 확인(`/health`).
//!
//! `/ws`는 데몬을 실행할 때마다 새로 만드는 토큰이 있어야 연결된다.
//! 같은 PC의 다른 프로그램이나 웹 페이지가 포트를 알아내도 토큰 없이는 연결할 수 없다.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use monochrome_shared::{
    ClientMessage, DaemonEvent, DaemonInfo, ErrorCode, Request, ResponseBody, ServerMessage,
};
use rusqlite::Connection;
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::db;

/// 서버 처리기들이 함께 쓰는 상태
pub struct AppState {
    /// 에이전트 프로세스와 설정 관리
    pub agents: Arc<crate::agents::Manager>,
    /// 데이터베이스 연결
    pub db: Arc<Mutex<Connection>>,
    /// WebSocket 연결 토큰
    pub token: String,
    /// HTTP 훅에만 허용하는 별도 토큰 (CLI에 WebSocket 권한을 주지 않는다)
    pub hook_token: String,
    /// `daemon_info` 요청에 돌려줄 정보
    pub info: DaemonInfo,
    /// 종료 신호 (true가 되면 열린 연결을 닫는다)
    pub shutdown: watch::Receiver<bool>,
}

/// `/ws` 주소의 쿼리 (`?token=...`)
#[derive(Debug, Deserialize)]
struct WsQuery {
    token: Option<String>,
}

/// 127.0.0.1의 지정한 포트(0이면 자동)에 서버 소켓을 연다
pub async fn bind(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await
}

/// 서버 경로를 만든다
pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ws", get(ws_upgrade))
        .route("/hooks/claude/{agent_id}", post(permission_hook))
        .with_state(state)
}

/// Claude 훅을 같은 실행 토큰으로 인증하고 사용자 승인 결과를 돌려준다
async fn permission_hook(
    State(state): State<Arc<AppState>>,
    Path(agent_id): Path<String>,
    headers: HeaderMap,
    axum::Json(payload): axum::Json<serde_json::Value>,
) -> Response {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    if !token.is_some_and(|t| token_matches(t, &state.hook_token)) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match state.agents.permission_hook(agent_id, payload).await {
        Ok(value) => axum::Json(value).into_response(),
        Err(_) => (
            StatusCode::BAD_REQUEST,
            axum::Json(serde_json::json!({"error":"유효한 승인 세션이 아닙니다"})),
        )
            .into_response(),
    }
}

/// 연결 토큰을 새로 만든다 (임의의 32바이트를 16진수 문자열로)
pub fn new_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// 두 토큰이 같은지 비교한다. 비교 시간으로 내용을 짐작할 수 없도록 끝까지 비교한다
fn token_matches(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// 상태 확인: 토큰 없이 "ok"를 돌려준다
async fn health() -> &'static str {
    "ok"
}

/// 토큰을 확인하고 WebSocket으로 전환한다. 토큰이 없거나 틀리면 401을 돌려준다
async fn ws_upgrade(
    State(state): State<Arc<AppState>>,
    Query(query): Query<WsQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let authorized = query
        .token
        .as_deref()
        .is_some_and(|t| token_matches(t, &state.token));
    if !authorized {
        tracing::warn!("토큰이 없거나 틀린 WebSocket 연결을 거부함");
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |socket| serve_socket(socket, state))
}

/// 연결 하나를 처리한다: 연결 알림을 보낸 뒤, 요청을 받아 응답한다.
/// 종료 신호가 오면 연결을 닫는다.
async fn serve_socket(mut socket: WebSocket, state: Arc<AppState>) {
    tracing::info!("화면이 연결됨");
    let mut shutdown = state.shutdown.clone();
    let mut events = state.agents.events.subscribe();
    let hello = ServerMessage::Event {
        event: DaemonEvent::Connected {
            version: state.info.version.clone(),
        },
    };
    if send(&mut socket, &hello).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            event = events.recv() => {
                match event {
                    Ok(event) => if send(&mut socket, &ServerMessage::Event { event }).await.is_err() { break; },
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        let _ = send(&mut socket, &ServerMessage::Error { id: None, code: ErrorCode::Internal, message: "이벤트 수신이 지연되었습니다. 세션 기록을 다시 불러오세요".into() }).await;
                    }
                    Err(_) => break,
                }
            }
            incoming = socket.recv() => {
                let Some(Ok(message)) = incoming else { break };
                let reply = match message {
                    Message::Text(text) => handle_text(&state, text.as_str()).await,
                    Message::Close(_) => break,
                    // Ping/Pong은 라이브러리가 처리하고, 바이너리는 쓰지 않는다
                    _ => continue,
                };
                if send(&mut socket, &reply).await.is_err() {
                    break;
                }
            }
            _ = shutdown.changed() => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        }
    }
    tracing::info!("화면 연결이 끊김");
}

/// 메시지 하나를 JSON 문자열로 보낸다
async fn send(socket: &mut WebSocket, message: &ServerMessage) -> Result<(), axum::Error> {
    let text = serde_json::to_string(message).expect("ServerMessage는 항상 직렬화된다");
    socket.send(Message::Text(text.into())).await
}

/// 받은 문자열을 요청으로 읽어 처리한다. 형식이 틀리면 오류 메시지를 만든다
pub async fn handle_text(state: &AppState, text: &str) -> ServerMessage {
    match serde_json::from_str::<ClientMessage>(text) {
        Ok(message) => handle_request(state, message).await,
        Err(e) => ServerMessage::Error {
            id: None,
            code: ErrorCode::BadRequest,
            message: format!("요청 형식 오류: {e}"),
        },
    }
}

/// 요청 하나를 처리해 응답을 만든다
async fn handle_request(state: &AppState, message: ClientMessage) -> ServerMessage {
    let id = message.id;
    let body = match message.request {
        Request::Ping => Ok(ResponseBody::Pong),
        Request::DaemonInfo => Ok(ResponseBody::DaemonInfo(state.info.clone())),
        Request::ListAgents => with_db(state, db::list_agents)
            .await
            .map(|agents| ResponseBody::Agents { agents }),
        request => state.agents.request(request).await,
    };
    match body {
        Ok(body) => ServerMessage::Response { id, body },
        Err(message) => {
            tracing::error!(%message, "요청 처리 실패");
            ServerMessage::Error {
                id: Some(id),
                code: ErrorCode::Internal,
                message,
            }
        }
    }
}

/// 데이터베이스 작업을 비동기 작업을 막지 않도록 별도 스레드에서 실행한다
async fn with_db<T, F>(state: &AppState, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
{
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db
            .lock()
            .map_err(|_| "데이터베이스 잠금 실패".to_string())?;
        work(&conn).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 토큰 비교가 길이와 내용을 모두 확인하는지 본다
    #[test]
    fn token_comparison() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abd", "abc"));
        assert!(!token_matches("ab", "abc"));
        assert!(!token_matches("", "abc"));
    }

    /// 새 토큰이 64자리 16진수이고 매번 다른지 확인한다
    #[test]
    fn new_token_is_random_hex() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 64);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
