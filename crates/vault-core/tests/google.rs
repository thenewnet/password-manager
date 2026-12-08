//! Chạy luồng đăng nhập và đồng bộ với một máy chủ giả lập Google Drive.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{atomic::AtomicBool, Arc, Mutex},
    thread,
};

use serde_json::{json, Value};
use tiny_http::{Header, Method, Response, Server};
use url::Url;
use vault_core::{
    google::{Drive, DriveFolder, DriveStore, Endpoints, Invite, OAuthClient},
    model::EntryData,
    sync,
    vault::{Storage, Vault},
    Error,
};

const PW: &str = "mật khẩu chính dài";

#[derive(Default)]
struct Fake {
    files: BTreeMap<String, (Value, Vec<u8>)>,
    uploads: HashMap<String, (Option<String>, Value)>,
    next: u32,
    token: u32,
    revoked: bool,
    fail_next: u32,
}

impl Fake {
    fn id(&mut self) -> String {
        self.next += 1;
        format!("id{}", self.next)
    }

    fn handle(
        &mut self,
        method: &Method,
        url: &Url,
        auth: Option<String>,
        body: Vec<u8>,
        base: &str,
    ) -> (u16, Value, Option<String>, Option<Vec<u8>>) {
        let path = url.path().to_owned();
        let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
        let ok = |v: Value| (200, v, None, None);
        if path == "/token" {
            let form: HashMap<_, _> = url::form_urlencoded::parse(&body).into_owned().collect();
            assert_eq!(form["client_secret"], "sec");
            if self.revoked {
                return (400, json!({"error": "invalid_grant"}), None, None);
            }
            if form["grant_type"] == "authorization_code" {
                assert_eq!(form["code"], "the-code");
                assert!(form["code_verifier"].len() >= 43);
            } else {
                assert_eq!(form["refresh_token"], "rt");
            }
            self.token += 1;
            return ok(
                json!({"access_token": format!("at{}", self.token), "expires_in": 3600, "refresh_token": "rt"}),
            );
        }
        if auth != Some(format!("Bearer at{}", self.token)) {
            return (401, json!({}), None, None);
        }
        if self.fail_next > 0 {
            self.fail_next -= 1;
            return (503, json!({}), None, None);
        }
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        match (method, parts.as_slice()) {
            (Method::Get, ["api", "about"]) => {
                ok(json!({"user": {"emailAddress": "trung@example.com"}}))
            }
            (Method::Get, ["api", "files"]) => {
                let query = &q["q"];
                let list: Vec<Value> = self
                    .files
                    .values()
                    .map(|f| f.0.clone())
                    .filter(|f| {
                        if query.starts_with("mimeType") {
                            f["mimeType"].is_string()
                        } else {
                            f["parents"][0]
                                .as_str()
                                .is_some_and(|p| query.contains(&format!("'{p}' in parents")))
                        }
                    })
                    .collect();
                // Chia trang, mỗi trang 2 file.
                let start: usize = q.get("pageToken").map_or(0, |p| p.parse().unwrap());
                let page: Vec<_> = list.iter().skip(start).take(2).cloned().collect();
                let mut out = json!({"files": page});
                if start + 2 < list.len() {
                    out["nextPageToken"] = json!((start + 2).to_string());
                }
                ok(out)
            }
            (Method::Post, ["api", "files"]) => {
                let id = self.id();
                let mut meta: Value = serde_json::from_slice(&body).unwrap();
                meta["id"] = json!(id);
                self.files.insert(id, (meta.clone(), vec![]));
                ok(meta)
            }
            (Method::Get, ["api", "files", id]) => match self.files.get(*id) {
                None => (404, json!({}), None, None),
                Some((_, data)) if q.contains_key("alt") => {
                    (200, json!(null), None, Some(data.clone()))
                }
                Some((meta, _)) => ok(json!({"trashed": meta["trashed"]})),
            },
            (Method::Delete, ["api", "files", id]) => {
                self.files.remove(*id);
                (204, json!(null), None, Some(vec![]))
            }
            (Method::Post | Method::Patch, ["upload", "files", rest @ ..]) => {
                let session = self.id();
                self.uploads.insert(
                    session.clone(),
                    (
                        rest.first().map(|s| s.to_string()),
                        serde_json::from_slice(&body).unwrap(),
                    ),
                );
                (
                    200,
                    json!({}),
                    Some(format!("{base}/session/{session}")),
                    None,
                )
            }
            (Method::Put, ["session", s]) => {
                let (existing, mut meta) = self.uploads.remove(*s).unwrap();
                let id = match existing {
                    Some(id) => {
                        meta = self.files[&id].0.clone();
                        id
                    }
                    None => self.id(),
                };
                meta["id"] = json!(id);
                self.next += 1;
                meta["md5Checksum"] = json!(format!("v{}", self.next));
                self.files.insert(id, (meta.clone(), body));
                ok(meta)
            }
            other => panic!("không hỗ trợ: {other:?}"),
        }
    }
}

