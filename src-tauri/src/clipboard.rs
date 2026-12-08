use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use arboard::Clipboard;
use vault_core::{Error, Result};
use zeroize::Zeroizing;

#[derive(Default)]
struct Inner {
    // Giữ lại vì trên Linux nội dung biến mất khi đối tượng này bị huỷ.
    board: Option<Clipboard>,
    secret: Option<Zeroizing<String>>,
    turn: u64,
}

#[derive(Clone, Default)]
pub struct Clip(Arc<Mutex<Inner>>);

impl Clip {
    /// `clear_after`: tự xoá sau chừng đó giây nếu clipboard vẫn còn đúng nội dung này.
    pub fn copy(&self, text: Zeroizing<String>, clear_after: Option<u32>) -> Result<()> {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fail = |_| Error::Invalid("Không ghi được vào clipboard.".into());
        if inner.board.is_none() {
            inner.board = Some(Clipboard::new().map_err(fail)?);
        }
        let set = inner.board.as_mut().expect("vừa khởi tạo").set();
        let set = if clear_after.is_some() {
            hide_from_history(set)
        } else {
            set
        };
        set.text(text.as_str()).map_err(fail)?;
        inner.turn += 1;
        inner.secret = clear_after.map(|_| text);
        if let Some(seconds) = clear_after {
            let (turn, clip) = (inner.turn, self.clone());
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(seconds.into()));
                clip.clear(Some(turn));
            });
        }
        Ok(())
    }

    pub fn clear_now(&self) {
        self.clear(None);
    }

    fn clear(&self, turn: Option<u64>) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if turn.is_some_and(|t| t != inner.turn) {
            return;
        }
        let Some(secret) = inner.secret.take() else {
            return;
        };
        if let Some(board) = inner.board.as_mut() {
            if board.get_text().is_ok_and(|now| now == *secret) {
                let _ = board.clear();
            }
        }
    }
}

/// Không cho lịch sử clipboard (Win+V) và clipboard đám mây lưu lại mật khẩu.
#[cfg(target_os = "windows")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtWindows;
    set.exclude_from_history()
        .exclude_from_cloud()
        .exclude_from_monitoring()
}

#[cfg(target_os = "macos")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtApple;
    set.exclude_from_history()
}

#[cfg(target_os = "linux")]
fn hide_from_history(set: arboard::Set<'_>) -> arboard::Set<'_> {
    use arboard::SetExtLinux;
    set.exclude_from_history()
}
