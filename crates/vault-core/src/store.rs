//! Nơi chứa dữ liệu đã mã hoá. Chỉ cần liệt kê, đọc, ghi, xoá file trong một thư mục.

use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use crate::{crypto, Error, Result};

#[derive(Clone, Debug)]
pub struct RemoteFile {
    pub id: String,
    pub name: String,
    /// Đổi khi nội dung đổi.
    pub version: String,
}

pub trait Store: Send + Sync {
    fn list(&self) -> Result<Vec<RemoteFile>>;
    fn get(&self, file: &RemoteFile) -> Result<Vec<u8>>;
    fn put(&self, name: &str, existing: Option<&RemoteFile>, bytes: &[u8]) -> Result<RemoteFile>;
    fn delete(&self, file: &RemoteFile) -> Result<()>;
}

/// Một thư mục trên máy, thường là thư mục do Google Drive cho máy tính đồng bộ.
pub struct FolderStore {
    root: PathBuf,
}

impl FolderStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        FolderStore { root: root.into() }
    }

    fn describe(&self, name: &str) -> Result<RemoteFile> {
        let meta = fs::metadata(self.root.join(name))?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        Ok(RemoteFile {
            id: name.to_owned(),
            name: name.to_owned(),
            version: format!("{modified}-{}", meta.len()),
        })
    }
}

impl Store for FolderStore {
    fn list(&self) -> Result<Vec<RemoteFile>> {
        // Không tự tạo thư mục: nếu ổ Drive chưa gắn, tạo mới sẽ ghi nhầm chỗ mà không ai biết.
        if !self.root.is_dir() {
            return Err(Error::StorageMissing(self.root.display().to_string()));
        }
        let mut files = vec![];
        for item in fs::read_dir(&self.root)? {
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if name.starts_with('.') || !item.file_type()?.is_file() {
                continue;
            }
            match self.describe(&name) {
                Ok(file) => files.push(file),
                Err(Error::Io(e)) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(files)
    }

    fn get(&self, file: &RemoteFile) -> Result<Vec<u8>> {
        Ok(fs::read(self.root.join(&file.name))?)
    }

    fn put(&self, name: &str, _existing: Option<&RemoteFile>, bytes: &[u8]) -> Result<RemoteFile> {
        if !self.root.is_dir() {
            return Err(Error::StorageMissing(self.root.display().to_string()));
        }
        write_atomic(&self.root.join(name), bytes)?;
        self.describe(name)
    }

    fn delete(&self, file: &RemoteFile) -> Result<()> {
        remove_if_exists(&self.root.join(&file.name))
    }
}

pub fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Ghi ra file tạm rồi đổi tên, để mất điện giữa chừng không làm hỏng bản cũ.
/// File tạo ra chỉ chủ sở hữu đọc được (trên Linux và macOS).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().ok_or(Error::NotFound)?;
    let tmp = dir.join(format!(".tmp-{}", crypto::random_id()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    Ok(result?)
}
