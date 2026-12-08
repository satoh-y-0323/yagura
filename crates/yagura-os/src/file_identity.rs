//! Telling files apart by what they are rather than by their names.

use std::path::Path;

/// What a file is on its volume, whatever it is named: two paths with the same
/// identity are one file (a hard link is another name of the same file).
///
/// Windows: the volume serial number and the file id. Unix: the device and the
/// inode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FileIdentity {
    volume: u64,
    file: u64,
}

/// The identity of the file at `path`, following links, read without asking for
/// any access to its content (a file another process holds open can still be
/// read).
///
/// Returns `None` when `path` cannot be opened or read: it is missing, or the
/// calling user may not look at it.
#[must_use]
pub fn file_identity(path: &Path) -> Option<FileIdentity> {
    #[cfg(windows)]
    {
        windows_identity(path)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::MetadataExt as _;
        let metadata = std::fs::metadata(path).ok()?;
        Some(FileIdentity {
            volume: metadata.dev(),
            file: metadata.ino(),
        })
    }
}

/// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`: asking about a
/// file must not be what makes another open of it fail.
#[cfg(windows)]
pub(crate) const SHARE_ALL: u32 = 0x7;

#[cfg(windows)]
fn windows_identity(path: &Path) -> Option<FileIdentity> {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;

    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
        GetFileInformationByHandle,
    };

    let file = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call and `info` is a live local.
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle() as isize), &mut info) }.ok()?;
    Some(FileIdentity {
        volume: u64::from(info.dwVolumeSerialNumber),
        file: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
    })
}
