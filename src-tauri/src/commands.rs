use std::{
    fs,
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
};

use serde::Serialize;
use tauri::State;
use tauri_plugin_opener::OpenerExt;
use vault_core::{
    files::{self, FileKind},
    generator,
    google::{Drive, DriveFolder, DriveStore, Endpoints, Invite, OAuthClient},
    model::{EntryData, Kind, Stamp},
    store::FolderStore,
    sync,
    vault::{self, Storage, Vault},
    Error, Result,
};
use zeroize::Zeroizing;

use crate::{
    platform::{self, LoadedFile, PhoneInfo},
    state::{lock, App, Pending, Shared, SyncStatus},
};

const FOLDER_NAME: &str = "Smart Vault";

#[derive(Serialize)]
pub struct Failure {
    code: &'static str,
    message: String,
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure {
            code: e.code(),
            message: e.to_string(),
        }
    }
}

type Reply<T> = std::result::Result<T, Failure>;

/// Chạy ngoài luồng giao diện: mở khoá tốn CPU, đồng bộ phải chờ mạng.
async fn run<T: Send + 'static>(
    app: State<'_, Shared>,
    f: impl FnOnce(Shared) -> Result<T> + Send + 'static,
) -> Reply<T> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(app))
        .await
        .map_err(|_| Failure {
            code: "internal",
            message: "Ứng dụng gặp lỗi bất ngờ.".into(),
        })?
        .map_err(Failure::from)
}

// ---------- Trạng thái ----------

#[derive(Serialize)]
pub struct Status {
    platform: &'static str,
    phase: &'static str,
    storage: Option<Storage>,
    auto_lock_minutes: u32,
    clipboard_seconds: u32,
    sync: SyncStatus,
    built_in_google: bool,
}

#[tauri::command]
pub async fn status(app: State<'_, Shared>) -> Reply<Status> {
    run(app, |app| {
        app.enforce_auto_lock();
        let config = vault::exists(&app.dir)
            .then(|| vault::read_config(&app.dir))
            .transpose()?;
        let phase = match config {
            None => "setup",
            Some(_) if app.is_unlocked() => "unlocked",
            Some(_) => "locked",
        };
        let sync = lock(&app.status).clone();
        Ok(Status {
            platform: platform::NAME,
            phase,
            auto_lock_minutes: config.as_ref().map_or(10, |c| c.auto_lock_minutes),
            clipboard_seconds: config.as_ref().map_or(30, |c| c.clipboard_seconds),
            storage: config.map(|c| c.storage),
            sync,
            built_in_google: built_in_client().is_some(),
        })
    })
    .await
}

#[tauri::command]
pub fn activity(app: State<'_, Shared>) {
    app.enforce_auto_lock();
    app.touch();
}

// ---------- Chọn nơi lưu ----------

#[derive(Serialize)]
pub struct Chosen {
    label: String,
    has_vault: bool,
}

fn choose(app: &App, pending: Pending, label: String) -> Result<Chosen> {
    let has_vault = sync::find_keyring(pending.store.as_ref())?.is_some();
    *lock(&app.pending) = Some(pending);
    Ok(Chosen { label, has_vault })
}

fn take_pending(app: &App) -> Result<Pending> {
    lock(&app.pending)
        .clone()
        .ok_or_else(|| Error::Invalid("Hãy chọn nơi lưu trước.".into()))
}

