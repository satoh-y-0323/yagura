//! Whether a drive is of this computer, told without reaching the computer a
//! network drive is on.

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, QueryDosDeviceW};
use windows::core::PCWSTR;

/// `DRIVE_REMOVABLE`, `DRIVE_FIXED`, `DRIVE_CDROM` and `DRIVE_RAMDISK`: what
/// `GetDriveTypeW` answers for a drive of this computer.
const LOCAL_DRIVE_TYPES: [u32; 4] = [2, 3, 5, 6];

/// How many drives made of a folder of another drive (`subst`) are followed.
const MAX_SUBSTITUTIONS: usize = 4;

/// Whether `path`, one from a drive (`C:\` or `\\?\C:\`), is on a drive of
/// this computer: neither a network drive nor one made of a network folder. A
/// drive that cannot be told is not.
#[must_use]
pub fn is_on_local_drive(path: &str) -> bool {
    let mut path = path.strip_prefix(r"\\?\").unwrap_or(path).to_owned();
    for _ in 0..=MAX_SUBSTITUTIONS {
        let [drive, b':', ..] = path.as_bytes() else {
            return false;
        };
        let drive = char::from(*drive);
        if !drive.is_ascii_alphabetic() || !LOCAL_DRIVE_TYPES.contains(&drive_type(drive)) {
            return false;
        }
        let Some(device) = device_of(drive) else {
            return false;
        };
        match device.strip_prefix(r"\??\") {
            // `UNC\server\share` is no drive, so the next turn refuses it.
            Some(folder) => path = folder.to_owned(),
            None => {
                let device = device.to_ascii_lowercase();
                return device.starts_with(r"\device\")
                    && !device.starts_with(r"\device\mup")
                    && !device.starts_with(r"\device\lanmanredirector");
            }
        }
    }
    false
}

fn drive_type(drive: char) -> u32 {
    let root = wide(&format!("{drive}:\\"));
    // SAFETY: `root` is a NUL-terminated UTF-16 buffer that outlives the call.
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }
}

/// What the drive stands for in the object namespace.
fn device_of(drive: char) -> Option<String> {
    let name = wide(&format!("{drive}:"));
    let mut target = [0u16; 1024];
    // SAFETY: `name` is a NUL-terminated UTF-16 buffer that outlives the call,
    // and `target` is passed with its own length.
    let written = unsafe { QueryDosDeviceW(PCWSTR(name.as_ptr()), Some(&mut target)) };
    if written == 0 {
        return None;
    }
    // The newest mapping comes first, each ended by a NUL.
    let end = target.iter().position(|unit| *unit == 0)?;
    String::from_utf16(&target[..end]).ok()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
