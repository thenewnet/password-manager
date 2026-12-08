//! Trả lời yêu cầu từ tiện ích trình duyệt.

use std::{sync::mpsc, thread, time::Duration};

use interprocess::local_socket::{prelude::*, GenericFilePath, ListenerOptions};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tauri::{Emitter, Manager};
use url::Url;
use vault_core::{
    autofill::{self, Capture, Match},
    generator,
    store::write_atomic,
    Error, Result,
};

use crate::{
    host,
    state::{lock, Shared},
};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Status {
        token: String,
    },
    Open,
    Pair {
        token: String,
        browser: String,
    },
    Find {
        token: String,
        url: String,
    },
    Fill {
        token: String,
        url: String,
        id: String,
    },
    Check {
        token: String,
        url: String,
        username: String,
        password: String,
    },
    Save {
        token: String,
        url: String,
        username: String,
        password: String,
    },
    Generate {
        token: String,
    },
}

pub struct PairRequest {
    pub code: String,
    pub browser: String,
    pub answer: mpsc::Sender<bool>,
}

pub fn start(app: Shared) -> Result<()> {
    let base = app.base.clone();
    // Tên ngẫu nhiên mỗi lần chạy, để tài khoản Windows khác không chiếm trước được.
    #[cfg(windows)]
    let address = format!(
        "\\\\.\\pipe\\smart-vault-{}",
        vault_core::crypto::random_id()
    );
    #[cfg(not(windows))]
    let address = {
        let path = base.join("bridge.sock");
        let _ = std::fs::remove_file(&path);
        path.to_str().ok_or(Error::NotFound)?.to_owned()
    };
    let listener = ListenerOptions::new()
        .name(address.as_str().to_fs_name::<GenericFilePath>()?)
        .create_sync()?;
    write_atomic(&host::address_file(&base), address.as_bytes())?;
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                thread::sleep(Duration::from_millis(50));
                continue;
            };
            let app = app.clone();
            thread::spawn(move || {
                let Ok(frame) = host::read_frame(&mut stream) else {
                    return;
                };
                let reply = match serde_json::from_slice(&frame) {
                    Ok(request) => answer(&app, request)
                        .unwrap_or_else(|e| json!({ "error": e.code(), "message": e.to_string() })),
                    Err(_) => json!({ "error": "invalid" }),
                };
                let _ = host::write_frame(&mut stream, reply.to_string().as_bytes());
            });
        }
    });
    Ok(())
}

pub fn show_window(app: &Shared) {
    if let Some(window) = app.handle.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Mã 6 số để người dùng đối chiếu giữa trình duyệt và ứng dụng. Tiện ích tính giống hệt.
fn short_code(token: &str) -> String {
    let hash = Sha256::digest(format!("code:{token}"));
    let n = u32::from_be_bytes([hash[0], hash[1], hash[2], hash[3]]) % 1_000_000;
    format!("{n:06}")
}

fn page(url: &str) -> Result<Url> {
    autofill::parse_page(url).ok_or(Error::NotFound)
}

fn answer(app: &Shared, request: Request) -> Result<Value> {
    let require = |token: &str| {
        app.read(|v| {
            if v.is_paired(token) {
                Ok(())
            } else {
                Err(Error::NotPaired)
            }
        })
    };
    match request {
        Request::Status { token } => Ok(match app.read(|v| Ok(v.is_paired(&token))) {
            Ok(paired) => json!({ "unlocked": true, "paired": paired }),
            Err(_) => json!({ "unlocked": false }),
        }),
        Request::Open => {
            show_window(app);
            Ok(json!({}))
        }
        Request::Pair { token, browser } => pair(app, &token, &browser),
        Request::Find { token, url } => {
            require(&token)?;
            let page = page(&url)?;
            app.read(|v| {
                let items: Vec<Value> = autofill::find(v.doc(), &page)
                    .into_iter()
                    .map(|(id, data, m)| {
                        json!({
                            "id": id,
                            "title": data.title,
                            "username": data.username,
                            "exact": m == Match::Exact,
                        })
                    })
                    .collect();
                Ok(json!({ "items": items }))
            })
        }
        Request::Fill { token, url, id } => {
            require(&token)?;
            let page = page(&url)?;
            let reply = app.read(|v| {
                let now = v.doc().live(&id)?;
                // Kiểm tra lại ở đây: tiện ích không thể xin mật khẩu của trang khác.
                if now.trashed || autofill::matches(&now.data, &page).is_none() {
                    return Err(Error::NotFound);
                }
                Ok(json!({ "username": now.data.username, "password": now.data.password }))
            })?;
            app.touch();
            Ok(reply)
        }
        Request::Check {
            token,
            url,
            username,
            password,
        } => {
            require(&token)?;
            let page = page(&url)?;
            app.read(|v| {
                Ok(json!({
                    "result": match autofill::classify(v.doc(), &page, &username, &password) {
                        Capture::Known => "known",
                        Capture::Update(_) => "update",
                        Capture::New => "new",
                    }
                }))
            })
        }
        Request::Save {
            token,
            url,
            username,
            password,
        } => {
            require(&token)?;
            let page = page(&url)?;
            app.write(|v| {
                v.edit(
                    |doc, device| match autofill::classify(doc, &page, &username, &password) {
                        Capture::Known => Ok(()),
                        Capture::Update(id) => {
                            let mut data = doc.live(&id)?.data.clone();
                            data.password = password.clone();
                            doc.save(device, Some(&id), data).map(|_| ())
                        }
                        Capture::New => {
                            let data = autofill::new_entry(&page, &username, &password);
                            doc.save(device, None, data).map(|_| ())
                        }
                    },
                )
            })?;
            app.touch();
            let _ = app.handle.emit("changed", ());
            Ok(json!({}))
        }
        Request::Generate { token } => {
            require(&token)?;
            let password = generator::generate(generator::Options {
                length: 20,
                uppercase: true,
                digits: true,
                symbols: true,
                readable: true,
            })?;
            Ok(json!({ "password": password.as_str() }))
        }
    }
}

/// Chờ người dùng bấm Cho phép trong ứng dụng.
fn pair(app: &Shared, token: &str, browser: &str) -> Result<Value> {
    show_window(app);
    if !app.is_unlocked() {
        return Err(Error::Locked);
    }
    let browser: String = browser
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let code = short_code(token);
    let (answer, reply) = mpsc::channel();
    *lock(&app.pairing) = Some(PairRequest {
        code: code.clone(),
        browser: browser.clone(),
        answer,
    });
    let _ = app
        .handle
        .emit("pair", json!({ "code": code, "browser": browser }));
    // Yêu cầu mới hơn sẽ thay `pairing`, làm kênh này đóng và coi như bị từ chối.
    let allowed = reply
        .recv_timeout(Duration::from_secs(120))
        .unwrap_or(false);
    if !allowed {
        let mut current = lock(&app.pairing);
        if current.as_ref().is_some_and(|p| p.code == code) {
            *current = None;
            let _ = app.handle.emit("pair", Value::Null);
        }
        return Err(Error::Invalid(
            "Yêu cầu kết nối chưa được chấp nhận.".into(),
        ));
    }
    app.write(|v| v.pair_browser(&browser, token))?;
    let _ = app.handle.emit("paired", ());
    Ok(json!({ "paired": true }))
}
