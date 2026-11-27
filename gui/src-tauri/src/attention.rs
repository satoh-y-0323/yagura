//! The outward signals that windows are waiting for the user: the count in the
//! main window's title, the request for the user's attention and the system's
//! desktop notices.
//!
//! The decisions are pure ([`AttentionState::observe`], [`DesktopNoticeGate`]
//! and [`check_desktop_notice_text`]) so they can be driven without a window;
//! [`crate::commands::set_attention_summary`] and
//! [`crate::commands::show_desktop_notice`] apply them.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::instance::compose_window_title;

/// Label of the application's single main window (`tauri.conf.json`).
pub const MAIN_WINDOW_LABEL: &str = "main";

/// What one observation asks the main window to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttentionUpdate {
    /// The window title, composed from the stem captured at startup.
    pub title: String,
    /// The number of things waiting for the user that the title shows.
    pub total: u32,
    /// Whether to request the user's attention for this observation.
    pub request_attention: bool,
}

/// The attention decision: remembers the title stem and instance id captured
/// at startup. It holds no per-observation state.
#[derive(Debug, Clone)]
pub struct AttentionState {
    stem: String,
    id: Option<String>,
}

impl AttentionState {
    /// Captures the title stem and instance id.
    #[must_use]
    pub fn new(stem: &str, id: Option<&str>) -> Self {
        Self {
            stem: stem.to_owned(),
            id: id.map(str::to_owned),
        }
    }

    /// The title for `total` waiting things, always built from the startup
    /// stem so earlier counts never accumulate in it.
    #[must_use]
    pub fn title(&self, total: u32) -> String {
        compose_window_title(&self.stem, self.id.as_deref(), total)
    }

    /// Decides what to show for one summary from the view.
    ///
    /// The title and badge follow the sum of the counts. Attention is
    /// requested only when the view reports that something `arrived` and the
    /// main window lacks focus; a rising total alone is not an arrival.
    #[must_use]
    pub fn observe(
        &self,
        needs_you: u32,
        pending_permissions: u32,
        arrived: bool,
        focused: bool,
    ) -> AttentionUpdate {
        let total = needs_you.saturating_add(pending_permissions);
        AttentionUpdate {
            title: self.title(total),
            total,
            request_attention: arrived && !focused,
        }
    }
}

/// The key of the notification's extra payload that carries its
/// [`DesktopNoticeTarget`].
pub const DESKTOP_NOTICE_EXTRA_KEY: &str = "yagura_target";

/// Where a desktop notice leads when it is clicked.
///
/// Serialized as `{"kind": "window", "window_id": …}` or
/// `{"kind": "permission", "requester": …}`, both in the command's argument
/// and in the activation event's payload.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DesktopNoticeTarget {
    /// A window waiting for the user.
    Window {
        /// The window's id.
        window_id: String,
    },
    /// A permission request, told apart by who asked.
    Permission {
        /// The requesting window's id, or `external` / `unknown`.
        requester: String,
    },
}

impl DesktopNoticeTarget {
    /// The value to store under [`DESKTOP_NOTICE_EXTRA_KEY`].
    ///
    /// # Errors
    /// Returns the serializer's error, which a target made of strings does
    /// not produce.
    pub fn to_extra(&self) -> Result<Value, serde_json::Error> {
        serde_json::to_value(self)
    }

    /// Reads the target back from a notification's extra payload; `None`
    /// when it holds none in the shape [`Self::to_extra`] writes.
    #[must_use]
    pub fn from_extra(extra: &HashMap<String, Value>) -> Option<Self> {
        Self::deserialize(extra.get(DESKTOP_NOTICE_EXTRA_KEY)?).ok()
    }
}

/// Keeps desktop notices from piling up: while the main window stays in the
/// back, each target is shown at most once.
///
/// A shown notice can neither be replaced nor removed on Windows and macOS,
/// so not showing another is what keeps them from piling up.
#[derive(Debug, Default)]
pub struct DesktopNoticeGate {
    shown: HashSet<DesktopNoticeTarget>,
    held: HashSet<DesktopNoticeTarget>,
}

impl DesktopNoticeGate {
    /// A gate that has shown nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether to show a notice for `target` now. An admitted target is held
    /// until [`Self::shown`] reports how its show ended.
    ///
    /// Nothing shows while the main window is `in_front`, and seeing it there
    /// ends the background period as [`Self::returned_to_front`] does.
    #[must_use]
    pub fn admit(&mut self, target: &DesktopNoticeTarget, in_front: bool) -> bool {
        if in_front {
            self.returned_to_front();
            return false;
        }
        if self.shown.contains(target) || self.held.contains(target) {
            return false;
        }
        self.held.insert(target.clone());
        true
    }

    /// Reports how the show of an admitted `target` ended. A target no longer
    /// held belongs to an earlier background period and is not remembered.
    pub fn shown(&mut self, target: &DesktopNoticeTarget, ok: bool) {
        if self.held.remove(target) && ok {
            self.shown.insert(target.clone());
        }
    }

    /// Ends the background period: every target may show once more.
    pub fn returned_to_front(&mut self) {
        self.shown.clear();
        self.held.clear();
    }
}

/// Most characters of a desktop notice's title: about what a notification
/// shows of it on one or two lines.
pub const MAX_DESKTOP_NOTICE_TITLE_CHARS: usize = 64;

/// The text of a desktop notice, checked to be handed to the system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopNoticeText {
    /// The title, cut at [`MAX_DESKTOP_NOTICE_TITLE_CHARS`].
    pub title: String,
    /// The body, unchanged.
    pub body: Option<String>,
}

/// Checks the text of a desktop notice before it reaches the system. A title
/// past [`MAX_DESKTOP_NOTICE_TITLE_CHARS`] characters is cut there and ends
/// in `…`. Markup characters pass unchanged: every system path takes the
/// text as text, never as markup.
///
/// # Errors
/// Returns a human-readable message when the title or the body holds a
/// control character (C0, DEL or C1).
pub fn check_desktop_notice_text(
    title: &str,
    body: Option<&str>,
) -> Result<DesktopNoticeText, String> {
    let mut text = title.chars().chain(body.unwrap_or_default().chars());
    if let Some(control) = text.find(|ch| ch.is_control()) {
        return Err(format!(
            "a desktop notice must not hold the control character U+{:04X}",
            u32::from(control)
        ));
    }
    let title = match title.char_indices().nth(MAX_DESKTOP_NOTICE_TITLE_CHARS) {
        Some((cut, _)) => format!("{}\u{2026}", &title[..cut]),
        None => title.to_owned(),
    };
    Ok(DesktopNoticeText {
        title,
        body: body.map(str::to_owned),
    })
}
