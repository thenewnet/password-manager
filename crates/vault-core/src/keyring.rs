//! Keyring giữ khoá kho đã được bọc bởi mật khẩu chính và bởi mã khôi phục.
//! File này nằm trên Drive; không có mật khẩu hoặc mã khôi phục thì không mở được.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use data_encoding::{Encoding, Specification};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

use crate::{
    crypto::{self, Key},
    model::now_ms,
    Error, Result,
};

pub const MIN_PASSWORD_CHARS: usize = 12;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kdf {
    pub algorithm: String,
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
    pub salt: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Keyring {
    pub format: u32,
    pub vault_id: String,
    pub generation: u64,
    pub updated_at: i64,
    pub kdf: Kdf,
    pub password_slot: String,
    pub recovery_slot: String,
    pub mac: String,
}

impl Keyring {
    /// Tạo kho mới. Trả về keyring, khoá kho và mã khôi phục (chỉ hiển thị một lần).
    pub fn create(password: &str) -> Result<(Keyring, Key, Zeroizing<String>)> {
        let vault_key = Key::random();
        let vault_id = crypto::random_id();
        let (kdf, password_slot) = seal_password(&vault_id, &vault_key, password)?;
        let (code, recovery_slot) = seal_recovery(&vault_id, &vault_key);
        let mut ring = Keyring {
            format: 1,
            vault_id,
            generation: 1,
            updated_at: now_ms(),
            kdf,
            password_slot,
            recovery_slot,
            mac: String::new(),
        };
        ring.mac = ring.compute_mac(&vault_key);
        Ok((ring, vault_key, code))
    }

    pub fn parse(bytes: &[u8]) -> Result<Keyring> {
        let ring: Keyring = serde_json::from_slice(bytes)
            .map_err(|_| Error::Corrupt("keyring.json không đọc được".into()))?;
        if ring.format != 1 {
            return Err(Error::Invalid(
                "Kho này được tạo bằng phiên bản mới hơn. Hãy cập nhật ứng dụng.".into(),
            ));
        }
        if !crypto::is_id(&ring.vault_id) {
            return Err(Error::Corrupt("mã kho không hợp lệ".into()));
        }
        Ok(ring)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).expect("keyring luôn serialize được")
    }

    pub fn unlock(&self, password: &str) -> Result<Key> {
        let kek = derive_kek(password, &self.kdf)?;
        self.open_slot(&kek, "password", &self.password_slot, Error::WrongPassword)
    }

    pub fn unlock_with_recovery(&self, code: &str) -> Result<Key> {
        let kek = recovery_kek(&self.vault_id, code)?;
        self.open_slot(
            &kek,
            "recovery",
            &self.recovery_slot,
            Error::WrongRecoveryCode,
        )
    }

    fn open_slot(&self, kek: &Key, slot: &str, data: &str, wrong: Error) -> Result<Key> {
        let sealed = B64
            .decode(data)
            .map_err(|_| Error::Corrupt("keyring.json".into()))?;
        let raw =
            crypto::open(kek, &slot_context(&self.vault_id, slot), &sealed).map_err(|_| wrong)?;
        let key = Key::from_slice(&raw)?;
        self.verify(&key)?;
        Ok(key)
    }

    /// Kiểm tra keyring đúng là do người giữ khoá kho tạo ra.
    pub fn verify(&self, vault_key: &Key) -> Result<()> {
        let tag = B64
            .decode(&self.mac)
            .map_err(|_| Error::Corrupt("keyring.json".into()))?;
        self.mac_state(vault_key)
            .verify_slice(&tag)
            .map_err(|_| Error::Corrupt("keyring.json đã bị sửa".into()))
    }

    pub fn change_password(&mut self, vault_key: &Key, password: &str) -> Result<()> {
        let (kdf, slot) = seal_password(&self.vault_id, vault_key, password)?;
        self.kdf = kdf;
        self.password_slot = slot;
        self.bump(vault_key);
        Ok(())
    }

    pub fn new_recovery_code(&mut self, vault_key: &Key) -> Zeroizing<String> {
        let (code, slot) = seal_recovery(&self.vault_id, vault_key);
        self.recovery_slot = slot;
        self.bump(vault_key);
        code
    }

    pub fn is_newer_than(&self, other: &Keyring) -> bool {
        (self.generation, self.updated_at, &self.mac)
            > (other.generation, other.updated_at, &other.mac)
    }

    fn bump(&mut self, vault_key: &Key) {
        self.generation += 1;
        self.updated_at = now_ms();
        self.mac = self.compute_mac(vault_key);
    }

    fn mac_state(&self, vault_key: &Key) -> Hmac<Sha256> {
        let mut unsigned = self.clone();
        unsigned.mac.clear();
        let key = vault_key.derive("keyring-mac");
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key.bytes()).expect("khoá 32 byte");
        mac.update(&serde_json::to_vec(&unsigned).expect("keyring luôn serialize được"));
        mac
    }

    fn compute_mac(&self, vault_key: &Key) -> String {
        B64.encode(self.mac_state(vault_key).finalize().into_bytes())
    }
}

fn slot_context(vault_id: &str, slot: &str) -> String {
    format!("{vault_id}/slot/{slot}")
}

fn seal_password(vault_id: &str, vault_key: &Key, password: &str) -> Result<(Kdf, String)> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(Error::WeakPassword(MIN_PASSWORD_CHARS));
    }
    let kdf = Kdf {
        algorithm: "argon2id".into(),
        memory_kib: 128 * 1024,
        iterations: 3,
        parallelism: 4,
        salt: B64.encode(crypto::random::<16>()),
    };
    let kek = derive_kek(password, &kdf)?;
    let slot = crypto::seal(&kek, &slot_context(vault_id, "password"), vault_key.bytes());
    Ok((kdf, B64.encode(slot)))
}

