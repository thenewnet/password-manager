# Smart Vault

Ứng dụng quản lý mật khẩu và file khoá, viết bằng Rust. Dữ liệu được mã hoá trên máy rồi cất trong Google Drive của chính bạn, không qua máy chủ nào khác.

- Cất mật khẩu web, thông tin VPS, ghi chú và file như `.agekey`, khoá SSH, `.pem`, `.env` (tối đa 25 MB mỗi file). Kéo thả vào cửa sổ là xong.
- Tự điền khi mở form đăng nhập, hỏi lưu khi đăng nhập bằng tài khoản mới, tạo mật khẩu mạnh khi đăng ký. Dùng với Chrome, Edge, Brave và trình duyệt nhân Chromium.
- Chạy trên Windows, macOS, Linux và Android.
- Dùng trên nhiều máy, làm việc được khi không có mạng. Hai máy cùng sửa một mục thì bản cũ hơn vẫn nằm trong lịch sử.
- Tự khoá khi không dùng, tự xoá clipboard, có mã khôi phục khi quên mật khẩu chính.

## Cài đặt

Tải bộ cài trong mục Releases, hoặc trong tab Actions, lượt chạy mới nhất, phần Artifacts. Bộ cài chưa có chữ ký số nên Windows SmartScreen và macOS Gatekeeper sẽ cảnh báo ở lần mở đầu.

### Chọn nơi lưu

| Cách | Cần gì | Ghi chú |
| --- | --- | --- |
| Qua thư mục trên máy | Đã cài Google Drive cho máy tính | Dễ nhất. Ứng dụng tự tìm ổ Drive. |
| Đăng nhập thẳng Google | Một OAuth client loại Desktop app | Ứng dụng hướng dẫn từng bước. Chỉ xin quyền `drive.file`, tức chỉ thấy file do nó tạo. |

Trên máy thứ hai, chọn cùng cách lưu và cùng thư mục rồi nhập mật khẩu chính. Nếu đăng nhập thẳng Google, phải dùng **cùng một OAuth client** trên mọi máy, vì quyền `drive.file` gắn với client. Cũng vì vậy, không nên trộn hai cách lưu cho cùng một thư mục.

Nếu OAuth client ở trạng thái Testing, Google bắt đăng nhập lại sau mỗi 7 ngày. Khi đó ứng dụng hiện nút Kết nối lại, dữ liệu trên máy vẫn dùng bình thường.

### Tiện ích trình duyệt

Trong ứng dụng, mở **Cài đặt**, phần **Tự điền trên trình duyệt**, bấm **Cài tiện ích** và làm theo ba bước. Tiện ích chưa có trên Chrome Web Store nên phải cài bằng Developer mode.

Tiện ích chỉ tự điền khi trang đúng máy chủ đã lưu và có đúng một tài khoản khớp. Các trường hợp khác, bấm vào ô đăng nhập để chọn. Tắt tự điền trong cửa sổ của tiện ích.

## Bảo mật

| Thành phần | Cách làm |
| --- | --- |
| Mật khẩu chính | Argon2id, 128 MiB, 3 vòng |
| Khoá kho | 256 bit ngẫu nhiên, bọc riêng bằng mật khẩu chính và bằng mã khôi phục 160 bit |
| Dữ liệu và file | XChaCha20-Poly1305, mỗi loại một khoá con, gắn với đúng vị trí nên không tráo được |
| Token Google | Mã hoá bằng khoá kho, chỉ nằm trên máy |
| Tiện ích | Native Messaging, phải được cho phép trong ứng dụng; ứng dụng tự kiểm tra lại tên miền trước khi trả mật khẩu |

Trên Drive chỉ có `keyring.json`, `device-*.vault` và `file-*.bin`. Tên mục, tên file, nội dung đều đã mã hoá. Người xem được thư mục vẫn biết có bao nhiêu máy, bao nhiêu file, dung lượng và thời điểm sửa.

Những điều cần biết:

- Mã độc chạy dưới tài khoản của bạn khi kho đang mở có thể đọc được dữ liệu. Không ứng dụng quản lý mật khẩu nào chặn hẳn được việc này.
- Đổi mật khẩu chính không đổi khoá kho. Ai đã có bản `keyring.json` cũ **và** biết mật khẩu cũ thì vẫn mở được. Nếu nghi mật khẩu đã lộ, hãy tạo kho mới và đổi các mật khẩu bên trong.
- Drive giữ phiên bản cũ của file một thời gian, nên mục đã xoá vĩnh viễn vẫn có thể còn trong phiên bản cũ, ở dạng mã hoá.
- Mất cả mật khẩu chính lẫn mã khôi phục là mất kho.
- Mã nguồn chưa được bên thứ ba kiểm định.

