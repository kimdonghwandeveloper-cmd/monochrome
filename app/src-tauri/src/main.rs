//! Monochrome 데스크톱 앱 (Tauri).
//!
//! 앱이 시작하면 데몬(`monochrome-daemon`)을 실행하고 준비 완료 줄에서 포트와 토큰을 받는다.
//! 화면은 `daemon_connection` 명령으로 그 값을 받아 데몬에 직접 WebSocket으로 연결한다.
//! 앱이 끝나면 데몬의 표준 입력을 닫아 종료시키고, 제때 끝나지 않으면 강제로 끝낸다.
//! 앱이 비정상 종료되어도 표준 입력이 닫히므로 데몬은 스스로 종료한다 (`--watch-stdin`).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod daemon;

use std::sync::Mutex;

use daemon::{DaemonConnection, DaemonProcess};
use tauri::{Manager, RunEvent};

/// 앱이 들고 있는 데몬 상태: 실행 중인 데몬, 또는 실행하지 못한 이유
struct DaemonState(Mutex<Result<DaemonProcess, String>>);

/// 화면에서 부르는 명령: 데몬의 포트와 토큰을 돌려준다 (데몬 실행에 실패했으면 그 이유)
#[tauri::command]
fn daemon_connection(state: tauri::State<'_, DaemonState>) -> Result<DaemonConnection, String> {
    let guard = state
        .0
        .lock()
        .map_err(|_| "데몬 상태 잠금 실패".to_string())?;
    match &*guard {
        Ok(process) => Ok(process.connection().clone()),
        Err(reason) => Err(reason.clone()),
    }
}

/// 앱을 만들고 실행한다. 데몬은 앱이 시작할 때 띄우고 앱이 끝날 때 정리한다
fn main() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let started = DaemonProcess::spawn().map_err(|e| e.to_string());
            if let Err(reason) = &started {
                eprintln!("데몬 실행 실패: {reason}");
            }
            app.manage(DaemonState(Mutex::new(started)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![daemon_connection])
        .build(tauri::generate_context!())
        .expect("Tauri 앱을 만들지 못했다");

    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            let state = handle.state::<DaemonState>();
            if let Ok(mut guard) = state.0.lock()
                && let Ok(process) = &mut *guard
            {
                process.shutdown();
            }
        }
    });
}
