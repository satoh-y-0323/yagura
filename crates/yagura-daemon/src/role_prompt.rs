//! A role's prompt: the file `roles/<name>.md` beside `roles.toml`, read into
//! one of three states and written only after it has been checked.
//!
//! The file functions here touch the disk and block, so `clippy.toml` lets
//! only `ipc`'s `RoleFiles` call them (on the blocking pool, under the role
//! file permit). Nothing here carries any of a file's text into an error or a
//! log line.

use std::path::{Path, PathBuf};

use yagura_protocol::{
    MultilineTextError, ROLE_PROMPT_MAX_BYTES, RolePromptDetail, RolePromptSummary,
    RolePromptUnreadableReason, normalize_to_lf, validate_multiline_text,
};

use crate::config_file::{ConfigFileError, read_config_file};

/// The byte-order mark a prompt written on Windows may start with.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// The folder beside `roles.toml` that holds the prompt files.
const PROMPT_DIR: &str = "roles";

/// What a role's prompt file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RolePrompt {
    /// There is no file.
    Absent,
    /// The file was read: its text, with any byte-order mark removed and the
    /// line ends turned into LF.
    Present(String),
    /// The file exists but cannot be used, and why.
    Unreadable(RolePromptUnreadableReason),
}

impl RolePrompt {
    /// The state as [`yagura_protocol::DaemonMessage::RoleDetail`] carries it.
    #[must_use]
    pub fn into_detail(self) -> RolePromptDetail {
        match self {
            Self::Absent => RolePromptDetail::Absent,
            Self::Present(text) => RolePromptDetail::Present { text },
            Self::Unreadable(reason) => RolePromptDetail::Unreadable { reason },
        }
    }

    /// The state as a role-list row carries it: the text's length, not the
    /// text.
    #[must_use]
    pub fn summary(&self) -> RolePromptSummary {
        match self {
            Self::Absent => RolePromptSummary::Absent,
            Self::Present(text) => RolePromptSummary::Present {
                bytes: text.len() as u64,
            },
            Self::Unreadable(reason) => RolePromptSummary::Unreadable { reason: *reason },
        }
    }
}

/// A prompt text that passed the same checks a prompt file does, so what
/// [`write_prompt`] writes is what [`read_prompt`] reads back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidPrompt(String);

impl ValidPrompt {
    /// Removes a leading byte-order mark, turns CRLF and a lone CR into LF,
    /// and checks the text is not empty, within [`ROLE_PROMPT_MAX_BYTES`] and
    /// free of forbidden characters.
    ///
    /// # Errors
    ///
    /// The [`RolePromptUnreadableReason`] the same text would have as a file:
    /// `empty`, `too_large` or `forbidden_char`.
    pub fn new(text: &str) -> Result<Self, RolePromptUnreadableReason> {
        let text = normalize_to_lf(text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text));
        match validate_multiline_text(&text, ROLE_PROMPT_MAX_BYTES) {
            Ok(()) => Ok(Self(text)),
            Err(MultilineTextError::Empty) => Err(RolePromptUnreadableReason::Empty),
            Err(MultilineTextError::TooLong { .. }) => Err(RolePromptUnreadableReason::TooLarge),
            Err(MultilineTextError::ForbiddenChar { .. }) => {
                Err(RolePromptUnreadableReason::ForbiddenChar)
            }
        }
    }
}

/// The folder the prompt files of the table at `roles_path` live in.
///
/// `roles_path` is made absolute first, so a bare file name still gets the
/// folder beside it rather than an empty parent.
fn prompt_dir(roles_path: &Path) -> std::io::Result<PathBuf> {
    let absolute = crate::config_rewrite::absolute_path(roles_path)?;
    let beside = absolute.parent().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "roles file has no parent")
    })?;
    Ok(beside.join(PROMPT_DIR))
}

