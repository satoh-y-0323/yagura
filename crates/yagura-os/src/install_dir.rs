//! What an installer step needs to stop the app's processes and to write into
//! the install directory: the names the installer ships, the mode a step runs
//! in, and, on Windows, the operations that choose, end and move aside the
//! processes and files that stand in the way.
//!
//! The operations are Windows-only because only there is a file in use
//! locked against being written; where one returns a `Result` it is
//! [`OsError::Unsupported`] elsewhere, so a caller fails closed.

/// The files the installer writes into the install directory, by name: the
/// app's own binary, each sidecar and each bundled resource. A process is
/// chosen as one the installer must end by running one of these.
pub const SHIPPED_FILE_NAMES: &[&str] = &[
    "yagura-gui.exe",
    "yagura-daemon.exe",
    "yagura-holder.exe",
    "yagura-mcp.exe",
    "OpenConsole.exe",
    "conpty.dll",
];

/// The environment variable the installer puts its mark in, so that the
/// uninstaller it starts can tell it is part of an update:
/// `<pid>.<creation ticks>` of the installer process, the ticks being the
/// raw 100 ns count the process's creation time is read as.
pub const INSTALLER_MARK_ENV: &str = "YAGURA_INSTALLER";

/// What an uninstaller is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallerMode {
    /// A newer version is being installed over this one.
    Update,
    /// The app is being removed.
    Uninstall,
}

/// The mode for the installer's `mark` and the creators of the process asking
/// (`chain`: each as `(id, creation ticks)`, from the process itself up).
///
/// It is [`InstallerMode::Update`] only when the mark reads as
/// `<pid>.<ticks>` and a process of the chain has both. Anything else (no
/// mark, a broken one, an id a later process took over, a process that is not
/// a creator) is [`InstallerMode::Uninstall`]: a mark that cannot be traced to
/// the installer is not trusted.
#[must_use]
pub fn installer_mode(mark: Option<&str>, chain: &[(u32, u64)]) -> InstallerMode {
    installer_mode_for_chain(mark, chain, true)
}

/// [`installer_mode`] for a chain that may not have been read to its end
/// (`complete` is false when a creator could not be opened or the walk was
/// cut short). A mark that reads fine but cannot be checked against such a
/// chain gives [`InstallerMode::Update`], the side that removes nothing;
/// a mark that is absent or broken is [`InstallerMode::Uninstall`] as before.
#[must_use]
pub fn installer_mode_for_chain(
    mark: Option<&str>,
    chain: &[(u32, u64)],
    complete: bool,
) -> InstallerMode {
    match mark.and_then(parse_mark) {
        Some(marked) if !complete || chain.contains(&marked) => InstallerMode::Update,
        _ => InstallerMode::Uninstall,
    }
}

/// `<pid>.<ticks>`, both plain decimal numbers.
fn parse_mark(mark: &str) -> Option<(u32, u64)> {
    let (pid, ticks) = mark.split_once('.')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(pid) || !digits(ticks) {
        return None;
    }
    Some((pid.parse().ok()?, ticks.parse().ok()?))
}

#[cfg(windows)]
pub use crate::platform_windows::install_dir::{
    can_delete, can_write, daemon_endpoint_pipes, end_image_processes, installer_mode_here,
    pipe_server_process_id, retire, same_file, select_image_processes, shut_down_gui_images,
    wait_image_processes_gone,
};

#[cfg(not(windows))]
pub use unsupported::{
    daemon_endpoint_pipes, end_image_processes, retire, select_image_processes,
    shut_down_gui_images, wait_image_processes_gone,
};

/// The operations that return a `Result`, where no file in use is locked.
#[cfg(not(windows))]
mod unsupported {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use crate::{OsError, TreeEndRest};

    const FEATURE: &str = "install directory processes";

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn select_image_processes(_images: &[PathBuf]) -> Result<Vec<u32>, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn retire(_path: &Path) -> Result<PathBuf, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn daemon_endpoint_pipes() -> Result<Vec<String>, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn shut_down_gui_images(_images: &[PathBuf]) -> Result<(), OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn end_image_processes(
        _images: &[PathBuf],
        _limit: Duration,
    ) -> Result<TreeEndRest, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn wait_image_processes_gone(
        _images: &[PathBuf],
        _limit: Duration,
    ) -> Result<TreeEndRest, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }
}
