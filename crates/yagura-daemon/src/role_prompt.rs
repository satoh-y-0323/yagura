//! A role's prompt: the file `roles/<name>.md` beside `roles.toml`, read into
//! one of three states and written only after it has been checked.
//!
//! The file functions here touch the disk and block, so `clippy.toml` lets
//! only `ipc`'s `RoleFiles` call them (on the blocking pool, under the role
//! file permit). Nothing here carries any of a file's text into an error or a
//! log line.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use yagura_protocol::{
    MultilineTextError, PromptCarry, ROLE_PROMPT_MAX_BYTES, RolePromptDetail, RolePromptSummary,
    RolePromptUnreadableReason, normalize_to_lf, validate_multiline_text,
};

use crate::config_file::{ConfigFileError, read_config_file};
use crate::roles::is_valid_role_name;

/// The byte-order mark a prompt written on Windows may start with.
const BYTE_ORDER_MARK: char = '\u{FEFF}';

/// The folder beside `roles.toml` that holds the prompt files.
const PROMPT_DIR: &str = "roles";

/// The folder inside [`PROMPT_DIR`] that holds the prompt files a save took
/// out of their places. It is not a place, so nothing in it is read.
const REMOVED_DIR: &str = "removed";

/// The extension of a prompt file.
const PROMPT_EXT: &str = ".md";

/// How many names one file is tried under in `removed/` before giving up.
const MOVE_ASIDE_ATTEMPTS: u32 = 100;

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

/// Frees the places a save touches, and moves each renamed row's file to its
/// new name. Nothing is deleted or replaced.
///
/// The names a save touches are `before` (the table as it was), `after` (the
/// table as saved) and every carry's `from` and `to`. Each of them whose place
/// (a file or a directory) is not a row that kept its name moves to
/// `removed/<name>-<UTC YYYYMMDD-HHMMSS>.md` (with `-2`, `-3`, ... when that
/// name is taken); a name in both tables is kept unless a carry mentions it.
/// Then each carry's file, the one taken from its `from` place, moves to its
/// `to` place. A file under any other name is left where it is. A failure stops
/// the work where it is: every file is in its place or in `removed/`.
///
/// Blocking.
///
/// # Errors
///
/// Any I/O error inspecting a place or moving a file.
#[allow(
    clippy::disallowed_methods,
    reason = "reached only through ipc's RoleFiles, which is what the lint on this function and on the move enforces"
)]
pub fn settle_prompt_places(
    roles_path: &Path,
    before: &HashSet<String>,
    after: &HashSet<String>,
    carry: &[PromptCarry],
) -> std::io::Result<()> {
    let dir = prompt_dir(roles_path)?;
    let base_dir = dir.parent().unwrap_or(&dir);
    let carried: HashSet<&str> = carry
        .iter()
        .flat_map(|c| [c.from.as_str(), c.to.as_str()])
        .collect();
    let mut names: Vec<&str> = before
        .iter()
        .chain(after)
        .map(String::as_str)
        .chain(carried.iter().copied())
        .filter(|name| {
            is_valid_role_name(name)
                && (carried.contains(name) || !(before.contains(*name) && after.contains(*name)))
        })
        .collect();
    names.sort_unstable();
    names.dedup();

    let mut moved_from: HashMap<&str, PathBuf> = HashMap::new();
    for name in names {
        let place = dir.join(format!("{name}{PROMPT_EXT}"));
        match std::fs::symlink_metadata(&place) {
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        }
        moved_from.insert(name, move_aside(base_dir, &dir, name)?);
    }
    for c in carry {
        if let Some(aside) = moved_from.get(c.from.as_str()) {
            let to_name = format!("{}{PROMPT_EXT}", c.to);
            yagura_os::move_config_no_replace(base_dir, aside, &dir, &to_name)?;
        }
    }
    Ok(())
}

/// Moves the place of `name` into `removed/` under a name that is free, and
/// returns where it went.
#[allow(
    clippy::disallowed_methods,
    reason = "reached only through settle_prompt_places"
)]
fn move_aside(base_dir: &Path, dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    let removed = dir.join(REMOVED_DIR);
    let from = dir.join(format!("{name}{PROMPT_EXT}"));
    let stamp = utc_stamp(SystemTime::now());
    for attempt in 1..=MOVE_ASIDE_ATTEMPTS {
        let leaf = if attempt == 1 {
            format!("{name}-{stamp}{PROMPT_EXT}")
        } else {
            format!("{name}-{stamp}-{attempt}{PROMPT_EXT}")
        };
        match yagura_os::move_config_no_replace(base_dir, &from, &removed, &leaf) {
            Ok(()) => return Ok(removed.join(leaf)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free name in removed/",
    ))
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn utc_stamp(at: SystemTime) -> String {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Days since 1970-01-01 to a civil date (proleptic Gregorian, March-based
    // years so the leap day is the last day of the year).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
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
