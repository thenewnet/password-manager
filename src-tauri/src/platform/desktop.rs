use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use arboard::Clipboard;
use tauri::{Builder, Manager, WindowEvent, Wry};
use tauri_plugin_dialog::DialogExt;
use vault_core::{files::MAX_FILE_BYTES, store::write_atomic, Error, Result};
use zeroize::Zeroizing;

use super::{LoadedFile, PhoneInfo};
use crate::state::{App, Shared};

pub use crate::host::install as install_extension;

pub const NAME: &str = "desktop";

pub fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    builder
        // Phải đăng ký trước các plugin khác thì lần mở thứ hai mới dừng sớm được.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .on_window_event(|window, event| {
            // Còn thay đổi chưa lên Drive thì ẩn cửa sổ và đồng bộ nốt rồi mới thoát.
            let WindowEvent::CloseRequested { api, .. } = event else {
                return;
            };
            let shared = window.state::<Shared>().inner().clone();
            if !shared.has_unsynced() {
                return;
            }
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
        })
}

// ---------- File ----------

pub fn pick_folder(app: &App) -> Result<Option<PathBuf>> {
    let picked = app.handle()?.dialog().file().blocking_pick_folder();
    Ok(picked.and_then(|p| p.into_path().ok()))
}

pub fn pick_files(app: &App, only_json: bool) -> Result<Vec<LoadedFile>> {
    let dialog = app.handle()?.dialog().file();
    let picked = if only_json {
        dialog
            .add_filter("JSON", &["json"])
            .blocking_pick_file()
            .map(|f| vec![f])
    } else {
        dialog.blocking_pick_files()
    };
    let paths: Vec<PathBuf> = picked
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    load_files(&paths)
}

/// Đọc hết trước khi ghi vào kho, để một file lỗi không để lại mục dở dang.
pub fn load_files(paths: &[PathBuf]) -> Result<Vec<LoadedFile>> {
    paths.iter().map(|path| load_file(path)).collect()
}

fn load_file(path: &Path) -> Result<LoadedFile> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let meta = fs::metadata(path)?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!(
            "{name} là thư mục. Hãy chọn từng file."
        )));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(Error::FileTooLarge {
            name,
            max_mb: MAX_FILE_BYTES / 1024 / 1024,
        });
    }
    Ok((name, Zeroizing::new(fs::read(path)?)))
}

/// Trả về `false` nếu người dùng bấm huỷ.
pub fn save_as(app: &App, name: &str, content: &[u8]) -> Result<bool> {
    let target = app
        .handle()?
        .dialog()
        .file()
        .set_file_name(name)
        .blocking_save_file()
        .and_then(|p| p.into_path().ok());
    match target {
        Some(path) => write_atomic(&path, content).map(|_| true),
        None => Ok(false),
    }
}

// ---------- Clipboard ----------

/// Giữ lại vì trên Linux nội dung biến mất khi đối tượng này bị huỷ.
#[derive(Default)]
pub struct Board(Option<Clipboard>);

impl Board {
    pub fn set(&mut self, text: &str, sensitive: bool) -> Result<()> {
        let fail = |_| Error::Invalid("Không ghi được vào clipboard.".into());
        if self.0.is_none() {
            self.0 = Some(Clipboard::new().map_err(fail)?);
        }
        let set = self.0.as_mut().expect("vừa khởi tạo").set();
        let set = if sensitive {
            hide_from_history(set)
        } else {
            set
        };
        set.text(text).map_err(fail)
    }

    /// Chỉ xoá nếu clipboard vẫn còn đúng nội dung này.
    pub fn clear(&mut self, text: &str) {
        if let Some(board) = self.0.as_mut() {
            if board.get_text().is_ok_and(|now| now == text) {
                let _ = board.clear();
            }
        }
    }
}

/// Không cho lịch sử clipboard (Win+V) và clipboard đám mây lưu lại mật khẩu.
#[cfg(target_os = "windows")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtWindows;
    set.exclude_from_history()
        .exclude_from_cloud()
        .exclude_from_monitoring()
}

#[cfg(target_os = "macos")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtApple;
    set.exclude_from_history()
}

#[cfg(target_os = "linux")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtLinux;
    set.exclude_from_history()
}

// ---------- Chỉ có trên điện thoại ----------

fn phone_only<T>() -> Result<T> {
    Err(Error::Invalid("Chỉ có trên điện thoại.".into()))
}

pub fn phone_info(_: &App) -> Result<PhoneInfo> {
    Ok(PhoneInfo::default())
}

pub fn set_biometric(_: &App, _: bool) -> Result<()> {
    phone_only()
}

pub fn unlock_biometric(_: &App) -> Result<()> {
    phone_only()
}

pub fn open_autofill_settings(_: &App) -> Result<()> {
    phone_only()
}

pub fn forget(_: &App) {}
