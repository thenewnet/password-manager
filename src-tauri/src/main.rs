#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod clipboard;
mod commands;
mod host;
mod state;

use std::{thread, time::Duration};

use state::{App, Shared};
use tauri::{Manager, RunEvent, WindowEvent};

fn main() {
    if host::launched_by_browser() {
        return host::relay();
    }
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let base = host::base_dir();
            create_private_dir(&base)?;
            let shared = App::start(app.handle().clone(), base.clone());
            // Không có cầu nối thì chỉ mất phần tự điền, ứng dụng vẫn phải mở được.
            if let Err(e) = bridge::start(shared.clone()) {
                eprintln!("Không mở được cầu nối trình duyệt: {e}");
            }
            if host::is_installed(&base) {
                let _ = host::install(&base);
            }
            app.manage(shared);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::activity,
            commands::suggest_folders,
            commands::pick_folder,
            commands::use_folder,
            commands::pick_google_client,
            commands::google_login,
            commands::google_cancel,
            commands::google_use_folder,
            commands::create_vault,
            commands::join_vault,
            commands::join_with_recovery,
            commands::unlock,
            commands::unlock_with_recovery,
            commands::lock_command,
            commands::change_storage,
            commands::reconnect_google,
            commands::forget_vault,
            commands::list_entries,
            commands::get_entry,
            commands::get_entry_data,
            commands::save_entry,
            commands::set_trashed,
            commands::purge_entry,
            commands::restore_revision,
            commands::reveal_secret,
            commands::copy_secret,
            commands::copy_text,
            commands::pick_files,
            commands::add_files,
            commands::preview_file,
            commands::copy_file,
            commands::export_file,
            commands::delete_file,
            commands::generate_password,
            commands::save_text,
            commands::change_password,
            commands::new_recovery_code,
            commands::set_preferences,
            commands::sync_now,
            commands::open_url,
            commands::install_extension,
            commands::list_browsers,
            commands::remove_browser,
            commands::pending_pair,
            commands::answer_pair,
        ])
        .on_window_event(|window, event| {
            // Còn thay đổi chưa lên Drive thì ẩn cửa sổ và đồng bộ nốt rồi mới thoát.
            if let WindowEvent::CloseRequested { api, .. } = event {
                let shared = window.state::<Shared>().inner().clone();
                if shared.has_unsynced() {
                    api.prevent_close();
                    let _ = window.hide();
                    let handle = window.app_handle().clone();
                    thread::spawn(move || {
                        let worker = thread::spawn(move || shared.sync());
                        for _ in 0..150 {
                            if worker.is_finished() {
                                break;
                            }
                            thread::sleep(Duration::from_millis(100));
                        }
                        handle.exit(0);
                    });
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("không khởi động được Smart Vault");
    app.run(|handle, event| {
        if let RunEvent::Exit = event {
            handle.state::<Shared>().clipboard.clear_now();
        }
    });
}

fn create_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
