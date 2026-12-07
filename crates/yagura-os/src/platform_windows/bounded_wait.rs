//! A wait on several handles that ends at a deadline, shared by the owners
//! that wait for processes to end.

use std::io;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::SystemServices::MAXIMUM_WAIT_OBJECTS;
use windows::Win32::System::Threading::{INFINITE, WaitForMultipleObjects};

/// How a bounded wait turned out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BoundedWait {
    /// At least one of the handles was signalled.
    Signalled,
    /// The deadline passed first.
    TimedOut,
}

/// How far `deadline` is, as a wait's milliseconds rounded up; `None` once
/// it has passed. No deadline, or one too far off to count, waits for ever.
fn wait_millis(deadline: Option<Instant>) -> Option<u32> {
    let Some(deadline) = deadline else {
        return Some(INFINITE);
    };
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return None;
    }
    let millis = left
        .as_nanos()
        .div_ceil(Duration::from_millis(1).as_nanos());
    Some(u32::try_from(millis).unwrap_or(INFINITE))
}

/// Waits until one of `handles` is signalled or `deadline` passes. At most
/// [`MAXIMUM_WAIT_OBJECTS`] handles can be waited on in one call: the caller
/// passes no more, and the rest take their turn.
///
/// # Safety
///
/// Every handle must stay open until the call returns.
///
/// # Errors
///
/// Returns the operating system's error when the wait fails.
pub(super) unsafe fn wait_any(
    handles: &[HANDLE],
    deadline: Option<Instant>,
) -> io::Result<BoundedWait> {
    let Some(millis) = wait_millis(deadline) else {
        return Ok(BoundedWait::TimedOut);
    };
    // SAFETY: the caller keeps each handle open for the call.
    let event = unsafe { WaitForMultipleObjects(handles, false, millis) };
    if event == WAIT_TIMEOUT {
        return Ok(BoundedWait::TimedOut);
    }
    let signalled = event.0.wrapping_sub(WAIT_OBJECT_0.0);
    if event == WAIT_FAILED || signalled as usize >= handles.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(BoundedWait::Signalled)
}

/// The most handles one [`wait_any`] takes.
pub(super) const MAX_HANDLES: usize = MAXIMUM_WAIT_OBJECTS as usize;
