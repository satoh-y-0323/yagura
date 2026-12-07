//! A role's prompt: the file `roles/<name>.md` beside `roles.toml`, read into
//! one of three states and written only after it has been checked.
//!
//! The file functions here touch the disk and block, so `clippy.toml` lets
//! only `ipc`'s `RoleFiles` call them (on the blocking pool, under the role
//! file permit). Nothing here carries any of a file's text into an error or a
//! log line.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use yagura_protocol::{
    MultilineTextError, ROLE_PROMPT_MAX_BYTES, RolePromptDetail, RolePromptSummary,
    RolePromptUnreadableReason, normalize_to_lf, validate_multiline_text,
};

use crate::config_file::{ConfigFileError, read_config_file};
use crate::config_rewrite::ConfigDirs;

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

/// Where the prompt files of the table at a `roles.toml` path live: the
/// `roles` folder beside the table, hardened up to the same boundary the
/// table's own folder stops at.
pub(crate) struct PromptPlaces {
    pub(crate) dirs: ConfigDirs,
}

impl PromptPlaces {
    /// The places for the table at `roles_path`, made absolute first so a bare
    /// file name still gets the folder beside it rather than an empty parent.
    pub(crate) fn of_table(roles_path: &Path) -> std::io::Result<Self> {
        Ok(Self {
            dirs: ConfigDirs::of_file(roles_path)?.child(PROMPT_DIR),
        })
    }

    /// The file name of role `name`'s prompt.
    pub(crate) fn file_name(name: &str) -> String {
        format!("{name}{PROMPT_EXT}")
    }

    /// The place of role `name`'s prompt.
    pub(crate) fn place(&self, name: &str) -> PathBuf {
        self.dirs.leaf_dir.join(Self::file_name(name))
    }

    /// The folder files a save took out of their places go to.
    pub(crate) fn removed_dir(&self) -> PathBuf {
        self.dirs.leaf_dir.join(REMOVED_DIR)
    }
}

/// What looking at a prompt's place found, before any of it is logged.
enum Inspected {
    Absent,
    Present(String),
    Unreadable(RolePromptUnreadableReason, Option<std::io::ErrorKind>),
}

fn inspect(path: &Path) -> Inspected {
    let bytes = match read_config_file(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Inspected::Absent,
        Err(ConfigFileError::Io(err)) => {
            return Inspected::Unreadable(RolePromptUnreadableReason::Io, Some(err.kind()));
        }
        Err(ConfigFileError::TooLarge) => {
            return Inspected::Unreadable(RolePromptUnreadableReason::TooLarge, None);
        }
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Inspected::Unreadable(RolePromptUnreadableReason::NotUtf8, None);
    };
    match ValidPrompt::new(&text) {
        Ok(ValidPrompt(text)) => Inspected::Present(text),
        Err(reason) => Inspected::Unreadable(reason, None),
    }
}

/// Reads the prompt of role `name`. `name` must already satisfy
/// [`crate::roles::is_valid_role_name`], so it cannot leave the prompt folder.
///
/// A file that cannot be used is logged with its path and the reason's kind,
/// never with any of its text, when it first cannot be used and again only
/// if the reason changes.
///
/// Blocking.
#[must_use]
pub fn read_prompt(roles_path: &Path, name: &str) -> RolePrompt {
    let path = match PromptPlaces::of_table(roles_path) {
        Ok(places) => places.place(name),
        Err(err) => {
            return unreadable(
                Path::new(name),
                RolePromptUnreadableReason::Io,
                Some(err.kind()),
            );
        }
    };
    match inspect(&path) {
        Inspected::Absent => {
            with_warn_memory(|memory| memory.forget(&path));
            RolePrompt::Absent
        }
        Inspected::Present(text) => {
            with_warn_memory(|memory| memory.forget(&path));
            RolePrompt::Present(text)
        }
        Inspected::Unreadable(reason, io_kind) => unreadable(&path, reason, io_kind),
    }
}

fn unreadable(
    path: &Path,
    reason: RolePromptUnreadableReason,
    io_kind: Option<std::io::ErrorKind>,
) -> RolePrompt {
    if with_warn_memory(|memory| memory.should_warn(path, reason)) {
        tracing::warn!(
            path = %path.display(),
            reason = ?reason,
            io_kind = ?io_kind,
            "a role's prompt file cannot be used"
        );
    }
    RolePrompt::Unreadable(reason)
}

