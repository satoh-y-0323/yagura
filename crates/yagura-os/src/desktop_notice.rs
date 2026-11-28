//! Desktop notices: whether the system shows yagura's, on every system, and
//! on Windows the toast yagura shows and the COM activator the system calls
//! when one is clicked, also from the notification centre.
//!
//! On Windows a click reaches the activator only when both halves of the
//! registration are in place: a Start menu shortcut to this exe that carries
//! yagura's AUMID and the activator's CLSID, and `LocalServer32` of that CLSID
//! naming this exe. [`NoticeRoute`] reads the two separately and falls back to
//! the in-process event of the shown toast whenever either half is missing.
//!
//! The activator serves only callers that could start yagura themselves: the
//! same user, at medium integrity or above, outside an AppContainer.

#[cfg(windows)]
use std::path::{Path, PathBuf};

#[cfg(windows)]
use windows_062::UI::Notifications::NotificationSetting;
#[cfg(windows)]
use windows_core::GUID;

#[cfg(windows)]
pub use crate::platform_windows::desktop_notice::{
    NoticeActivator, NoticeHandler, availability, notice_xml, show,
};

/// Whether the system shows yagura's desktop notices, and if not, why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopNoticeAvailability {
    /// The system shows them.
    Available,
    /// The user turned them off for yagura alone.
    BlockedForApp,
    /// The user turned them off for every app.
    BlockedForUser,
    /// A policy on this computer turns them off.
    BlockedByPolicy,
    /// No notification service runs in this desktop session.
    NoServer,
    /// It could not be read; never reported as blocked.
    Unknown,
}

impl DesktopNoticeAvailability {
    /// The value's kebab-case name, as the GUI hands it to its WebView.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Available => "available",
            Self::BlockedForApp => "blocked-for-app",
            Self::BlockedForUser => "blocked-for-user",
            Self::BlockedByPolicy => "blocked-by-policy",
            Self::NoServer => "no-server",
            Self::Unknown => "unknown",
        }
    }
}

/// What reading [`availability`] keeps between reads: one connection to the
/// session bus, made at the first read and made again after one fails.
///
/// The connection works on the async runtime it was made on, so keep one
/// where every read runs on the same runtime.
#[cfg(target_os = "linux")]
#[derive(Debug, Default)]
pub struct SessionBus(std::sync::Mutex<Option<zbus::Connection>>);

#[cfg(target_os = "linux")]
impl SessionBus {
    fn kept(&self) -> std::sync::MutexGuard<'_, Option<zbus::Connection>> {
        // The value is a whole connection or none, whatever a panic left.
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    async fn notification_service_present(&self) -> zbus::Result<bool> {
        let kept = self.kept().clone();
        if let Some(conn) = kept {
            match notification_service_on(&conn).await {
                Ok(present) => return Ok(present),
                Err(error) => {
                    tracing::debug!(%error, "the kept session bus connection failed; connecting again");
                }
            }
        }
        let conn = zbus::Connection::session().await?;
        *self.kept() = Some(conn.clone());
        notification_service_on(&conn).await
    }
}

/// Whether a notification service can show notices in this desktop session:
/// one owns `org.freedesktop.Notifications` on the session bus, or the bus
/// can start one. A bus that cannot be asked gives
/// [`DesktopNoticeAvailability::Unknown`]; whether the service hides yagura's
/// notices is not something it tells, so a service present is
/// [`DesktopNoticeAvailability::Available`].
#[cfg(target_os = "linux")]
pub async fn availability(bus: &SessionBus) -> DesktopNoticeAvailability {
    match bus.notification_service_present().await {
        Ok(true) => DesktopNoticeAvailability::Available,
        Ok(false) => DesktopNoticeAvailability::NoServer,
        Err(error) => {
            tracing::debug!(%error, "failed to ask the session bus for a notification service");
            DesktopNoticeAvailability::Unknown
        }
    }
}

#[cfg(target_os = "linux")]
async fn notification_service_on(conn: &zbus::Connection) -> zbus::Result<bool> {
    const NOTIFICATIONS: &str = "org.freedesktop.Notifications";
    const BUS: &str = "org.freedesktop.DBus";
    const BUS_PATH: &str = "/org/freedesktop/DBus";
    let owned: bool = conn
        .call_method(
            Some(BUS),
            BUS_PATH,
            Some(BUS),
            "NameHasOwner",
            &(NOTIFICATIONS,),
        )
        .await?
        .body()
        .deserialize()?;
    if owned {
        return Ok(true);
    }
    let activatable: Vec<String> = conn
        .call_method(Some(BUS), BUS_PATH, Some(BUS), "ListActivatableNames", &())
        .await?
        .body()
        .deserialize()?;
    Ok(activatable.iter().any(|name| name == NOTIFICATIONS))
}

