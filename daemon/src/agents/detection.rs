//! PATH 탐색과 공식 CLI 로그인 확인. 사용자 인증 파일을 읽거나 변경하지 않는다.
use monochrome_shared::{AgentKind, Detection};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;

/// PATH 전체에서 exe를 먼저 찾고, 없을 때만 cmd를 선택한다
pub fn find_cli(name: &str) -> Option<PathBuf> {
    find_in(
        name,
        &std::env::split_paths(&std::env::var_os("PATH")?).collect::<Vec<_>>(),
    )
}

/// 주어진 경로 목록에서 실행 파일을 우선순위대로 찾는다
fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let suffixes = if cfg!(windows) {
        vec![".exe", ".cmd"]
    } else {
        vec![""]
    };
    suffixes
        .into_iter()
        .flat_map(|ext| dirs.iter().map(move |dir| dir.join(format!("{name}{ext}"))))
        .find(|path| path.is_file())
}

/// Windows 배치 래퍼는 셸 확장 글자를 거부하고 cmd로 실행한다. 실제 프롬프트는 stdin으로 보낸다.
pub fn command(path: &Path, args: &[String]) -> Result<Command, String> {
    let is_cmd = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd"));
    let mut command = if is_cmd {
        let path_text = path.to_string_lossy();
        if std::iter::once(path_text.as_ref())
            .chain(args.iter().map(String::as_str))
            .any(|s| s.contains(['"', '%', '!', '&', '|', '<', '>', '^', '\r', '\n']))
        {
            return Err(
                ".cmd 실행 인자에 셸 확장 문자가 있습니다. 공식 .exe CLI를 사용하세요".into(),
            );
        }
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/s", "/c"]);
        let quoted = std::iter::once(path_text.as_ref())
            .chain(args.iter().map(String::as_str))
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(" ");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.as_std_mut().raw_arg(format!("\"{quoted}\""));
        }
        #[cfg(not(windows))]
        c.arg(quoted);
        c
    } else {
        let mut c = Command::new(path);
        c.args(args);
        c
    };
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(command)
}

/// 시간 제한을 두고 설치 확인 명령의 결과를 읽는다
async fn probe(path: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let mut cmd = command(
        path,
        &args.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
    )?;
    let out = tokio::time::timeout(Duration::from_secs(5), cmd.output())
        .await
        .map_err(|_| "CLI 확인 시간 초과".to_string())?
        .map_err(|e| e.to_string())?;
    Ok((
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    ))
}

/// Claude와 Codex 설치·로그인 및 Ollama 모델을 동시에 확인한다
pub async fn detect() -> Vec<Detection> {
    let (claude, codex, ollama) = tokio::join!(
        detect_cli(AgentKind::Claude),
        detect_cli(AgentKind::Codex),
        detect_ollama()
    );
    vec![claude, codex, ollama]
}

/// 공식 인증 상태 명령의 종료 코드와 JSON을 확인한다
pub async fn detect_cli(kind: AgentKind) -> Detection {
    let name = kind.as_str();
    let mut result = Detection {
        kind,
        path: None,
        version: None,
        logged_in: false,
        detail: format!("{name} CLI가 PATH에 없습니다"),
        models: vec![],
    };
    let Some(path) = find_cli(name) else {
        return result;
    };
    result.path = Some(path.display().to_string());
    let version = probe(&path, &["--version"]).await;
    result.version = version
        .ok()
        .filter(|(ok, _)| *ok)
        .map(|(_, s)| s.trim().to_string());
    let args = if kind == AgentKind::Claude {
        vec!["auth", "status"]
    } else {
        vec!["login", "status"]
    };
    match probe(&path, &args).await {
        Ok((success, text)) => {
            result.logged_in = success
                && (kind != AgentKind::Claude
                    || serde_json::from_str::<serde_json::Value>(&text)
                        .ok()
                        .is_some_and(|v| v["loggedIn"] == true));
            result.detail = if result.logged_in {
                "설치와 로그인이 확인되었습니다".into()
            } else {
                format!(
                    "공식 터미널에서 `{name} {}`을 실행하세요",
                    if kind == AgentKind::Claude {
                        "auth login"
                    } else {
                        "login"
                    }
                )
            };
        }
        Err(e) => result.detail = e,
    }
    result
}

/// 고정된 loopback 주소로 Ollama 모델 목록을 읽는다
pub async fn ollama_models() -> Result<Vec<String>, String> {
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .map_err(|e| e.to_string())?
        .get("http://127.0.0.1:11434/api/tags")
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let value: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    Ok(value["models"]
        .as_array()
        .ok_or("Ollama 모델 목록 형식이 바뀌었습니다")?
        .iter()
        .filter_map(|m| m["name"].as_str().map(String::from))
        .collect())
}

/// 모델 다운로드 없이 Ollama의 연결 가능 여부를 알린다
async fn detect_ollama() -> Detection {
    let mut d = Detection {
        kind: AgentKind::Ollama,
        path: None,
        version: None,
        logged_in: false,
        detail: String::new(),
        models: vec![],
    };
    match ollama_models().await {
        Ok(models) => {
            d.logged_in = !models.is_empty();
            d.models = models;
            d.detail = if d.logged_in {
                "로컬 대화용 모델 · 사용량 한도 없음".into()
            } else {
                "모델이 없습니다. Ollama의 OLLAMA_MODELS를 D 드라이브로 바꾼 다음 공식 CLI에서 모델을 받으세요".into()
            };
        }
        Err(_) => d.detail = "Ollama를 실행하세요 (127.0.0.1:11434)".into(),
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    /// PATH 앞의 cmd보다 뒤의 exe가 우선인지 확인한다
    #[test]
    fn exe_before_cmd_and_batch_rejects_expansion() {
        let root = crate::test_support::temp_dir("detect-path");
        let a = root.join("a");
        let b = root.join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        if cfg!(windows) {
            std::fs::write(a.join("codex.cmd"), "").unwrap();
            std::fs::write(b.join("codex.exe"), "").unwrap();
            assert_eq!(find_in("codex", &[a, b.clone()]), Some(b.join("codex.exe")));
        }
        assert!(command(Path::new("x.cmd"), &["hello & whoami".into()]).is_err());
    }

    /// exe가 없는 Windows 환경에서도 cmd 래퍼로 버전을 확인할 수 있는지 검증한다
    #[cfg(windows)]
    #[tokio::test]
    async fn cmd_wrapper_probe() {
        let root = crate::test_support::temp_dir("detect-cmd");
        let path = root.join("agent.cmd");
        std::fs::write(&path, "@echo off\r\necho fixture-cli 1.0\r\n").unwrap();
        let (success, text) = probe(&path, &["--version"]).await.unwrap();
        assert!(success);
        assert_eq!(text.trim(), "fixture-cli 1.0");
    }
}
