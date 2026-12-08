//! Đăng nhập Google (OAuth cho ứng dụng desktop, có PKCE) và đọc/ghi một thư mục Drive.
//!
//! Chỉ xin quyền `drive.file`: ứng dụng chỉ thấy những file do chính nó tạo ra.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use reqwest::{
    blocking::{Client, RequestBuilder, Response},
    StatusCode,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    crypto,
    store::{RemoteFile, Store},
    Error, Result,
};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Clone, Serialize, Deserialize)]
pub struct OAuthClient {
    pub id: String,
    pub secret: String,
}

impl OAuthClient {
    /// Đọc file `client_secret_*.json` tải từ Google Cloud Console.
    pub fn from_json(bytes: &[u8]) -> Result<OAuthClient> {
        let bad = |m: &str| Error::Invalid(m.into());
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|_| bad("File này không phải JSON tải từ Google Cloud Console."))?;
        if value.get("web").is_some() {
            return Err(bad(
                "Đây là client loại Web application. Hãy tạo lại với loại Desktop app.",
            ));
        }
        let text = |key: &str| value["installed"][key].as_str().map(str::to_owned);
        match (text("client_id"), text("client_secret")) {
            (Some(id), Some(secret)) => Ok(OAuthClient { id, secret }),
            _ => Err(bad("Không thấy client_id và client_secret trong file này.")),
        }
    }
}

/// Nội dung mã QR chuyển thiết lập Google từ máy tính sang điện thoại. Không chứa khoá kho hay
/// token: điện thoại vẫn phải đăng nhập Google và nhập mật khẩu chính.
#[derive(Serialize, Deserialize)]
pub struct Invite {
    pub client: OAuthClient,
    pub folder: DriveFolder,
}

const INVITE: &str = "smart-vault:";

impl Invite {
    pub fn to_text(&self) -> String {
        format!(
            "{INVITE}{}",
            serde_json::to_string(self).expect("luôn serialize được")
        )
    }

    pub fn parse(text: &str) -> Result<Invite> {
        text.strip_prefix(INVITE)
            .and_then(|json| serde_json::from_str(json).ok())
            .ok_or_else(|| Error::Invalid("Đây không phải mã QR của Smart Vault.".into()))
    }
}

/// Thông tin đăng nhập. Chỉ được lưu sau khi mã hoá bằng khoá kho.
#[derive(Clone, Serialize, Deserialize)]
pub struct GoogleAuth {
    pub client: OAuthClient,
    pub refresh_token: String,
}

#[derive(Clone)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub api: String,
    pub upload: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            api: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

struct AccessToken {
    value: String,
    expires: Instant,
}

impl From<&TokenResponse> for AccessToken {
    fn from(t: &TokenResponse) -> Self {
        AccessToken {
            value: t.access_token.clone(),
            expires: Instant::now() + Duration::from_secs(t.expires_in.saturating_sub(60)),
        }
    }
}

fn http() -> Result<Client> {
    Ok(Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .build()?)
}

fn request_token(http: &Client, url: &str, form: &[(&str, &str)]) -> Result<TokenResponse> {
    let res = http.post(url).form(form).send()?;
    if res.status().is_success() {
        return Ok(res.json()?);
    }
    let status = res.status();
    let body: Value = res.json().unwrap_or_default();
    match body["error"].as_str() {
        Some("invalid_grant") => Err(Error::AuthExpired),
        Some("invalid_client") | Some("unauthorized_client") => Err(Error::Google(
            "Client ID hoặc Client secret không đúng. Hãy chọn lại file JSON.".into(),
        )),
        _ if status.is_server_error() => Err(Error::Offline),
        _ => Err(Error::Google(
            body["error_description"]
                .as_str()
                .unwrap_or(status.as_str())
                .to_owned(),
        )),
    }
}

