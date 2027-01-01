//! Whether a drive is of this computer, told without reaching the computer a
//! network drive is on.

use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLongPathNameW, QueryDosDeviceW};
use windows::core::PCWSTR;

use crate::path_look::{Look, look_at};

/// `DRIVE_REMOVABLE`, `DRIVE_FIXED`, `DRIVE_CDROM` and `DRIVE_RAMDISK`: what
/// `GetDriveTypeW` answers for a drive of this computer.
const LOCAL_DRIVE_TYPES: [u32; 4] = [2, 3, 5, 6];

/// The devices of a local volume, each followed by a number: a disk's
/// partition, an optical drive and a floppy drive. Any other may reach another
/// computer, a file system a program serves included, and is refused.
const LOCAL_DEVICES: [&str; 3] = [
    r"\device\harddiskvolume",
    r"\device\cdrom",
    r"\device\floppy",
];

/// How many drives made of a folder of another drive (`subst`) are followed.
const MAX_SUBSTITUTIONS: usize = 4;

/// In front of a path that Windows takes as it is written.
const VERBATIM: &str = r"\\?\";

/// Whether `path`, one from a drive (`C:\` or `\\?\C:\`), is on a drive of
/// this computer: neither a network drive nor one made of a network folder. A
/// drive that cannot be told is not.
///
/// What the drive stands for is read from this computer's own table first, and
/// only a local volume is asked for its type, since asking a drive of another
/// computer may wait for that computer.
///
/// A drive made of a folder (`subst`) is as local as that folder: its own
/// drive has to be local, and no link may be in it, since the folder is the
/// drive's root and a link there would be followed by every look at the drive.
#[must_use]
pub fn is_on_local_drive(path: &str) -> bool {
    let mut path = path.strip_prefix(r"\\?\").unwrap_or(path).to_owned();
    let mut folders = Vec::new();
    for _ in 0..=MAX_SUBSTITUTIONS {
        let [drive, b':', ..] = path.as_bytes() else {
            return false;
        };
        let drive = char::from(*drive);
        if !drive.is_ascii_alphabetic() {
            return false;
        }
        let Some(device) = device_of(drive) else {
            return false;
        };
        match device.strip_prefix(r"\??\") {
            // `UNC\server\share` is no drive, so the next turn refuses it.
            Some(folder) => {
                path = folder.to_owned();
                folders.push(path.clone());
            }
            None => {
                return is_local_volume(&device)
                    && LOCAL_DRIVE_TYPES.contains(&drive_type(drive))
                    // The one on the volume itself first: each is a folder of
                    // the drive the one after it makes.
                    && folders
                        .iter()
                        .rev()
                        .all(|folder| look_at(folder) == Look::Folder);
            }
        }
    }
    false
}

/// Whether `device`, what a drive stands for, is a volume of this computer.
fn is_local_volume(device: &str) -> bool {
    let device = device.to_ascii_lowercase();
    LOCAL_DEVICES.iter().any(|local| {
        device
            .strip_prefix(local)
            .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
    })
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

/// `path`, which stands on a local drive, with each name that Windows made up
/// for programs of old (`RUNNER~1`) written out. `None` when nothing is there.
/// `path` is absolute, with `\` between its names.
pub(crate) fn long_path(path: &str) -> Option<String> {
    // Only with this prefix is a path of more than 260 characters taken.
    let plain = path.strip_prefix(VERBATIM).unwrap_or(path);
    let asked = wide(&format!("{VERBATIM}{plain}"));
    let long = long_name(&asked)?;
    if plain.len() < path.len() {
        return Some(long);
    }
    long.strip_prefix(VERBATIM).map(str::to_owned)
}

/// What Windows answers as the long name of `path`, which ends with a NUL.
fn long_name(path: &[u16]) -> Option<String> {
    let path = PCWSTR(path.as_ptr());
    // SAFETY: the caller's `path` is a NUL-terminated UTF-16 buffer that outlives both
    // calls; without a buffer this one only tells the length with the NUL.
    let room = unsafe { GetLongPathNameW(path, None) };
    let mut long = vec![0u16; usize::try_from(room).ok()?];
    // SAFETY: as above, and `long` is passed with its own length.
    let written = unsafe { GetLongPathNameW(path, Some(&mut long)) };
    let written = usize::try_from(written).ok()?;
    // As long as the buffer or longer, it did not fit: a name changed meanwhile.
    if written == 0 || written >= long.len() {
        return None;
    }
    String::from_utf16(&long[..written]).ok()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::is_local_volume;

    #[test]
    fn only_a_volume_of_this_computer_is_asked_for_its_type() {
        for (device, local) in [
            (r"\Device\HarddiskVolume3", true),
            (r"\Device\CdRom0", true),
            (r"\Device\HarddiskVolume", false),
            (r"\Device\HarddiskVolume3\folder", false),
            (
                r"\Device\LanmanRedirector\;Z:0000000000012345\server\share",
                false,
            ),
            (r"\Device\Mup\;WebDavRedirector\;Z:0\server\share", false),
            (r"\Device\WinDfs\Z:0000000000012345", false),
            (
                r"\Device\Volume{d8b2a1c0-0000-0000-0000-000000000000}",
                false,
            ),
            ("", false),
        ] {
            assert_eq!(is_local_volume(device), local, "{device}");
        }
    }
}
