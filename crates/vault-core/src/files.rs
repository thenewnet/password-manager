//! Nhận diện các loại file khoá thường gặp từ tên và nội dung.

use serde::{Deserialize, Serialize};

pub const MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_PREVIEW_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    Age,
    Ssh,
    Pem,
    Env,
    Kubeconfig,
    Putty,
    Other,
}

pub fn detect(name: &str, content: &[u8]) -> (FileKind, Option<String>) {
    let name = name.to_lowercase();
    let text = String::from_utf8_lossy(&content[..content.len().min(64 * 1024)]);
    if text.contains("AGE-SECRET-KEY-") || name.ends_with(".agekey") {
        // age-keygen ghi khoá công khai trong dòng chú thích "# public key: age1..."
        let public = text.lines().find_map(|line| {
            let value = line
                .trim_start()
                .strip_prefix('#')?
                .trim()
                .strip_prefix("public key:")?;
            let value = value.trim();
            value.starts_with("age1").then(|| value.to_owned())
        });
        return (FileKind::Age, public);
    }
    let kind = if text.contains("-----BEGIN OPENSSH PRIVATE KEY-----")
        || text.contains("-----BEGIN RSA PRIVATE KEY-----")
        || text.contains("-----BEGIN EC PRIVATE KEY-----")
        || name.starts_with("id_")
    {
        FileKind::Ssh
    } else if text.starts_with("PuTTY-User-Key-File") || name.ends_with(".ppk") {
        FileKind::Putty
    } else if text.contains("-----BEGIN ") || name.ends_with(".pem") || name.ends_with(".p12") {
        FileKind::Pem
    } else if name.starts_with(".env") || name.ends_with(".env") {
        FileKind::Env
    } else if text.contains("apiVersion:") && text.contains("clusters:") {
        FileKind::Kubeconfig
    } else {
        FileKind::Other
    };
    (kind, None)
}

/// Nội dung dạng chữ để xem trong ứng dụng; `None` nếu là file nhị phân hoặc quá dài.
pub fn as_text(content: &[u8]) -> Option<&str> {
    if content.len() > MAX_PREVIEW_BYTES || content.contains(&0) {
        return None;
    }
    std::str::from_utf8(content).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_common_files() {
        let age = b"# created: 2026-01-01\n# public key: age1abc\nAGE-SECRET-KEY-1XYZ\n";
        assert_eq!(
            detect("prod.txt", age),
            (FileKind::Age, Some("age1abc".into()))
        );
        assert_eq!(detect("PROD.AGEKEY", b""), (FileKind::Age, None));
        assert_eq!(detect("id_ed25519", b"x").0, FileKind::Ssh);
        assert_eq!(
            detect("k", b"-----BEGIN OPENSSH PRIVATE KEY-----").0,
            FileKind::Ssh
        );
        assert_eq!(
            detect("tls.key", b"-----BEGIN PRIVATE KEY-----").0,
            FileKind::Pem
        );
        assert_eq!(detect(".env.production", b"A=1").0, FileKind::Env);
        assert_eq!(detect("a.bin", &[0, 159, 146]).0, FileKind::Other);
        assert!(as_text(&[0, 1]).is_none());
    }
}
