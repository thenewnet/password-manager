//! Cầu nối với trình duyệt qua Native Messaging.
//!
//! Trình duyệt tự chạy chính file exe này cho mỗi yêu cầu của tiện ích. Tiến trình đó chỉ chuyển
//! nguyên gói tin sang ứng dụng đang mở rồi thoát; nó không giữ khoá và không đọc được kho.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use interprocess::local_socket::{prelude::*, GenericFilePath, Stream};
use serde_json::json;
use vault_core::{store::write_atomic, Result};

pub const HOST_NAME: &str = "vn.smartaio.vault";
/// Suy ra từ trường `key` trong `extension/manifest.json`.
pub const EXTENSION_ID: &str = "lgkjigkipdhkkpgpgmcfekjcdpcfeibh";
const MAX_FRAME: usize = 1024 * 1024;

const EXTENSION: [(&str, &[u8]); 10] = [
    (
        "manifest.json",
        include_bytes!("../../extension/manifest.json"),
    ),
    (
        "background.js",
        include_bytes!("../../extension/background.js"),
    ),
    ("content.js", include_bytes!("../../extension/content.js")),
    ("popup.html", include_bytes!("../../extension/popup.html")),
    ("popup.js", include_bytes!("../../extension/popup.js")),
    (
        "connect.html",
        include_bytes!("../../extension/connect.html"),
    ),
    ("connect.js", include_bytes!("../../extension/connect.js")),
    ("style.css", include_bytes!("../../extension/style.css")),
    (
        "icons/32.png",
        include_bytes!("../../extension/icons/32.png"),
    ),
    (
        "icons/128.png",
        include_bytes!("../../extension/icons/128.png"),
    ),
];

pub fn base_dir() -> PathBuf {
    std::env::var_os("SMART_VAULT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::data_local_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(HOST_NAME)
        })
}

/// File chứa địa chỉ ứng dụng đang lắng nghe, nằm trong thư mục riêng của người dùng.
pub fn address_file(base: &Path) -> PathBuf {
    base.join("bridge-address")
}

// ---------- Khung tin: 4 byte độ dài rồi tới JSON, đúng chuẩn Native Messaging ----------

pub fn read_frame(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    from.read_exact(&mut len)?;
    let len = u32::from_ne_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut body = vec![0; len];
    from.read_exact(&mut body)?;
    Ok(body)
}

pub fn write_frame(to: &mut impl Write, body: &[u8]) -> io::Result<()> {
    to.write_all(&(body.len() as u32).to_ne_bytes())?;
    to.write_all(body)?;
    to.flush()
}

// ---------- Phía tiến trình do trình duyệt chạy ----------

/// Trình duyệt truyền địa chỉ tiện ích làm tham số đầu tiên.
pub fn launched_by_browser() -> bool {
    std::env::args()
        .nth(1)
        .is_some_and(|a| a.starts_with("chrome-extension://"))
}

pub fn relay() {
    if std::env::args().nth(1) != Some(format!("chrome-extension://{EXTENSION_ID}/")) {
        return;
    }
    let (mut stdin, mut stdout) = (io::stdin().lock(), io::stdout().lock());
    while let Ok(request) = read_frame(&mut stdin) {
        let reply = forward(&request).unwrap_or_else(|_| {
            let wants_open = serde_json::from_slice::<serde_json::Value>(&request)
                .is_ok_and(|r| r["type"] == "open");
            if wants_open {
                launch_app();
            }
            json!({ "error": "not_running" }).to_string().into_bytes()
        });
        if write_frame(&mut stdout, &reply).is_err() {
            return;
        }
    }
}

fn forward(request: &[u8]) -> io::Result<Vec<u8>> {
    let address = fs::read_to_string(address_file(&base_dir()))?;
    let mut stream = Stream::connect(address.to_fs_name::<GenericFilePath>()?)?;
    write_frame(&mut stream, request)?;
    read_frame(&mut stream)
}

