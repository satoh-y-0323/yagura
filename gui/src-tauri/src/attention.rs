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
/// `{"kind": "permission", "requester": …}`, in the command's argument, the
/// answer of `take_pending_desktop_notice` and a Windows notice's launch. A
/// field it does not know is refused.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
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

/// Where a Windows desktop notice leads, carried as the toast's `launch`: the
/// instance whose notice it is and its target.
///
/// The system hands the launch back to the activator of whoever clicked it,
/// and any process allowed to activate it can write one, so it is read only
/// through [`DesktopNoticeLaunch::parse`].
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopNoticeLaunch {
    /// The instance identifier, `None` for the default instance.
    pub instance: Option<String>,
    /// Where the notice leads.
    pub target: DesktopNoticeTarget,
}

#[cfg(windows)]
impl DesktopNoticeLaunch {
    /// The launch string: `{"instance": null | "<id>", "target": {…}}`.
    #[must_use]
    pub fn to_launch(&self) -> String {
        // A value made of strings and options always serializes.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Reads a launch back; `None` when it is longer than
    /// [`yagura_os::desktop_notice::MAX_NOTICE_LAUNCH_BYTES`], is not in the
    /// shape [`Self::to_launch`] writes (a field it does not know at any
    /// level included), or names an instance identifier
    /// [`yagura_os::resolve_instance_from`] refuses.
    #[must_use]
    pub fn parse(launch: &str) -> Option<Self> {
        if launch.len() > yagura_os::desktop_notice::MAX_NOTICE_LAUNCH_BYTES {
            return None;
        }
        let parsed: Self = serde_json::from_str(launch).ok()?;
        parsed.namespace().ok()?;
        Some(parsed)
    }

    /// The namespace of the instance the notice belongs to.
    ///
    /// # Errors
    /// Returns the identifier's error, which a launch [`Self::parse`] read
    /// does not produce.
    pub fn namespace(&self) -> Result<yagura_os::InstanceNamespace, yagura_os::InstanceIdError> {
        yagura_os::resolve_instance_from(self.instance.as_deref().map(std::ffi::OsStr::new))
    }

    /// Where the launch leads in a GUI of `own`: its target when it is a
    /// notice of that very instance, otherwise `None`, and always `None` in
    /// a process that resolved no instance (`own` is `None`). Every way a
    /// click reaches a GUI decides by this alone.
    #[must_use]
    pub fn target_for(
        &self,
        own: Option<&yagura_os::InstanceNamespace>,
    ) -> Option<&DesktopNoticeTarget> {
        own.filter(|own| self.instance.as_deref() == own.id())
            .map(|_| &self.target)
    }
}

/// The changes to the environment of a GUI started for a notice of
/// `namespace`: `YAGURA_INSTANCE` names that instance (removed for the
/// default one), and `YAGURA_STORE_DB` is removed.
#[cfg(windows)]
#[must_use]
pub fn notice_child_env_ops(
    namespace: &yagura_os::InstanceNamespace,
) -> Vec<yagura_os::pty::EnvOp> {
    use yagura_os::pty::EnvOp;

    let instance = match namespace.id() {
        Some(id) => EnvOp::Set("YAGURA_INSTANCE".into(), id.into()),
        None => EnvOp::Remove("YAGURA_INSTANCE".into()),
    };
    // A store the clicked process was started with belongs to its own
    // instance, and a named instance refuses one.
    vec![instance, EnvOp::Remove("YAGURA_STORE_DB".into())]
}

/// How a Windows GUI process was started, read from its arguments by
/// [`DesktopNoticeStart::read`].
#[cfg(windows)]
#[derive(Debug, PartialEq, Eq)]
pub enum DesktopNoticeStart {
    /// By COM, to serve the notice activator: the first argument is
    /// [`crate::foreground::NOTICE_ACTIVATOR_ARG`] and COM's `-Embedding`
    /// follows.
    ServeActivator,
    /// With [`crate::foreground::NOTICE_ACTIVATOR_ARG`] but not by COM: it
    /// ends without registering anything.
    EndWithoutServing,
    /// By a process that received a click, to show the notice's target: the
    /// first argument is [`crate::foreground::OPEN_DESKTOP_NOTICE_ARG`].
    ForNotice {
        /// The launch that followed it, `None` when there was not exactly one
        /// or it was not UTF-8.
        launch: Option<String>,
    },
    /// Any other way.
    Plain,
}

#[cfg(windows)]
impl DesktopNoticeStart {
    /// Reads how a process was started from all of its arguments, the
    /// executable's first. A last argument starting with
    /// [`yagura_os::gui_presence::HOLD_REPORT_ARG`] is the starter's report
    /// channel and is not part of the launch.
    #[must_use]
    pub fn read(args: &[std::ffi::OsString]) -> Self {
        use crate::foreground::{NOTICE_ACTIVATOR_ARG, OPEN_DESKTOP_NOTICE_ARG};

        match args.get(1).and_then(|arg| arg.to_str()) {
            Some(NOTICE_ACTIVATOR_ARG) => {
                if args.iter().skip(2).any(|arg| is_embedding_flag(arg)) {
                    Self::ServeActivator
                } else {
                    Self::EndWithoutServing
                }
            }
            Some(OPEN_DESKTOP_NOTICE_ARG) => {
                let args = match args.split_last() {
                    Some((last, rest)) if is_hold_report(last) => rest,
                    _ => args,
                };
                let launch = match args {
                    [_, _, launch] => launch.to_str().map(str::to_owned),
                    _ => None,
                };
                Self::ForNotice { launch }
            }
            _ => Self::Plain,
        }
    }
}

// COM appends `-Embedding` to the `LocalServer32` command; the `/` form and
// any case are what COM servers conventionally accept as the same flag.
#[cfg(windows)]
fn is_embedding_flag(arg: &std::ffi::OsStr) -> bool {
    arg.to_str().is_some_and(|arg| {
        arg.strip_prefix(['-', '/'])
            .is_some_and(|flag| flag.eq_ignore_ascii_case("Embedding"))
    })
}

#[cfg(windows)]
fn is_hold_report(arg: &std::ffi::OsStr) -> bool {
    arg.to_str()
        .is_some_and(|arg| arg.starts_with(yagura_os::gui_presence::HOLD_REPORT_ARG))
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
    pub body: Option<DesktopNoticeWord>,
}

/// The body of a desktop notice: one of the WebView's fixed words, with none
/// of the characters (`<`, `>`, `&`) a system could read as markup. Only
/// [`check_desktop_notice_text`] makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopNoticeWord(String);

impl DesktopNoticeWord {
    /// The word as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::ops::Deref for DesktopNoticeWord {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

/// Checks the text of a desktop notice before it reaches the system. A title
/// past [`MAX_DESKTOP_NOTICE_TITLE_CHARS`] characters is cut there and ends
/// in `…`. The title's markup characters pass unchanged, since every system
/// takes a notice's title as plain text; the body must be a
/// [`DesktopNoticeWord`], since a Linux notification service may read a body
/// as markup.
///
/// The hidden characters refused are the controls (Cc) and the format
/// characters (Cf), apart from the joiners U+200C and U+200D and a flag's tag
/// sequence (U+1F3F4, tags, U+E007F), which shape what the WebView draws of a
/// name.
///
/// # Errors
/// Returns a human-readable message when the title or the body holds a
/// hidden character, or the body holds `<`, `>` or `&`.
pub fn check_desktop_notice_text(
    title: &str,
    body: Option<&str>,
) -> Result<DesktopNoticeText, String> {
    if let Some(hidden) = [Some(title), body]
        .into_iter()
        .flatten()
        .find_map(first_hidden_char)
    {
        return Err(format!(
            "a desktop notice must not hold the hidden character U+{:04X}",
            u32::from(hidden)
        ));
    }
    if let Some(markup) =
        body.and_then(|body| body.chars().find(|ch| matches!(ch, '<' | '>' | '&')))
    {
        return Err(format!(
            "a desktop notice's body must not hold the markup character {markup:?}"
        ));
    }
    let title = match title.char_indices().nth(MAX_DESKTOP_NOTICE_TITLE_CHARS) {
        Some((cut, _)) => format!("{}\u{2026}", &title[..cut]),
        None => title.to_owned(),
    };
    Ok(DesktopNoticeText {
        title,
        body: body.map(|body| DesktopNoticeWord(body.to_owned())),
    })
}

const BLACK_FLAG: char = '\u{1F3F4}';
const CANCEL_TAG: char = '\u{E007F}';

fn first_hidden_char(text: &str) -> Option<char> {
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == BLACK_FLAG {
            let rest = chars.as_str();
            let spec: usize = rest
                .chars()
                .take_while(|ch| ('\u{E0020}'..='\u{E007E}').contains(ch))
                .map(char::len_utf8)
                .sum();
            if spec > 0 && rest[spec..].starts_with(CANCEL_TAG) {
                chars = rest[spec + CANCEL_TAG.len_utf8()..].chars();
            }
        } else if ch.is_control() || (is_format_char(ch) && !matches!(ch, '\u{200C}' | '\u{200D}'))
        {
            return Some(ch);
        }
    }
    None
}

// Unicode 16.0's General_Category=Cf; `std` cannot look the category up.
fn is_format_char(ch: char) -> bool {
    matches!(ch,
        '\u{00AD}'
        | '\u{0600}'..='\u{0605}'
        | '\u{061C}'
        | '\u{06DD}'
        | '\u{070F}'
        | '\u{0890}'..='\u{0891}'
        | '\u{08E2}'
        | '\u{180E}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206F}'
        | '\u{FEFF}'
        | '\u{FFF9}'..='\u{FFFB}'
        | '\u{110BD}'
        | '\u{110CD}'
        | '\u{13430}'..='\u{1343F}'
        | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0001}'
        | '\u{E0020}'..='\u{E007F}'
    )
}