/// How many paths [`WarnMemory`] holds before it starts over.
const WARN_MEMORY_CAP: usize = 256;

/// The reason each path was last warned about, so a path that stays unusable
/// is logged once instead of once per read.
#[derive(Default)]
struct WarnMemory {
    last: HashMap<PathBuf, RolePromptUnreadableReason>,
}

impl WarnMemory {
    /// Whether to warn that `path` cannot be used for `reason`: yes the first
    /// time and when the reason changed, no while it stays the same.
    fn should_warn(&mut self, path: &Path, reason: RolePromptUnreadableReason) -> bool {
        if self.last.get(path) == Some(&reason) {
            return false;
        }
        if self.last.len() >= WARN_MEMORY_CAP && !self.last.contains_key(path) {
            self.last.clear();
        }
        self.last.insert(path.to_path_buf(), reason);
        true
    }

    /// `path` can be used (or is not there): a later failure is a new one.
    fn forget(&mut self, path: &Path) {
        self.last.remove(path);
    }
}

static WARNED: Mutex<Option<WarnMemory>> = Mutex::new(None);

/// Runs `f` on the process-wide memory; a poisoned lock only means an earlier
/// holder panicked, and the memory is still well formed.
fn with_warn_memory<R>(f: impl FnOnce(&mut WarnMemory) -> R) -> R {
    let mut guard = WARNED.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_with(WarnMemory::default))
}

/// Writes the prompt of role `name`. The place is replaced in place only when
/// it holds a readable prompt equal to `seen_text` (the text the sender last
/// saw); anything else there is first moved into `removed/` (see
/// [`set_aside_unless_seen`]) and put back if the write fails. Returns whether
/// something was moved aside. `name` must already satisfy
/// [`crate::roles::is_valid_role_name`].
///
/// Blocking.
///
/// # Errors
///
/// Any I/O error resolving, securing, moving aside or replacing the file.
pub fn write_prompt(
    roles_path: &Path,
    name: &str,
    prompt: &ValidPrompt,
    seen_text: Option<&str>,
) -> std::io::Result<bool> {
    let places = PromptPlaces::of_table(roles_path)?;
    let aside = set_aside_unless_seen(&places, name, seen_text)?;
    let written = yagura_os::replace_config_file(
        &places.dirs.base_dir,
        &places.dirs.leaf_dir,
        &PromptPlaces::file_name(name),
        &prompt.0,
    );
    if written.is_err() {
        put_back(&places, name, aside);
        return written.map(|()| false);
    }
    Ok(aside.is_some())
}

/// Deletes the prompt of role `name` when the place holds a readable prompt
/// equal to `seen_text`; anything else there is moved into `removed/` instead
/// (see [`set_aside_unless_seen`]), and a place that is empty is not an error.
/// Returns whether something was moved aside. `name` must already satisfy
/// [`crate::roles::is_valid_role_name`].
///
/// Blocking.
///
/// # Errors
///
/// Any I/O error other than the file not existing.
pub fn remove_prompt(
    roles_path: &Path,
    name: &str,
    seen_text: Option<&str>,
) -> std::io::Result<bool> {
    let places = PromptPlaces::of_table(roles_path)?;
    if set_aside_unless_seen(&places, name, seen_text)?.is_some() {
        return Ok(true);
    }
    match std::fs::remove_file(places.place(name)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(false),
    }
}

/// The one rule for what a save may replace: the place is left for the save to
/// replace only when it is empty or holds a readable prompt equal to
/// `seen_text`. Anything else (another text, an unreadable file, a folder) is
/// moved into `removed/` first, and the path it went to is returned.
///
/// The guarantee holds for the text the daemon judged: a writer outside the
/// daemon's writer lock may change the place between the judgement and the
/// replacement, and that text is replaced outside the rule.
fn set_aside_unless_seen(
    places: &PromptPlaces,
    name: &str,
    seen_text: Option<&str>,
) -> std::io::Result<Option<PathBuf>> {
    match inspect(&places.place(name)) {
        Inspected::Absent => Ok(None),
        Inspected::Present(text) if seen_matches(seen_text, &text) => Ok(None),
        Inspected::Present(_) | Inspected::Unreadable(..) => {
            move_aside(places, name, SystemTime::now()).map(Some)
        }
    }
}

