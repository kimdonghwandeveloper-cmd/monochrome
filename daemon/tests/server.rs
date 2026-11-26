//! 데몬 통합 테스트: 실제 서버를 열어 WebSocket으로 요청을 보내고,
//! 실제 실행 파일이 준비 완료 줄을 쓰고 표준 입력이 닫히면 종료하는지 확인한다.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use monochrome_daemon::server::{self, AppState};
use monochrome_daemon::{db, paths::DataPaths};
use monochrome_shared::{
    ClientMessage, DaemonEvent, DaemonInfo, DaemonStdout, ErrorCode, Request, ResponseBody,
    ServerMessage,
};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

/// 테스트용 빈 폴더를 빌드 폴더 안에 만든다
fn temp_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 테스트용 서버를 자동 포트로 띄우고 (포트, 토큰, 종료 신호 송신기)를 돌려준다
async fn start_server(name: &str) -> (u16, String, watch::Sender<bool>) {
    let paths = DataPaths::at(temp_dir(name));
    paths.ensure().unwrap();
    let conn = db::open(&paths.database_file()).unwrap();
    let token = server::new_token().unwrap();
    let (tx, rx) = watch::channel(false);
    let db = Arc::new(Mutex::new(conn));
    let agents = Arc::new(monochrome_daemon::agents::Manager::new(
        db.clone(),
        paths.root().to_path_buf(),
        rx.clone(),
    ));
    let state = Arc::new(AppState {
        db,
        agents,
        token: token.clone(),
        hook_token: format!("hook-{token}"),
        info: DaemonInfo {
            version: "test".into(),
            data_dir: paths.root().display().to_string(),
            schema_version: db::latest_version(),
            started_at_ms: 0,
        },
        shutdown: rx,
    });
    let listener = server::bind(0).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        axum::serve(listener, server::router(state)).await.unwrap();
    });
    (port, token, tx)
}

/// 다음 서버 메시지를 읽어 해석한다
async fn next_message<S>(ws: &mut S) -> ServerMessage
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let message = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("응답 대기 시간 초과")
        .expect("연결이 끊김")
        .expect("수신 오류");
    serde_json::from_str(message.to_text().unwrap()).unwrap()
}

/// 토큰으로 연결해 연결 알림, ping, daemon_info, list_agents, 형식 오류를 차례로 확인한다
#[tokio::test]
async fn websocket_round_trip() {
    let (port, token, _shutdown) = start_server("ws-round-trip").await;
    let url = format!("ws://127.0.0.1:{port}/ws?token={token}");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();

    assert_eq!(
        next_message(&mut ws).await,
        ServerMessage::Event {
            event: DaemonEvent::Connected {
                version: "test".into()
            }
        }
    );

    for (id, request) in [
        (1, Request::Ping),
        (2, Request::DaemonInfo),
        (3, Request::ListAgents),
    ] {
        let text = serde_json::to_string(&ClientMessage { id, request }).unwrap();
        ws.send(Message::Text(text.into())).await.unwrap();
    }
    assert_eq!(
        next_message(&mut ws).await,
        ServerMessage::Response {
            id: 1,
            body: ResponseBody::Pong
        }
    );
    match next_message(&mut ws).await {
        ServerMessage::Response {
            id: 2,
            body: ResponseBody::DaemonInfo(info),
        } => assert_eq!(info.schema_version, db::latest_version()),
        other => panic!("daemon_info 응답이 아님: {other:?}"),
    }
    assert_eq!(
        next_message(&mut ws).await,
        ServerMessage::Response {
            id: 3,
            body: ResponseBody::Agents { agents: vec![] }
        }
    );

    ws.send(Message::Text("not json".into())).await.unwrap();
    match next_message(&mut ws).await {
        ServerMessage::Error {
            id: None,
            code: ErrorCode::BadRequest,
            ..
        } => {}
        other => panic!("형식 오류 응답이 아님: {other:?}"),
    }
}

/// 토큰이 없거나 틀리면 연결이 거부되는지 확인한다
#[tokio::test]
async fn websocket_requires_token() {
    let (port, _token, _shutdown) = start_server("ws-token").await;
    for url in [
        format!("ws://127.0.0.1:{port}/ws"),
        format!("ws://127.0.0.1:{port}/ws?token=wrong"),
    ] {
        let err = tokio_tungstenite::connect_async(url).await.unwrap_err();
        match err {
            tokio_tungstenite::tungstenite::Error::Http(response) => {
                assert_eq!(response.status(), 401)
            }
            other => panic!("401이 아님: {other:?}"),
        }
    }
}

/// HTTP 승인 훅도 토큰이 없으면 거부하고, 등록되지 않은 세션은 받아들이지 않는다
#[tokio::test]
async fn permission_hook_requires_token_and_active_session() {
    let (port, token, _shutdown) = start_server("hook-token").await;
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/hooks/claude/missing");
    let response = client
        .post(&url)
        .json(&serde_json::json!({"hook_event_name":"PermissionRequest"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 401);
    let response = client
        .post(&url)
        .bearer_auth(format!("hook-{token}"))
        .json(&serde_json::json!({"hook_event_name":"PermissionRequest"}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 400);
}

/// 종료 신호를 보내면 열린 연결이 닫히는지 확인한다
#[tokio::test]
async fn shutdown_closes_connections() {
    let (port, token, shutdown) = start_server("ws-shutdown").await;
    let url = format!("ws://127.0.0.1:{port}/ws?token={token}");
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    let _ = next_message(&mut ws).await; // 연결 알림

    shutdown.send(true).unwrap();
    let closed = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(Ok(message)) = ws.next().await {
            if message.is_close() {
                return true;
            }
        }
        true
    })
    .await;
    assert_eq!(closed, Ok(true), "종료 신호 뒤 연결이 닫혀야 한다");
}

/// 실제 실행 파일을 띄워 준비 완료 줄을 확인하고, 표준 입력을 닫으면 종료하는지 확인한다
#[test]
fn binary_announces_ready_and_exits_when_stdin_closes() {
    let dir = temp_dir("binary");
    let mut child = Command::new(env!("CARGO_BIN_EXE_monochrome-daemon"))
        .args(["--data-dir"])
        .arg(&dir)
        .arg("--watch-stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    match serde_json::from_str::<DaemonStdout>(&line).unwrap() {
        DaemonStdout::Ready { port, token, .. } => {
            assert_ne!(port, 0);
            assert_eq!(token.len(), 64);
        }
    }
    assert!(dir.join("config.toml").exists(), "설정 파일이 생겨야 한다");
    assert!(
        dir.join("monochrome.db").exists(),
        "데이터베이스가 생겨야 한다"
    );

    drop(child.stdin.take()); // 표준 입력을 닫는다
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "정상 종료해야 한다: {status}");
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            panic!("표준 입력을 닫은 뒤 10초 안에 종료하지 않음");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
