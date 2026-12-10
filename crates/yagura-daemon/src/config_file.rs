//! Reading files the daemon takes in from disk, with a size cap.

use std::io::Read;
use std::path::Path;

/// The largest config file read, in bytes. A config file is a short table an
/// operator writes; the cap keeps a stray large file from being loaded whole
/// on every request that reads it.
pub const MAX_CONFIG_FILE_BYTES: usize = 64 * 1024;

/// Why [`read_config_file`] returned no bytes.
#[derive(Debug)]
pub(crate) enum ConfigFileError {
    /// The file exists but could not be read.
    Io(std::io::Error),
    /// The file is larger than the cap it was read with.
    TooLarge,
}

/// Reads `path` whole, or `None` when it does not exist, with the cap
/// [`MAX_CONFIG_FILE_BYTES`].
pub(crate) fn read_config_file(path: &Path) -> Result<Option<Vec<u8>>, ConfigFileError> {
    read_config_file_up_to(path, MAX_CONFIG_FILE_BYTES)
}

/// The text of the regular file at `path`, read whole.
pub(crate) fn read_regular_text(path: &Path) -> std::io::Result<String> {
    let mut text = String::new();
    yagura_os::open_regular_file(path)?.read_to_string(&mut text)?;
    Ok(text)
}

/// The bytes of the regular file at `path`, read whole.
pub(crate) fn read_regular_bytes(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    yagura_os::open_regular_file(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// [`read_config_file`] with the cap `max_bytes`. Reads at most one byte past
/// the cap, so an oversized file is rejected without being loaded.
pub(crate) fn read_config_file_up_to(
    path: &Path,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, ConfigFileError> {
    read_opened_up_to(yagura_os::open_regular_file(path), max_bytes)
}

fn read_opened_up_to(
    opened: std::io::Result<std::fs::File>,
    max_bytes: usize,
) -> Result<Option<Vec<u8>>, ConfigFileError> {
    let file = match opened {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(ConfigFileError::Io(err)),
    };
    let mut bytes = Vec::new();
    file.take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(ConfigFileError::Io)?;
    if bytes.len() > max_bytes {
        return Err(ConfigFileError::TooLarge);
    }
    Ok(Some(bytes))
}

/// The bytes of the file `name` that lies in the credentials folder `dir`
/// itself, read up to `max_bytes`; `None` when it is absent, a link (a link
/// could name another folder's file, so it is refused when opened, not
/// followed), not a plain file, or larger than `max_bytes`.
pub(crate) fn read_folder_own_file(dir: &Path, name: &str, max_bytes: usize) -> Option<Vec<u8>> {
    let opened = yagura_os::open_regular_file_no_follow(&dir.join(name));
    read_opened_up_to(opened, max_bytes).ok()?
}