fn serve() -> (Endpoints, Arc<Mutex<Fake>>) {
    let server = Server::http("127.0.0.1:0").unwrap();
    let base = format!("http://{}", server.server_addr().to_ip().unwrap());
    let fake = Arc::new(Mutex::new(Fake::default()));
    let (f, b) = (fake.clone(), base.clone());
    thread::spawn(move || {
        for mut req in server.incoming_requests() {
            let mut body = vec![];
            req.as_reader().read_to_end(&mut body).unwrap();
            let auth = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Authorization"))
                .map(|h| h.value.to_string());
            let url = Url::parse(&b).unwrap().join(req.url()).unwrap();
            let (status, json, location, raw) =
                f.lock()
                    .unwrap()
                    .handle(&req.method().clone(), &url, auth, body, &b);
            let mut res = Response::from_data(raw.unwrap_or_else(|| json.to_string().into_bytes()))
                .with_status_code(status);
            if let Some(l) = location {
                res.add_header(Header::from_bytes("Location", l).unwrap());
            }
            let _ = req.respond(res);
        }
    });
    let e = Endpoints {
        auth: format!("{base}/auth"),
        token: format!("{base}/token"),
        api: format!("{base}/api"),
        upload: format!("{base}/upload"),
    };
    (e, fake)
}

/// Đóng vai trình duyệt: kiểm tra URL đăng nhập rồi gọi về địa chỉ của ứng dụng.
fn browser(url: &str, reply: &'static str) -> vault_core::Result<()> {
    let url = Url::parse(url).unwrap();
    let q: HashMap<_, _> = url.query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["scope"], "https://www.googleapis.com/auth/drive.file");
    let (redirect, state) = (q["redirect_uri"].clone(), q["state"].clone());
    thread::spawn(move || {
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap();
        // Lượt gọi sai state phải bị bỏ qua.
        http.get(format!("{redirect}/?state=gia-mao&code=xau"))
            .send()
            .unwrap();
        http.get(format!("{redirect}/?state={state}&{reply}"))
            .send()
            .unwrap();
    });
    Ok(())
}

fn client() -> OAuthClient {
    OAuthClient::from_json(br#"{"installed":{"client_id":"cid","client_secret":"sec"}}"#).unwrap()
}

fn login(e: &Endpoints) -> Arc<Drive> {
    Arc::new(
        Drive::login(client(), e.clone(), &AtomicBool::new(false), |u| {
            browser(u, "code=the-code")
        })
        .unwrap(),
    )
}

#[test]
fn login_create_folder_and_sync_two_devices() {
    let (e, fake) = serve();
    let tmp = tempfile::tempdir().unwrap();
    let drive = login(&e);
    assert_eq!(drive.email().unwrap(), "trung@example.com");
    let folder = drive.create_folder("Smart Vault").unwrap();
    let storage = Storage::Google {
        folder: folder.clone(),
        email: "trung@example.com".into(),
    };
    let store = DriveStore {
        drive: drive.clone(),
        folder: folder.clone(),
    };
    let (mut a, _) = Vault::create(
        &tmp.path().join("a"),
        PW,
        storage.clone(),
        Some(drive.auth().clone()),
        &store,
    )
    .unwrap();
    let id = a
        .edit(|d, dev| {
            d.save(
                dev,
                None,
                EntryData {
                    title: "VPS".into(),
                    ..Default::default()
                },
            )
        })
        .unwrap();
    let files: Vec<_> = (0..3)
        .map(|i| {
            a.attach(&id, &format!("{i}.agekey"), b"AGE-SECRET-KEY-1")
                .unwrap()
        })
        .collect();
    fake.lock().unwrap().fail_next = 2; // Google quá tải hai lần rồi trở lại.
    let out = sync::run(a.snapshot(), &store).unwrap();
    a.absorb(out).unwrap();

    // Máy thứ hai: đăng nhập, thấy thư mục cũ, mở kho.
    let drive2 = login(&e);
    let found = drive2.folders().unwrap();
    assert_eq!(found.len(), 1);
    let store2 = DriveStore {
        drive: drive2.clone(),
        folder: found[0].clone(),
    };
    let b = Vault::join(
        &tmp.path().join("b"),
        PW,
        storage,
        Some(drive2.auth().clone()),
        &store2,
    )
    .unwrap();
    for f in &files {
        assert!(b.read_attachment(f).is_ok());
    }

    // Token của `drive` đã cũ (401) nên phải tự làm mới; xoá phải tới được Drive.
    a.edit(|d, _| d.purge(&id)).unwrap();
    sync::run(a.snapshot(), &store).unwrap();
    assert!(!fake
        .lock()
        .unwrap()
        .files
        .values()
        .any(|f| f.0["name"].as_str().unwrap().starts_with("file-")));

    // Thư mục bị bỏ vào thùng rác.
    fake.lock().unwrap().files.get_mut(&folder.id).unwrap().0["trashed"] = json!(true);
    assert!(matches!(
        sync::run(a.snapshot(), &store),
        Err(Error::StorageMissing(_))
    ));

    // Google thu hồi quyền.
    {
        let mut f = fake.lock().unwrap();
        f.revoked = true;
        f.token += 1;
    }
    assert!(matches!(
        sync::run(a.snapshot(), &store),
        Err(Error::AuthExpired)
    ));
}

#[test]
fn login_denied_cancelled_or_wrong_client() {
    let (e, _) = serve();
    let no = AtomicBool::new(false);
    assert!(Drive::login(client(), e.clone(), &no, |u| browser(
        u,
        "error=access_denied"
    ))
    .is_err());
    assert!(Drive::login(client(), e, &AtomicBool::new(true), |_| Ok(())).is_err());
    assert!(OAuthClient::from_json(br#"{"web":{"client_id":"a","client_secret":"b"}}"#).is_err());
    assert!(OAuthClient::from_json(b"khong phai json").is_err());
    let invite = Invite {
        client: client(),
        folder: DriveFolder {
            id: "f".into(),
            name: "Kho".into(),
        },
    };
    assert_eq!(Invite::parse(&invite.to_text()).unwrap().folder.id, "f");
    assert!(Invite::parse("https://example.com").is_err());
}
