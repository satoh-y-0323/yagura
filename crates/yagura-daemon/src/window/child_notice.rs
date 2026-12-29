//! What a window's end or approval wait is told to the window it reports to
//! under, and who closed it.

use std::sync::Mutex;

use crate::pty::lock_recover;

/// The key the notice of what happened to the window `window_id` is held
/// under in another window's inbox: one per window, so the newer word of it
/// replaces the older.
pub(crate) fn child_notice_key(window_id: &str) -> String {
    format!("{CHILD_NOTICE_PREFIX}{window_id}")
}

const CHILD_NOTICE_PREFIX: &str = "window:";

/// Whether `key` is one of [`child_notice_key`]'s, which a kept notice is told
/// from other parcels by.
pub(crate) fn is_child_notice_key(key: &str) -> bool {
    key.starts_with(CHILD_NOTICE_PREFIX)
}

/// The windows that asked for one window's close: they know of its end.
#[derive(Debug, Default)]
pub(crate) struct Closers(Mutex<Vec<String>>);

impl Closers {
    /// Records that `window_id` closes the window, before it does.
    pub(crate) fn add(&self, window_id: &str) {
        lock_recover(&self.0).push(window_id.to_string());
    }

    /// Takes back one [`Self::add`], for a close that did not happen.
    pub(crate) fn remove(&self, window_id: &str) {
        let mut closers = lock_recover(&self.0);
        if let Some(position) = closers.iter().position(|closer| closer == window_id) {
            closers.swap_remove(position);
        }
    }

    pub(crate) fn contains(&self, window_id: &str) -> bool {
        lock_recover(&self.0)
            .iter()
            .any(|closer| closer == window_id)
    }
}
