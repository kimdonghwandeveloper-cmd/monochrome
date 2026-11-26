//! 데몬 프로세스 실행과 정리.

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use monochrome_shared::DaemonStdout;
use serde::Serialize;

/// 데몬 실행 파일 위치를 바꾸는 환경변수 (없으면 앱 실행 파일 옆에서 찾는다)
const DAEMON_PATH_ENV: &str = "MONOCHROME_DAEMON_PATH";
/// 데몬이 준비 완료 줄을 쓸 때까지 기다리는 최대 시간
const READY_TIMEOUT: Duration = Duration::from_secs(15);
/// 앱 종료 때 데몬이 스스로 끝나기를 기다리는 최대 시간
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
/// 오류 설명에 붙일 데몬 표준 오류의 최근 줄 수
const STDERR_TAIL_LINES: usize = 20;

/// 화면에 넘기는 데몬 연결 정보
#[derive(Debug, Clone, Serialize)]
pub struct DaemonConnection {
    /// 데몬 포트 (127.0.0.1)
    pub port: u16,
    /// WebSocket 연결 토큰
    pub token: String,
}

/// 실행 중인 데몬
pub struct DaemonProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    connection: DaemonConnection,
}

impl DaemonProcess {
    /// 데몬을 실행하고 준비 완료 줄을 기다린다.
    /// 제시간에 준비되지 않으면 데몬을 끝내고, 데몬이 표준 오류에 남긴 내용을 붙여 오류를 돌려준다.
    pub fn spawn() -> io::Result<Self> {
        let path = daemon_path()?;
        let mut command = Command::new(&path);
        command
            .arg("--watch-stdin")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_console_window(&mut command);
        let mut child = command
            .spawn()
            .map_err(|e| io::Error::new(e.kind(), format!("{} 실행 실패: {e}", path.display())))?;

        let stderr_tail = collect_stderr(&mut child);
        let ready = wait_for_ready(&mut child);
        match ready {
            Ok(connection) => Ok(Self {
                stdin: child.stdin.take(),
                child,
                connection,
            }),
            Err(reason) => {
                let _ = child.kill();
                let _ = child.wait();
                let tail = stderr_tail
                    .lock()
                    .map(|lines| lines.iter().cloned().collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                Err(io::Error::other(if tail.is_empty() {
                    reason
                } else {
                    format!("{reason}\n데몬 출력:\n{tail}")
                }))
            }
        }
    }

    /// 화면에 넘길 연결 정보
    pub fn connection(&self) -> &DaemonConnection {
        &self.connection
    }

    /// 데몬을 정리한다: 표준 입력을 닫아 스스로 끝나게 하고, 제때 끝나지 않으면 강제로 끝낸다
    pub fn shutdown(&mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + EXIT_TIMEOUT;
        while Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        eprintln!("데몬이 제때 끝나지 않아 강제로 종료함");
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for DaemonProcess {
    /// 어떤 경로로든 앱이 데몬을 놓으면 정리한다 (이미 끝났으면 아무것도 하지 않는다)
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            self.shutdown();
        }
    }
}

/// 데몬 실행 파일 경로를 정한다: 환경변수 → 앱 실행 파일과 같은 폴더
fn daemon_path() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os(DAEMON_PATH_ENV) {
        return Ok(PathBuf::from(path));
    }
    let exe = std::env::current_exe()?;
    let dir = exe
        .parent()
        .ok_or_else(|| io::Error::other("앱 실행 파일 폴더를 알 수 없다"))?;
    let path = dir.join(format!("monochrome-daemon{}", std::env::consts::EXE_SUFFIX));
    if path.exists() {
        Ok(path)
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "데몬 실행 파일이 없다: {} (cargo build -p monochrome-daemon 필요)",
                path.display()
            ),
        ))
    }
}

/// Windows에서 데몬 콘솔 창이 뜨지 않게 한다 (다른 OS에서는 아무것도 하지 않는다)
fn hide_console_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// 데몬 표준 오류를 별도 스레드에서 읽어 최근 줄만 보관한다 (파이프가 차서 데몬이 멈추지 않게 계속 비운다)
fn collect_stderr(child: &mut Child) -> Arc<Mutex<VecDeque<String>>> {
    let tail = Arc::new(Mutex::new(VecDeque::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if let Ok(mut lines) = tail.lock() {
                    if lines.len() == STDERR_TAIL_LINES {
                        lines.pop_front();
                    }
                    lines.push_back(line);
                }
            }
        });
    }
    tail
}

/// 데몬 표준 출력에서 준비 완료 줄을 기다린다. 읽기는 별도 스레드에서 하고 여기서는 시간 제한만 둔다
fn wait_for_ready(child: &mut Child) -> Result<DaemonConnection, String> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "데몬 표준 출력을 열지 못했다".to_string())?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(stdout);
        let mut line = String::new();
        let result = match reader.read_line(&mut line) {
            Ok(0) => Err("데몬이 준비되기 전에 종료됐다".to_string()),
            Ok(_) => parse_ready_line(&line),
            Err(e) => Err(format!("데몬 출력 읽기 실패: {e}")),
        };
        let _ = tx.send(result);
        // 이후 출력은 쓰지 않지만, 파이프가 차지 않도록 계속 비운다
        let _ = io::copy(&mut reader, &mut io::sink());
    });
    rx.recv_timeout(READY_TIMEOUT).unwrap_or_else(|_| {
        Err(format!(
            "데몬이 {}초 안에 준비되지 않았다",
            READY_TIMEOUT.as_secs()
        ))
    })
}

/// 준비 완료 줄(JSON)을 읽어 연결 정보로 바꾼다
fn parse_ready_line(line: &str) -> Result<DaemonConnection, String> {
    match serde_json::from_str::<DaemonStdout>(line.trim()) {
        Ok(DaemonStdout::Ready { port, token, .. }) => Ok(DaemonConnection { port, token }),
        Err(e) => Err(format!(
            "데몬 준비 줄을 읽지 못했다: {e} (받은 내용: {})",
            line.trim()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 데몬이 쓰는 준비 완료 줄을 읽을 수 있는지 확인한다
    #[test]
    fn parses_ready_line() {
        let line =
            "{\"event\":\"ready\",\"port\":51234,\"token\":\"abc\",\"version\":\"0.1.0\"}\r\n";
        let connection = parse_ready_line(line).unwrap();
        assert_eq!(connection.port, 51234);
        assert_eq!(connection.token, "abc");
    }

    /// 준비 완료 줄이 아니면 받은 내용을 담아 오류를 돌려주는지 확인한다
    #[test]
    fn rejects_other_output() {
        let err = parse_ready_line("hello").unwrap_err();
        assert!(err.contains("hello"));
    }
}
