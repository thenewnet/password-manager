//! Đồng bộ kho với một thư mục.
//!
//! Trong thư mục có:
//! - `keyring.json`: khoá kho đã bọc.
//! - `device-<id>.vault`: bản đầy đủ của kho do từng máy ghi. Mỗi máy chỉ ghi file của mình và đọc
//!   file của mọi máy, nên hai máy đồng bộ cùng lúc không bao giờ ghi đè nhau.
//! - `file-<id>.bin`: từng file đính kèm, ghi một lần rồi không sửa.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{
    crypto::{self, Key},
    keyring::Keyring,
    model::Document,
    store::{remove_if_exists, write_atomic, RemoteFile, Store},
    Error, Result,
};

pub const KEYRING: &str = "keyring.json";

/// Mọi thứ một lượt đồng bộ cần, tách khỏi kho đang mở để giao diện không phải chờ mạng.
pub struct Snapshot {
    pub blobs: PathBuf,
    pub device_id: String,
    pub key: Key,
    pub keyring: Keyring,
    pub doc: Document,
    pub published: Option<String>,
    pub seen: HashMap<String, String>,
}

pub struct Outcome {
    pub keyring: Keyring,
    pub doc: Document,
    pub published: Option<String>,
    pub seen: HashMap<String, String>,
    pub warnings: Vec<String>,
}

pub fn device_file(id: &str) -> String {
    format!("device-{id}.vault")
}

pub fn blob_file(id: &str) -> String {
    format!("file-{id}.bin")
}

fn parse_name<'a>(name: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    let id = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
    crypto::is_id(id).then_some(id)
}

pub fn blob_context(vault_id: &str, id: &str) -> String {
    format!("{vault_id}/file/{id}")
}

fn doc_context(vault_id: &str, device: &str) -> String {
    format!("{vault_id}/device/{device}")
}

pub fn fingerprint(key: &Key, bytes: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key.derive("fingerprint").bytes())
        .expect("khoá 32 byte");
    mac.update(bytes);
    data_encoding::HEXLOWER.encode(&mac.finalize().into_bytes())
}

/// Tìm keyring trong thư mục; `None` nghĩa là thư mục chưa có kho.
pub fn find_keyring(store: &dyn Store) -> Result<Option<Keyring>> {
    let files = store.list()?;
    let rings = read_keyrings(store, &files)?;
    let newest =
        rings
            .into_iter()
            .map(|(_, ring)| ring)
            .reduce(|a, b| if b.is_newer_than(&a) { b } else { a });
    if newest.is_none()
        && files
            .iter()
            .any(|f| parse_name(&f.name, "device-", ".vault").is_some())
    {
        return Err(Error::Corrupt(
            "thư mục có dữ liệu kho nhưng thiếu keyring.json. Nếu vừa cài Google Drive, hãy chờ tải xong."
                .into(),
        ));
    }
    Ok(newest)
}

fn read_keyrings<'a>(
    store: &dyn Store,
    files: &'a [RemoteFile],
) -> Result<Vec<(&'a RemoteFile, Keyring)>> {
    files
        .iter()
        .filter(|f| f.name == KEYRING)
        .map(|f| Ok((f, Keyring::parse(&store.get(f)?)?)))
        .collect()
}

pub fn run(mut s: Snapshot, store: &dyn Store) -> Result<Outcome> {
    let files = store.list()?;
    let mut warnings = vec![];
    sync_keyring(&mut s, store, &files)?;
    let vault_id = s.keyring.vault_id.clone();
    let doc_key = s.key.derive("document");
    let own_name = device_file(&s.device_id);

    for file in &files {
        let Some(device) = parse_name(&file.name, "device-", ".vault") else {
            continue;
        };
        if s.seen.get(&file.id) == Some(&file.version) {
            continue;
        }
        let sealed = match store.get(file) {
            Ok(bytes) => bytes,
            Err(Error::NotFound) => continue,
            Err(e) => return Err(e),
        };
        let doc = crypto::open(&doc_key, &doc_context(&vault_id, device), &sealed)
            .ok()
            .and_then(|plain| serde_json::from_slice::<Document>(&plain).ok());
        match doc {
            Some(doc) => {
                s.doc.merge(&doc);
                s.seen.insert(file.id.clone(), file.version.clone());
            }
            // File của chính máy này hỏng thì ghi lại từ bản trên máy.
            None if device == s.device_id => s.published = None,
            None => warnings.push(format!(
                "Bỏ qua {} vì không đọc được. Có thể file đang được tải dở.",
                file.name
            )),
        }
    }

    sync_blobs(&s, store, &files, &vault_id, &mut warnings)?;

    // Ghi kho sau cùng: máy khác thấy tên file đính kèm thì file đã có sẵn.
    let plain =
        zeroize::Zeroizing::new(serde_json::to_vec(&s.doc).expect("kho luôn serialize được"));
    let print = fingerprint(&s.key, &plain);
    let own = files.iter().find(|f| f.name == own_name);
    if own.is_none() || s.published.as_deref() != Some(print.as_str()) {
        let sealed = crypto::seal(&doc_key, &doc_context(&vault_id, &s.device_id), &plain);
        let file = store.put(&own_name, own, &sealed)?;
        s.seen.insert(file.id, file.version);
        s.published = Some(print);
    }
    Ok(Outcome {
        keyring: s.keyring,
        doc: s.doc,
        published: s.published,
        seen: s.seen,
        warnings,
    })
}

fn sync_keyring(s: &mut Snapshot, store: &dyn Store, files: &[RemoteFile]) -> Result<()> {
    let rings = read_keyrings(store, files)?;
    for (_, ring) in &rings {
        if ring.vault_id != s.keyring.vault_id {
            return Err(Error::DifferentVault);
        }
        ring.verify(&s.key)?;
        if ring.is_newer_than(&s.keyring) {
            s.keyring = ring.clone();
        }
    }
    if rings.is_empty() {
        store.put(KEYRING, None, &s.keyring.to_bytes())?;
    }
    for (file, ring) in &rings {
        if *ring != s.keyring {
            store.put(KEYRING, Some(file), &s.keyring.to_bytes())?;
        }
    }
    Ok(())
}

fn sync_blobs(
    s: &Snapshot,
    store: &dyn Store,
    files: &[RemoteFile],
    vault_id: &str,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let blob_key = s.key.derive("file");
    let mut remote: HashMap<&str, Vec<&RemoteFile>> = HashMap::new();
    for file in files {
        if let Some(id) = parse_name(&file.name, "file-", ".bin") {
            remote.entry(id).or_default().push(file);
        }
    }
    for (id, info) in &s.doc.attachments {
        if !crypto::is_id(id) {
            continue;
        }
        let local = blob_path(&s.blobs, id);
        let copies = remote.get(id.as_str()).map_or(&[][..], |v| v);
        if info.deleted {
            remove_if_exists(&local)?;
            for file in copies {
                store.delete(file)?;
            }
        } else if !local.exists() {
            let mut found = false;
            for file in copies {
                let sealed = store.get(file)?;
                if crypto::open(&blob_key, &blob_context(vault_id, id), &sealed).is_ok() {
                    write_atomic(&local, &sealed)?;
                    found = true;
                    break;
                }
            }
            if !found {
                warnings.push(format!("Chưa tải được file {}.", info.name));
            }
        } else if copies.is_empty() {
            store.put(&blob_file(id), None, &std::fs::read(&local)?)?;
        }
    }
    Ok(())
}

pub fn blob_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(blob_file(id))
}
