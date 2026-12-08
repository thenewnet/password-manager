use std::{fs, path::Path};

use vault_core::{
    model::EntryData,
    store::FolderStore,
    sync,
    vault::{self, Storage, Vault},
    Error,
};

const PW: &str = "mật khẩu chính dài";

struct Rig {
    tmp: tempfile::TempDir,
}

impl Rig {
    fn new() -> Rig {
        let rig = Rig {
            tmp: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(rig.remote()).unwrap();
        rig
    }
    fn remote(&self) -> std::path::PathBuf {
        self.tmp.path().join("drive")
    }
    fn dir(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join(name)
    }
    fn store(&self) -> FolderStore {
        FolderStore::new(self.remote())
    }
    fn storage(&self) -> Storage {
        Storage::Folder {
            path: self.remote(),
        }
    }
    fn create(&self, name: &str) -> (Vault, String) {
        let (v, code) =
            Vault::create(&self.dir(name), PW, self.storage(), None, &self.store()).unwrap();
        (v, code.to_string())
    }
    fn join(&self, name: &str) -> Vault {
        Vault::join(&self.dir(name), PW, self.storage(), None, &self.store()).unwrap()
    }
    fn sync(&self, v: &mut Vault) -> Vec<String> {
        let out = sync::run(v.snapshot(), &self.store()).unwrap();
        v.absorb(out).unwrap()
    }
}

fn entry(title: &str, password: &str) -> EntryData {
    EntryData {
        title: title.into(),
        password: password.into(),
        ..Default::default()
    }
}

fn all_bytes(dir: &Path) -> Vec<u8> {
    let mut out = vec![];
    for f in fs::read_dir(dir).unwrap() {
        let p = f.unwrap().path();
        out.extend(p.file_name().unwrap().to_string_lossy().bytes());
        if p.is_dir() {
            out.extend(all_bytes(&p))
        } else {
            out.extend(fs::read(p).unwrap())
        }
    }
    out
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}

#[test]
fn two_devices_share_entries_and_key_files() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let id = a
        .edit(|d, dev| d.save(dev, None, entry("VPS Hostinger", "s3cr3t-pw")))
        .unwrap();
    let key = b"# public key: age1xyz\nAGE-SECRET-KEY-1TEST\n";
    let file = a.attach(&id, "prod.agekey", key).unwrap();
    rig.sync(&mut a);

    let mut b = rig.join("b");
    assert_eq!(b.doc().live(&id).unwrap().data.password, "s3cr3t-pw");
    let (name, content) = b.read_attachment(&file).unwrap();
    assert_eq!((name.as_str(), &content[..]), ("prod.agekey", &key[..]));
    assert_eq!(
        b.doc().attachments[&file].public_key.as_deref(),
        Some("age1xyz")
    );

    // Không có gì bí mật lộ ra ở Drive hay trên ổ đĩa, kể cả tên file và tiêu đề.
    for dir in [rig.remote(), rig.dir("a"), rig.dir("b")] {
        let bytes = all_bytes(&dir);
        for secret in [
            "s3cr3t-pw",
            "Hostinger",
            "prod.agekey",
            "AGE-SECRET",
            "age1xyz",
        ] {
            assert!(!contains(&bytes, secret), "{secret} lộ trong {dir:?}");
        }
    }

    // Hai máy sửa cùng lúc, không mất gì.
    a.edit(|d, dev| d.save(dev, Some(&id), entry("VPS Hostinger", "A")))
        .unwrap();
    b.edit(|d, dev| d.save(dev, Some(&id), entry("VPS Hostinger", "B")))
        .unwrap();
    let extra = b
        .edit(|d, dev| d.save(dev, None, entry("Cloudflare", "cf")))
        .unwrap();
    for _ in 0..2 {
        rig.sync(&mut a);
        rig.sync(&mut b);
    }
    assert_eq!(a.doc(), b.doc());
    assert!(a.doc().live(&extra).is_ok());
    assert_eq!(a.doc().entries[&id].revisions.len(), 3);

    // Xoá vĩnh viễn thì file mã hoá cũng biến mất khỏi mọi nơi.
    a.edit(|d, _| d.purge(&id)).unwrap();
    rig.sync(&mut a);
    rig.sync(&mut b);
    assert!(b.read_attachment(&file).is_err());
    assert!(!rig.remote().join(sync::blob_file(&file)).exists());
    assert!(!rig
        .dir("b")
        .join("files")
        .join(sync::blob_file(&file))
        .exists());
}

#[test]
fn sync_settles_without_rewriting() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let mut b = rig.join("b");
    a.edit(|d, dev| d.save(dev, None, entry("x", "y"))).unwrap();
    for _ in 0..2 {
        rig.sync(&mut a);
        rig.sync(&mut b);
    }
    let before = all_bytes(&rig.remote());
    rig.sync(&mut a);
    rig.sync(&mut b);
    assert!(
        before == all_bytes(&rig.remote()),
        "không đổi gì thì không ghi lại"
    );
}

