//! Names for files moved aside while a process still runs them
//! (`<name>.old-<n>`), and the sweep that removes the ones nothing runs any
//! more.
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
/// A file that cannot be removed (a process still runs it) is left: the next
/// sweep tries again. A `dir` that does not exist has nothing to sweep.
///
/// # Errors
///
/// Returns the error of reading `dir` when it exists but cannot be read.
pub fn remove_unheld_retired(dir: &Path, names: &[&str]) -> io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if names.iter().any(|name| is_retired_of(file_name, name))
            && let Err(error) = std::fs::remove_file(entry.path())
        {
            tracing::debug!(%error, file = file_name, "a retired file is still held");
        }
    }
    Ok(())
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
