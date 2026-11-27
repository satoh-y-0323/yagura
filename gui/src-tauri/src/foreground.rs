//! Whether the main window is in front, and bringing it there: for a later
//! start of the same instance, the macOS reopen and a click on a desktop
//! notice.

use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_notification::ActionPerformed;

use crate::attention::{DesktopNoticeTarget, MAIN_WINDOW_LABEL};
use crate::events::{DesktopNoticeActivatedPayload, EVENT_DESKTOP_NOTICE_ACTIVATED};

/// The action the notification plugin reports for a click on a notice
/// itself; no notice carries buttons, so it is the only action handled.
const NOTICE_CLICK_ACTION: &str = "tap";

/// The longest [`ActivationToken`] taken, in bytes: well above the tokens GNOME
/// sends and below what one Wayland request carries.
pub const MAX_ACTIVATION_TOKEN_BYTES: usize = 1024;

/// The permission to bring a window to the front that a notification server
/// sends with a click, as the windowing library takes it.
///
/// It comes from another process on the session bus and is handed to GTK as a
/// C string, so it is checked here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationToken(String);

impl ActivationToken {
    /// Takes `token` unchanged, or `None` when it is empty, holds a NUL (which
    /// a C string cannot carry) or is longer than [`MAX_ACTIVATION_TOKEN_BYTES`].
    #[must_use]
    pub fn new(token: String) -> Option<Self> {
        if token.is_empty() || token.contains('\0') || token.len() > MAX_ACTIVATION_TOKEN_BYTES {
            return None;
        }
        Some(Self(token))
    }

    /// The token as the notification server sent it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether the main window is in front: the system's foreground window is the
/// main window or a window it owns, wherever inside it the keyboard focus is.
/// Every signal that depends on the front reads it here.
///
/// A state that cannot be read counts as the back, where a needless signal
/// costs less than a missed one.
#[must_use]
pub fn main_window_in_front(app: &AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW_LABEL)
        .is_some_and(|window| window_in_front(&window))
}

// The windowing library's focus flag follows the top-level window's keyboard
// focus, which the WebView takes at start-up and keeps until the next
// activation, so Windows asks the system for its foreground window instead.
#[cfg(windows)]
fn window_in_front(window: &WebviewWindow) -> bool {
    window
        .hwnd()
        .is_ok_and(|hwnd| yagura_os::foreground::is_in_front(hwnd.0 as isize))
}

#[cfg(not(windows))]
fn window_in_front(window: &WebviewWindow) -> bool {
    window.is_focused().unwrap_or(false)
}

/// Handles an action on a desktop notice: a click on the notice brings the
/// main window forward and then tells the WebView where the notice leads.
///
/// The plugin calls this on a background thread, so the work is handed to the
/// main thread, as [`bring_main_forward`] needs.
pub fn open_desktop_notice(app: &AppHandle, performed: &ActionPerformed) {
    if performed.action_id() != NOTICE_CLICK_ACTION {
        return;
    }
    let target = performed
        .notification()
        .and_then(|notice| DesktopNoticeTarget::from_extra(notice.extra()));
    let activation = performed
        .activation_token()
        .and_then(|token| ActivationToken::new(token.to_owned()));
    let main = app.clone();
    let handed = app.run_on_main_thread(move || {
        bring_main_forward(&main, activation.as_ref());
        if let Some(target) = target
            && let Err(error) = main.emit(
                EVENT_DESKTOP_NOTICE_ACTIVATED,
                DesktopNoticeActivatedPayload { target },
            )
        {
            eprintln!("failed to report the clicked desktop notice: {error}");
        }
    });
    if let Err(error) = handed {
        eprintln!("failed to hand a desktop notice click to the main thread: {error}");
    }
}

/// Restores the main window if it is minimized, shows it and brings it to the
/// front. Failures are logged and the remaining steps still run.
///
/// `activation` is the permission the user's click gave, which Linux and the
/// BSDs need to take the front from another application; Windows and macOS do
/// not use it.
///
/// Call it on the main thread, where the window calls run in order before the
/// window is brought to the front.
pub fn bring_main_forward(app: &AppHandle, activation: Option<&ActivationToken>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        eprintln!("no main window to bring forward");
        return;
    };
    #[cfg(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    bring_gtk_window_forward(&window, activation);
    #[cfg(not(any(
        target_os = "linux",
        target_os = "dragonfly",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    )))]
    bring_window_forward(&window, activation);
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
fn bring_window_forward(window: &WebviewWindow, _activation: Option<&ActivationToken>) {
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

// The windowing library's focus call cannot pass the activation token, and on
// X11 does nothing for a minimized window, so GTK is driven directly. The
// token reaches the compositor while the window is presented.
#[cfg(any(
    target_os = "linux",
    target_os = "dragonfly",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
fn bring_gtk_window_forward(window: &WebviewWindow, activation: Option<&ActivationToken>) {
    use gtk::prelude::GtkWindowExt;

    let gtk_window = match window.gtk_window() {
        Ok(gtk_window) => gtk_window,
        Err(error) => {
            eprintln!("failed to reach the main window's GTK window: {error}");
            return;
        }
    };
    match window.is_minimized() {
        Ok(true) => gtk_window.deiconify(),
        Ok(false) => {}
        Err(error) => eprintln!("failed to read whether the main window is minimized: {error}"),
    }
    if let Some(activation) = activation {
        gtk_window.set_startup_id(activation.as_str());
    }
    gtk_window.present();
}
