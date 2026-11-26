//! 테스트를 실행하지 않고 Rust 통신 타입에서 TypeScript 파일을 갱신한다.
use monochrome_shared::*;
use ts_rs::{Config, TS};

/// 요청·응답에 연결된 모든 타입을 지정된 export 폴더로 생성한다
fn main() -> Result<(), ts_rs::ExportError> {
    let config = Config::from_env();
    ClientMessage::export_all(&config)?;
    ServerMessage::export_all(&config)?;
    DaemonStdout::export_all(&config)
}
