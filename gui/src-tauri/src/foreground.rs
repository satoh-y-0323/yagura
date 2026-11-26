//! Bringing the main window to the front, for a later start of the same
//! instance and for the macOS reopen.

use tauri::{AppHandle, Manager};

use crate::attention::MAIN_WINDOW_LABEL;

/// Restores the main window if it is minimized, shows it and brings it to the
/// front. Failures are logged and the remaining steps still run.
///
/// Call it on the main thread, where the window calls run in order before the
/// window is brought to the front.
pub fn bring_main_forward(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        eprintln!("no main window to bring forward");
        return;
    };
    // Restoring a window that is not minimized would also undo a maximized
    // size, so an unknown state leaves the size alone.
    match window.is_minimized() {
        Ok(true) => {
            if let Err(error) = window.unminimize() {
                eprintln!("failed to restore the main window: {error}");
            }
        }
        Ok(false) => {}
        Err(error) => eprintln!("failed to read whether the main window is minimized: {error}"),
    }
    if let Err(error) = window.show() {
        eprintln!("failed to show the main window: {error}");
    }

    // The windowing library's own focus call retries a refusal by injecting
    // an Alt key press into whatever application is in front.
    #[cfg(windows)]
    match window.hwnd() {
        Ok(hwnd) => {
            let _ = yagura_os::foreground::bring_to_foreground(hwnd.0 as isize);
        }
        Err(error) => eprintln!("failed to reach the main window's handle: {error}"),
    }
    #[cfg(not(windows))]
    if let Err(error) = window.set_focus() {
        eprintln!("failed to focus the main window: {error}");
    }
}
