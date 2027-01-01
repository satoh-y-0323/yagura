//! This host's mount table, read from what the kernel already knows: no file
//! system is asked, so one over a network is not contacted.

use crate::path_look::MountTable;

/// The mount table of this process, `None` when it cannot be read.
#[cfg(target_os = "linux")]
pub(crate) fn mount_table() -> Option<MountTable> {
    MountTable::parse(&std::fs::read_to_string("/proc/self/mountinfo").ok()?)
}

/// The mount table of this host, `None` when it cannot be read.
#[cfg(target_os = "macos")]
pub(crate) fn mount_table() -> Option<MountTable> {
    use std::ffi::CStr;

    /// Room for file systems mounted between the count and the read.
    const SPARE: usize = 16;

    // SAFETY: with no buffer the call only counts the mounted file systems.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let room = usize::try_from(count).ok()?.checked_add(SPARE)?;
    // SAFETY: `statfs` is made of integers and byte arrays, for which zero is
    // a value.
    let mut table: Vec<libc::statfs> = vec![unsafe { std::mem::zeroed() }; room];
    let bytes = libc::c_int::try_from(std::mem::size_of_val(table.as_slice())).ok()?;
    // SAFETY: the buffer holds `bytes` bytes and is written by the call alone;
    // `MNT_NOWAIT` has it answer from the kernel's own record.
    let read = unsafe { libc::getfsstat(table.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    let read = usize::try_from(read).ok()?;
    // A full buffer may have left some out.
    if read == 0 || read >= room {
        return None;
    }
    let local = u32::try_from(libc::MNT_LOCAL).ok()?;
    let mounts = table[..read]
        .iter()
        .map(|mount| {
            // SAFETY: the kernel ends the name with a NUL inside the array.
            let point = unsafe { CStr::from_ptr(mount.f_mntonname.as_ptr()) };
            Some((point.to_str().ok()?.to_owned(), mount.f_flags & local != 0))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(MountTable::of_mac(mounts))
}

/// No way to read the mount table is known here, so no path is taken for a
/// local one.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn mount_table() -> Option<MountTable> {
    None
}