/// Whether `seen_text`, normalized as a saved prompt is, is `current`. A text
/// no prompt could hold (too large, empty, forbidden characters) matches
/// nothing; one over the size limit is not normalized at all.
fn seen_matches(seen_text: Option<&str>, current: &str) -> bool {
    let Some(seen) = seen_text else { return false };
    if seen.len() > ROLE_PROMPT_MAX_BYTES {
        return false;
    }
    ValidPrompt::new(seen).is_ok_and(|ValidPrompt(seen)| seen == current)
}

/// Puts a file [`set_aside_unless_seen`] moved back without replacing what is
/// in the place now; when it cannot be put back it stays in `removed/`.
#[allow(
    clippy::disallowed_methods,
    reason = "the lint on the move enforces that file access goes through ipc's RoleFiles"
)]
fn put_back(places: &PromptPlaces, name: &str, aside: Option<PathBuf>) {
    let Some(aside) = aside else { return };
    if let Err(err) = yagura_os::move_config_no_replace(
        &places.dirs.base_dir,
        &aside,
        &places.dirs.leaf_dir,
        &PromptPlaces::file_name(name),
    ) {
        tracing::warn!(error = %err, "a prompt file moved aside could not be put back");
    }
}

/// The name `name`'s file takes in `removed/` on its `attempt`-th try (1-based).
fn removed_leaf(name: &str, stamp: &str, attempt: u32) -> String {
    if attempt == 1 {
        format!("{name}-{stamp}{PROMPT_EXT}")
    } else {
        format!("{name}-{stamp}-{attempt}{PROMPT_EXT}")
    }
}

/// Whether `leaf` is a name [`removed_leaf`] gives `name`'s file at `stamp`.
pub(crate) fn is_removed_leaf(leaf: &str, name: &str, stamp: &str) -> bool {
    (1..=MOVE_ASIDE_ATTEMPTS).any(|attempt| removed_leaf(name, stamp, attempt) == leaf)
}

/// The first name in `removed/` that nothing holds yet for `name` at `stamp`.
/// Nothing is created or moved.
///
/// # Errors
///
/// Any I/O error inspecting `removed/`, or `AlreadyExists` when
/// [`MOVE_ASIDE_ATTEMPTS`] names are all taken.
pub(crate) fn free_removed_leaf(
    places: &PromptPlaces,
    name: &str,
    stamp: &str,
) -> std::io::Result<String> {
    let removed = places.removed_dir();
    for attempt in 1..=MOVE_ASIDE_ATTEMPTS {
        let leaf = removed_leaf(name, stamp, attempt);
        match std::fs::symlink_metadata(removed.join(&leaf)) {
            Ok(_) => {}
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(leaf);
            }
            Err(err) => return Err(err),
        }
    }
    Err(no_free_name())
}

fn no_free_name() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "no free name in removed/",
    )
}

