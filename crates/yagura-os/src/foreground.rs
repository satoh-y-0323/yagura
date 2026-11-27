//! Bringing a window to the front on Windows without synthesizing input, and
//! whether a window is in front.
//!
//! The windowing library's own focus call retries a refused
//! `SetForegroundWindow` by injecting an Alt key press, which reaches whatever
//! application is in front. These functions never inject input: a refusal ends
//! in a flashing taskbar button instead. Restoring a minimized window and
//! showing it stay with the caller's windowing library.

use crate::OsError;
use crate::platform_windows::win32_error_to_io;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx,
    GA_ROOTOWNER, GetAncestor, GetForegroundWindow, SetForegroundWindow,
};

/// How [`bring_to_foreground`] ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Foreground {
    /// The window is now the foreground window.
    Raised,
    /// The system refused, so the window's taskbar button flashes until the
    /// window comes to the front.
    Flashed,
}

/// Lets the process `pid` bring a window to the front, which the system
/// otherwise grants only to the process holding the foreground right. Call it
/// from the process that holds that right (the one a user just started or
/// clicked) before handing work to `pid`.
///
/// # Errors
///
/// Returns [`OsError::Io`] when the system refuses, for instance because the
/// caller holds no foreground right or `pid` no longer exists.
pub fn allow_set_foreground(pid: u32) -> Result<(), OsError> {
    // SAFETY: the call takes a process id by value and touches no memory.
    unsafe { AllowSetForegroundWindow(pid) }.map_err(|error| OsError::Io(win32_error_to_io(&error)))
}

/// Brings the window `hwnd` to the front, or makes its taskbar button flash
/// when the system refuses. The window must already be shown and not
/// minimized.
///
/// Never fails: a refusal is the [`Foreground::Flashed`] outcome. A window that
/// is gone is reported the same way, since nothing is left to bring forward.
pub fn bring_to_foreground(hwnd: isize) -> Foreground {
    let window = HWND(hwnd);
    // SAFETY: the call takes a window handle by value; a stale or foreign
    // handle only makes it return FALSE.
    if unsafe { SetForegroundWindow(window) }.as_bool() {
        return Foreground::Raised;
    }
    let info = FLASHWINFO {
        // The struct is a few words, far below `u32::MAX`.
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 0,
        dwTimeout: 0,
    };
    // SAFETY: `info` is a valid FLASHWINFO that outlives the call. The return
    // value is the window's previous flash state, not a success flag.
    let _ = unsafe { FlashWindowEx(&info) };
    Foreground::Flashed
}

/// Whether the system's foreground window is `hwnd` or a window whose root
/// owner is `hwnd` (a dialog it opened). Keyboard focus inside the window, a
/// WebView's for one, does not matter.
///
/// No foreground window (a locked session, a switch between applications)
/// counts as not in front.
#[must_use]
pub fn is_in_front(hwnd: isize) -> bool {
    // SAFETY: the call takes no arguments and touches no memory.
    let front = unsafe { GetForegroundWindow() };
    if front.0 == 0 || hwnd == 0 {
        return false;
    }
    if front.0 == hwnd {
        return true;
    }
    // SAFETY: the call takes a window handle by value; a window gone in the
    // meantime only makes it return a null handle.
    unsafe { GetAncestor(front, GA_ROOTOWNER) }.0 == hwnd
}