fn launch_app() {
    let Ok(exe) = app_path() else { return };
    let build = || {
        let mut command = Command::new(&exe);
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command
    };
    // Trên Windows, trình duyệt có thể tắt mọi tiến trình con khi yêu cầu kết thúc, nên phải tách ra.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        if build()
            .creation_flags(DETACHED_PROCESS | CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    let _ = build().spawn();
}

fn app_path() -> io::Result<PathBuf> {
    // Bản AppImage chạy từ một thư mục tạm, phải trỏ về file gốc.
    match std::env::var_os("APPIMAGE") {
        Some(path) => Ok(path.into()),
        None => std::env::current_exe(),
    }
}

// ---------- Cài đặt ----------

pub fn extension_dir(base: &Path) -> PathBuf {
    base.join("browser-extension")
}

pub fn is_installed(base: &Path) -> bool {
    extension_dir(base).join("manifest.json").exists()
}

/// Chép tiện ích ra thư mục và đăng ký với các trình duyệt. Chạy lại nhiều lần không sao;
/// mỗi lần khởi động đều chạy lại để tiện ích khớp phiên bản và đường dẫn ứng dụng.
pub fn install(base: &Path) -> Result<PathBuf> {
    let dir = extension_dir(base);
    fs::create_dir_all(dir.join("icons"))?;
    for (name, content) in EXTENSION {
        let path = dir.join(name);
        if fs::read(&path).ok().as_deref() != Some(content) {
            write_atomic(&path, content)?;
        }
    }
    let manifest = json!({
        "name": HOST_NAME,
        "description": "Smart Vault",
        "path": app_path()?,
        "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{EXTENSION_ID}/")],
    });
    register(
        base,
        &serde_json::to_vec_pretty(&manifest).expect("JSON cố định"),
    )?;
    Ok(dir)
}

#[cfg(windows)]
fn register(base: &Path, manifest: &[u8]) -> Result<()> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let path = base.join(format!("{HOST_NAME}.json"));
    write_atomic(&path, manifest)?;
    let user = RegKey::predef(HKEY_CURRENT_USER);
    // Brave, Vivaldi và Opera đọc khoá của Chrome.
    for browser in [
        "Google\\Chrome",
        "Chromium",
        "Microsoft\\Edge",
        "CocCoc\\Browser",
    ] {
        let (key, _) = user.create_subkey(format!(
            "Software\\{browser}\\NativeMessagingHosts\\{HOST_NAME}"
        ))?;
        key.set_value("", &path.as_os_str())?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn register(_base: &Path, manifest: &[u8]) -> Result<()> {
    use vault_core::Error;
    let config = dirs::config_dir().ok_or(Error::NotFound)?;
    let browsers: &[&str] = if cfg!(target_os = "macos") {
        &[
            "Google/Chrome",
            "Chromium",
            "Microsoft Edge",
            "BraveSoftware/Brave-Browser",
            "Vivaldi",
            "CocCoc/Browser",
        ]
    } else {
        &[
            "google-chrome",
            "chromium",
            "microsoft-edge",
            "BraveSoftware/Brave-Browser",
            "vivaldi",
        ]
    };
    let mut found = false;
    for browser in browsers
        .iter()
        .map(|b| config.join(b))
        .filter(|b| b.is_dir())
    {
        let dir = browser.join("NativeMessagingHosts");
        fs::create_dir_all(&dir)?;
        write_atomic(&dir.join(format!("{HOST_NAME}.json")), manifest)?;
        found = true;
    }
    if !found {
        return Err(Error::Invalid(
            "Không tìm thấy trình duyệt được hỗ trợ (Chrome, Edge, Brave, Chromium, Vivaldi)."
                .into(),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn extension_id_matches_manifest_key() {
        let manifest: serde_json::Value = serde_json::from_slice(EXTENSION[0].1).unwrap();
        let key = data_encoding::BASE64
            .decode(manifest["key"].as_str().unwrap().as_bytes())
            .unwrap();
        let id: String = Sha256::digest(key)[..16]
            .iter()
            .flat_map(|b| [b >> 4, b & 15])
            .map(|n| (b'a' + n) as char)
            .collect();
        assert_eq!(id, EXTENSION_ID);
    }

    #[test]
    fn frames() {
        let mut buf = vec![];
        write_frame(&mut buf, b"{}").unwrap();
        assert_eq!(read_frame(&mut &buf[..]).unwrap(), b"{}");
        assert!(read_frame(&mut &u32::MAX.to_ne_bytes()[..]).is_err());
    }
}
