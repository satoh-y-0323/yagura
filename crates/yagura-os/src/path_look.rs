//! What stands at a path, told without opening it and without reaching over a
//! network to find out.
//!
//! [`LocalPlaces`] is read first: it says from what this host already knows
//! (its mount table, its drives) whether looking at a path stays on this
//! computer. Only then does [`look_at`] look, and it stops at the first link,
//! so a caller judges where the link leads before anything follows it.

use std::path::Path;

/// What stands at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// A regular file, with no link on the way to it.
    File,
    /// A folder, with no link on the way to it.
    Folder,
    /// Something else: a device, a pipe, a socket.
    Other,
    /// Nothing.
    Missing,
    /// The first link on the way: where it is, and where it leads as it is
    /// written there.
    Link {
        /// The link's own path.
        at: String,
        /// What the link holds, relative to the link's folder or absolute.
        target: String,
    },
    /// It could not be told.
    Failed,
}

/// The file systems that keep their files on the computer that mounts them.
/// Any other is taken for one that may reach over a network.
const LOCAL_FILE_SYSTEMS: &[&str] = &[
    "apfs", "bcachefs", "btrfs", "ecryptfs", "erofs", "exfat", "ext2", "ext3", "ext4", "f2fs",
    "fuseblk", "hfs", "hfsplus", "iso9660", "jfs", "msdos", "nilfs2", "ntfs", "ntfs3", "overlay",
    "ramfs", "reiserfs", "rootfs", "squashfs", "tmpfs", "udf", "ufs", "vfat", "xfs", "zfs",
];

/// A mount table: where each file system is, and whether its files are on
/// this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountTable {
    /// Each mount point with whether it is local, in the table's order: a
    /// later mount covers an earlier one at the same place.
    mounts: Vec<(String, bool)>,
    /// Whether a mount point is also met by a path written in another case.
    ignores_case: bool,
}

impl MountTable {
    /// The table of `mounts` of a Mac, each a mount point with whether it is
    /// local. Its volumes take two names that differ in case alone for one
    /// unless they were made not to, so a path is held against every mount
    /// point it may mean.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn of_mac(mounts: Vec<(String, bool)>) -> Self {
        Self {
            mounts,
            ignores_case: true,
        }
    }

    /// Reads `mountinfo`, as Linux prints it at `/proc/self/mountinfo`. `None`
    /// when a line of it does not read or it has no root, so that nothing is
    /// taken for local by what is missing.
    ///
    /// A drive of Windows that a WSL distribution has mounted is local when
    /// Windows says that it is. Only a process on Windows can ask, so read
    /// anywhere else such a drive is not taken for local.
    ///
    /// Blocking: call it from a thread that may wait on a disk.
    #[must_use]
    pub fn parse(mountinfo: &str) -> Option<Self> {
        Self::parse_with(mountinfo, is_local_host_drive)
    }

    fn parse_with(mountinfo: &str, is_local_drive: impl Fn(char) -> bool) -> Option<Self> {
        let mounts = mountinfo
            .lines()
            .map(|line| {
                let (place, kind) = line.split_once(" - ")?;
                let point = unescaped(place.split(' ').nth(4)?)?;
                let mut kind = kind.split(' ');
                let (file_system, _source) = (kind.next()?, kind.next()?);
                let options = kind.next().unwrap_or_default();
                let local = match host_drive(file_system, options) {
                    Some(drive) => is_local_drive(drive),
                    None => LOCAL_FILE_SYSTEMS.contains(&file_system),
                };
                Some((point, local))
            })
            .collect::<Option<Vec<_>>>()?;
        mounts
            .iter()
            .any(|(point, _)| point == "/")
            .then_some(Self {
                mounts,
                ignores_case: false,
            })
    }

    /// Whether every folder on the way to `path`, an absolute one from `/`
    /// with no `.` or `..` part, and `path` itself are on a local file system.
    #[must_use]
    pub fn holds(&self, path: &str) -> bool {
        path.starts_with('/')
            && self
                .mounts
                .iter()
                .enumerate()
                .filter(|(at, (point, _))| {
                    !self.mounts[at + 1..]
                        .iter()
                        .any(|(later, _)| later == point)
                })
                .filter(|(_, (point, _))| {
                    is_under(path, point)
                        || (self.ignores_case
                            && is_under(&path.to_lowercase(), &point.to_lowercase()))
                })
                .all(|(_, (_, local))| *local)
    }
}