## Phát triển

Cần Rust stable, Node 22 và [các gói hệ thống của Tauri](https://tauri.app/start/prerequisites/).

```sh
npm ci
npx tauri dev                 # chạy thử
cargo test --workspace        # test; cần có thư mục dist, chạy `npm run build` một lần trước
npx tauri build               # tạo bộ cài
```

`e2e/run.py` chạy ứng dụng thật cùng tiện ích thật trên Linux; cách chạy ghi ở đầu file.

| Thư mục | Nội dung |
| --- | --- |
| `crates/vault-core` | Mã hoá, mô hình dữ liệu, gộp thay đổi, đồng bộ, luật tự điền. Không phụ thuộc giao diện |
| `src-tauri` | Ứng dụng: lệnh cho giao diện, đồng bộ nền, clipboard, cầu nối trình duyệt |
| `src` | Giao diện React |
| `extension` | Tiện ích trình duyệt, được đóng sẵn trong file chạy |

Biến `SMART_VAULT_DIR` đổi nơi lưu dữ liệu trên máy, tiện khi thử nghiệm.

**Phát hành:** đặt cùng phiên bản trong `Cargo.toml`, `package.json`, `src-tauri/tauri.conf.json` và `extension/manifest.json`, rồi đẩy tag `v0.1.0`. GitHub Actions tạo bản Release nháp kèm bộ cài.

**Để người dùng khỏi tự tạo OAuth client:** thêm secret `SMART_VAULT_GOOGLE_CLIENT_ID` và `SMART_VAULT_GOOGLE_CLIENT_SECRET` vào repo. Client secret của loại Desktop app không được Google coi là bí mật.

## Android

Cần Android 9 trở lên, máy 64 bit (arm64). Mở khoá bằng vân tay cần Android 11. Tải `smart-vault-android` trong tab Actions, lượt chạy **Android** mới nhất, phần Artifacts, giải nén rồi cài file APK. Máy sẽ hỏi quyền cài ứng dụng ngoài Play Store.

1. Kho phải lưu bằng cách **đăng nhập thẳng Google**. Nếu máy tính đang dùng thư mục, vào Cài đặt, bấm Đổi nơi lưu. Google không cho ứng dụng điện thoại mở thư mục do Google Drive cho máy tính tạo.
2. Trên máy tính, mở Cài đặt, phần Điện thoại, bấm Hiện mã QR. Mã chứa OAuth client và mã thư mục, không chứa mật khẩu hay khoá kho.
3. Trên điện thoại, bấm Quét mã QR, đăng nhập cùng tài khoản Google, nhập mật khẩu chính.
4. Trong Cài đặt trên điện thoại, bật tự điền và vân tay. Với Chrome, bật thêm tự động điền bằng dịch vụ khác trong cài đặt của Chrome.

Trong ứng dụng, lần đầu bạn tự chọn tài khoản, lần sau Smart Vault gợi ý sẵn. Ứng dụng được nhận ra bằng tên gói kèm chứng chỉ ký, nên bản giả trùng tên không khớp. Tên miền chỉ được tin khi do trình duyệt quen thuộc khai báo; danh sách nằm trong `LoginForm.kt`.

Vân tay mở một khoá trong Android Keystore. Thêm vân tay mới vào máy hoặc đổi mật khẩu chính ở bất kỳ đâu thì phải nhập mật khẩu chính và bật lại.

### Khoá ký APK

Android chỉ cho cài đè khi hai bản cùng khoá ký. Chưa có khoá riêng thì mỗi lần build một khoá tạm, muốn lên bản mới phải gỡ bản cũ. Tạo khoá một lần, cất file và mật khẩu cẩn thận vì mất là không cập nhật được nữa:

```sh
keytool -genkeypair -keystore release.keystore -alias smart-vault -keyalg RSA -keysize 4096 -validity 10000
base64 -w0 release.keystore | gh secret set ANDROID_KEYSTORE_BASE64
gh secret set ANDROID_KEYSTORE_PASSWORD
```

### Phát triển

`npx tauri android dev` chạy trên máy thật hoặc máy ảo, cần Android SDK, NDK và JDK 21. Phần Kotlin ở `src-tauri/gen/android/app/src/main/java`, phần Rust tương ứng ở `src-tauri/src/platform/android.rs`. Kịch bản thử trên máy ảo ở `e2e/android`.

iOS chưa có. Cần máy Mac, tài khoản Apple Developer, và phần tự điền viết riêng bằng Swift.
