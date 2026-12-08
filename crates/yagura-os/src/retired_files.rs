//! Names for files moved aside while a process still runs them
//! (`<name>.old-<n>`), moving a file aside and back, and the sweep that
//! removes the ones nothing runs any more.
//!
//! Where a running executable can be replaced in place nothing is ever moved
//! aside; the sweep then only removes what an earlier version left behind. It
//! is the same on every platform, so a caller never branches on one.

use std::io;
use std::path::{Path, PathBuf};

/// What follows a file's name in the name of its moved-aside copy.
const RETIRED_INFIX: &str = ".old-";

/// The name `path` is moved aside under: its own name followed by `.old-<n>`
/// in the same directory, with the smallest `n` that no entry there uses yet.
///
/// Nothing is created; two calls with nothing made in between give the same
/// name.
#[must_use]
pub fn retired_path(path: &Path) -> PathBuf {
    let mut number: u64 = 1;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(format!("{RETIRED_INFIX}{number}"));
        let candidate = PathBuf::from(name);
        // A dangling link still occupies the name, so the entry itself is asked.
        if std::fs::symlink_metadata(&candidate).is_err() {
            return candidate;
        }
        number = number.saturating_add(1);
    }
}

/// Removes, in `dir`, every `<name>.old-<n>` (`n` a number) of the given
/// `names`. The files themselves, other names' leftovers and anything else
/// stay, and nothing is created.
///
/// A file that cannot be removed is left: the next sweep tries again. A name
/// of a file that other names remain for is removed even while a process runs
/// the file; only the last name of a running file stays. A `dir` that does
/// not exist has nothing to sweep.
///
/// # Errors
///
/// Returns the error of reading `dir` when it exists but cannot be read.
pub fn remove_retired(dir: &Path, names: &[&str]) -> io::Result<()> {
    for path in list_retired(dir, names)? {
        if let Err(error) = std::fs::remove_file(&path) {
            tracing::debug!(%error, file = %path.display(), "a retired file is still held");
        }
    }
    Ok(())
}

/// The `<name>.old-<n>` entries of the given `names` in `dir`, whatever holds
/// them. A `dir` that does not exist has none.
///
/// # Errors
///
/// Returns the error of reading `dir` when it exists but cannot be read.
pub fn list_retired(dir: &Path, names: &[&str]) -> io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(entries
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|file_name| names.iter().any(|name| is_retired_of(file_name, name)))
        })
        .map(|entry| entry.path())
        .collect())
}

/// Whether `file_name` is `<name>.old-<n>` (`n` a number).
#[must_use]
pub fn is_retired_of(file_name: &str, name: &str) -> bool {
    file_name
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix(RETIRED_INFIX))
        .is_some_and(|number| {
            !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// Why a name could not be moved aside and given a new file.
#[derive(Debug, thiserror::Error)]
pub enum PlaceError {
    /// The name could not be moved aside (or is not a file); it is untouched.
    #[error("cannot move the file aside: {0}")]
    NotMovedAside(#[source] io::Error),
    /// Giving the name a new file failed and the file is back under its name.
    #[error("cannot place a new file, the old one is back: {0}")]
    Restored(#[source] io::Error),
    /// Giving the name a new file failed and the file could not be put back:
    /// it is still at `retired`.
    #[error("cannot place a new file ({place}) and cannot put the old one back from {}: {restore}", retired.display())]
    NotRestored {
        /// Where the file was moved aside to, and still is.
        retired: PathBuf,
        /// Why giving the name a new file failed.
        place: io::Error,
        /// Why putting it back failed.
        restore: io::Error,
    },
}

/// Moves the file at `path` to its [`retired_path`] and returns that name, or
/// `None` when nothing is at `path`.
///
/// # Errors
///
/// Returns an error when the entry at `path` cannot be read, is not a regular
/// file (anything else at the name is no copy of a shipped file), or cannot be
/// renamed.
pub fn move_aside(path: &Path) -> io::Result<Option<PathBuf>> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(io::Error::other("not a regular file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let retired = retired_path(path);
    std::fs::rename(path, &retired)?;
    Ok(Some(retired))
}

/// Puts a file moved aside back under its name.
///
/// # Errors
///
/// Returns the error of the rename.
pub fn move_back(retired: &Path, path: &Path) -> io::Result<()> {
    std::fs::rename(retired, path)
}

/// Moves the file at `path` aside, then gives the name a new file by calling
/// `place` with the name the old one was moved to. When `place` fails, whatever
/// it left under the name is removed and the old file is put back. Returns the
/// name the old file was moved to, or `None` (and `place` is not called) when
/// nothing was at `path`.
///
/// # Errors
///
/// Returns [`PlaceError`]: the file could not be moved aside, `place` failed
/// and the file is back, or `place` failed and the file could not be put back.
pub fn move_aside_and_place(
    path: &Path,
    place: impl FnOnce(&Path) -> io::Result<()>,
) -> Result<Option<PathBuf>, PlaceError> {
    let Some(retired) = move_aside(path).map_err(PlaceError::NotMovedAside)? else {
        return Ok(None);
    };
    let Err(place_error) = place(&retired) else {
        return Ok(Some(retired));
    };
    // A half-written file may stand under the name; it is not the old one.
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(removal) if removal.kind() == io::ErrorKind::NotFound => {}
        Err(removal) => {
            tracing::warn!(%removal, path = %path.display(), "cannot remove a half-placed file");
        }
    }
    match move_back(&retired, path) {
        Ok(()) => Err(PlaceError::Restored(place_error)),
        Err(restore) => Err(PlaceError::NotRestored {
            retired,
            place: place_error,
            restore,
        }),
    }
}