/// Phiên làm việc với một tài khoản Google.
pub struct Drive {
    auth: GoogleAuth,
    endpoints: Endpoints,
    http: Client,
    token: Mutex<Option<AccessToken>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DriveFolder {
    pub id: String,
    pub name: String,
}

impl Drive {
    pub fn new(auth: GoogleAuth, endpoints: Endpoints) -> Result<Drive> {
        Ok(Drive {
            auth,
            endpoints,
            http: http()?,
            token: Mutex::new(None),
        })
    }

    pub fn auth(&self) -> &GoogleAuth {
        &self.auth
    }

    /// Mở trình duyệt để đăng nhập rồi chờ Google gọi về `127.0.0.1`.
    pub fn login(
        client: OAuthClient,
        endpoints: Endpoints,
        cancel: &AtomicBool,
        open_browser: impl FnOnce(&str) -> Result<()>,
    ) -> Result<Drive> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        let verifier = URL_SAFE_NO_PAD.encode(crypto::random::<48>());
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let state = crypto::random_id();
        let url = Url::parse_with_params(
            &endpoints.auth,
            &[
                ("client_id", client.id.as_str()),
                ("redirect_uri", &redirect),
                ("response_type", "code"),
                ("scope", SCOPE),
                ("code_challenge", &challenge),
                ("code_challenge_method", "S256"),
                ("state", &state),
                ("access_type", "offline"),
                ("prompt", "consent"),
            ],
        )
        .map_err(|e| Error::Invalid(e.to_string()))?;
        open_browser(url.as_str())?;

