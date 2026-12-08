//! Kho trên máy này: luôn có một bản đầy đủ đã mã hoá để dùng khi không có mạng.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    crypto::{self, Key},
    files,
    google::{DriveFolder, GoogleAuth},
    keyring::Keyring,
    model::{now_ms, Attachment, Document},
    store::{write_atomic, Store},
    sync::{self, Outcome, Snapshot},
    Error, Result,
};

const LOCAL: &str = "local.vault";
const CONFIG: &str = "config.json";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Storage {
    Folder { path: PathBuf },
    Google { folder: DriveFolder, email: String },
}

/// Cấu hình không bí mật, đọc được cả khi kho đang khoá.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub device_id: String,
    pub storage: Storage,
    pub auto_lock_minutes: u32,
    pub clipboard_seconds: u32,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LocalData {
    doc: Document,
    google: Option<GoogleAuth>,
    published: Option<String>,
    browsers: Vec<Browser>,
}

/// Tiện ích trình duyệt đã được người dùng cho phép lấy mật khẩu trên máy này.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Browser {
    pub id: String,
    pub name: String,
    pub token_hash: String,
    pub paired_at: i64,
}

fn hash_token(token: &str) -> String {
    data_encoding::HEXLOWER.encode(&Sha256::digest(token))
}

pub struct Vault {
    dir: PathBuf,
    key: Key,
    keyring: Keyring,
    config: Config,
    data: LocalData,
    seen: HashMap<String, String>,
}

pub fn exists(dir: &Path) -> bool {
    dir.join(sync::KEYRING).exists() && dir.join(LOCAL).exists() && dir.join(CONFIG).exists()
}

pub fn read_config(dir: &Path) -> Result<Config> {
    serde_json::from_slice(&fs::read(dir.join(CONFIG))?).map_err(|_| Error::Corrupt(CONFIG.into()))
}

fn read_keyring(dir: &Path) -> Result<Keyring> {
    Keyring::parse(&fs::read(dir.join(sync::KEYRING))?)
}

