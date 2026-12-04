//! Which side of WSL a process runs on, and the side mark a window carries.
//!
//! A relay or a hook door reaches only a daemon of its own side (a named pipe
//! on Windows, a Unix socket under WSL's Linux), so it reads the side of the
//! daemon that opened its window before anything else. The mark's two
//! spellings live here, beside [`Platform`], so the daemon that sets it and the
//! relay and door that read it share one copy.

use std::ffi::OsStr;

use crate::program::{HostOs, Platform};

/// Where the Linux kernel reports its own release.
const KERNEL_RELEASE_PATH: &str = "/proc/sys/kernel/osrelease";

/// The variable WSL sets for its Linux processes.
const DISTRO_NAME_ENV: &str = "WSL_DISTRO_NAME";

/// Whether a Linux whose kernel names itself `kernel_release`, with
/// `WSL_DISTRO_NAME` set to `distro_name`, runs under WSL: either the release
/// contains `microsoft` (ignoring ASCII case) or the distro name is non-empty.
///
/// Either sign alone is enough: a false answer leaves a WSL window unable to
/// mark its side across the boundary, while a true one on another Linux only
/// adds a `WSLENV` nothing there reads.
#[must_use]
pub fn is_wsl(kernel_release: Option<&str>, distro_name: Option<&OsStr>) -> bool {
    let microsoft_kernel =
        kernel_release.is_some_and(|release| release.to_ascii_lowercase().contains("microsoft"));
    microsoft_kernel || distro_name.is_some_and(|name| !name.is_empty())
}

/// Whether this process runs on Linux under WSL, read from the kernel's
/// release and this process's `WSL_DISTRO_NAME`. Always `false` off Linux.
#[must_use]
pub fn host_is_wsl() -> bool {
    if HostOs::host() != HostOs::Linux {
        return false;
    }
    let kernel_release = std::fs::read_to_string(KERNEL_RELEASE_PATH).ok();
    let distro_name = std::env::var_os(DISTRO_NAME_ENV);
    is_wsl(kernel_release.as_deref(), distro_name.as_deref())
}

/// Which names a window's `WSLENV` carries across the WSL boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WslSide {
    /// A Windows host: a WSL child runs the daemon's own relay and doors
    /// through interop, so every window mark crosses into WSL.
    WindowsHost,
    /// Linux under WSL: a Windows program started from the window is never
    /// one of its daemon's parts, so only the side mark crosses.
    LinuxGuest,
    /// No WSL boundary: `WSLENV` is left as it is.
    None,
}

impl WslSide {
    /// The side of a daemon on `host`, which runs under WSL when `wsl` is
    /// true (only Linux can).
    #[must_use]
    pub fn of(host: HostOs, wsl: bool) -> Self {
        match host {
            HostOs::Windows => Self::WindowsHost,
            HostOs::Linux if wsl => Self::LinuxGuest,
            HostOs::Linux | HostOs::MacOs => Self::None,
        }
    }
}

/// The side mark (`YAGURA_WINDOW_HOST`) a daemon on `platform` gives its
/// windows: `windows` or `unix`.
#[must_use]
pub fn side_mark(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => "windows",
        Platform::Unix => "unix",
    }
}

/// How a window's side mark reads to a relay or a door running on `own`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowSide {
    /// No mark, or an empty one: nothing is said about the side.
    Absent,
    /// The window belongs to a daemon of the reader's own side.
    Own,
    /// The window belongs to a daemon of this other side.
    Other(Platform),
    /// The mark names neither side, so the window's daemon cannot be known.
    Unreadable,
}

impl WindowSide {
    /// Whether the window's daemon is one the reader cannot reach, or cannot
    /// be told apart from one: a relay steps down and a door stays silent.
    #[must_use]
    pub fn is_unreachable(self) -> bool {
        matches!(self, Self::Other(_) | Self::Unreadable)
    }
}

/// Reads the side mark `mark` for a reader running on `own`. Only the exact
/// spellings [`side_mark`] gives name a side.
#[must_use]
pub fn window_side(mark: Option<&OsStr>, own: Platform) -> WindowSide {
    let Some(mark) = mark.filter(|mark| !mark.is_empty()) else {
        return WindowSide::Absent;
    };
    let named = [Platform::Windows, Platform::Unix]
        .into_iter()
        .find(|platform| mark == side_mark(*platform));
    match named {
        Some(platform) if platform == own => WindowSide::Own,
        Some(platform) => WindowSide::Other(platform),
        None => WindowSide::Unreadable,
    }
}
