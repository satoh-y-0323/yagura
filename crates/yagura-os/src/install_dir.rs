//! What an installer step needs to stop the app's processes and to write into
//! the install directory: the names the installer ships, the mode a step runs
//! in, and, on Windows, the operations that choose and end the processes that
//! stand in the way, cut off the names an outside process could start a file
//! from, and list the names a file has. Nothing here opens the daemons' pipes
//! to ask who serves them; the pipes are only listed by name
//! (`daemon_endpoint_pipes`).
//!
//! A process is chosen before the names of its image change and ended after
//! them: [`HeldImages`] holds the choice across a rename, and
//! [`cut_off_links`] takes it by value so a name cannot be cut off before the
//! processes are chosen.
//!
//! The operations are Windows-only because only there is a file in use
//! locked against being written; where one returns a `Result` it is
//! [`OsError::Unsupported`] elsewhere, so a caller fails closed.

use std::path::PathBuf;

/// Whether another distribution may ship a file of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sharing {
    /// Only the app ships a file of this name: finding one in a directory
    /// shows the directory is the app's.
    AppOnly,
    /// Other distributions ship a file of this name too, so it says nothing
    /// about whose directory it is in, and is ended, moved or removed only in
    /// a directory the app's own files show to be the app's.
    Shared,
}

/// A file the installer writes into the install directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShippedFile {
    /// The file's name.
    pub name: &'static str,
    /// Whether another distribution may ship a file of the same name.
    pub sharing: Sharing,
}

/// The shipped names a step addresses one by one. Each is written here once;
/// [`SHIPPED_FILES`] and the steps use these.
pub const GUI_EXE_NAME: &str = "yagura-gui.exe";
/// The daemon's file name in the install directory.
pub const DAEMON_EXE_NAME: &str = "yagura-daemon.exe";
/// The windows' holder process's file name.
pub const HOLDER_EXE_NAME: &str = "yagura-holder.exe";
/// The MCP relay's file name, the one an external CLI starts by name.
pub const RELAY_EXE_NAME: &str = "yagura-mcp.exe";
/// The console host the app bundles.
pub const OPEN_CONSOLE_EXE_NAME: &str = crate::bundled_conpty_pins::OPEN_CONSOLE_EXE_NAME;
/// The ConPTY library the app bundles.
pub const CONPTY_DLL_NAME: &str = crate::bundled_conpty_pins::CONPTY_DLL_NAME;

/// The files the installer writes into the install directory: the app's own
/// binary, each sidecar and each bundled resource. Every row says whether the
/// name is shared with other software, so a name cannot be added without
/// choosing.
pub const SHIPPED_FILES: &[ShippedFile] = &[
    ShippedFile {
        name: GUI_EXE_NAME,
        sharing: Sharing::AppOnly,
    },
    ShippedFile {
        name: DAEMON_EXE_NAME,
        sharing: Sharing::AppOnly,
    },
    ShippedFile {
        name: HOLDER_EXE_NAME,
        sharing: Sharing::AppOnly,
    },
    ShippedFile {
        name: RELAY_EXE_NAME,
        sharing: Sharing::AppOnly,
    },
    ShippedFile {
        name: OPEN_CONSOLE_EXE_NAME,
        sharing: Sharing::Shared,
    },
    ShippedFile {
        name: CONPTY_DLL_NAME,
        sharing: Sharing::Shared,
    },
];

/// Whether `file` is of the kind `wanted`; `None` wants every file.
const fn is_wanted(file: ShippedFile, wanted: Option<Sharing>) -> bool {
    matches!(
        (wanted, file.sharing),
        (None, _)
            | (Some(Sharing::AppOnly), Sharing::AppOnly)
            | (Some(Sharing::Shared), Sharing::Shared)
    )
}

/// How many [`SHIPPED_FILES`] are of the kind `wanted`.
const fn count_of(wanted: Option<Sharing>) -> usize {
    let mut count = 0;
    let mut index = 0;
    while index < SHIPPED_FILES.len() {
        if is_wanted(SHIPPED_FILES[index], wanted) {
            count += 1;
        }
        index += 1;
    }
    count
}

/// The names of the [`SHIPPED_FILES`] of the kind `wanted`, in order, derived
/// at compile time so that no name is written twice.
const fn names_of<const N: usize>(wanted: Option<Sharing>) -> [&'static str; N] {
    let mut names = [""; N];
    let mut taken = 0;
    let mut index = 0;
    while index < SHIPPED_FILES.len() {
        if is_wanted(SHIPPED_FILES[index], wanted) {
            names[taken] = SHIPPED_FILES[index].name;
            taken += 1;
        }
        index += 1;
    }
    names
}

const ALL_NAMES: [&str; count_of(None)] = names_of(None);
const APP_ONLY_NAMES: [&str; count_of(Some(Sharing::AppOnly))] = names_of(Some(Sharing::AppOnly));

/// The names of every file the installer writes into the install directory. A
/// process is chosen as one the installer must end by running one of these.
pub const SHIPPED_FILE_NAMES: &[&str] = &ALL_NAMES;

/// The names of [`SHIPPED_FILE_NAMES`] that only the app uses: a directory
/// holding one of them is the app's.
pub const APP_ONLY_FILE_NAMES: &[&str] = &APP_ONLY_NAMES;

/// What [`cut_off_links`] did with the names of a file.
#[derive(Debug, Default)]
pub struct CutOff {
    /// The names that now hold a copy nobody runs.
    pub cut: Vec<PathBuf>,
    /// The names that could not be cut off, with why.
    pub uncut: Vec<Uncut>,
}

