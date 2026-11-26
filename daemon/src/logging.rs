//! 로그 설정: 표준 오류(stderr)와 데이터 폴더의 `logs/daemon.log.<날짜>`에 함께 쓴다.
//!
//! 표준 출력(stdout)은 앱과의 약속(준비 완료 줄)에 쓰므로 로그를 쓰지 않는다.

use std::path::Path;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// 로그를 시작한다. 돌려받은 guard를 버리면 파일에 남은 로그가 쓰이지 않으므로 끝까지 들고 있어야 한다.
/// 로그 수준은 환경변수 `RUST_LOG`가 있으면 그 값을, 없으면 `level`을 쓴다.
pub fn init(logs_dir: &Path, level: &str) -> WorkerGuard {
    let file_appender = tracing_appender::rolling::daily(logs_dir, "daemon.log");
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));

    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(file_writer),
        )
        .init();

    guard
}