        let code = wait_for_code(&listener, &state, cancel)?;
        let http = http()?;
        let token = request_token(
            &http,
            &endpoints.token,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("client_id", &client.id),
                ("client_secret", &client.secret),
                ("redirect_uri", &redirect),
                ("code_verifier", &verifier),
            ],
        )?;
        if !token
            .scope
            .as_deref()
            .unwrap_or(SCOPE)
            .split(' ')
            .any(|s| s == SCOPE)
        {
            return Err(Error::Invalid(
                "Bạn chưa tích ô cho phép truy cập Google Drive. Hãy đăng nhập lại và tích ô đó."
                    .into(),
            ));
        }
        let access = AccessToken::from(&token);
        let refresh_token = token
            .refresh_token
            .ok_or_else(|| Error::Google("không cấp quyền truy cập lâu dài".into()))?;
        Ok(Drive {
            auth: GoogleAuth {
                client,
                refresh_token,
            },
            endpoints,
            http,
            token: Mutex::new(Some(access)),
        })
    }

    fn access_token(&self, force: bool) -> Result<String> {
        let mut slot = self.token.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(token) = slot
            .as_ref()
            .filter(|t| !force && t.expires > Instant::now())
        {
            return Ok(token.value.clone());
        }
        let token = request_token(
            &self.http,
            &self.endpoints.token,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", &self.auth.refresh_token),
                ("client_id", &self.auth.client.id),
                ("client_secret", &self.auth.client.secret),
            ],
        )?;
        *slot = Some(AccessToken::from(&token));
        Ok(token.access_token)
    }

    /// Gửi yêu cầu; tự làm mới token khi 401 và thử lại khi Google quá tải.
    fn send(&self, build: impl Fn(&Client) -> RequestBuilder) -> Result<Response> {
        let mut refreshed = false;
        let mut attempt = 0u32;
        loop {
            let token = self.access_token(false)?;
            let res = build(&self.http).bearer_auth(token).send()?;
            let status = res.status();
            if status.is_success() {
                return Ok(res);
            }
            if status == StatusCode::UNAUTHORIZED {
                if refreshed {
                    return Err(Error::AuthExpired);
                }
                refreshed = true;
                self.access_token(true)?;
                continue;
            }
            let body: Value = res.json().unwrap_or_default();
            let reason = body["error"]["errors"][0]["reason"]
                .as_str()
                .unwrap_or("")
                .to_owned();
            let busy = status == StatusCode::TOO_MANY_REQUESTS
                || status.is_server_error()
                || reason.ends_with("ateLimitExceeded");
            if busy && attempt < 3 {
                thread::sleep(Duration::from_millis(500 << attempt));
                attempt += 1;
                continue;
            }
            return Err(match (status, reason.as_str()) {
                (StatusCode::NOT_FOUND, _) => Error::NotFound,
                (_, "storageQuotaExceeded") => Error::Google("Drive đã hết dung lượng.".into()),
                (_, "accessNotConfigured") => Error::Google(
                    "Google Drive API chưa được bật trong project. Hãy bật API rồi thử lại.".into(),
                ),
                _ => Error::Google(
                    body["error"]["message"]
                        .as_str()
                        .unwrap_or(status.as_str())
                        .to_owned(),
                ),
            });
        }
    }

    pub fn email(&self) -> Result<String> {
        let url = format!("{}/about", self.endpoints.api);
        let body: Value = self
            .send(|c| c.get(&url).query(&[("fields", "user(emailAddress)")]))?
            .json()?;
        Ok(body["user"]["emailAddress"]
            .as_str()
            .unwrap_or_default()
            .to_owned())
    }

    fn query(&self, q: &str) -> Result<Vec<Value>> {
        let url = format!("{}/files", self.endpoints.api);
        let mut out = vec![];
        let mut page = String::new();
        loop {
            let mut params = vec![
                ("q", q),
                (
                    "fields",
                    "nextPageToken,files(id,name,md5Checksum,modifiedTime)",
                ),
                ("pageSize", "1000"),
            ];
            if !page.is_empty() {
                params.push(("pageToken", &page));
            }
            let mut body: Value = self.send(|c| c.get(&url).query(&params))?.json()?;
            if let Value::Array(files) = body["files"].take() {
                out.extend(files);
            }
            match body["nextPageToken"].as_str() {
                Some(next) => page = next.to_owned(),
                None => return Ok(out),
            }
        }
    }

    /// Các thư mục mà ứng dụng này đã tạo (kể cả từ máy khác).
    pub fn folders(&self) -> Result<Vec<DriveFolder>> {
        let files = self.query(&format!("mimeType = '{FOLDER_MIME}' and trashed = false"))?;
        Ok(files
            .into_iter()
            .filter_map(|f| serde_json::from_value(f).ok())
            .collect())
    }

    pub fn create_folder(&self, name: &str) -> Result<DriveFolder> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::Invalid("Hãy đặt tên cho thư mục.".into()));
        }
        let url = format!("{}/files", self.endpoints.api);
        let meta = json!({ "name": name, "mimeType": FOLDER_MIME });
        Ok(self
            .send(|c| c.post(&url).query(&[("fields", "id,name")]).json(&meta))?
            .json()?)
    }
}

fn wait_for_code(listener: &TcpListener, state: &str, cancel: &AtomicBool) -> Result<String> {
    listener.set_nonblocking(true)?;
    let deadline = Instant::now() + LOGIN_TIMEOUT;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Invalid("Đã huỷ đăng nhập.".into()));
        }
        if Instant::now() > deadline {
            return Err(Error::Invalid(
                "Quá thời gian chờ đăng nhập. Hãy thử lại.".into(),
            ));
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = read_callback(stream, state) {
                    return result;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(100))
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// `None` nếu không phải lượt gọi về của lần đăng nhập này (favicon, trang khác thử gọi vào...).
fn read_callback(mut stream: TcpStream, state: &str) -> Option<Result<String>> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut data = vec![];
    let mut buf = [0u8; 2048];
    while !data.windows(4).any(|w| w == b"\r\n\r\n") && data.len() < 16 * 1024 {
        match stream.read(&mut buf) {
            Ok(n) if n > 0 => data.extend_from_slice(&buf[..n]),
            _ => break,
        }
    }
    let text = String::from_utf8_lossy(&data);
    let path = text.strip_prefix("GET ")?.split(' ').next()?;
    let url = Url::parse("http://127.0.0.1").ok()?.join(path).ok()?;
    let param = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let (result, message) = if param("state").as_deref() != Some(state) {
        (None, "Yêu cầu không hợp lệ.")
    } else if let Some(code) = param("code") {
        (
            Some(Ok(code)),
            "Đã kết nối Google Drive. Bạn có thể đóng trang này và quay lại Smart Vault.",
        )
    } else {
        (
            Some(Err(Error::Invalid(
                "Bạn đã từ chối cấp quyền trên trang Google.".into(),
            ))),
            "Chưa cấp quyền. Hãy quay lại Smart Vault để thử lại.",
        )
    };
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Smart Vault</title>\
         <body style=\"font:18px system-ui;max-width:32em;margin:20vh auto;padding:0 1em\">{message}"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{html}",
        html.len()
    );
    result
}