/// Reads the prompt of role `name`. `name` must already satisfy
/// [`crate::roles::is_valid_role_name`], so it cannot leave the prompt folder.
///
/// A file that cannot be used is logged once with its path and the reason's
/// kind, never with any of its text.
///
/// Blocking.
#[must_use]
pub fn read_prompt(roles_path: &Path, name: &str) -> RolePrompt {
    let path = match prompt_dir(roles_path) {
        Ok(dir) => dir.join(format!("{name}.md")),
        Err(err) => return unreadable(Path::new(name), RolePromptUnreadableReason::Io, Some(&err)),
    };
    let bytes = match read_config_file(&path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return RolePrompt::Absent,
        Err(ConfigFileError::Io(err)) => {
            return unreadable(&path, RolePromptUnreadableReason::Io, Some(&err));
        }
        Err(ConfigFileError::TooLarge) => {
            return unreadable(&path, RolePromptUnreadableReason::TooLarge, None);
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return unreadable(&path, RolePromptUnreadableReason::NotUtf8, None);
    };
    match ValidPrompt::new(&text) {
        Ok(ValidPrompt(text)) => RolePrompt::Present(text),
        Err(reason) => unreadable(&path, reason, None),
    }
}

fn unreadable(
    path: &Path,
    reason: RolePromptUnreadableReason,
    io: Option<&std::io::Error>,
) -> RolePrompt {
    tracing::warn!(
        path = %path.display(),
        reason = ?reason,
        io_kind = ?io.map(std::io::Error::kind),
        "a role's prompt file cannot be used"
    );
    RolePrompt::Unreadable(reason)
}

/// Writes the prompt of role `name`, replacing any file there. `name` must
/// already satisfy [`crate::roles::is_valid_role_name`].
///
/// Blocking.
///
/// # Errors
///
/// Any I/O error resolving, securing or replacing the file.
pub fn write_prompt(roles_path: &Path, name: &str, prompt: &ValidPrompt) -> std::io::Result<()> {
    let leaf_dir = prompt_dir(roles_path)?;
    let base_dir = leaf_dir.parent().unwrap_or(&leaf_dir);
    yagura_os::replace_config_file(base_dir, &leaf_dir, &format!("{name}.md"), &prompt.0)
}

/// Deletes the prompt of role `name`; a prompt that is not there is not an
/// error. `name` must already satisfy [`crate::roles::is_valid_role_name`].
///
/// Blocking.
///
/// # Errors
///
/// Any I/O error other than the file not existing.
pub fn remove_prompt(roles_path: &Path, name: &str) -> std::io::Result<()> {
    let path = prompt_dir(roles_path)?.join(format!("{name}.md"));
    match std::fs::remove_file(path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// What tells a window its role at start-up: the role's whole text (only when
/// it was read), and the one line that stands for it otherwise.
///
/// Only this module builds one, so the lines are the same wherever a
/// start-up text is composed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleLead {
    full: Option<String>,
    pointer: String,
}

impl RoleLead {
    /// The lead of role `name` whose prompt read as `prompt`. The whole text
    /// exists only for a prompt that was read.
    #[must_use]
    pub fn named(name: &str, prompt: &RolePrompt) -> Self {
        let full = match prompt {
            RolePrompt::Present(text) => Some(format!(
                "[yagura role] {name}: read it again any time with get_role.\n{text}"
            )),
            RolePrompt::Absent | RolePrompt::Unreadable(_) => None,
        };
        Self {
            full,
            pointer: pointer_to(name),
        }
    }

    /// The lead of role `name` for a place that never carries a role's text:
    /// it has the pointer only, so nothing of a prompt file is read for it.
    #[must_use]
    pub fn pointer_to(name: &str) -> Self {
        Self {
            full: None,
            pointer: pointer_to(name),
        }
    }

    /// The lead of a role that could not be found out: it names no role and
    /// has no text.
    #[must_use]
    pub fn unresolved() -> Self {
        Self {
            full: None,
            pointer: "[yagura role] your role could not be read just now: call get_role."
                .to_string(),
        }
    }

    /// The whole text. Only [`BodyRoom::Within`] reaches it.
    fn full(&self) -> Option<&str> {
        self.full.as_deref()
    }
}

fn pointer_to(name: &str) -> String {
    format!("[yagura role] {name}: read it with get_role.")
}

/// How much room the place a start-up text goes to has for a role's text.
#[derive(Clone, Copy)]
pub enum BodyRoom<'a> {
    /// The place carries text up to `max_bytes` as `measure` counts it.
    Within {
        /// The most bytes one answer carries.
        max_bytes: usize,
        /// The bytes `text` takes once printed.
        measure: &'a dyn Fn(&str) -> usize,
    },
    /// The place must never carry a role's text (a command line).
    PointerOnly,
}

/// A start-up text's role part and intro, as they are to be printed: the role
/// part is never cut, the intro may be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chosen<'a> {
    /// The role's lead; empty when the window has no role.
    pub role: &'a str,
    /// The room's intro; empty when there is none.
    pub intro: &'a str,
}

/// What a window is told when it starts: its role, then the room's intro.
#[derive(Debug, Clone, Copy)]
pub struct StartupText<'a> {
    role: Option<&'a RoleLead>,
    intro: &'a str,
}

impl<'a> StartupText<'a> {
    /// The text for a window with `role` (none when it has none) and `intro`.
    #[must_use]
    pub fn new(role: Option<&'a RoleLead>, intro: &'a str) -> Self {
        Self { role, intro }
    }

    /// The one rule for what of the role goes where: where the whole text may
    /// go, it does when it and the intro fit together; every other case is
    /// the pointer.
    #[must_use]
    pub fn choose(&self, room: BodyRoom<'_>) -> Chosen<'a> {
        let Some(lead) = self.role else {
            return Chosen {
                role: "",
                intro: self.intro,
            };
        };
        let role = match room {
            BodyRoom::Within { max_bytes, measure } => lead
                .full()
                .filter(|full| measure(&join(full, self.intro)) <= max_bytes)
                .unwrap_or(&lead.pointer),
            BodyRoom::PointerOnly => &lead.pointer,
        };
        Chosen {
            role,
            intro: self.intro,
        }
    }
}

/// `lead`, then `intro` after a separator when both are there.
#[must_use]
pub(crate) fn join(lead: &str, intro: &str) -> String {
    match (lead.is_empty(), intro.is_empty()) {
        (true, _) => intro.to_string(),
        (false, true) => lead.to_string(),
        (false, false) => format!("{lead}{}{intro}", crate::inbox::SEPARATOR),
    }
}
