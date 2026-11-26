//! Phase 1-4 스파이크: tauri-plugin-notification(2.6 이상)에서 데스크톱 알림의
//! 클릭(`tap`)과 버튼(승인/거부)이 `Notification::on_action`으로 전달되는지 확인한다.
//!
//! 받은 동작은 화면에 표시하고, `MONOCHROME_NOTIFY_LOG`(없으면 임시 폴더) 파일에도 기록한다.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::Write;
use std::path::PathBuf;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::{Action, ActionType, NotificationExt};

/// 동작 기록 파일의 경로를 정한다 (환경변수 우선, 없으면 임시 폴더)
fn log_path() -> PathBuf {
    std::env::var_os("MONOCHROME_NOTIFY_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("monochrome-notify-spike.log"))
}

/// 기록 파일 끝에 한 줄을 덧붙인다 (실패해도 앱은 계속 동작한다)
fn append_log(line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = writeln!(file, "{line}");
    }
}

/// 승인/거부 버튼이 달린 테스트 알림을 한 건 보낸다
fn send_test_notification(app: &AppHandle) -> Result<(), String> {
    app.notification()
        .builder()
        .title("Monochrome 알림 테스트")
        .body("알림 본문을 클릭하거나 승인/거부 버튼을 눌러 보세요.")
        .action_type_id("approval")
        .show()
        .map_err(|e| e.to_string())?;
    append_log("sent");
    Ok(())
}

/// 화면의 버튼에서 호출하는 명령: 테스트 알림을 다시 보낸다
#[tauri::command]
fn notify_again(app: AppHandle) -> Result<(), String> {
    send_test_notification(&app)
}

/// 알림에서 일어난 동작을 기록하고, 창을 앞으로 가져온 뒤 화면에 전달한다
fn handle_action(app: &AppHandle, action_id: &str) {
    append_log(&format!("action: {action_id}"));
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
    let _ = app.emit("notify-action", action_id.to_string());
}

/// 동작 종류(승인/거부)와 처리기를 등록하고 첫 알림을 보낸다
fn setup_notifications(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let approval = ActionType::builder("approval")
        .actions(vec![
            Action::builder("approve", "승인").build(),
            Action::builder("deny", "거부").build(),
        ])
        .build();
    app.notification().register_action_types(vec![approval])?;

    let handle = app.clone();
    app.notification()
        .on_action(move |performed| handle_action(&handle, performed.action_id()))?;

    append_log(&format!(
        "started: permission={:?}",
        app.notification().permission_state()
    ));
    send_test_notification(app)?;
    Ok(())
}

/// 앱을 만들고 알림 플러그인을 붙여 실행한다
fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .invoke_handler(tauri::generate_handler![notify_again])
        .setup(|app| setup_notifications(app.handle()))
        .run(tauri::generate_context!())
        .expect("Tauri 앱 실행 실패");
}
