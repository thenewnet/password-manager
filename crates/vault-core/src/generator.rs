use serde::Deserialize;
use zeroize::Zeroizing;

use crate::{crypto, Error, Result};

#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Options {
    pub length: usize,
    pub uppercase: bool,
    pub digits: bool,
    pub symbols: bool,
    /// Bỏ các ký tự dễ nhìn nhầm: 0 O o 1 l I
    pub readable: bool,
}

pub fn generate(opt: Options) -> Result<Zeroizing<String>> {
    if !(8..=128).contains(&opt.length) {
        return Err(Error::Invalid("Độ dài mật khẩu từ 8 đến 128 ký tự.".into()));
    }
    let sets: Vec<Vec<u8>> = [
        (true, "abcdefghijklmnopqrstuvwxyz"),
        (opt.uppercase, "ABCDEFGHIJKLMNOPQRSTUVWXYZ"),
        (opt.digits, "0123456789"),
        (opt.symbols, "!@#$%^&*-_=+?"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, s)| {
        s.bytes()
            .filter(|c| !opt.readable || !b"0Oo1lI".contains(c))
            .collect()
    })
    .collect();
    let all: Vec<u8> = sets.concat();
    // Bốc lại cho tới khi đủ mọi nhóm, để phân bố giữa các mật khẩu hợp lệ vẫn đều.
    loop {
        let out: Zeroizing<Vec<u8>> =
            Zeroizing::new((0..opt.length).map(|_| all[below(all.len())]).collect());
        if sets.iter().all(|set| out.iter().any(|c| set.contains(c))) {
            return Ok(Zeroizing::new(out.iter().map(|&b| b as char).collect()));
        }
    }
}

/// Số ngẫu nhiên đều trong [0, n), n <= 256; loại phần dư để không lệch xác suất.
fn below(n: usize) -> usize {
    let limit = 256 - 256 % n;
    loop {
        let byte = crypto::random::<1>()[0] as usize;
        if byte < limit {
            return byte % n;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_options() {
        let opt = Options {
            length: 8,
            uppercase: true,
            digits: true,
            symbols: true,
            readable: true,
        };
        for _ in 0..300 {
            let p = generate(opt).unwrap();
            assert_eq!(p.len(), 8);
            assert!(p.chars().any(|c| c.is_ascii_uppercase()));
            assert!(p.chars().any(|c| c.is_ascii_digit()));
            assert!(p.chars().any(|c| c.is_ascii_punctuation()));
            assert!(!p.contains(['0', 'O', 'o', '1', 'l', 'I']));
        }
        assert!(generate(Options { length: 4, ..opt }).is_err());
    }
}