/// Always [`DesktopNoticeAvailability::Unknown`]: the notification centre
/// gives the notices' sender no sign that the user turned them off.
#[cfg(not(any(windows, target_os = "linux")))]
pub async fn availability() -> DesktopNoticeAvailability {
    DesktopNoticeAvailability::Unknown
}

/// The CLSID of yagura's notice activator. The installer writes the same
/// value under `HKCU\Software\Classes\CLSID` and on the Start menu shortcut.
#[cfg(windows)]
pub const NOTICE_ACTIVATOR_CLSID: GUID = GUID::from_u128(0xff6bf341_3b86_42e7_b05e_2cf6c1538faa);

/// The AUMID notices fall back to when no shortcut of yagura's names this exe,
/// which the system shows without one.
#[cfg(windows)]
pub const POWERSHELL_APP_USER_MODEL_ID: &str =
    "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe";

/// The most bytes of `invokedArgs` the activator passes on; longer ones are
/// refused before the handler. A launch yagura writes stays far below it.
#[cfg(windows)]
pub const MAX_NOTICE_LAUNCH_BYTES: usize = 2048;

/// `SECURITY_MANDATORY_MEDIUM_RID`: the integrity level of every click
/// measured, and so the lowest one served.
#[cfg(windows)]
const MEDIUM_INTEGRITY_RID: u32 = 0x2000;

/// Which AUMID a notice is shown under and how its click comes back.
#[cfg(windows)]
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
#[cfg(windows)]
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
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeShortcut {
    /// The exe the shortcut starts.
    pub target: PathBuf,
    /// `System.AppUserModel.ID`, if set.
    pub app_user_model_id: Option<String>,
    /// `System.AppUserModel.ToastActivatorCLSID`, if set.
    pub toast_activator_clsid: Option<GUID>,
}

#[cfg(windows)]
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

/// The availability `ToastNotifier.Setting` gives for a notifier of the
/// route's AUMID, or `None` when the setting could not be read.
///
/// Under PowerShell's AUMID the per-app switch is PowerShell's, and the
/// system lists no row of yagura's to turn on, so that block is
/// [`DesktopNoticeAvailability::Unknown`]; the blocks that hold for every app
/// do not depend on the AUMID. `DisabledByManifest` and a value this build
/// does not know are not reported as a block.
#[cfg(windows)]
#[must_use]
pub fn availability_from_setting(
    route: NoticeRoute,
    setting: Option<NotificationSetting>,
) -> DesktopNoticeAvailability {
    match setting {
        Some(NotificationSetting::Enabled) => DesktopNoticeAvailability::Available,
        Some(NotificationSetting::DisabledForApplication)
            if route != NoticeRoute::PowerShellInProcess =>
        {
            DesktopNoticeAvailability::BlockedForApp
        }
        Some(NotificationSetting::DisabledForUser) => DesktopNoticeAvailability::BlockedForUser,
        Some(NotificationSetting::DisabledByGroupPolicy) => {
            DesktopNoticeAvailability::BlockedByPolicy
        }
        _ => DesktopNoticeAvailability::Unknown,
    }
}

/// The program of a command line, read as `CommandLineToArgvW` reads its
/// first argument: up to the closing quote when it starts with one, otherwise
/// up to the first space or tab.
#[cfg(windows)]
fn command_exe(command: &str) -> &str {
    let command = command.trim_start();
    match command.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => command.split([' ', '\t']).next().unwrap_or_default(),
    }
}

/// Whether two paths name the same exe as Windows compares them: case and
/// the separator spelling do not matter.
#[cfg(windows)]
fn same_exe(a: &Path, b: &Path) -> bool {
    fn folded(path: &Path) -> String {
        let text = path.to_string_lossy();
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        text.replace('/', "\\").to_lowercase()
    }
    folded(a) == folded(b)
}

/// What the activator reads from a caller's token.
#[cfg(windows)]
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
#[cfg(windows)]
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
#[cfg(windows)]
#[must_use]
pub fn may_register(own_integrity_rid: u32) -> bool {
    own_integrity_rid >= MEDIUM_INTEGRITY_RID
}