pub struct DriveStore {
    pub drive: std::sync::Arc<Drive>,
    pub folder: DriveFolder,
}

impl DriveStore {
    fn file_url(&self, id: &str) -> String {
        format!("{}/files/{id}", self.drive.endpoints.api)
    }

    /// Thư mục trong thùng rác vẫn ghi vào được nhưng sẽ bị xoá sau 30 ngày, nên phải chặn.
    fn check_folder(&self) -> Result<()> {
        let missing = || Error::StorageMissing(format!("{} (trên Google Drive)", self.folder.name));
        let url = self.file_url(&self.folder.id);
        let body: Value = match self
            .drive
            .send(|c| c.get(&url).query(&[("fields", "trashed")]))
        {
            Err(Error::NotFound) => return Err(missing()),
            other => other?.json()?,
        };
        if body["trashed"].as_bool() == Some(true) {
            return Err(missing());
        }
        Ok(())
    }
}

fn to_remote(value: &Value) -> Result<RemoteFile> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    match (text("id"), text("name")) {
        (Some(id), Some(name)) => Ok(RemoteFile {
            id,
            name,
            version: text("md5Checksum")
                .or_else(|| text("modifiedTime"))
                .unwrap_or_default(),
        }),
        _ => Err(Error::Google("trả về dữ liệu không như mong đợi".into())),
    }
}

impl Store for DriveStore {
    fn list(&self) -> Result<Vec<RemoteFile>> {
        self.check_folder()?;
        self.drive
            .query(&format!(
                "'{}' in parents and trashed = false",
                self.folder.id
            ))?
            .iter()
            .map(to_remote)
            .collect()
    }

    fn get(&self, file: &RemoteFile) -> Result<Vec<u8>> {
        let url = self.file_url(&file.id);
        Ok(self
            .drive
            .send(|c| c.get(&url).query(&[("alt", "media")]))?
            .bytes()?
            .to_vec())
    }

    fn put(&self, name: &str, existing: Option<&RemoteFile>, bytes: &[u8]) -> Result<RemoteFile> {
        let base = format!("{}/files", self.drive.endpoints.upload);
        let query = [
            ("uploadType", "resumable"),
            ("fields", "id,name,md5Checksum,modifiedTime"),
        ];
        let start = self.drive.send(|c| match existing {
            Some(file) => c
                .patch(format!("{base}/{}", file.id))
                .query(&query)
                .json(&json!({})),
            None => c
                .post(&base)
                .query(&query)
                .json(&json!({ "name": name, "parents": [self.folder.id] })),
        })?;
        let session = start
            .headers()
            .get("location")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| Error::Google("không mở được phiên tải lên".into()))?
            .to_owned();
        let body: Value = self
            .drive
            .send(|c| {
                c.put(&session)
                    .header("content-type", "application/octet-stream")
                    .body(bytes.to_vec())
            })?
            .json()?;
        to_remote(&body)
    }

    fn delete(&self, file: &RemoteFile) -> Result<()> {
        let url = self.file_url(&file.id);
        match self.drive.send(|c| c.delete(&url)) {
            Ok(_) | Err(Error::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
