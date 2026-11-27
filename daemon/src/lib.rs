//! Monochrome 데몬 라이브러리. 실행 파일(`main.rs`)과 통합 테스트가 함께 쓴다.

pub mod agents;
pub mod approvals;
pub mod attachments;
pub mod config;
pub mod db;
pub mod logging;
pub mod paths;
pub mod repository;
pub mod server;
pub mod tasks;

use std::time::{SystemTime, UNIX_EPOCH};

/// 데몬 버전 (Cargo.toml의 버전)
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 현재 시각을 Unix 밀리초로 돌려준다
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    /// 테스트용 빈 폴더를 빌드 폴더(target/test-tmp) 안에 만든다.
    /// C 드라이브의 임시 폴더를 쓰지 않도록 테스트 실행 파일 위치를 기준으로 한다.
    pub fn temp_dir(name: &str) -> PathBuf {
        let exe = std::env::current_exe().expect("테스트 실행 파일 위치");
        // target/debug/deps/<테스트>.exe → target
        let target = exe.ancestors().nth(3).expect("target 폴더").to_path_buf();
        let dir = target.join("test-tmp").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("테스트 폴더 생성");
        dir
    }
}