/// Whether the POSIX path `path` is `folder` or under it.
fn is_under(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder.trim_end_matches('/'))
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The drive of Windows that a `file_system` mounted with `options` is, as WSL
/// mounts one: by itself as `path=C:\`, by hand also as `path=Z:`.
fn host_drive(file_system: &str, options: &str) -> Option<char> {
    let mut options = options.split([',', ';']);
    if file_system != "9p" || !options.clone().any(|option| option == "aname=drvfs") {
        return None;
    }
    let path = options.find_map(|option| option.strip_prefix("path="))?;
    match path.as_bytes() {
        [drive, b':'] | [drive, b':', b'\\'] if drive.is_ascii_alphabetic() => {
            Some(char::from(*drive))
        }
        _ => None,
    }
}

/// Whether the drive of Windows `drive` is one of this computer.
fn is_local_host_drive(drive: char) -> bool {
    #[cfg(windows)]
    {
        crate::platform_windows::is_on_local_drive(&format!("{drive}:\\"))
    }
    #[cfg(not(windows))]
    {
        let _ = drive;
        false
    }
}

/// A field of the mount table, whose space, tab, newline and backslash are
/// written as three octal digits after a backslash.
fn unescaped(field: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(field.len());
    let mut rest = field.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        if *first == b'\\' {
            let digits = std::str::from_utf8(after.get(..3)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 8).ok()?);
            rest = &after[3..];
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    String::from_utf8(bytes).ok()
}

/// What this host knows of where its own files are, without asking any of them.
#[derive(Debug)]
pub struct LocalPlaces {
    #[cfg(not(windows))]
    mounts: Option<MountTable>,
}

impl LocalPlaces {
    /// Reads the mount table. A table that cannot be read holds no path. On
    /// Windows each drive is asked about as a path on it is.
    #[must_use]
    pub fn read() -> Self {
        Self {
            #[cfg(not(windows))]
            mounts: crate::platform_unix::mount_table(),
        }
    }

    /// Whether looking at `path`, an absolute one in this host's form with no
    /// `.` or `..` part, stays on this computer.
    #[must_use]
    pub fn holds(&self, path: &str) -> bool {
        #[cfg(windows)]
        {
            crate::platform_windows::is_on_local_drive(path)
        }
        #[cfg(not(windows))]
        {
            self.mounts
                .as_ref()
                .is_some_and(|mounts| mounts.holds(path))
        }
    }
}

/// `path` by the one spelling its folders list it under, where this host has a
/// second, short one for a long name (Windows); `path` itself everywhere else,
/// and when that cannot be told.
///
/// Every folder on the way is asked, so `path` is one [`LocalPlaces`] holds and
/// [`look_at`] has found no link in. Blocking, as that is.
#[must_use]
pub fn spelled_out(path: String) -> String {
    #[cfg(windows)]
    {
        crate::platform_windows::long_path(&path).unwrap_or(path)
    }
    #[cfg(not(windows))]
    {
        path
    }
}

/// Looks at `path`, an absolute one in this host's form, part by part from its
/// root, and stops at the first link. Nothing is opened for reading.
///
/// Blocking: call it from a thread that may wait on a disk.
#[must_use]
pub fn look_at(path: &str) -> Look {
    let mut parts: Vec<&Path> = Path::new(path).ancestors().collect();
    parts.reverse();
    let mut last = Look::Missing;
    for part in parts {
        let metadata = match std::fs::symlink_metadata(part) {
            Ok(metadata) => metadata,
            Err(error) => {
                return match error.kind() {
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => {
                        Look::Missing
                    }
                    _ => Look::Failed,
                };
            }
        };
        let kind = metadata.file_type();
        if kind.is_symlink() {
            let target = std::fs::read_link(part).ok();
            let named = part.to_str().zip(target.as_deref().and_then(Path::to_str));
            return named.map_or(Look::Failed, |(at, target)| Look::Link {
                at: at.to_owned(),
                target: target.to_owned(),
            });
        }
        last = if kind.is_file() {
            Look::File
        } else if kind.is_dir() {
            Look::Folder
        } else {
            Look::Other
        };
    }
    last
}

