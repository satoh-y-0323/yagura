//! Desktop notices on Windows: the toast yagura shows, and the COM activator
//! the system calls when one is clicked, also from the notification centre.
//!
//! A click reaches the activator only when both halves of the registration
//! are in place: a Start menu shortcut to this exe that carries yagura's
//! AUMID and the activator's CLSID, and `LocalServer32` of that CLSID naming
//! this exe. [`NoticeRoute`] reads the two separately and falls back to the
//! in-process event of the shown toast whenever either half is missing.
//!
//! The activator serves only callers that could start yagura themselves: the
//! same user, at medium integrity or above, outside an AppContainer.

use std::path::{Path, PathBuf};

use windows_core::GUID;

pub use crate::platform_windows::desktop_notice::{
    NoticeActivator, NoticeHandler, notice_xml, show,
};

/// The CLSID of yagura's notice activator. The installer writes the same
/// value under `HKCU\Software\Classes\CLSID` and on the Start menu shortcut.
pub const NOTICE_ACTIVATOR_CLSID: GUID = GUID::from_u128(0xff6bf341_3b86_42e7_b05e_2cf6c1538faa);

/// The AUMID notices fall back to when no shortcut of yagura's names this exe,
/// which the system shows without one.
pub const POWERSHELL_APP_USER_MODEL_ID: &str =
    "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

/// The most bytes of `invokedArgs` the activator passes on; longer ones are
/// refused before the handler. A launch yagura writes stays far below it.
pub const MAX_NOTICE_LAUNCH_BYTES: usize = 2048;

/// `SECURITY_MANDATORY_MEDIUM_RID`: the integrity level of every click
/// measured, and so the lowest one served.
const MEDIUM_INTEGRITY_RID: u32 = 0x2000;

/// Which AUMID a notice is shown under and how its click comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeRoute {
    /// yagura's AUMID; the click comes through the COM activator, carrying
    /// the toast's `launch`, even from the notification centre.
    Com,
    /// yagura's AUMID; the click comes as the shown toast's own event, only
    /// while the toast is on screen.
    OwnInProcess,
    /// PowerShell's AUMID (no shortcut of yagura's); the click comes as the
    /// shown toast's own event, only while the toast is on screen.
    PowerShellInProcess,
}

/// The two registration facts [`NoticeRoute::decide`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeRouteFacts {
    /// The exe of this process.
    pub current_exe: PathBuf,
    /// The default value of the activator's `LocalServer32`, as stored
    /// (quotes and arguments included), or `None` when there is none.
    pub local_server: Option<String>,
    /// What the Start menu shortcut holds, or `None` when there is none.
    pub shortcut: Option<NoticeShortcut>,
}

/// The parts of a Start menu shortcut a notice depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeShortcut {
    /// The exe the shortcut starts.
    pub target: PathBuf,
    /// `System.AppUserModel.ID`, if set.
    pub app_user_model_id: Option<String>,
    /// `System.AppUserModel.ToastActivatorCLSID`, if set.
    pub toast_activator_clsid: Option<GUID>,
}

impl NoticeRoute {
    /// Decides the route from the two facts.
    ///
    /// The AUMID is yagura's when a shortcut to this exe carries it. The
    /// click goes through COM only when that shortcut also carries
    /// [`NOTICE_ACTIVATOR_CLSID`] and `LocalServer32` names this exe; with
    /// only one half the system could not start the activator, and the toast's
    /// own event still works while it is on screen.
    #[must_use]
    pub fn decide(facts: &NoticeRouteFacts) -> Self {
        let Some(shortcut) = facts.shortcut.as_ref().filter(|shortcut| {
            same_exe(&shortcut.target, &facts.current_exe)
                && shortcut.app_user_model_id.as_deref() == Some(crate::APP_IDENTIFIER)
        }) else {
            return Self::PowerShellInProcess;
        };
        let served_here = facts
            .local_server
            .as_deref()
            .is_some_and(|value| same_exe(Path::new(command_exe(value)), &facts.current_exe));
        if served_here && shortcut.toast_activator_clsid == Some(NOTICE_ACTIVATOR_CLSID) {
            Self::Com
        } else {
            Self::OwnInProcess
        }
    }

    /// The AUMID a notice on this route is shown under.
    #[must_use]
    pub fn app_user_model_id(self) -> &'static str {
        match self {
            Self::Com | Self::OwnInProcess => crate::APP_IDENTIFIER,
            Self::PowerShellInProcess => POWERSHELL_APP_USER_MODEL_ID,
        }
    }
}

/// The program of a command line, read as `CommandLineToArgvW` reads its
/// first argument: up to the closing quote when it starts with one, otherwise
/// up to the first space or tab.
fn command_exe(command: &str) -> &str {
    let command = command.trim_start();
    match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => command.split([' ', '\t']).next().unwrap_or_default(),
    }
}

/// Whether two paths name the same exe as Windows compares them: case and
/// the separator spelling do not matter.
fn same_exe(a: &Path, b: &Path) -> bool {
    fn folded(path: &Path) -> String {
        let text = path.to_string_lossy();
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        text.replace('/', "\\").to_lowercase()
    }
    folded(a) == folded(b)
}

/// What the activator reads from a caller's token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallerFacts {
    /// The caller's user SID in string form (`S-1-5-21-...`).
    pub user_sid: String,
    /// The last sub-authority of the token's mandatory label.
    pub integrity_rid: u32,
    /// Whether the token is an AppContainer token.
    pub app_container: bool,
}

/// Whether the activator serves `caller`: the user `own_sid`, at medium
/// integrity or above, outside an AppContainer. A caller whose token could
/// not be read (`None`) is refused.
#[must_use]
pub fn caller_allowed(caller: Option<&CallerFacts>, own_sid: &str) -> bool {
    caller.is_some_and(|caller| {
        caller.user_sid == own_sid
            && caller.integrity_rid >= MEDIUM_INTEGRITY_RID
            && !caller.app_container
    })
}

/// Whether a process at `own_integrity_rid` may register the activator. One
/// below medium integrity does not, so it can never stand in for yagura.
#[must_use]
pub fn may_register(own_integrity_rid: u32) -> bool {
    own_integrity_rid >= MEDIUM_INTEGRITY_RID
}
