use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc::{self, RecvTimeoutError, Sender},
        Arc, Mutex, MutexGuard, OnceLock,
    },
    thread,
    time::Duration,
};

use serde::Serialize;
use tauri::{AppHandle, Emitter};
use vault_core::{
    google::{Drive, DriveStore, Endpoints, GoogleAuth, OAuthClient},
    model::now_ms,
    store::{FolderStore, Store},
    sync,
    vault::{Storage, Vault},
    Error, Result,
};

use crate::clipboard::Clip;

const SYNC_EVERY: Duration = Duration::from_secs(60);
const SYNC_DEBOUNCE: Duration = Duration::from_millis(1500);

pub type Shared = Arc<App>;

/// Trình duyệt đang chờ người dùng cho phép.
pub struct PairRequest {
    pub code: String,
    pub browser: String,
    pub answer: Sender<bool>,
}

/// Nơi lưu vừa được chọn trong phần thiết lập nhưng chưa xác nhận.
#[derive(Clone)]
pub struct Pending {
    pub storage: Storage,
    pub google: Option<GoogleAuth>,
    pub store: Arc<dyn Store>,
    pub drive: Option<Arc<Drive>>,
}

#[derive(Clone, Default, Serialize)]
pub struct SyncStatus {
    pub state: &'static str,
    pub at: Option<i64>,
    pub code: Option<&'static str>,
    pub message: Option<String>,
    pub warnings: Vec<String>,
}

