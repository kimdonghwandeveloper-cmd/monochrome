//! 데몬 설정 파일(`config.toml`).
//!
//! 데몬 자체의 동작(포트, 로그 수준)만 담는다. 화면에서 바꾸는 사용자 설정은
//! 데이터베이스의 `settings` 테이블에 둔다.

use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// 설정 파일이 없을 때 새로 만드는 기본 내용
const DEFAULT_CONFIG: &str = r#"# Monochrome 데몬 설정
# 이 파일을 지우면 다음 실행 때 기본값으로 다시 만든다.

[server]
# 데몬이 여는 로컬 포트 (127.0.0.1). 0이면 빈 포트를 자동으로 고른다.
port = 0

[log]
# 로그 수준: error, warn, info, debug, trace
# 환경변수 RUST_LOG가 있으면 그 값을 우선한다.
level = "info"
"#;

/// 데몬 설정 전체
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// 로컬 서버 설정
    pub server: ServerConfig,
    /// 로그 설정
    pub log: LogConfig,
}

/// 로컬 서버 설정 (기본 포트는 0, 즉 자동)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// 포트 (0이면 자동)
    pub port: u16,
}

/// 로그 설정
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LogConfig {
    /// 로그 수준
    pub level: String,
}

impl Default for LogConfig {
    /// 기본 로그 수준은 info
    fn default() -> Self {
        Self {
            level: "info".into(),
        }
    }
}

impl Config {
    /// 설정 파일을 읽는다. 파일이 없으면 기본 내용으로 만든 뒤 기본값을 돌려준다.
    /// 파일 형식이 틀리면 오류를 돌려주고 파일은 건드리지 않는다.
    pub fn load_or_create(path: &Path) -> io::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                std::fs::write(path, DEFAULT_CONFIG)?;
                Self::parse(DEFAULT_CONFIG)
            }
            Err(e) => Err(e),
        }
    }

    /// TOML 문자열을 설정으로 읽는다
    pub fn parse(text: &str) -> io::Result<Self> {
        toml::from_str(text)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("설정 파일 오류: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 기본 설정 파일 내용이 기본값과 같은지 확인한다
    #[test]
    fn default_file_matches_default_values() {
        assert_eq!(Config::parse(DEFAULT_CONFIG).unwrap(), Config::default());
    }

    /// 일부 값만 적어도 나머지는 기본값으로 채워지는지 확인한다
    #[test]
    fn partial_config_uses_defaults() {
        let config = Config::parse("[server]\nport = 4000\n").unwrap();
        assert_eq!(config.server.port, 4000);
        assert_eq!(config.log.level, "info");
    }

    /// 모르는 키가 있으면 오류로 알려 주는지 확인한다 (오타를 놓치지 않기 위해)
    #[test]
    fn unknown_key_is_error() {
        let err = Config::parse("[server]\nprot = 4000\n").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    /// 파일이 없으면 기본 파일을 만들고, 있으면 고치지 않는지 확인한다
    #[test]
    fn load_or_create_writes_default_once() {
        let dir = crate::test_support::temp_dir("config");
        let path = dir.join("config.toml");

        let first = Config::load_or_create(&path).unwrap();
        assert_eq!(first, Config::default());
        assert!(path.exists());

        std::fs::write(&path, "[log]\nlevel = \"debug\"\n").unwrap();
        let second = Config::load_or_create(&path).unwrap();
        assert_eq!(second.log.level, "debug");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "[log]\nlevel = \"debug\"\n"
        );
    }
}
