//! Những việc mỗi hệ điều hành làm một kiểu: chọn file, lưu file, clipboard, vân tay.

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[cfg(target_os = "android")]
mod android;
#[cfg(desktop)]
mod desktop;

#[cfg(target_os = "android")]
pub use android::*;
#[cfg(desktop)]
pub use desktop::*;

/// Tên và nội dung.
pub type LoadedFile = (String, Zeroizing<Vec<u8>>);

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all(deserialize = "camelCase"))]
pub struct PhoneInfo {
    pub biometric_available: bool,
    pub biometric_enabled: bool,
    pub autofill_enabled: bool,
}