/// Moves the place of `name` into `removed/` under a name that is free (the
/// stamp comes from `now`, so the names of one save share it), and returns
/// where it went.
#[allow(
    clippy::disallowed_methods,
    reason = "the lint on the move enforces that file access goes through ipc's RoleFiles"
)]
fn move_aside(places: &PromptPlaces, name: &str, now: SystemTime) -> std::io::Result<PathBuf> {
    let removed = places.removed_dir();
    let from = places.place(name);
    let stamp = utc_stamp(now);
    for attempt in 1..=MOVE_ASIDE_ATTEMPTS {
        let leaf = removed_leaf(name, &stamp, attempt);
        match yagura_os::move_config_no_replace(&places.dirs.base_dir, &from, &removed, &leaf) {
            Ok(()) => return Ok(removed.join(leaf)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(no_free_name())
}

/// `YYYYMMDD-HHMMSS` in UTC.
pub(crate) fn utc_stamp(at: SystemTime) -> String {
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use yagura_test_support::paths::TempDir;

    use super::*;

    fn stamp_at(secs: u64) -> String {
        utc_stamp(UNIX_EPOCH + Duration::from_secs(secs))
    }

    #[test]
    fn utc_stamp_names_the_civil_time_in_utc() {
        assert_eq!(stamp_at(0), "19700101-000000");
        assert_eq!(stamp_at(951_782_400), "20000229-000000");
        assert_eq!(stamp_at(1_709_251_199), "20240229-235959");
        assert_eq!(stamp_at(4_107_542_400), "21000301-000000");
    }

    fn places_with_file(root: &TempDir, name: &str, text: &str) -> PromptPlaces {
        let table = root.path().join("roles.toml");
        let places = PromptPlaces::of_table(&table).expect("the places must resolve");
        std::fs::create_dir_all(&places.dirs.leaf_dir).expect("create the prompt folder");
        std::fs::write(places.place(name), text).expect("write the prompt");
        places
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn a_taken_name_in_removed_gets_the_next_number_and_the_taken_file_stays() {
        let root = TempDir::new("yagura-role-prompt-unit", "taken");
        let places = places_with_file(&root, "dev", "new");
        std::fs::create_dir_all(places.removed_dir()).expect("create removed");
        let taken = places.removed_dir().join("dev-19700101-000000.md");
        std::fs::write(&taken, "old").expect("write the taken name");

        let went = move_aside(&places, "dev", UNIX_EPOCH).expect("the move must succeed");

        assert_eq!(went, places.removed_dir().join("dev-19700101-000000-2.md"));
        assert_eq!(std::fs::read_to_string(&taken).expect("read taken"), "old");
        assert_eq!(std::fs::read_to_string(&went).expect("read moved"), "new");
        assert!(!places.place("dev").exists());
    }

    #[test]
    #[allow(clippy::disallowed_methods)]
    fn a_full_removed_folder_fails_and_leaves_the_file_in_its_place() {
        let root = TempDir::new("yagura-role-prompt-unit", "full");
        let places = places_with_file(&root, "dev", "keep");
        std::fs::create_dir_all(places.removed_dir()).expect("create removed");
        for attempt in 1..=MOVE_ASIDE_ATTEMPTS {
            let leaf = if attempt == 1 {
                "dev-19700101-000000.md".to_string()
            } else {
                format!("dev-19700101-000000-{attempt}.md")
            };
            std::fs::write(places.removed_dir().join(leaf), "x").expect("fill a name");
        }

        let err = move_aside(&places, "dev", UNIX_EPOCH).expect_err("no name is free");

        assert_eq!(err.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(
            std::fs::read_to_string(places.place("dev")).expect("read in place"),
            "keep"
        );
    }

    #[test]
    fn seen_text_is_compared_as_a_saved_prompt_is_normalized() {
        let current = "a\nb\nc";

        assert!(seen_matches(Some("\u{FEFF}a\r\nb\rc"), current));
        assert!(seen_matches(Some(current), current));
        assert!(!seen_matches(None, current));
        assert!(!seen_matches(Some("a\nb\nd"), current));
        assert!(!seen_matches(Some(""), ""), "a text no prompt could hold");
        assert!(!seen_matches(Some("a\0b"), "a\0b"), "forbidden characters");
    }

    #[test]
    fn a_seen_text_over_the_limit_as_written_matches_nothing_even_if_it_would_fit_normalized() {
        let seen = "a\r\n".repeat(ROLE_PROMPT_MAX_BYTES / 3 + 1);
        let current = "a\n".repeat(ROLE_PROMPT_MAX_BYTES / 3 + 1);
        assert!(seen.len() > ROLE_PROMPT_MAX_BYTES);
        assert!(current.len() <= ROLE_PROMPT_MAX_BYTES);

        assert!(!seen_matches(Some(&seen), &current));
    }

    #[test]
    fn a_path_is_warned_about_once_per_reason_and_again_after_it_reads() {
        use RolePromptUnreadableReason::{Io, NotUtf8};
        let mut memory = WarnMemory::default();
        let path = Path::new("roles/dev.md");

        assert!(memory.should_warn(path, NotUtf8), "the first failure warns");
        assert!(
            !memory.should_warn(path, NotUtf8),
            "the same reason is quiet"
        );
        assert!(memory.should_warn(path, Io), "a changed reason warns");
        memory.forget(path);
        assert!(memory.should_warn(path, Io), "a read forgets the path");
        assert!(
            memory.should_warn(Path::new("roles/other.md"), Io),
            "another path has its own memory"
        );
    }

    #[test]
    fn a_full_warning_memory_starts_over_instead_of_growing() {
        let mut memory = WarnMemory::default();
        for n in 0..WARN_MEMORY_CAP {
            let path = PathBuf::from(format!("roles/{n}.md"));
            assert!(memory.should_warn(&path, RolePromptUnreadableReason::Io));
        }
        assert!(memory.should_warn(Path::new("roles/new.md"), RolePromptUnreadableReason::Io));
        assert_eq!(memory.last.len(), 1);
    }
}