/// Tìm thư mục của Google Drive cho máy tính.
#[tauri::command]
pub async fn suggest_folders(app: State<'_, Shared>) -> Reply<Vec<PathBuf>> {
    run(app, |app| {
        use tauri::Manager;
        const ROOTS: [&str; 3] = ["My Drive", "Drive của tôi", "Google Drive"];
        let mut bases: Vec<PathBuf> = vec![];
        if cfg!(windows) {
            bases.extend(('D'..='Z').map(|letter| PathBuf::from(format!("{letter}:\\"))));
        }
        if let Ok(home) = app.handle()?.path().home_dir() {
            if let Ok(items) = fs::read_dir(home.join("Library/CloudStorage")) {
                bases.extend(
                    items
                        .flatten()
                        .filter(|i| i.file_name().to_string_lossy().starts_with("GoogleDrive-"))
                        .map(|i| i.path()),
                );
            }
            bases.push(home);
        }
        Ok(bases
            .iter()
            .flat_map(|base| ROOTS.iter().map(move |name| base.join(name)))
            .filter(|path| path.is_dir())
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn pick_folder(app: State<'_, Shared>) -> Reply<Option<PathBuf>> {
    run(app, |app| platform::pick_folder(&app)).await
}

/// Dùng thẳng thư mục nếu nó trống hoặc đã có kho; nếu đang chứa thứ khác thì tạo thư mục con.
fn resolve_folder(path: &Path) -> Result<PathBuf> {
    if !path.is_dir() {
        return Err(Error::StorageMissing(path.display().to_string()));
    }
    let nested = path.join(FOLDER_NAME);
    if path.join(sync::KEYRING).exists() {
        return Ok(path.to_owned());
    }
    let empty = !fs::read_dir(path)?
        .flatten()
        .any(|i| !matches!(i.file_name().to_str(), Some("desktop.ini" | ".DS_Store")));
    if empty {
        return Ok(path.to_owned());
    }
    fs::create_dir_all(&nested)?;
    Ok(nested)
}

#[tauri::command]
pub async fn use_folder(app: State<'_, Shared>, path: PathBuf) -> Reply<Chosen> {
    run(app, move |app| {
        let path = resolve_folder(&path)?;
        let label = path.display().to_string();
        let pending = Pending {
            store: Arc::new(FolderStore::new(&path)),
            storage: Storage::Folder { path },
            google: None,
            drive: None,
        };
        choose(&app, pending, label)
    })
    .await
}

/// Client OAuth đóng sẵn lúc build, để người dùng cuối chỉ cần bấm đăng nhập.
fn built_in_client() -> Option<OAuthClient> {
    match (
        option_env!("SMART_VAULT_GOOGLE_CLIENT_ID"),
        option_env!("SMART_VAULT_GOOGLE_CLIENT_SECRET"),
    ) {
        (Some(id), Some(secret)) if !id.is_empty() && !secret.is_empty() => Some(OAuthClient {
            id: id.into(),
            secret: secret.into(),
        }),
        _ => None,
    }
}

#[tauri::command]
pub async fn pick_google_client(app: State<'_, Shared>) -> Reply<Option<String>> {
    run(app, |app| {
        let Some((_, content)) = platform::pick_files(&app, true)?.pop() else {
            return Ok(None);
        };
        let client = OAuthClient::from_json(&content)?;
        let id = client.id.clone();
        *lock(&app.oauth_client) = Some(client);
        Ok(Some(id))
    })
    .await
}

fn login(app: &App, client: OAuthClient) -> Result<Arc<Drive>> {
    app.cancel_login.store(false, Ordering::Relaxed);
    let drive = Drive::login(client, Endpoints::default(), &app.cancel_login, |url| {
        app.handle()?
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|_| Error::Invalid("Không mở được trình duyệt.".into()))
    })?;
    Ok(Arc::new(drive))
}

#[derive(Serialize)]
pub struct GoogleAccount {
    email: String,
    folders: Vec<DriveFolder>,
}

#[tauri::command]
pub async fn google_login(app: State<'_, Shared>) -> Reply<GoogleAccount> {
    run(app, |app| {
        let client = lock(&app.oauth_client)
            .clone()
            .or_else(built_in_client)
            .ok_or_else(|| Error::Invalid("Hãy chọn file JSON của OAuth client trước.".into()))?;
        let drive = login(&app, client)?;
        let account = GoogleAccount {
            email: drive.email()?,
            folders: drive.folders()?,
        };
        *lock(&app.logged_in) = Some(drive);
        Ok(account)
    })
    .await
}

#[tauri::command]
pub fn google_cancel(app: State<'_, Shared>) {
    app.cancel_login.store(true, Ordering::Relaxed);
}

/// Dùng thư mục có sẵn (`id`) hoặc tạo thư mục mới tên `name`.
#[tauri::command]
pub async fn google_use_folder(
    app: State<'_, Shared>,
    id: Option<String>,
    name: String,
) -> Reply<Chosen> {
    run(app, move |app| {
        let drive = lock(&app.logged_in).clone().ok_or(Error::AuthExpired)?;
        let folder = match id {
            Some(id) => DriveFolder { id, name },
            None => drive.create_folder(&name)?,
        };
        let label = folder.name.clone();
        let pending = Pending {
            storage: Storage::Google {
                folder: folder.clone(),
                email: drive.email()?,
            },
            google: Some(drive.auth().clone()),
            store: Arc::new(DriveStore {
                drive: drive.clone(),
                folder,
            }),
            drive: Some(drive),
        };
        choose(&app, pending, label)
    })
    .await
}

// ---------- Tạo, mở, khoá kho ----------

fn ensure_no_vault(app: &App) -> Result<()> {
    if vault::exists(&app.dir) {
        return Err(Error::Invalid("Máy này đã có kho.".into()));
    }
    Ok(())
}

#[tauri::command]
pub async fn create_vault(app: State<'_, Shared>, password: String) -> Reply<String> {
    let password = Zeroizing::new(password);
    run(app, move |app| {
        ensure_no_vault(&app)?;
        let p = take_pending(&app)?;
        let (vault, code) =
            Vault::create(&app.dir, &password, p.storage, p.google, p.store.as_ref())?;
        app.open(vault, p.drive);
        Ok(code.to_string())
    })
    .await
}

#[tauri::command]
pub async fn join_vault(app: State<'_, Shared>, password: String) -> Reply<()> {
    let password = Zeroizing::new(password);
    run(app, move |app| {
        ensure_no_vault(&app)?;
        let p = take_pending(&app)?;
        let vault = Vault::join(&app.dir, &password, p.storage, p.google, p.store.as_ref())?;
        app.open(vault, p.drive);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn join_with_recovery(
    app: State<'_, Shared>,
    code: String,
    password: String,
) -> Reply<()> {
    let (code, password) = (Zeroizing::new(code), Zeroizing::new(password));
    run(app, move |app| {
        ensure_no_vault(&app)?;
        let p = take_pending(&app)?;
        let vault = Vault::join_with_recovery(
            &app.dir,
            &code,
            &password,
            p.storage,
            p.google,
            p.store.as_ref(),
        )?;
        app.open(vault, p.drive);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn unlock(app: State<'_, Shared>, password: String) -> Reply<()> {
    let password = Zeroizing::new(password);
    run(app, move |app| {
        let vault = Vault::unlock(&app.dir, &password)?;
        app.open(vault, None);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn unlock_with_recovery(
    app: State<'_, Shared>,
    code: String,
    password: String,
) -> Reply<()> {
    let (code, password) = (Zeroizing::new(code), Zeroizing::new(password));
    run(app, move |app| {
        let vault = Vault::unlock_with_recovery(&app.dir, &code, &password)?;
        app.open(vault, None);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn lock_command(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| {
        app.lock_vault();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn change_storage(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| {
        let p = take_pending(&app)?;
        app.exclusive(|vault| {
            let vault = vault.as_mut().ok_or(Error::Locked)?;
            vault.set_storage(p.storage, p.google, p.store.as_ref())
        })?;
        app.replace_drive(p.drive);
        app.request_sync();
        Ok(())
    })
    .await
}

/// Đăng nhập lại khi Google hết hạn quyền, giữ nguyên thư mục đang dùng.
#[tauri::command]
pub async fn reconnect_google(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| {
        let (client, storage) = app.read(|v| {
            let auth = v.google().ok_or(Error::AuthExpired)?;
            Ok((auth.client.clone(), v.config().storage.clone()))
        })?;
        let Storage::Google { folder, .. } = storage else {
            return Err(Error::NotFound);
        };
        let drive = login(&app, client)?;
        let storage = Storage::Google {
            folder: folder.clone(),
            email: drive.email()?,
        };
        let store = DriveStore {
            drive: drive.clone(),
            folder,
        };
        app.exclusive(|vault| {
            let vault = vault.as_mut().ok_or(Error::Locked)?;
            vault.set_storage(storage, Some(drive.auth().clone()), &store)
        })?;
        app.replace_drive(Some(drive));
        app.request_sync();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn forget_vault(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| {
        app.exclusive(|slot| {
            *slot = None;
            vault::forget(&app.dir)
        })?;
        app.replace_drive(None);
        platform::forget(&app);
        *lock(&app.status) = SyncStatus::default();
        Ok(())
    })
    .await
}

// ---------- Các mục ----------

#[derive(Serialize)]
pub struct Summary {
    id: String,
    kind: Kind,
    title: String,
    username: String,
    host: String,
    url: String,
    tags: Vec<String>,
    files: Vec<String>,
    trashed: bool,
    updated_at: i64,
}

#[tauri::command]
pub async fn list_entries(app: State<'_, Shared>) -> Reply<Vec<Summary>> {
    run(app, |app| {
        app.read(|v| {
            let doc = v.doc();
            Ok(doc
                .entries
                .iter()
                .filter_map(|(id, entry)| {
                    let now = entry.current()?;
                    let d = &now.data;
                    Some(Summary {
                        id: id.clone(),
                        kind: d.kind,
                        title: d.title.clone(),
                        username: d.username.clone(),
                        host: d.host.clone(),
                        url: d.url.clone(),
                        tags: d.tags.clone(),
                        files: doc
                            .attachments
                            .values()
                            .filter(|a| !a.deleted && a.entry_id == *id)
                            .map(|a| a.name.clone())
                            .collect(),
                        trashed: now.trashed,
                        updated_at: now.stamp.at,
                    })
                })
                .collect())
        })
    })
    .await
}

#[derive(Serialize)]
pub struct FileInfo {
    id: String,
    name: String,
    size: u64,
    kind: FileKind,
    public_key: Option<String>,
    created_at: i64,
}

#[derive(Serialize)]
pub struct RevisionInfo {
    stamp: Stamp,
    title: String,
    username: String,
    has_password: bool,
    trashed: bool,
}

#[derive(Serialize)]
pub struct Detail {
    id: String,
    /// Đã bỏ trống mọi giá trị bí mật; giao diện phải xin riêng khi cần hiện.
    data: EntryData,
    has_password: bool,
    trashed: bool,
    updated_at: i64,
    files: Vec<FileInfo>,
    history: Vec<RevisionInfo>,
}

#[tauri::command]
pub async fn get_entry(app: State<'_, Shared>, id: String) -> Reply<Detail> {
    run(app, move |app| {
        app.read(|v| {
            let now = v.doc().live(&id)?;
            let mut data = now.data.clone();
            let has_password = !data.password.is_empty();
            data.password.clear();
            for field in data.fields.iter_mut().filter(|f| f.secret) {
                field.value.clear();
            }
            let mut files: Vec<FileInfo> = v
                .doc()
                .attachments
                .iter()
                .filter(|(_, a)| !a.deleted && a.entry_id == id)
                .map(|(file_id, a)| FileInfo {
                    id: file_id.clone(),
                    name: a.name.clone(),
                    size: a.size,
                    kind: a.kind,
                    public_key: a.public_key.clone(),
                    created_at: a.created_at,
                })
                .collect();
            files.sort_by_key(|f| f.created_at);
            let history = v.doc().entries[&id].revisions[1..]
                .iter()
                .map(|r| RevisionInfo {
                    stamp: r.stamp.clone(),
                    title: r.data.title.clone(),
                    username: r.data.username.clone(),
                    has_password: !r.data.password.is_empty(),
                    trashed: r.trashed,
                })
                .collect();
            Ok(Detail {
                id: id.clone(),
                data,
                has_password,
                trashed: now.trashed,
                updated_at: now.stamp.at,
                files,
                history,
            })
        })
    })
    .await
}

/// Bản đầy đủ, chỉ dùng cho màn hình sửa.
#[tauri::command]
pub async fn get_entry_data(app: State<'_, Shared>, id: String) -> Reply<EntryData> {
    run(app, move |app| {
        app.read(|v| Ok(v.doc().live(&id)?.data.clone()))
    })
    .await
}

#[tauri::command]
pub async fn save_entry(
    app: State<'_, Shared>,
    id: Option<String>,
    data: EntryData,
) -> Reply<String> {
    run(app, move |app| {
        app.write(|v| v.edit(|d, dev| d.save(dev, id.as_deref(), data)))
    })
    .await
}

#[tauri::command]
pub async fn set_trashed(app: State<'_, Shared>, id: String, trashed: bool) -> Reply<()> {
    run(app, move |app| {
        app.write(|v| v.edit(|d, dev| d.set_trashed(dev, &id, trashed)))
    })
    .await
}

#[tauri::command]
pub async fn purge_entry(app: State<'_, Shared>, id: String) -> Reply<()> {
    run(app, move |app| app.write(|v| v.edit(|d, _| d.purge(&id)))).await
}

#[tauri::command]
pub async fn restore_revision(app: State<'_, Shared>, id: String, stamp: Stamp) -> Reply<()> {
    run(app, move |app| {
        app.write(|v| v.edit(|d, dev| d.restore_revision(dev, &id, &stamp)))
    })
    .await
}

/// `field = None` là mật khẩu, ngược lại là trường tự thêm thứ n. `stamp` để lấy từ lịch sử.
fn secret(
    app: &App,
    id: &str,
    field: Option<usize>,
    stamp: Option<Stamp>,
) -> Result<Zeroizing<String>> {
    app.read(|v| {
        let entry = v.doc().entries.get(id).ok_or(Error::NotFound)?;
        let data = match stamp {
            Some(stamp) => entry.revisions.iter().find(|r| r.stamp == stamp),
            None => entry.current(),
        }
        .map(|r| &r.data)
        .ok_or(Error::NotFound)?;
        let value = match field {
            None => &data.password,
            Some(n) => &data.fields.get(n).ok_or(Error::NotFound)?.value,
        };
        Ok(Zeroizing::new(value.clone()))
    })
}

#[tauri::command]
pub async fn reveal_secret(
    app: State<'_, Shared>,
    id: String,
    field: Option<usize>,
) -> Reply<String> {
    run(app, move |app| {
        Ok(secret(&app, &id, field, None)?.to_string())
    })
    .await
}

fn copy_and_clear(app: &App, text: Zeroizing<String>) -> Result<u32> {
    let seconds = app.read(|v| Ok(v.config().clipboard_seconds))?;
    app.clipboard.copy(text, Some(seconds))?;
    Ok(seconds)
}

/// Trả về số giây trước khi clipboard tự xoá.
#[tauri::command]
pub async fn copy_secret(
    app: State<'_, Shared>,
    id: String,
    field: Option<usize>,
    stamp: Option<Stamp>,
) -> Reply<u32> {
    run(app, move |app| {
        copy_and_clear(&app, secret(&app, &id, field, stamp)?)
    })
    .await
}

#[tauri::command]
pub async fn copy_text(app: State<'_, Shared>, text: String) -> Reply<()> {
    run(app, move |app| {
        app.clipboard.copy(Zeroizing::new(text), None)
    })
    .await
}

// ---------- File đính kèm ----------

/// Thêm file vào mục `id`, hoặc tạo mục mới nếu không có. Trả về mã mục.
fn attach(app: &App, id: Option<String>, loaded: Vec<LoadedFile>) -> Result<String> {
    let Some((first, _)) = loaded.first() else {
        return Err(Error::Invalid("Chưa chọn file nào.".into()));
    };
    app.write(|v| {
        let id = match id {
            Some(id) => id,
            None => v.edit(|d, dev| {
                let data = EntryData {
                    kind: Kind::Key,
                    title: first.clone(),
                    ..Default::default()
                };
                d.save(dev, None, data)
            })?,
        };
        for (name, content) in &loaded {
            v.attach(&id, name, content)?;
        }
        Ok(id)
    })
}

/// Mở hộp chọn file rồi đính vào mục. `None` nếu người dùng bấm huỷ.
#[tauri::command]
pub async fn attach_picked(app: State<'_, Shared>, id: Option<String>) -> Reply<Option<String>> {
    run(app, move |app| {
        let loaded = platform::pick_files(&app, false)?;
        if loaded.is_empty() {
            return Ok(None);
        }
        app.touch();
        attach(&app, id, loaded).map(Some)
    })
    .await
}

/// Đính các file được kéo thả vào cửa sổ.
#[tauri::command]
pub async fn add_files(
    app: State<'_, Shared>,
    id: Option<String>,
    paths: Vec<PathBuf>,
) -> Reply<String> {
    run(app, move |app| {
        attach(&app, id, platform::load_files(&paths)?)
    })
    .await
}

fn file_text(app: &App, id: &str) -> Result<Option<Zeroizing<String>>> {
    let (_, content) = app.read(|v| v.read_attachment(id))?;
    Ok(files::as_text(&content).map(|t| Zeroizing::new(t.to_owned())))
}

#[tauri::command]
pub async fn preview_file(app: State<'_, Shared>, id: String) -> Reply<Option<String>> {
    run(app, move |app| {
        Ok(file_text(&app, &id)?.map(|t| t.to_string()))
    })
    .await
}

#[tauri::command]
pub async fn copy_file(app: State<'_, Shared>, id: String) -> Reply<u32> {
    run(app, move |app| {
        let text = file_text(&app, &id)?.ok_or_else(|| {
            Error::Invalid("File này không phải dạng chữ. Hãy dùng Lưu ra máy.".into())
        })?;
        copy_and_clear(&app, text)
    })
    .await
}

/// Trả về `false` nếu người dùng bấm huỷ.
#[tauri::command]
pub async fn export_file(app: State<'_, Shared>, id: String) -> Reply<bool> {
    run(app, move |app| {
        let (name, content) = app.read(|v| v.read_attachment(&id))?;
        platform::save_as(&app, &name, &content)
    })
    .await
}

#[tauri::command]
pub async fn save_text(app: State<'_, Shared>, name: String, text: String) -> Reply<bool> {
    let text = Zeroizing::new(text);
    run(app, move |app| {
        platform::save_as(&app, &name, text.as_bytes())
    })
    .await
}

#[tauri::command]
pub async fn delete_file(app: State<'_, Shared>, id: String) -> Reply<()> {
    run(app, move |app| {
        app.write(|v| v.edit(|d, _| d.delete_attachment(&id)))
    })
    .await
}

// ---------- Công cụ và cài đặt ----------

#[tauri::command]
pub async fn generate_password(
    app: State<'_, Shared>,
    options: generator::Options,
) -> Reply<String> {
    run(app, move |_| Ok(generator::generate(options)?.to_string())).await
}

#[tauri::command]
pub async fn change_password(
    app: State<'_, Shared>,
    current: String,
    password: String,
) -> Reply<()> {
    let (current, password) = (Zeroizing::new(current), Zeroizing::new(password));
    run(app, move |app| {
        app.write(|v| v.change_password(&current, &password))
    })
    .await
}

#[tauri::command]
pub async fn new_recovery_code(app: State<'_, Shared>, password: String) -> Reply<String> {
    let password = Zeroizing::new(password);
    run(app, move |app| {
        app.write(|v| Ok(v.new_recovery_code(&password)?.to_string()))
    })
    .await
}

#[tauri::command]
pub async fn set_preferences(
    app: State<'_, Shared>,
    auto_lock_minutes: u32,
    clipboard_seconds: u32,
) -> Reply<()> {
    run(app, move |app| {
        app.write(|v| v.set_preferences(auto_lock_minutes, clipboard_seconds))
    })
    .await
}

#[tauri::command]
pub async fn sync_now(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| {
        app.sync();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn open_url(app: State<'_, Shared>, url: String) -> Reply<()> {
    run(app, move |app| {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(Error::Invalid(
                "Chỉ mở được địa chỉ http hoặc https.".into(),
            ));
        }
        app.handle()?
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|_| Error::Invalid("Không mở được trình duyệt.".into()))
    })
    .await
}

// ---------- Trình duyệt ----------

/// Cài cầu nối, mở thư mục tiện ích và trả về đường dẫn của nó.
#[tauri::command]
pub async fn install_extension(app: State<'_, Shared>) -> Reply<PathBuf> {
    run(app, |app| {
        let dir = platform::install_extension(&app.base)?;
        let _ = app
            .handle()?
            .opener()
            .open_path(dir.to_string_lossy(), None::<&str>);
        Ok(dir)
    })
    .await
}

#[derive(Serialize)]
pub struct BrowserInfo {
    id: String,
    name: String,
    paired_at: i64,
}

#[tauri::command]
pub async fn list_browsers(app: State<'_, Shared>) -> Reply<Vec<BrowserInfo>> {
    run(app, |app| {
        app.read(|v| {
            Ok(v.browsers()
                .iter()
                .map(|b| BrowserInfo {
                    id: b.id.clone(),
                    name: b.name.clone(),
                    paired_at: b.paired_at,
                })
                .collect())
        })
    })
    .await
}

#[tauri::command]
pub async fn remove_browser(app: State<'_, Shared>, id: String) -> Reply<()> {
    run(app, move |app| app.write(|v| v.unpair_browser(&id))).await
}

#[derive(Serialize)]
pub struct PairInfo {
    code: String,
    browser: String,
}

#[tauri::command]
pub fn pending_pair(app: State<'_, Shared>) -> Option<PairInfo> {
    lock(&app.pairing).as_ref().map(|p| PairInfo {
        code: p.code.clone(),
        browser: p.browser.clone(),
    })
}

/// `code` để chắc chắn câu trả lời dành cho đúng yêu cầu đang hiện trên màn hình.
#[tauri::command]
pub fn answer_pair(app: State<'_, Shared>, code: String, allow: bool) {
    let mut pairing = lock(&app.pairing);
    if pairing.as_ref().is_some_and(|p| p.code == code) {
        let _ = pairing.take().expect("vừa kiểm tra").answer.send(allow);
    }
}

// ---------- Điện thoại ----------

/// Ảnh SVG của mã QR để điện thoại quét. `None` nếu kho không lưu bằng cách đăng nhập Google.
#[tauri::command]
pub async fn phone_qr(app: State<'_, Shared>) -> Reply<Option<String>> {
    run(app, |app| {
        let invite = app.read(|v| {
            Ok(match (v.google(), &v.config().storage) {
                (Some(auth), Storage::Google { folder, .. }) => Some(Invite {
                    client: auth.client.clone(),
                    folder: folder.clone(),
                }),
                _ => None,
            })
        })?;
        let Some(invite) = invite else {
            return Ok(None);
        };
        let code =
            qrcode::QrCode::with_error_correction_level(invite.to_text(), qrcode::EcLevel::L)
                .map_err(|_| Error::Invalid("Không tạo được mã QR.".into()))?;
        Ok(Some(
            code.render::<qrcode::render::svg::Color>()
                .min_dimensions(280, 280)
                .build(),
        ))
    })
    .await
}

/// Nhận nội dung mã QR vừa quét. Trả về thư mục cần dùng sau khi đăng nhập.
#[tauri::command]
pub async fn accept_invite(app: State<'_, Shared>, text: String) -> Reply<DriveFolder> {
    run(app, move |app| {
        let invite = Invite::parse(&text)?;
        *lock(&app.oauth_client) = Some(invite.client);
        Ok(invite.folder)
    })
    .await
}

#[tauri::command]
pub async fn phone_info(app: State<'_, Shared>) -> Reply<PhoneInfo> {
    run(app, |app| platform::phone_info(&app)).await
}

#[tauri::command]
pub async fn set_biometric(app: State<'_, Shared>, on: bool) -> Reply<()> {
    run(app, move |app| platform::set_biometric(&app, on)).await
}

#[tauri::command]
pub async fn unlock_biometric(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| platform::unlock_biometric(&app)).await
}

#[tauri::command]
pub async fn open_autofill_settings(app: State<'_, Shared>) -> Reply<()> {
    run(app, |app| platform::open_autofill_settings(&app)).await
}
