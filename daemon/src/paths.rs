//! 데몬이 쓰는 파일 위치 (데이터 폴더와 그 안의 설정·데이터베이스·로그)

use std::io;
use std::path::{Path, PathBuf};

/// 데이터 폴더를 지정하는 환경변수
pub const HOME_ENV: &str = "MONOCHROME_HOME";

/// 데이터 폴더와 그 안의 파일 경로
#[derive(Debug, Clone)]
pub struct DataPaths {
    root: PathBuf,
}

impl DataPaths {
    /// 데이터 폴더를 정한다.
    /// 우선순위: 명령줄 `--data-dir` → 환경변수 `MONOCHROME_HOME` → OS 기본 데이터 폴더/Monochrome
    pub fn resolve(cli_dir: Option<PathBuf>) -> io::Result<Self> {
        let root = cli_dir
            .or_else(|| std::env::var_os(HOME_ENV).map(PathBuf::from))
            .or_else(|| dirs::data_dir().map(|d| d.join("Monochrome")))
            .ok_or_else(|| io::Error::other("데이터 폴더를 정할 수 없다"))?;
        Ok(Self { root })
    }

    /// 이미 정해진 폴더를 그대로 쓴다 (테스트용)
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// 데이터 폴더와 로그 폴더를 만든다 (이미 있으면 그대로 둔다)
    pub fn ensure(&self) -> io::Result<()> {
        std::fs::create_dir_all(self.logs_dir())
    }

    /// 데이터 폴더
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 설정 파일 경로
    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    /// 데이터베이스 파일 경로
    pub fn database_file(&self) -> PathBuf {
        self.root.join("monochrome.db")
    }

    /// 로그 폴더 경로
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }
}
