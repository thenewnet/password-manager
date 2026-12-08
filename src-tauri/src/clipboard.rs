use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use vault_core::Result;
use zeroize::Zeroizing;

use crate::{platform::Board, state::lock};

#[derive(Default)]
struct Inner {
    board: Board,
    secret: Option<Zeroizing<String>>,
    turn: u64,
}

#[derive(Clone, Default)]
pub struct Clip(Arc<Mutex<Inner>>);

impl Clip {
    /// `clear_after`: tự xoá sau chừng đó giây.
    pub fn copy(&self, text: Zeroizing<String>, clear_after: Option<u32>) -> Result<()> {
        let mut inner = lock(&self.0);
        inner.board.set(&text, clear_after.is_some())?;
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

    #[cfg(desktop)]
    pub fn clear_now(&self) {
        self.clear(None);
    }

    fn clear(&self, turn: Option<u64>) {
        let mut inner = lock(&self.0);
        if turn.is_some_and(|t| t != inner.turn) {
            return;
        }
        if let Some(secret) = inner.secret.take() {
            inner.board.clear(&secret);
        }
    }
}
