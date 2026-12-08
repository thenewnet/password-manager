//! Mô hình dữ liệu và phép gộp.
//!
//! Mỗi mục là một tập phiên bản có dấu thời gian; phiên bản mới nhất là nội dung hiện tại, phần
//! còn lại là lịch sử. Gộp = lấy hợp hai tập rồi giữ N bản mới nhất, nên gộp theo thứ tự nào, bao
//! nhiêu lần cũng ra cùng kết quả, và khi hai máy cùng sửa thì bản thua vẫn nằm trong lịch sử.

use std::{
    collections::BTreeMap,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{crypto, files::FileKind, Error, Result};

pub const MAX_VERSIONS: usize = 20;

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp {
    pub at: i64,
    pub device: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Login,
    Server,
    Key,
    Note,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct Field {
    pub label: String,
    pub value: String,
    pub secret: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(default)]
pub struct EntryData {
    pub kind: Kind,
    pub title: String,
    pub username: String,
    pub password: String,
    pub url: String,
    pub host: String,
    pub port: String,
    pub notes: String,
    pub tags: Vec<String>,
    pub fields: Vec<Field>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Revision {
    pub stamp: Stamp,
    #[serde(default)]
    pub trashed: bool,
    pub data: EntryData,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Mới nhất đứng đầu. Rỗng khi và chỉ khi mục đã bị xoá vĩnh viễn.
    pub revisions: Vec<Revision>,
    #[serde(default)]
    pub purged: bool,
}

impl Entry {
    pub fn current(&self) -> Option<&Revision> {
        self.revisions.first()
    }

    fn normalize(&mut self) {
        if self.purged {
            self.revisions.clear();
            return;
        }
        self.revisions.sort_by(|a, b| b.cmp(a));
        self.revisions.dedup_by(|a, b| a.stamp == b.stamp);
        self.revisions.truncate(MAX_VERSIONS);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub entry_id: String,
    pub name: String,
    pub size: u64,
    pub kind: FileKind,
    /// Khoá công khai đọc được từ file age, để nhận ra key mà không phải mở nó.
    #[serde(default)]
    pub public_key: Option<String>,
    pub created_at: i64,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub entries: BTreeMap<String, Entry>,
    pub attachments: BTreeMap<String, Attachment>,
}

impl Document {
    pub fn merge(&mut self, other: &Document) {
        for (id, theirs) in &other.entries {
            match self.entries.get_mut(id) {
                Some(ours) => {
                    ours.purged |= theirs.purged;
                    ours.revisions.extend(theirs.revisions.iter().cloned());
                    ours.normalize();
                }
                None => {
                    let mut entry = theirs.clone();
                    entry.normalize();
                    self.entries.insert(id.clone(), entry);
                }
            }
        }
        for (id, theirs) in &other.attachments {
            self.attachments
                .entry(id.clone())
                .and_modify(|ours| ours.deleted |= theirs.deleted)
                .or_insert_with(|| theirs.clone());
        }
        self.drop_orphans();
    }

    fn drop_orphans(&mut self) {
        for file in self.attachments.values_mut() {
            if self.entries.get(&file.entry_id).is_some_and(|e| e.purged) {
                file.deleted = true;
            }
            if file.deleted {
                file.name.clear();
                file.public_key = None;
            }
        }
    }

    pub fn live(&self, id: &str) -> Result<&Revision> {
        self.entries
            .get(id)
            .and_then(Entry::current)
            .ok_or(Error::NotFound)
    }

    /// Thêm mới (`id = None`) hoặc sửa một mục.
    pub fn save(&mut self, device: &str, id: Option<&str>, data: EntryData) -> Result<String> {
        if data.title.trim().is_empty() {
            return Err(Error::Invalid("Hãy đặt tên cho mục này.".into()));
        }
        let Some(id) = id else {
            let id = crypto::random_id();
            self.entries.insert(
                id.clone(),
                Entry {
                    revisions: vec![],
                    purged: false,
                },
            );
            self.push(device, &id, data, false);
            return Ok(id);
        };
        let current = self.live(id)?;
        if current.data != data {
            let trashed = current.trashed;
            self.push(device, id, data, trashed);
        }
        Ok(id.to_owned())
    }

    pub fn set_trashed(&mut self, device: &str, id: &str, trashed: bool) -> Result<()> {
        let current = self.live(id)?;
        if current.trashed != trashed {
            let data = current.data.clone();
            self.push(device, id, data, trashed);
        }
        Ok(())
    }

    pub fn restore_revision(&mut self, device: &str, id: &str, stamp: &Stamp) -> Result<()> {
        let entry = self.entries.get(id).ok_or(Error::NotFound)?;
        let data = entry
            .revisions
            .iter()
            .find(|r| &r.stamp == stamp)
            .ok_or(Error::NotFound)?
            .data
            .clone();
        self.save(device, Some(id), data).map(|_| ())
    }

    pub fn purge(&mut self, id: &str) -> Result<()> {
        let entry = self.entries.get_mut(id).ok_or(Error::NotFound)?;
        entry.purged = true;
        entry.normalize();
        self.drop_orphans();
        Ok(())
    }

    pub fn delete_attachment(&mut self, id: &str) -> Result<()> {
        self.attachments.get_mut(id).ok_or(Error::NotFound)?.deleted = true;
        self.drop_orphans();
        Ok(())
    }

    fn push(&mut self, device: &str, id: &str, data: EntryData, trashed: bool) {
        let entry = self.entries.get_mut(id).expect("đã kiểm tra tồn tại");
        // Luôn lớn hơn bản đang thấy, kể cả khi đồng hồ máy này chạy chậm.
        let after = entry.current().map_or(0, |r| r.stamp.at + 1);
        entry.revisions.push(Revision {
            stamp: Stamp {
                at: now_ms().max(after),
                device: device.to_owned(),
            },
            trashed,
            data,
        });
        entry.normalize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(title: &str, password: &str) -> EntryData {
        EntryData {
            title: title.into(),
            password: password.into(),
            ..Default::default()
        }
    }

    fn file(entry: &str) -> Attachment {
        Attachment {
            entry_id: entry.into(),
            name: "a.agekey".into(),
            size: 1,
            kind: FileKind::Age,
            public_key: None,
            created_at: 1,
            deleted: false,
        }
    }

    fn joined(a: &Document, b: &Document) -> Document {
        let mut out = a.clone();
        out.merge(b);
        out
    }

    #[test]
    fn concurrent_edits_converge_and_keep_the_loser() {
        let mut a = Document::default();
        let id = a.save("a", None, data("VPS", "cũ")).unwrap();
        let mut b = a.clone();
        a.save("a", Some(&id), data("VPS", "từ máy A")).unwrap();
        b.save("b", Some(&id), data("VPS", "từ máy B")).unwrap();
        let ab = joined(&a, &b);
        assert_eq!(ab, joined(&b, &a));
        assert_eq!(ab, joined(&ab, &a));
        let all: Vec<_> = ab.entries[&id]
            .revisions
            .iter()
            .map(|r| r.data.password.as_str())
            .collect();
        assert_eq!(all.len(), 3);
        assert!(all.contains(&"từ máy A") && all.contains(&"từ máy B") && all.contains(&"cũ"));
    }

    #[test]
    fn merge_is_associative_past_the_history_cap() {
        let mut base = Document::default();
        let id = base.save("a", None, data("x", "0")).unwrap();
        let mut docs = [base.clone(), base.clone(), base];
        for (n, doc) in docs.iter_mut().enumerate() {
            for i in 0..15 {
                doc.save(&format!("d{n}"), Some(&id), data("x", &format!("{n}-{i}")))
                    .unwrap();
            }
        }
        let [a, b, c] = &docs;
        assert_eq!(joined(&joined(a, b), c), joined(a, &joined(b, c)));
        assert_eq!(joined(a, b).entries[&id].revisions.len(), MAX_VERSIONS);
    }

    #[test]
    fn attaching_on_one_device_survives_an_edit_on_another() {
        let mut a = Document::default();
        let id = a.save("a", None, data("VPS", "1")).unwrap();
        let mut b = a.clone();
        a.attachments.insert("f".into(), file(&id));
        b.save("b", Some(&id), data("VPS mới", "2")).unwrap();
        let merged = joined(&b, &a);
        assert_eq!(merged.live(&id).unwrap().data.title, "VPS mới");
        assert!(!merged.attachments["f"].deleted);
    }

    #[test]
    fn purge_wins_and_erases_everything() {
        let mut a = Document::default();
        let id = a.save("a", None, data("x", "bí mật")).unwrap();
        let mut b = a.clone();
        b.attachments.insert("f".into(), file(&id));
        a.purge(&id).unwrap();
        for merged in [joined(&a, &b), joined(&b, &a)] {
            assert!(merged.entries[&id].revisions.is_empty());
            assert!(merged.attachments["f"].deleted);
            assert!(!serde_json::to_string(&merged).unwrap().contains("bí mật"));
            assert!(merged.live(&id).is_err());
        }
    }

    #[test]
    fn trash_restore_and_unchanged_save() {
        let mut d = Document::default();
        let id = d.save("a", None, data("x", "1")).unwrap();
        d.save("a", Some(&id), data("x", "1")).unwrap();
        assert_eq!(d.entries[&id].revisions.len(), 1);
        d.save("a", Some(&id), data("x", "2")).unwrap();
        d.set_trashed("a", &id, true).unwrap();
        assert!(d.live(&id).unwrap().trashed);
        d.set_trashed("a", &id, false).unwrap();
        let first = d.entries[&id].revisions.last().unwrap().stamp.clone();
        d.restore_revision("a", &id, &first).unwrap();
        assert_eq!(d.live(&id).unwrap().data.password, "1");
        assert!(d.save("a", None, data("  ", "")).is_err());
    }
}
