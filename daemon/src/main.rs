//! Monochrome 데몬 실행 파일.
//!
//! 사용법: `monochrome-daemon [--data-dir <폴더>] [--port <포트>] [--watch-stdin]`
//! - `--data-dir`: 데이터 폴더 (없으면 `MONOCHROME_HOME`, 그것도 없으면 OS 기본 폴더)
//! - `--port`: 설정 파일의 포트 대신 쓸 포트 (0이면 자동)
//! - `--watch-stdin`: 표준 입력이 닫히면 종료한다. 앱이 데몬을 실행할 때 쓴다
//!   (앱이 비정상 종료되어도 데몬이 남지 않게 하기 위함)
//!
//! 준비가 끝나면 표준 출력에 `{"event":"ready","port":..,"token":..,"version":..}` 한 줄을 쓴다.

use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use monochrome_daemon::config::Config;
use monochrome_daemon::paths::DataPaths;
use monochrome_daemon::server::{self, AppState};
use monochrome_daemon::{VERSION, db, logging, now_ms};
use monochrome_shared::{DaemonInfo, DaemonStdout};
use tokio::sync::{oneshot, watch};

/// 명령줄 인자
#[derive(Debug, Default)]
struct Args {
    data_dir: Option<PathBuf>,
    port: Option<u16>,
    watch_stdin: bool,
}

/// 명령줄 인자를 읽는다. 모르는 인자가 있으면 오류 문자열을 돌려준다
fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => {
                let value = args.next().ok_or("--data-dir 뒤에 폴더가 필요하다")?;
                parsed.data_dir = Some(PathBuf::from(value));
            }
            "--port" => {
                let value = args.next().ok_or("--port 뒤에 숫자가 필요하다")?;
                parsed.port = Some(value.parse().map_err(|_| format!("잘못된 포트: {value}"))?);
            }
            "--watch-stdin" => parsed.watch_stdin = true,
            other => return Err(format!("모르는 인자: {other}")),
        }
    }
    Ok(parsed)
}

/// 표준 입력이 닫히면 신호를 보내는 스레드를 띄운다.
/// tokio의 stdin 대신 일반 스레드를 써서, 종료할 때 런타임이 이 읽기를 기다리지 않게 한다.
fn watch_stdin() -> oneshot::Receiver<()> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let mut stdin = io::stdin();
        let mut buf = [0u8; 256];
        while matches!(stdin.read(&mut buf), Ok(n) if n > 0) {}
        let _ = tx.send(());
    });
    rx
}

/// 종료 신호(Ctrl+C, 또는 `--watch-stdin`일 때 표준 입력 닫힘)를 기다린다
async fn wait_for_shutdown(stdin_closed: Option<oneshot::Receiver<()>>) {
    let stdin = async {
        match stdin_closed {
            Some(rx) => {
                let _ = rx.await;
            }
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => tracing::info!("Ctrl+C로 종료"),
        _ = stdin => tracing::info!("표준 입력이 닫혀 종료"),
    }
}

/// 준비 완료 줄을 표준 출력에 쓴다
fn announce_ready(port: u16, token: &str) -> io::Result<()> {
    let line = serde_json::to_string(&DaemonStdout::Ready {
        port,
        token: token.to_string(),
        version: VERSION.to_string(),
    })?;
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{line}")?;
    stdout.flush()
}

/// 데몬을 준비하고 종료 신호가 올 때까지 서버를 실행한다
async fn run(args: Args) -> io::Result<()> {
    let paths = DataPaths::resolve(args.data_dir)?;
    paths.ensure()?;
    let config = Config::load_or_create(&paths.config_file())?;
    let _log_guard = logging::init(&paths.logs_dir(), &config.log.level);
    tracing::info!(version = VERSION, data_dir = %paths.root().display(), "데몬 시작");

    let conn = db::open(&paths.database_file()).map_err(io::Error::other)?;
    let schema_version = db::schema_version(&conn).map_err(io::Error::other)?;

    let stdin_closed = args.watch_stdin.then(watch_stdin);
    let token = server::new_token()?;
    let listener = server::bind(args.port.unwrap_or(config.server.port)).await?;
    let port = listener.local_addr()?.port();
    // 앱 전용 훅만 이 토큰을 환경변수로 전달받는다. 사용자 설정에는 기록하지 않는다.
    // 자식 프로세스 환경은 실행 시 직접 구성한다.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    // 이전 데몬이 비정상 종료됐을 때 남은 실행 상태를 정리한다.
    conn.execute("UPDATE sessions SET status='stopped',ended_at=?1 WHERE status IN ('starting','running','waiting')", [now_ms()]).map_err(io::Error::other)?;
    conn.execute(
        "UPDATE notifications SET resolved_at=?1 WHERE kind='approval' AND resolved_at IS NULL",
        [now_ms()],
    )
    .map_err(io::Error::other)?;
    let db = Arc::new(Mutex::new(conn));
    let agents = Arc::new(monochrome_daemon::agents::Manager::new(
        db.clone(),
        paths.root().to_path_buf(),
        shutdown_rx.clone(),
    ));
    agents.configure_hook(port, token.clone());
    let state = Arc::new(AppState {
        db,
        agents: agents.clone(),
        token: token.clone(),
        info: DaemonInfo {
            version: VERSION.to_string(),
            data_dir: paths.root().display().to_string(),
            schema_version,
            started_at_ms: now_ms(),
        },
        shutdown: shutdown_rx.clone(),
    });

    let mut graceful = shutdown_rx;
    let server_task = tokio::spawn(async move {
        axum::serve(listener, server::router(state))
            .with_graceful_shutdown(async move {
                let _ = graceful.wait_for(|stop| *stop).await;
            })
            .await
    });

    announce_ready(port, &token)?;
    tracing::info!(port, "서버 준비 완료");

    wait_for_shutdown(stdin_closed).await;
    let _ = shutdown_tx.send(true);
    if tokio::time::timeout(Duration::from_secs(3), agents.wait_stopped())
        .await
        .is_err()
    {
        tracing::warn!("에이전트 종료 대기 시간 초과");
    }
    // 열린 연결이 정리되기를 잠깐 기다리고, 넘으면 그대로 끝낸다
    match tokio::time::timeout(Duration::from_secs(3), server_task).await {
        Ok(Ok(Err(e))) => tracing::error!(error = %e, "서버 오류"),
        Err(_) => tracing::warn!("서버 종료 대기 시간 초과"),
        _ => {}
    }
    tracing::info!("데몬 종료");
    Ok(())
}

/// 인자를 읽고 데몬을 실행한다. 실패하면 이유를 표준 오류에 쓰고 종료 코드 1로 끝낸다
#[tokio::main]
async fn main() {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("{message}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(args).await {
        eprintln!("데몬 실행 실패: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 문자열 목록을 인자처럼 넘겨 읽는다
    fn parse(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    /// 모든 인자를 읽을 수 있는지 확인한다
    #[test]
    fn parses_all_flags() {
        let args = parse(&["--data-dir", "D:/x", "--port", "4000", "--watch-stdin"]).unwrap();
        assert_eq!(args.data_dir, Some(PathBuf::from("D:/x")));
        assert_eq!(args.port, Some(4000));
        assert!(args.watch_stdin);
    }

    /// 잘못된 인자는 오류로 알려 주는지 확인한다
    #[test]
    fn rejects_bad_flags() {
        assert!(parse(&["--port", "abc"]).is_err());
        assert!(parse(&["--data-dir"]).is_err());
        assert!(parse(&["--unknown"]).is_err());
    }
}