#[cfg(test)]
mod tests {
    use super::MountTable;

    /// The mounts of a WSL distribution, with what a user added to it.
    const TABLE: &str = "\
85 69 8:48 / / rw,relatime - ext4 /dev/sdd rw,discard
145 85 0:75 / /tmp rw,nosuid - tmpfs tmpfs rw
136 85 0:71 / /mnt/c rw,noatime shared:1 - 9p C:\\134 rw,aname=drvfs;path=C:\\;uid=1000;symlinkroot=/mnt/,cache=0x5
137 85 0:72 / /mnt/z rw,noatime - 9p Z: rw,aname=drvfs;path=Z:;uid=1000;symlinkroot=/mnt/,cache=0x5
138 85 0:73 / /mnt/y rw,noatime - 9p Y:\\134 rw,aname=drvfs;path=Y:\\;uid=1000;symlinkroot=/mnt/,cache=0x5
139 85 0:74 / /mnt/d rw,noatime - 9p D: rw,aname=drvfs;path=D:;uid=1000;symlinkroot=/mnt/,cache=0x5
140 85 0:76 / /mnt/share rw,noatime - 9p share rw,aname=drvfs;path=UNC\\server\\share;uid=1000,cache=0x5
150 85 0:80 / /srv/a\\040share rw - nfs4 server:/export rw
151 85 0:81 / /home/someone/far rw - fuse.sshfs someone@server: rw
152 151 8:49 / /home/someone/far/near rw - ext4 /dev/sde rw
153 85 0:82 / /auto rw - autofs systemd-1 rw
154 153 8:50 / /auto rw - ext4 /dev/sdf rw
155 85 8:51 / /late rw - ext4 /dev/sdg rw
156 155 0:83 / /late rw - cifs //server/share rw
";

    #[test]
    fn only_a_path_whose_every_folder_is_on_this_computer_is_held() {
        let table = MountTable::parse_with(TABLE, |drive| "CD".contains(drive)).unwrap();
        for (path, held) in [
            ("/home/someone/.claude/projects/p/s.jsonl", true),
            ("/tmp/s.jsonl", true),
            ("/mnt/c/Users/someone/s.jsonl", true),
            ("/auto/s.jsonl", true),
            // The name of a mount point is no more than a beginning of these.
            ("/home/someone/farther/s.jsonl", true),
            ("/srv/a", true),
            ("/mnt/d/s.jsonl", true),
            // The drive is one of a network, however it was mounted.
            ("/mnt/z/s.jsonl", false),
            ("/mnt/y/s.jsonl", false),
            ("/mnt/share/s.jsonl", false),
            ("/srv/a share", false),
            ("/srv/a share/s.jsonl", false),
            ("/home/someone/far/s.jsonl", false),
            // Local itself, but the way to it is not.
            ("/home/someone/far/near/s.jsonl", false),
            ("/late/s.jsonl", false),
            ("relative/s.jsonl", false),
        ] {
            assert_eq!(table.holds(path), held, "{path}");
        }
    }

    #[test]
    fn on_a_mac_a_mount_point_is_met_in_any_case() {
        let mounts = [("/", true), ("/Volumes/Far", false)];
        let mounts = mounts.map(|(point, local)| (point.to_owned(), local));
        let table = MountTable::of_mac(mounts.to_vec());
        for (path, held) in [
            ("/Users/someone/s.jsonl", true),
            ("/Volumes/Farther/s.jsonl", true),
            ("/Volumes/Far/s.jsonl", false),
            ("/volumes/far/s.jsonl", false),
        ] {
            assert_eq!(table.holds(path), held, "{path}");
        }
    }

    #[test]
    fn a_table_that_does_not_read_in_full_is_no_table() {
        for broken in [
            "",
            "145 85 0:75 / /tmp rw - tmpfs tmpfs rw",
            "85 69 8:48 / / rw - ext4 /dev/sdd rw\nnonsense",
            "85 69 8:48 / / rw - ext4 /dev/sdd rw\n1 85 0:1 / /a\\9 rw - ext4 /dev/sde rw",
        ] {
            assert_eq!(MountTable::parse(broken), None, "{broken:?}");
        }
    }
}
