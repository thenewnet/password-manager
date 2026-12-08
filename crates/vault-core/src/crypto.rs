use chacha20poly1305::{
    aead::{Aead, KeyInit, Payload},
    XChaCha20Poly1305, XNonce,
};
use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::{Error, Result};

const NONCE_LEN: usize = 24;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Key([u8; 32]);

impl Key {
    pub fn random() -> Self {
        Key(random())
    }

    pub fn from_slice(bytes: &[u8]) -> Result<Self> {
        Ok(Key(bytes
            .try_into()
            .map_err(|_| Error::Corrupt("độ dài khoá".into()))?))
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Khoá con riêng cho từng mục đích, để không dùng chung một khoá cho nhiều loại dữ liệu.
    pub fn derive(&self, purpose: &str) -> Key {
        hkdf(&self.0, b"", purpose)
    }
}

pub fn hkdf(secret: &[u8], salt: &[u8], purpose: &str) -> Key {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(salt), secret)
        .expand(format!("smart-vault/v1/{purpose}").as_bytes(), &mut out)
        .expect("32 byte luôn hợp lệ với HKDF-SHA256");
    Key(out)
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("hệ điều hành không cấp được số ngẫu nhiên");
    buf
}

pub fn random_id() -> String {
    data_encoding::HEXLOWER.encode(&random::<16>())
}

pub fn is_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Kết quả: nonce (24 byte) + bản mã có tag xác thực. `context` gắn bản mã với đúng vị trí của nó,
/// nên không thể tráo file này sang chỗ file khác.
pub fn seal(key: &Key, context: &str, plain: &[u8]) -> Vec<u8> {
    let nonce: [u8; NONCE_LEN] = random();
    let mut out = nonce.to_vec();
    let body = XChaCha20Poly1305::new(key.bytes().into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: context.as_bytes(),
            },
        )
        .expect("dữ liệu vượt giới hạn mã hoá");
    out.extend(body);
    out
}

pub fn open(key: &Key, context: &str, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if sealed.len() < NONCE_LEN + 16 {
        return Err(Error::Corrupt("file quá ngắn".into()));
    }
    let (nonce, body) = sealed.split_at(NONCE_LEN);
    XChaCha20Poly1305::new(key.bytes().into())
        .decrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: body,
                aad: context.as_bytes(),
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Corrupt("sai chữ ký xác thực".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tamper() {
        let key = Key::random();
        let mut sealed = seal(&key, "a", b"hello");
        assert_eq!(&**open(&key, "a", &sealed).unwrap(), b"hello");
        assert!(
            open(&key, "b", &sealed).is_err(),
            "khác ngữ cảnh phải bị từ chối"
        );
        assert!(open(&Key::random(), "a", &sealed).is_err());
        *sealed.last_mut().unwrap() ^= 1;
        assert!(open(&key, "a", &sealed).is_err());
        assert!(open(&key, "a", b"short").is_err());
    }
}