/// A name [`cut_off_links`] could not cut off.
#[derive(Debug)]
pub struct Uncut {
    /// The name, or the file itself when its names could not be listed.
    pub path: PathBuf,
    /// Why it was left.
    pub reason: UncutReason,
}

/// Why a name was left as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UncutReason {
    /// The names of the file could not be listed.
    NotListed,
    /// The directory of the name could not be opened, so it cannot be told
    /// whether it is the one to keep.
    ParentNotOpened,
    /// The name could not be moved aside.
    NotMovedAside,
    /// A copy could not be placed and the file is back under its name.
    NotPlacedRestored,
    /// A copy could not be placed and the file could not be put back.
    NotPlacedNotRestored,
}

/// The environment variable the installer puts its mark in, so that the
/// uninstaller it starts can tell it is part of an update:
/// `<pid>.<creation ticks>` of the installer process, the ticks being the
/// raw 100 ns count the process's creation time is read as.
pub const INSTALLER_MARK_ENV: &str = "YAGURA_INSTALLER";

/// The environment variable the installer puts the folder of its materials in
/// (its `$PLUGINSDIR`), so that the uninstaller it starts reads them from there.
pub const INSTALLER_MATERIALS_ENV: &str = "YAGURA_INSTALLER_PLUGINSDIR";

/// Every variable the installer puts in its own environment. Only the
/// uninstaller the installer starts reads them, so a window's child never gets
/// one.
pub const INSTALLER_ENV_VARS: &[&str] = &[INSTALLER_MARK_ENV, INSTALLER_MATERIALS_ENV];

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
/// cut short). In order:
///
/// 1. No mark, or a broken one: [`InstallerMode::Uninstall`].
/// 2. The marked process is in the chain: [`InstallerMode::Update`].
/// 3. The chain was not read to its end and no process of it holds the marked
///    id: [`InstallerMode::Update`], the side that removes nothing, since the
///    marked process may be in the part that was not read.
/// 4. Otherwise [`InstallerMode::Uninstall`]. A process of the chain that holds
///    the marked id under another start is another process that took the id,
///    and an id names one live process, so the marked process is gone however
///    far the chain was read.
#[must_use]
pub fn installer_mode_for_chain(
    mark: Option<&str>,
    chain: &[(u32, u64)],
    complete: bool,
) -> InstallerMode {
    let Some(marked) = mark.and_then(parse_mark) else {
        return InstallerMode::Uninstall;
    };
    if chain.contains(&marked) {
        return InstallerMode::Update;
    }
    if !complete && chain.iter().all(|&(id, _)| id != marked.0) {
        return InstallerMode::Update;
    }
    InstallerMode::Uninstall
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
    ChosenProcess, HeldImages, Renamed, can_delete, can_write, cut_off_links,
    daemon_endpoint_pipes, end_image_processes, file_names, installer_mode_here, same_file,
    select_image_processes, shut_down_gui_images,
};

#[cfg(not(windows))]
pub use unsupported::{
    ChosenProcess, HeldImages, Renamed, cut_off_links, daemon_endpoint_pipes, end_image_processes,
    file_names, select_image_processes, shut_down_gui_images,
};

/// The operations that return a `Result`, where no file in use is locked.
#[cfg(not(windows))]
mod unsupported {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::CutOff;
    use crate::{OsError, TreeEndRest};

    const FEATURE: &str = "install directory processes";

    /// A process chosen by its image. None is ever chosen on this platform.
    #[derive(Debug)]
    pub struct ChosenProcess(u32);

    impl ChosenProcess {
        /// The process id.
        #[must_use]
        pub fn pid(&self) -> u32 {
            self.0
        }
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn select_image_processes(_images: &[PathBuf]) -> Result<Vec<ChosenProcess>, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// The processes chosen by one file's image. Nothing is chosen on this
    /// platform.
    #[derive(Debug)]
    pub struct HeldImages {
        file: PathBuf,
    }

    impl HeldImages {
        /// Not supported on this platform.
        ///
        /// # Errors
        ///
        /// Always returns [`OsError::Unsupported`].
        pub fn of(_file: &Path) -> Result<Self, OsError> {
            Err(OsError::Unsupported { feature: FEATURE })
        }

        /// Calls `rename` with the file; nothing is held.
        pub fn rename_with<R>(self, rename: impl FnOnce(&Path) -> R) -> Renamed<R> {
            Renamed {
                outcome: rename(&self.file),
            }
        }
    }

    /// What a rename returned. Nothing is held on this platform.
    #[derive(Debug)]
    #[must_use = "the held processes are ended only by `end`"]
    pub struct Renamed<R> {
        outcome: R,
    }

    impl<R> Renamed<R> {
        /// What the rename returned.
        #[must_use]
        pub fn outcome(&self) -> &R {
            &self.outcome
        }

        /// Not supported on this platform.
        ///
        /// # Errors
        ///
        /// Always returns [`OsError::Unsupported`].
        pub fn end(self, _reselect: &[PathBuf], _limit: Duration) -> Result<TreeEndRest, OsError> {
            Err(OsError::Unsupported { feature: FEATURE })
        }
    }

    /// Not supported on this platform.
    ///
    /// # Errors
    ///
    /// Always returns [`OsError::Unsupported`].
    pub fn file_names(_path: &Path) -> Result<Vec<PathBuf>, OsError> {
        Err(OsError::Unsupported { feature: FEATURE })
    }

    /// Nothing is cut off on this platform: a running file is not locked
    /// against being written, so no name needs cutting.
    pub fn cut_off_links(held: HeldImages, _keep_dir: &Path, _name: &str) -> Renamed<CutOff> {
        held.rename_with(|_| CutOff::default())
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
}