pub struct App {
    /// Trống khi Android chỉ chạy dịch vụ tự điền mà chưa mở giao diện.
    handle: OnceLock<AppHandle>,
    pub base: PathBuf,
    pub dir: PathBuf,
    pub pairing: Mutex<Option<PairRequest>>,
    pub clipboard: Clip,
    pub pending: Mutex<Option<Pending>>,
    pub oauth_client: Mutex<Option<OAuthClient>>,
    /// Đã đăng nhập nhưng chưa chọn thư mục.
    pub logged_in: Mutex<Option<Arc<Drive>>>,
    pub cancel_login: AtomicBool,
    pub status: Mutex<SyncStatus>,
    vault: Mutex<Option<Vault>>,
    drive: Mutex<Option<Arc<Drive>>>,
    /// Chỉ một lượt đồng bộ chạy tại một thời điểm. Luôn lấy khoá này trước `vault`.
    syncing: Mutex<()>,
    dirty: AtomicBool,
    last_activity: AtomicI64,
    wake: Sender<()>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn start(base: PathBuf) -> Shared {
        let (wake, requests) = mpsc::channel();
        let app = Arc::new(App {
            handle: OnceLock::new(),
            dir: base.join("vault"),
            base,
            pairing: Mutex::default(),
            clipboard: Clip::default(),
            pending: Mutex::default(),
            oauth_client: Mutex::default(),
            logged_in: Mutex::default(),
            cancel_login: AtomicBool::new(false),
            status: Mutex::default(),
            vault: Mutex::default(),
            drive: Mutex::default(),
            syncing: Mutex::default(),
            dirty: AtomicBool::new(false),
            last_activity: AtomicI64::new(now_ms()),
            wake,
        });

        let worker = app.clone();
        thread::spawn(move || loop {
            match requests.recv_timeout(SYNC_EVERY) {
                // Gom các thay đổi liên tiếp vào một lượt.
                Ok(()) => while requests.recv_timeout(SYNC_DEBOUNCE).is_ok() {},
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            worker.sync();
        });

        let watcher = app.clone();
        thread::spawn(move || loop {
            thread::sleep(Duration::from_secs(5));
            watcher.enforce_auto_lock();
        });
        app
    }

    pub fn attach_handle(&self, handle: AppHandle) {
        let _ = self.handle.set(handle);
    }

    pub fn handle(&self) -> Result<&AppHandle> {
        self.handle
            .get()
            .ok_or_else(|| Error::Invalid("Hãy mở ứng dụng Smart Vault trước.".into()))
    }

    pub fn emit<T: Serialize + Clone>(&self, event: &str, payload: T) {
        if let Some(handle) = self.handle.get() {
            let _ = handle.emit(event, payload);
        }
    }

    /// Khoá nếu đã để quá lâu. Gọi trước khi dùng kho, vì máy ngủ thì luồng canh giờ cũng ngủ.
    pub fn enforce_auto_lock(self: &Arc<Self>) {
        let idle = now_ms() - self.last_activity.load(Ordering::Relaxed);
        let limit = lock(&self.vault)
            .as_ref()
            .map(|v| i64::from(v.config().auto_lock_minutes) * 60_000);
        if limit.is_some_and(|limit| idle >= limit) {
            self.lock_vault();
        }
    }

    pub fn touch(&self) {
        self.last_activity.store(now_ms(), Ordering::Relaxed);
    }

    pub fn is_unlocked(&self) -> bool {
        lock(&self.vault).is_some()
    }

    pub fn read<T>(&self, f: impl FnOnce(&Vault) -> Result<T>) -> Result<T> {
        f(lock(&self.vault).as_ref().ok_or(Error::Locked)?)
    }

    /// Sửa kho và hẹn đồng bộ.
    pub fn write<T>(&self, f: impl FnOnce(&mut Vault) -> Result<T>) -> Result<T> {
        let value = f(lock(&self.vault).as_mut().ok_or(Error::Locked)?)?;
        self.dirty.store(true, Ordering::Relaxed);
        self.request_sync();
        Ok(value)
    }

    /// Thao tác cần ghi trực tiếp lên nơi lưu, không chạy chồng với lượt đồng bộ nền.
    pub fn exclusive<T>(&self, f: impl FnOnce(&mut Option<Vault>) -> Result<T>) -> Result<T> {
        let _guard = lock(&self.syncing);
        f(&mut lock(&self.vault))
    }

    pub fn open(&self, vault: Vault, drive: Option<Arc<Drive>>) {
        self.touch();
        *lock(&self.drive) = drive;
        *lock(&self.vault) = Some(vault);
        *lock(&self.pending) = None;
        *lock(&self.logged_in) = None;
        // Lần mở trước có thể đã tắt trước khi kịp đồng bộ.
        self.dirty.store(true, Ordering::Relaxed);
        self.request_sync();
        self.emit("unlocked", ());
    }

    pub fn replace_drive(&self, drive: Option<Arc<Drive>>) {
        *lock(&self.drive) = drive;
        *lock(&self.pending) = None;
        *lock(&self.logged_in) = None;
    }

    pub fn lock_vault(self: &Arc<Self>) {
        // Lấy ảnh chụp trước khi bỏ khoá để vẫn đẩy nốt thay đổi lên Drive.
        let last = self
            .has_unsynced()
            .then(|| self.prepare())
            .and_then(Result::ok);
        let vault = lock(&self.vault).take();
        *lock(&self.drive) = None;
        if vault.is_none() {
            return;
        }
        drop(vault);
        if let Some((snapshot, store)) = last {
            let app = self.clone();
            thread::spawn(move || {
                let _guard = lock(&app.syncing);
                let _ = sync::run(snapshot, store.as_ref());
            });
        }
        self.emit("locked", ());
    }

    pub fn has_unsynced(&self) -> bool {
        self.dirty.load(Ordering::Relaxed) && self.is_unlocked()
    }

    pub fn request_sync(&self) {
        let _ = self.wake.send(());
    }

    fn prepare(&self) -> Result<(sync::Snapshot, Arc<dyn Store>)> {
        let vault = lock(&self.vault);
        let vault = vault.as_ref().ok_or(Error::Locked)?;
        let store: Arc<dyn Store> = match &vault.config().storage {
            Storage::Folder { path } => Arc::new(FolderStore::new(path)),
            Storage::Google { folder, .. } => {
                let mut drive = lock(&self.drive);
                if drive.is_none() {
                    let auth = vault.google().cloned().ok_or(Error::AuthExpired)?;
                    *drive = Some(Arc::new(Drive::new(auth, Endpoints::default())?));
                }
                let drive = drive.clone().expect("vừa khởi tạo");
                Arc::new(DriveStore {
                    drive,
                    folder: folder.clone(),
                })
            }
        };
        Ok((vault.snapshot(), store))
    }

    pub fn sync(&self) {
        let _guard = lock(&self.syncing);
        if !self.is_unlocked() {
            return;
        }
        let at = lock(&self.status).at;
        self.publish(SyncStatus {
            state: "running",
            at,
            ..Default::default()
        });
        // Hạ cờ trước khi chụp: sửa đổi đến sau sẽ dựng cờ lên lại.
        self.dirty.store(false, Ordering::Relaxed);
        let result = self.prepare().and_then(|(snapshot, store)| {
            let outcome = sync::run(snapshot, store.as_ref())?;
            let mut vault = lock(&self.vault);
            let vault = vault.as_mut().ok_or(Error::Locked)?;
            let before = vault.doc().clone();
            let warnings = vault.absorb(outcome)?;
            Ok((warnings, *vault.doc() != before))
        });
        match result {
            Ok((warnings, changed)) => {
                self.publish(SyncStatus {
                    state: "ok",
                    at: Some(now_ms()),
                    warnings,
                    ..Default::default()
                });
                if changed {
                    self.emit("changed", ());
                }
            }
            Err(Error::Locked) => {}
            Err(e) => {
                self.dirty.store(true, Ordering::Relaxed);
                self.publish(SyncStatus {
                    state: "error",
                    at,
                    code: Some(e.code()),
                    message: Some(e.to_string()),
                    warnings: vec![],
                });
            }
        }
    }

    pub fn publish(&self, status: SyncStatus) {
        *lock(&self.status) = status.clone();
        self.emit("sync", status);
    }
}