#[test]
fn edits_made_during_a_sync_are_kept() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let outcome = sync::run(a.snapshot(), &rig.store()).unwrap();
    let id = a
        .edit(|d, dev| d.save(dev, None, entry("thêm khi đang đồng bộ", "1")))
        .unwrap();
    a.absorb(outcome).unwrap();
    assert!(a.doc().live(&id).is_ok());
    rig.sync(&mut a);
    assert!(rig.join("b").doc().live(&id).is_ok());
}

#[test]
fn password_change_reaches_other_devices() {
    let rig = Rig::new();
    let (mut a, code) = rig.create("a");
    let mut b = rig.join("b");
    assert!(matches!(
        a.change_password("sai mật khẩu cũ", "mật khẩu mới dài"),
        Err(Error::WrongPassword)
    ));
    a.change_password(PW, "mật khẩu mới dài").unwrap();
    rig.sync(&mut a);
    rig.sync(&mut b);
    drop(b);
    assert!(matches!(
        Vault::unlock(&rig.dir("b"), PW),
        Err(Error::WrongPassword)
    ));
    assert!(Vault::unlock(&rig.dir("b"), "mật khẩu mới dài").is_ok());

    let c = Vault::join_with_recovery(
        &rig.dir("c"),
        &code,
        "đặt lại bằng mã khôi phục",
        rig.storage(),
        None,
        &rig.store(),
    );
    assert!(c.is_ok());
    rig.sync(&mut a);
    assert!(Vault::unlock(&rig.dir("a"), "đặt lại bằng mã khôi phục").is_ok());
}

#[test]
fn works_offline_then_catches_up() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let away = rig.dir("away");
    fs::rename(rig.remote(), &away).unwrap();
    let id = a
        .edit(|d, dev| d.save(dev, None, entry("offline", "1")))
        .unwrap();
    assert!(matches!(
        sync::run(a.snapshot(), &rig.store()),
        Err(Error::StorageMissing(_))
    ));
    assert!(!rig.remote().exists(), "không được tự tạo lại thư mục");
    drop(a);
    let mut a = Vault::unlock(&rig.dir("a"), PW).unwrap();
    assert!(a.doc().live(&id).is_ok());
    fs::rename(&away, rig.remote()).unwrap();
    rig.sync(&mut a);
    assert!(rig.join("b").doc().live(&id).is_ok());
}

#[test]
fn damaged_remote_files_do_not_damage_the_vault() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let mut b = rig.join("b");
    let id = a.edit(|d, dev| d.save(dev, None, entry("x", "1"))).unwrap();
    let file = a.attach(&id, "k.pem", b"pem").unwrap();
    rig.sync(&mut a);
    let a_file = rig.remote().join(sync::device_file(&a.config().device_id));
    let good = fs::read(&a_file).unwrap();
    fs::write(&a_file, &good[..good.len() / 2]).unwrap();
    assert_eq!(rig.sync(&mut b).len(), 1);
    // Máy A tự sửa file của mình, và đưa lại file đính kèm lỡ bị xoá trên Drive.
    fs::remove_file(rig.remote().join(sync::blob_file(&file))).unwrap();
    rig.sync(&mut a);
    assert!(rig.sync(&mut b).is_empty());
    assert!(b.read_attachment(&file).is_ok());
}

#[test]
fn refuses_a_folder_with_another_vault() {
    let rig = Rig::new();
    let (a, _) = rig.create("a");
    assert!(matches!(
        Vault::create(&rig.dir("b"), PW, rig.storage(), None, &rig.store()),
        Err(Error::DifferentVault)
    ));
    assert!(!vault::exists(&rig.dir("b")));
    let other = Rig::new();
    other.create("x");
    assert!(matches!(
        sync::run(a.snapshot(), &other.store()),
        Err(Error::DifferentVault)
    ));
    assert!(Vault::join(
        &rig.dir("c"),
        "sai mật khẩu rồi nhé",
        rig.storage(),
        None,
        &rig.store()
    )
    .is_err());
    assert!(!vault::exists(&rig.dir("c")));
}

#[test]
fn moving_storage_copies_everything() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let id = a.edit(|d, dev| d.save(dev, None, entry("x", "1"))).unwrap();
    let file = a.attach(&id, "k.pem", b"pem").unwrap();
    let new = rig.dir("new");
    fs::create_dir(&new).unwrap();
    let storage = Storage::Folder { path: new.clone() };
    a.set_storage(storage.clone(), None, &FolderStore::new(&new))
        .unwrap();
    let b = Vault::join(&rig.dir("b"), PW, storage, None, &FolderStore::new(&new)).unwrap();
    assert_eq!(&b.read_attachment(&file).unwrap().1[..], b"pem");
}

#[test]
fn quick_token_dies_with_the_password() {
    let rig = Rig::new();
    let (mut a, _) = rig.create("a");
    let token = a.quick_token();
    assert!(Vault::unlock_with_token(&rig.dir("a"), &token).is_ok());
    assert!(Vault::unlock_with_token(&rig.dir("a"), &token[..20]).is_err());
    let other = Rig::new();
    let (b, _) = other.create("b");
    assert!(Vault::unlock_with_token(&rig.dir("a"), &b.quick_token()).is_err());
    a.change_password(PW, "mật khẩu mới dài").unwrap();
    assert!(matches!(
        Vault::unlock_with_token(&rig.dir("a"), &token),
        Err(Error::WrongPassword)
    ));
}
