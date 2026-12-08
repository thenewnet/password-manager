//! Lõi của Smart Vault: mã hoá, mô hình dữ liệu, gộp thay đổi và đồng bộ.
//! Không phụ thuộc giao diện nên kiểm thử được độc lập.

pub mod autofill;
pub mod crypto;
pub mod error;
pub mod files;
pub mod generator;
pub mod google;
pub mod keyring;
pub mod model;
pub mod store;
pub mod sync;
pub mod vault;

pub use error::{Error, Result};
