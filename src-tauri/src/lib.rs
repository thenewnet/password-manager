mod clipboard;
mod commands;
mod platform;
mod state;

#[cfg(desktop)]
mod bridge;
#[cfg(desktop)]
mod host;

#[cfg(desktop)]
use state::App;
use state::Shared;
use tauri::Manager;

/// Điểm vào của file chạy trên máy tính.
#[cfg(desktop)]
pub fn main() {
    if host::launched_by_browser() {
        return host::relay();
    }
    run();
}

#[cfg(mobile)]
pub fn main() {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_opener::init());
    let app = platform::configure(builder)
        .setup(|app| {
            let shared = open_state()?;
            shared.attach_handle(app.handle().clone());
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
            commands::attach_picked,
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
            commands::phone_qr,
            commands::accept_invite,
            commands::phone_info,
            commands::set_biometric,
            commands::unlock_biometric,
            commands::open_autofill_settings,
        ])
        .build(tauri::generate_context!())
        .expect("không khởi động được Smart Vault");
    app.run(|_handle, _event| {
        // Trên Android lệnh này phải chờ luồng giao diện, mà đây chính là luồng giao diện.
        #[cfg(desktop)]
        if let tauri::RunEvent::Exit = _event {
            _handle.state::<Shared>().clipboard.clear_now();
        }
    });
}

#[cfg(mobile)]
fn open_state() -> vault_core::Result<Shared> {
    platform::shared()
}

#[cfg(desktop)]
fn open_state() -> vault_core::Result<Shared> {
    let base = host::base_dir();
    create_private_dir(&base)?;
    let shared = App::start(base.clone());
    // Không có cầu nối thì chỉ mất phần tự điền, ứng dụng vẫn phải mở được.
    if let Err(e) = bridge::start(shared.clone()) {
        eprintln!("Không mở được cầu nối trình duyệt: {e}");
    }
    if host::is_installed(&base) {
        let _ = host::install(&base);
    }
    Ok(shared)
}

#[cfg(desktop)]
fn create_private_dir(path: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}