fn derive_kek(password: &str, kdf: &Kdf) -> Result<Key> {
    let bad = || Error::Corrupt("tham số khoá không hợp lệ".into());
    // Chặn trên để một keyring bị sửa không thể làm ứng dụng ngốn hết RAM.
    if kdf.algorithm != "argon2id"
        || !(19 * 1024..=1024 * 1024).contains(&kdf.memory_kib)
        || !(1..=20).contains(&kdf.iterations)
        || !(1..=16).contains(&kdf.parallelism)
    {
        return Err(bad());
    }
    let salt = B64.decode(&kdf.salt).map_err(|_| bad())?;
    let params = Params::new(kdf.memory_kib, kdf.iterations, kdf.parallelism, Some(32))
        .map_err(|_| bad())?;
    // Bộ gõ trên macOS và Windows có thể sinh cùng một chữ có dấu bằng các byte khác nhau.
    let normalized: Zeroizing<String> = Zeroizing::new(password.nfkc().collect());
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(normalized.as_bytes(), &salt, &mut *out)
        .map_err(|_| bad())?;
    Key::from_slice(&*out)
}

/// Crockford base32: bỏ I, L, O, U để chép tay không nhầm.
fn recovery_encoding() -> Encoding {
    let mut spec = Specification::new();
    spec.symbols.push_str("0123456789ABCDEFGHJKMNPQRSTVWXYZ");
    spec.translate.from.push_str("abcdefghjkmnpqrstvwxyzIiLlOo");
    spec.translate.to.push_str("ABCDEFGHJKMNPQRSTVWXYZ111100");
    spec.ignore.push_str(" -\r\n\t");
    spec.encoding().expect("bảng mã cố định")
}

fn seal_recovery(vault_id: &str, vault_key: &Key) -> (Zeroizing<String>, String) {
    let raw = Zeroizing::new(crypto::random::<20>());
    let text = Zeroizing::new(recovery_encoding().encode(&*raw));
    let groups: Vec<&str> = (0..text.len())
        .step_by(4)
        .map(|i| &text[i..i + 4])
        .collect();
    let kek = crypto::hkdf(&*raw, vault_id.as_bytes(), "recovery");
    let slot = crypto::seal(&kek, &slot_context(vault_id, "recovery"), vault_key.bytes());
    (Zeroizing::new(groups.join("-")), B64.encode(slot))
}

fn recovery_kek(vault_id: &str, code: &str) -> Result<Key> {
    let raw = Zeroizing::new(
        recovery_encoding()
            .decode(code.as_bytes())
            .map_err(|_| Error::WrongRecoveryCode)?,
    );
    if raw.len() != 20 {
        return Err(Error::WrongRecoveryCode);
    }
    Ok(crypto::hkdf(&raw, vault_id.as_bytes(), "recovery"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PW: &str = "mật khẩu rất dài 1";

    #[test]
    fn password_and_recovery_open_the_same_key() {
        let (ring, key, code) = Keyring::create(PW).unwrap();
        let ring = Keyring::parse(&ring.to_bytes()).unwrap();
        assert_eq!(ring.unlock(PW).unwrap().bytes(), key.bytes());
        assert!(matches!(
            ring.unlock("sai mật khẩu rồi"),
            Err(Error::WrongPassword)
        ));
        let typed = code
            .to_lowercase()
            .replace('-', " ")
            .replace('0', "o")
            .replace('1', "l");
        assert_eq!(
            ring.unlock_with_recovery(&typed).unwrap().bytes(),
            key.bytes()
        );
        assert!(matches!(
            ring.unlock_with_recovery("AAAA-BBBB"),
            Err(Error::WrongRecoveryCode)
        ));
    }

    #[test]
    fn decomposed_vietnamese_input_still_unlocks() {
        let (ring, _, _) = Keyring::create(PW).unwrap();
        let nfd: String = PW.nfd().collect();
        assert_ne!(nfd, PW);
        assert!(ring.unlock(&nfd).is_ok());
    }

    #[test]
    fn change_password_invalidates_old_one_and_is_newer() {
        let (old, key, code) = Keyring::create(PW).unwrap();
        let mut ring = old.clone();
        ring.change_password(&key, "mật khẩu mới hoàn toàn")
            .unwrap();
        assert!(ring.is_newer_than(&old) && !old.is_newer_than(&ring));
        assert!(matches!(ring.unlock(PW), Err(Error::WrongPassword)));
        assert!(ring.unlock("mật khẩu mới hoàn toàn").is_ok());
        assert!(ring.unlock_with_recovery(&code).is_ok());
        let new_code = ring.new_recovery_code(&key);
        assert!(ring.unlock_with_recovery(&code).is_err());
        assert!(ring.unlock_with_recovery(&new_code).is_ok());
    }

    #[test]
    fn tampering_is_detected() {
        let (mut ring, key, _) = Keyring::create(PW).unwrap();
        ring.generation = 99;
        assert!(ring.verify(&key).is_err());
        assert!(ring.unlock(PW).is_err());
        ring.kdf.memory_kib = u32::MAX;
        assert!(ring.unlock(PW).is_err());
    }

    #[test]
    fn short_password_rejected() {
        assert!(matches!(
            Keyring::create("ngắn"),
            Err(Error::WeakPassword(_))
        ));
    }
}
