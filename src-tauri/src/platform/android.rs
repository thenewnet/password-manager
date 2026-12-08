//! Phía Rust của bản Android. Phần Kotlin ở `gen/android/app/src/main/java/vn/smartaio/vault`.
//!
//! Giao diện gọi Kotlin qua plugin `VaultPlugin`. Dịch vụ tự điền gọi ngược vào đây qua
//! `Native.call`, dùng chung kho đang mở vì cùng một tiến trình.

use std::{
    fs::File,
    io::{Read, Write},
    os::fd::FromRawFd,
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use jni::{
    objects::{JClass, JString},
    sys::jstring,
    JNIEnv,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{
    plugin::{Builder as PluginBuilder, PluginHandle},
    Builder, Wry,
};
use vault_core::{
    autofill::{self, Page},
    files::MAX_FILE_BYTES,
    model::{EntryData, Kind},
    vault::{self, Vault},
    Error, Result,
};
use zeroize::Zeroizing;

use super::{LoadedFile, PhoneInfo};
use crate::state::{App, Shared};

pub const NAME: &str = "android";

static APP: OnceLock<Shared> = OnceLock::new();
static PLUGIN: OnceLock<PluginHandle<Wry>> = OnceLock::new();

pub fn shared() -> Result<Shared> {
    APP.get()
        .cloned()
        .ok_or_else(|| Error::Invalid("Native.start chưa được gọi.".into()))
}

pub fn configure(builder: Builder<Wry>) -> Builder<Wry> {
    builder.plugin(tauri_plugin_barcode_scanner::init()).plugin(
        PluginBuilder::<Wry>::new("vault")
            .setup(|_, api| {
                let handle = api.register_android_plugin("vn.smartaio.vault", "VaultPlugin")?;
                let _ = PLUGIN.set(handle);
                Ok(())
            })
            .build(),
    )
}

fn ask<T: DeserializeOwned>(command: &str, args: impl Serialize) -> Result<T> {
    let plugin = PLUGIN
        .get()
        .ok_or_else(|| Error::Invalid("Hãy mở ứng dụng Smart Vault trước.".into()))?;
    plugin
        .run_mobile_plugin(command, args)
        .map_err(|e| match e {
            tauri::plugin::mobile::PluginInvokeError::InvokeRejected(r) => Error::Invalid(
                r.message
                    .unwrap_or_else(|| "Thao tác không thành công.".into()),
            ),
            other => Error::Invalid(other.to_string()),
        })
}

// ---------- File: Kotlin mở file rồi trao lại số hiệu (fd) để Rust đọc, ghi ----------

#[derive(Deserialize)]
struct Opened {
    name: String,
    fd: i32,
}

#[derive(Deserialize)]
struct OpenedList {
    files: Vec<Opened>,
}

/// Kotlin đã gọi `detachFd`, nên Rust là chủ duy nhất và phải đóng file.
fn own(fd: i32) -> File {
    unsafe { File::from_raw_fd(fd) }
}

pub fn pick_files(_: &App, only_json: bool) -> Result<Vec<LoadedFile>> {
    let picked: OpenedList = ask("pickFiles", json!({ "multiple": !only_json }))?;
    // Nhận hết quyền sở hữu trước, để lỗi giữa chừng vẫn đóng đủ mọi file.
    let opened: Vec<(String, File)> = picked
        .files
        .into_iter()
        .map(|f| (f.name, own(f.fd)))
        .collect();
    opened
        .into_iter()
        .map(|(name, file)| {
            let mut content = Zeroizing::new(vec![]);
            file.take(MAX_FILE_BYTES + 1).read_to_end(&mut content)?;
            if content.len() as u64 > MAX_FILE_BYTES {
                return Err(Error::FileTooLarge {
                    name,
                    max_mb: MAX_FILE_BYTES / 1024 / 1024,
                });
            }
            Ok((name, content))
        })
        .collect()
}

pub fn save_as(_: &App, name: &str, content: &[u8]) -> Result<bool> {
    let target: OpenedList = ask("saveFile", json!({ "name": name }))?;
    let Some(target) = target.files.into_iter().next() else {
        return Ok(false);
    };
    let mut file = own(target.fd);
    file.write_all(content)?;
    file.flush()?;
    Ok(true)
}

pub fn load_files(_: &[PathBuf]) -> Result<Vec<LoadedFile>> {
    desktop_only()
}

pub fn pick_folder(_: &App) -> Result<Option<PathBuf>> {
    desktop_only()
}

pub fn install_extension(_: &Path) -> Result<PathBuf> {
    desktop_only()
}

fn desktop_only<T>() -> Result<T> {
    Err(Error::Invalid("Chỉ có trên máy tính.".into()))
}

// ---------- Clipboard ----------

#[derive(Default)]
pub struct Board;

impl Board {
    pub fn set(&mut self, text: &str, sensitive: bool) -> Result<()> {
        ask::<Value>("copy", json!({ "text": text, "sensitive": sensitive })).map(|_| ())
    }

    /// Android không cho ứng dụng chạy nền đọc clipboard, nên không so được nội dung trước khi xoá.
    pub fn clear(&mut self, _: &str) {
        let _ = ask::<Value>("clearClipboard", json!({}));
    }
}

// ---------- Vân tay và tự điền ----------

pub fn phone_info(_: &App) -> Result<PhoneInfo> {
    ask("info", json!({}))
}

pub fn set_biometric(_: &App, on: bool) -> Result<()> {
    ask::<Value>("setBiometric", json!({ "on": on })).map(|_| ())
}

pub fn unlock_biometric(_: &App) -> Result<()> {
    ask::<Value>("unlockBiometric", json!({})).map(|_| ())
}

pub fn open_autofill_settings(_: &App) -> Result<()> {
    ask::<Value>("openAutofillSettings", json!({})).map(|_| ())
}

pub fn forget(_: &App) {
    let _ = ask::<Value>("setBiometric", json!({ "on": false }));
}

// ---------- Yêu cầu từ Kotlin ----------

#[derive(Deserialize)]
struct Target {
    /// Địa chỉ trang khi đang ở trình duyệt tin cậy, ngược lại để trống.
    url: Option<String>,
    link: String,
    label: String,
}

impl Target {
    fn page(&self) -> Result<Page> {
        match &self.url {
            Some(url) => Page::web(url),
            None => Page::app(&self.link, &self.label),
        }
        .ok_or(Error::NotFound)
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Status,
    Unlock {
        password: String,
    },
    ExportToken,
    UnlockToken {
        token: String,
    },
    Find {
        target: Target,
    },
    Search {
        query: String,
    },
    Fill {
        id: String,
        target: Target,
        remember: bool,
    },
    Save {
        target: Target,
        username: String,
        password: String,
    },
}

fn item(id: &str, data: &EntryData) -> Value {
    json!({ "id": id, "title": data.title, "username": data.username })
}

fn answer(app: &Shared, request: Request) -> Result<Value> {
    app.enforce_auto_lock();
    match request {
        Request::Status => Ok(json!({
            "exists": vault::exists(&app.dir),
            "unlocked": app.is_unlocked(),
        })),
        Request::Unlock { password } => {
            let password = Zeroizing::new(password);
            app.open(Vault::unlock(&app.dir, &password)?, None);
            Ok(json!({}))
        }
        Request::ExportToken => {
            let token = app.read(|v| Ok(v.quick_token()))?;
            Ok(json!({ "token": B64.encode(&*token) }))
        }
        Request::UnlockToken { token } => {
            let token = Zeroizing::new(B64.decode(token).map_err(|_| Error::WrongPassword)?);
            app.open(Vault::unlock_with_token(&app.dir, &token)?, None);
            Ok(json!({}))
        }
        Request::Find { target } => {
            let page = target.page()?;
            app.read(|v| {
                let items: Vec<Value> = autofill::find(v.doc(), &page)
                    .into_iter()
                    .take(6)
                    .map(|(id, data, _)| {
                        let mut item = item(id, data);
                        item["password"] = json!(data.password);
                        item
                    })
                    .collect();
                Ok(json!({ "items": items }))
            })
        }
        Request::Search { query } => {
            let query = query.to_lowercase();
            app.touch();
            app.read(|v| {
                let mut items: Vec<(&str, &EntryData)> = v
                    .doc()
                    .entries
                    .iter()
                    .filter_map(|(id, e)| Some((id.as_str(), e.current().filter(|r| !r.trashed)?)))
                    .map(|(id, r)| (id, &r.data))
                    .filter(|(_, d)| matches!(d.kind, Kind::Login | Kind::Server))
                    .filter(|(_, d)| {
                        [&d.title, &d.username, &d.url]
                            .iter()
                            .any(|t| t.to_lowercase().contains(&query))
                    })
                    .collect();
                items.sort_by_key(|(_, d)| d.title.to_lowercase());
                let items: Vec<Value> = items.into_iter().map(|(id, d)| item(id, d)).collect();
                Ok(json!({ "items": items }))
            })
        }
        Request::Fill {
            id,
            target,
            remember,
        } => {
            let data = app.read(|v| Ok(v.doc().live(&id)?.data.clone()))?;
            if remember {
                let mut linked = data.clone();
                autofill::link(&mut linked, &target.page()?);
                if linked != data {
                    app.write(|v| v.edit(|doc, device| doc.save(device, Some(&id), linked)))?;
                    app.emit("changed", ());
                }
            }
            app.touch();
            let mut item = item(&id, &data);
            item["password"] = json!(data.password);
            Ok(item)
        }
        Request::Save {
            target,
            username,
            password,
        } => {
            let page = target.page()?;
            app.write(|v| {
                v.edit(|doc, device| autofill::store(doc, device, &page, &username, &password))
            })?;
            app.emit("changed", ());
            Ok(json!({}))
        }
    }
}

fn reply(request: &str) -> Value {
    let result = shared().and_then(|app| {
        let request = serde_json::from_str(request)
            .map_err(|_| Error::Invalid("Yêu cầu không hợp lệ.".into()))?;
        answer(&app, request)
    });
    result.unwrap_or_else(|e| json!({ "error": e.code(), "message": e.to_string() }))
}

#[no_mangle]
pub extern "system" fn Java_vn_smartaio_vault_Native_start(
    mut env: JNIEnv,
    _: JClass,
    base: JString,
) {
    let Ok(base) = env.get_string(&base).map(String::from) else {
        return;
    };
    let _ = catch_unwind(|| APP.get_or_init(|| App::start(PathBuf::from(base))).clone());
}

#[no_mangle]
pub extern "system" fn Java_vn_smartaio_vault_Native_call(
    mut env: JNIEnv,
    _: JClass,
    request: JString,
) -> jstring {
    let request = env
        .get_string(&request)
        .map(|s| Zeroizing::new(String::from(s)))
        .unwrap_or_default();
    // Panic không được phép lan qua ranh giới với Java.
    let reply = catch_unwind(AssertUnwindSafe(|| reply(&request)))
        .unwrap_or_else(|_| json!({ "error": "internal", "message": "Ứng dụng gặp lỗi bất ngờ." }));
    env.new_string(reply.to_string())
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}
