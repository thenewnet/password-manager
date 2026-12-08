pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Mật khẩu chính không đúng.")]
    WrongPassword,
    #[error("Mã khôi phục không đúng.")]
    WrongRecoveryCode,
    #[error("Mật khẩu chính cần ít nhất {0} ký tự.")]
    WeakPassword(usize),
    #[error("Dữ liệu bị hỏng hoặc đã bị sửa: {0}")]
    Corrupt(String),
    #[error("Thư mục này đang chứa một kho khác. Hãy chọn thư mục khác.")]
    DifferentVault,
    #[error("Không tìm thấy thư mục lưu trữ: {0}")]
    StorageMissing(String),
    #[error("Google yêu cầu đăng nhập lại. Bấm Kết nối lại để tiếp tục đồng bộ.")]
    AuthExpired,
    #[error("Không kết nối được Google Drive. Kiểm tra mạng rồi thử lại.")]
    Offline,
    #[error("Google Drive báo lỗi: {0}")]
    Google(String),
    #[error("Không tìm thấy mục này, có thể đã bị xoá trên máy khác.")]
    NotFound,
    #[error("File {0} chưa được tải về máy này. Hãy đồng bộ rồi thử lại.")]
    FileMissing(String),
    #[error("File {name} quá lớn. Tối đa {max_mb} MB mỗi file.")]
    FileTooLarge { name: String, max_mb: u64 },
    #[error("Trình duyệt này chưa được kết nối với Smart Vault.")]
    NotPaired,
    #[error("Kho đang khoá.")]
    Locked,
    #[error("{0}")]
    Invalid(String),
    #[error("Lỗi đọc/ghi file: {0}")]
    Io(#[from] std::io::Error),
}

impl Error {
    /// Mã ổn định để giao diện xử lý theo từng trường hợp.
    pub fn code(&self) -> &'static str {
        match self {
            Error::WrongPassword => "wrong_password",
            Error::WrongRecoveryCode => "wrong_recovery_code",
            Error::WeakPassword(_) => "weak_password",
            Error::Corrupt(_) => "corrupt",
            Error::DifferentVault => "different_vault",
            Error::StorageMissing(_) => "storage_missing",
            Error::AuthExpired => "auth_expired",
            Error::Offline => "offline",
            Error::Google(_) => "google",
            Error::NotFound => "not_found",
            Error::FileMissing(_) => "file_missing",
            Error::FileTooLarge { .. } => "file_too_large",
            Error::NotPaired => "not_paired",
            Error::Locked => "locked",
            Error::Invalid(_) => "invalid",
            Error::Io(_) => "io",
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.is_connect() || e.is_timeout() || e.is_request() || e.is_body() {
            Error::Offline
        } else {
            // without_url: URL có thể chứa mã xác thực.
            Error::Google(e.without_url().to_string())
        }
    }
}