/// Gỡ kho khỏi máy này. Không đụng tới bản trên Drive.
pub fn forget(dir: &Path) -> Result<()> {
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

impl Vault {
    /// Tạo kho mới trong một thư mục chưa có kho. Trả về kèm mã khôi phục.
    pub fn create(
        dir: &Path,
        password: &str,
        storage: Storage,
        google: Option<GoogleAuth>,
        store: &dyn Store,
    ) -> Result<(Vault, Zeroizing<String>)> {
        if sync::find_keyring(store)?.is_some() {
            return Err(Error::DifferentVault);
        }
        let (keyring, key, code) = Keyring::create(password)?;
        let vault = Vault::init(dir, key, keyring, storage, google, store)?;
        Ok((vault, code))
    }

    /// Mở kho đã có sẵn trong thư mục lưu trữ, dùng khi thêm máy mới.
    pub fn join(
        dir: &Path,
        password: &str,
        storage: Storage,
        google: Option<GoogleAuth>,
        store: &dyn Store,
    ) -> Result<Vault> {
        let keyring = sync::find_keyring(store)?.ok_or(Error::NotFound)?;
        let key = keyring.unlock(password)?;
        Vault::init(dir, key, keyring, storage, google, store)
    }

    /// Như `join` nhưng dùng mã khôi phục và đặt mật khẩu chính mới.
    pub fn join_with_recovery(
        dir: &Path,
        code: &str,
        new_password: &str,
        storage: Storage,
        google: Option<GoogleAuth>,
        store: &dyn Store,
    ) -> Result<Vault> {
        let mut keyring = sync::find_keyring(store)?.ok_or(Error::NotFound)?;
        let key = keyring.unlock_with_recovery(code)?;
        keyring.change_password(&key, new_password)?;
        Vault::init(dir, key, keyring, storage, google, store)
    }

    /// Chỉ ghi xuống máy sau khi lượt đồng bộ đầu tiên thành công, để lỗi giữa chừng
    /// không để lại một kho dở dang.
    fn init(
        dir: &Path,
        key: Key,
        keyring: Keyring,
        storage: Storage,
        google: Option<GoogleAuth>,
        store: &dyn Store,
    ) -> Result<Vault> {
        let mut vault = Vault {
            dir: dir.to_owned(),
            key,
            keyring,
            config: Config {
                device_id: crypto::random_id(),
                storage,
                auto_lock_minutes: 10,
                clipboard_seconds: 30,
            },
            data: LocalData {
                google,
                ..Default::default()
            },
            seen: HashMap::new(),
        };
        fs::create_dir_all(vault.blobs())?;
        let outcome = sync::run(vault.snapshot(), store)?;
        vault.absorb(outcome)?;
        vault.save_config()?;
        Ok(vault)
    }

    pub fn unlock(dir: &Path, password: &str) -> Result<Vault> {
        let keyring = read_keyring(dir)?;
        let key = keyring.unlock(password)?;
        Vault::load(dir, key, keyring)
    }

    pub fn unlock_with_recovery(dir: &Path, code: &str, new_password: &str) -> Result<Vault> {
        let keyring = read_keyring(dir)?;
        let key = keyring.unlock_with_recovery(code)?;
        let mut vault = Vault::load(dir, key, keyring)?;
        vault.set_password(new_password)?;
        Ok(vault)
    }

    /// Dữ liệu để mở lại kho mà không cần mật khẩu. Người gọi phải cất nó trong vùng bảo mật của
    /// hệ điều hành (Android Keystore, khoá bằng vân tay).
    pub fn quick_token(&self) -> Zeroizing<Vec<u8>> {
        let mut token = Zeroizing::new(self.key.bytes().to_vec());
        token.extend(self.keyring.generation.to_le_bytes());
        token
    }

    /// Đổi mật khẩu chính ở bất kỳ máy nào cũng làm token cũ hết hiệu lực.
    pub fn unlock_with_token(dir: &Path, token: &[u8]) -> Result<Vault> {
        let keyring = read_keyring(dir)?;
        let (key, generation) = token.split_at_checked(32).ok_or(Error::WrongPassword)?;
        if generation != keyring.generation.to_le_bytes() {
            return Err(Error::WrongPassword);
        }
        let key = Key::from_slice(key)?;
        keyring.verify(&key).map_err(|_| Error::WrongPassword)?;
        Vault::load(dir, key, keyring)
    }

    fn load(dir: &Path, key: Key, keyring: Keyring) -> Result<Vault> {
        let context = local_context(&keyring.vault_id);
        let plain = crypto::open(&key.derive("local"), &context, &fs::read(dir.join(LOCAL))?)?;
        let data = serde_json::from_slice(&plain).map_err(|_| Error::Corrupt(LOCAL.into()))?;
        Ok(Vault {
            dir: dir.to_owned(),
            key,
            keyring,
            config: read_config(dir)?,
            data,
            seen: HashMap::new(),
        })
    }

    pub fn doc(&self) -> &Document {
        &self.data.doc
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn google(&self) -> Option<&GoogleAuth> {
        self.data.google.as_ref()
    }

    pub fn id(&self) -> &str {
        &self.keyring.vault_id
    }

    fn blobs(&self) -> PathBuf {
        self.dir.join("files")
    }

    /// Sửa kho rồi lưu ngay. Nếu lưu lỗi thì trả lại trạng thái cũ để màn hình khớp với ổ đĩa.
    pub fn edit<T>(&mut self, f: impl FnOnce(&mut Document, &str) -> Result<T>) -> Result<T> {
        let before = self.data.doc.clone();
        let result = f(&mut self.data.doc, &self.config.device_id)
            .and_then(|value| self.save_local().map(|_| value));
        if result.is_err() {
            self.data.doc = before;
        }
        result
    }

    pub fn attach(&mut self, entry_id: &str, name: &str, content: &[u8]) -> Result<String> {
        self.data.doc.live(entry_id)?;
        if content.len() as u64 > files::MAX_FILE_BYTES {
            return Err(Error::FileTooLarge {
                name: name.to_owned(),
                max_mb: files::MAX_FILE_BYTES / 1024 / 1024,
            });
        }
        let id = crypto::random_id();
        let (kind, public_key) = files::detect(name, content);
        let sealed = crypto::seal(
            &self.key.derive("file"),
            &sync::blob_context(&self.keyring.vault_id, &id),
            content,
        );
        write_atomic(&sync::blob_path(&self.blobs(), &id), &sealed)?;
        let info = Attachment {
            entry_id: entry_id.to_owned(),
            name: name.to_owned(),
            size: content.len() as u64,
            kind,
            public_key,
            created_at: now_ms(),
            deleted: false,
        };
        self.edit(|doc, _| {
            doc.attachments.insert(id.clone(), info);
            Ok(id)
        })
    }

    pub fn read_attachment(&self, id: &str) -> Result<(String, Zeroizing<Vec<u8>>)> {
        let info = self
            .data
            .doc
            .attachments
            .get(id)
            .filter(|a| !a.deleted)
            .ok_or(Error::NotFound)?;
        let sealed = fs::read(sync::blob_path(&self.blobs(), id))
            .map_err(|_| Error::FileMissing(info.name.clone()))?;
        let context = sync::blob_context(&self.keyring.vault_id, id);
        let plain = crypto::open(&self.key.derive("file"), &context, &sealed)?;
        Ok((info.name.clone(), plain))
    }

    pub fn change_password(&mut self, current: &str, new: &str) -> Result<()> {
        self.keyring.unlock(current)?;
        self.set_password(new)
    }

    fn set_password(&mut self, new: &str) -> Result<()> {
        let mut ring = self.keyring.clone();
        ring.change_password(&self.key, new)?;
        self.save_keyring(ring)
    }

    pub fn new_recovery_code(&mut self, password: &str) -> Result<Zeroizing<String>> {
        self.keyring.unlock(password)?;
        let mut ring = self.keyring.clone();
        let code = ring.new_recovery_code(&self.key);
        self.save_keyring(ring)?;
        Ok(code)
    }

    pub fn set_preferences(
        &mut self,
        auto_lock_minutes: u32,
        clipboard_seconds: u32,
    ) -> Result<()> {
        self.config.auto_lock_minutes = auto_lock_minutes.clamp(1, 240);
        self.config.clipboard_seconds = clipboard_seconds.clamp(5, 300);
        self.save_config()
    }

    /// Chuyển sang nơi lưu khác (hoặc đăng nhập lại). Nơi mới phải trống hoặc chứa đúng kho này.
    pub fn set_storage(
        &mut self,
        storage: Storage,
        google: Option<GoogleAuth>,
        store: &dyn Store,
    ) -> Result<Vec<String>> {
        let mut snapshot = self.snapshot();
        snapshot.published = None;
        snapshot.seen.clear();
        let outcome = sync::run(snapshot, store)?;
        self.config.storage = storage;
        self.data.google = google;
        self.seen.clear();
        let warnings = self.absorb(outcome)?;
        self.save_config()?;
        Ok(warnings)
    }

    pub fn browsers(&self) -> &[Browser] {
        &self.data.browsers
    }

    pub fn is_paired(&self, token: &str) -> bool {
        let hash = hash_token(token);
        self.data.browsers.iter().any(|b| b.token_hash == hash)
    }

    pub fn pair_browser(&mut self, name: &str, token: &str) -> Result<()> {
        // Tiện ích tự sinh mã 32 byte ngẫu nhiên; từ chối mã ngắn có thể đoán được.
        if token.len() < 43 {
            return Err(Error::Invalid(
                "Mã kết nối của tiện ích không hợp lệ.".into(),
            ));
        }
        if !self.is_paired(token) {
            self.data.browsers.push(Browser {
                id: crypto::random_id(),
                name: name.to_owned(),
                token_hash: hash_token(token),
                paired_at: now_ms(),
            });
        }
        self.save_local()
    }

    pub fn unpair_browser(&mut self, id: &str) -> Result<()> {
        self.data.browsers.retain(|b| b.id != id);
        self.save_local()
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            blobs: self.blobs(),
            device_id: self.config.device_id.clone(),
            key: self.key.clone(),
            keyring: self.keyring.clone(),
            doc: self.data.doc.clone(),
            published: self.data.published.clone(),
            seen: self.seen.clone(),
        }
    }

    /// Nhận kết quả đồng bộ. Gộp chứ không thay, vì người dùng có thể đã sửa trong lúc chờ mạng.
    pub fn absorb(&mut self, outcome: Outcome) -> Result<Vec<String>> {
        if outcome.keyring.vault_id != self.keyring.vault_id {
            return Err(Error::DifferentVault);
        }
        self.data.doc.merge(&outcome.doc);
        self.data.published = outcome.published;
        self.seen = outcome.seen;
        self.save_local()?;
        if outcome.keyring.is_newer_than(&self.keyring) || !self.dir.join(sync::KEYRING).exists() {
            self.save_keyring(outcome.keyring)?;
        }
        Ok(outcome.warnings)
    }

    fn save_local(&self) -> Result<()> {
        let plain =
            Zeroizing::new(serde_json::to_vec(&self.data).expect("kho luôn serialize được"));
        let context = local_context(&self.keyring.vault_id);
        let sealed = crypto::seal(&self.key.derive("local"), &context, &plain);
        write_atomic(&self.dir.join(LOCAL), &sealed)
    }

    fn save_keyring(&mut self, ring: Keyring) -> Result<()> {
        write_atomic(&self.dir.join(sync::KEYRING), &ring.to_bytes())?;
        self.keyring = ring;
        Ok(())
    }

    fn save_config(&self) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(&self.config).expect("cấu hình luôn serialize được");
        write_atomic(&self.dir.join(CONFIG), &bytes)
    }
}

fn local_context(vault_id: &str) -> String {
    format!("{vault_id}/local")
}
