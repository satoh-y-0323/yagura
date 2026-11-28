//! Whether the main window is in front, and bringing it there: for a later
//! start of the same instance, the macOS reopen and a click on a desktop
//! notice, which also leads the WebView to the notice's target.

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_notification::ActionPerformed;
use yagura_os::InstanceNamespace;

use crate::attention::{DesktopNoticeTarget, MAIN_WINDOW_LABEL};
use crate::events::EVENT_DESKTOP_NOTICE_ACTIVATED;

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
/// main window forward and leads to its target, as
/// [`follow_desktop_notice`] does.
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
    let handed = app.run_on_main_thread(move || match target {
        Some(target) => follow_desktop_notice(&main, target, activation.as_ref()),
        None => bring_main_forward(&main, activation.as_ref()),
    });
    if let Err(error) = handed {
        eprintln!("failed to hand a desktop notice click to the main thread: {error}");
    }
}

/// The one place a clicked desktop notice's target waits for the WebView,
/// whichever way the click came; the WebView takes it with
/// `take_pending_desktop_notice`. Kept as managed state.
#[derive(Debug, Default)]
pub struct PendingDesktopNotice(Mutex<Option<DesktopNoticeTarget>>);

impl PendingDesktopNotice {
    /// A place holding `target`, if any.
    #[must_use]
    pub fn new(target: Option<DesktopNoticeTarget>) -> Self {
        Self(Mutex::new(target))
    }

    /// Keeps `target`, replacing one not taken yet: the later click wins.
    pub fn put(&self, target: DesktopNoticeTarget) {
        *lock(&self.0) = Some(target);
    }

    /// Takes the target, leaving the place empty.
    pub fn take(&self) -> Option<DesktopNoticeTarget> {
        lock(&self.0).take()
    }
}

/// Follows a clicked desktop notice: brings the main window forward, keeps
/// `target` in the [`PendingDesktopNotice`] and tells the WebView, with
/// `desktop-notice://activated` (no payload), that one is there.
///
/// Call it on the main thread, as [`bring_main_forward`] needs.
pub fn follow_desktop_notice(
    app: &AppHandle,
    target: DesktopNoticeTarget,
    activation: Option<&ActivationToken>,
) {
    bring_main_forward(app, activation);
    let Some(pending) = app.try_state::<PendingDesktopNotice>() else {
        eprintln!("no place to keep the target of a clicked desktop notice");
        return;
    };
    pending.put(target);
    if let Err(error) = app.emit(EVENT_DESKTOP_NOTICE_ACTIVATED, ()) {
        eprintln!("failed to report the clicked desktop notice: {error}");
    }
}

/// Whether a clicked notice may start the GUI of `namespace`: only when the
/// instance's data directory under `data_base` already exists, so a notice
/// never makes an instance. With no data location (`None`) nothing may be
/// started.
#[must_use]
pub fn may_start_instance(data_base: Option<&Path>, namespace: &InstanceNamespace) -> bool {
    data_base.is_some_and(|base| yagura_os::instance_dir(base, namespace).is_dir())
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

#[cfg(windows)]
pub use notice_activation::{
    GuiEnd, NOTICE_ACTIVATOR_ARG, OPEN_DESKTOP_NOTICE_ARG, hand_notice_on, on_notice_activated,
};

/// What a click on a Windows notice does once the COM activator received it.
#[cfg(windows)]
mod notice_activation {
    use std::collections::HashSet;
    use std::ffi::{OsStr, OsString};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};

    use tauri::{AppHandle, Manager};
    use yagura_os::gui_presence::{
        self, AwaitReport, ChildOutcome, HandOver, HandOverOutcome, ReportingEnv,
    };
    use yagura_os::pty::EnvOp;
    use yagura_os::{InstanceNamespace, OsError};

    use super::{follow_desktop_notice, lock, may_start_instance};
    use crate::attention::DesktopNoticeLaunch;
    use crate::single_gui::{GuiPresenceStatus, SingleGui};

    /// The first argument of the process COM starts to serve the activator;
    /// the installer writes it into `LocalServer32`.
    pub const NOTICE_ACTIVATOR_ARG: &str = "--notice-activator";

    /// The first argument of a GUI started to show a clicked notice's
    /// target, followed by the notice's launch.
    pub const OPEN_DESKTOP_NOTICE_ARG: &str = "--open-desktop-notice";

    /// The signal that the GUI ends, which ends every click still waiting for
    /// work handed to the main thread: once the event loop has ended, that
    /// work may neither run nor be dropped.
    #[derive(Debug, Default)]
    pub struct GuiEnd {
        state: Mutex<EndState>,
        changed: Condvar,
    }

    #[derive(Debug, Default)]
    struct EndState {
        ended: bool,
        next: u64,
        running: HashSet<u64>,
    }

    impl GuiEnd {
        /// Signals that the GUI ends, without waiting for anything.
        pub fn end(&self) {
            lock(&self.state).ended = true;
            self.changed.notify_all();
        }

        /// A mark for work about to be handed on, `None` once the GUI ends.
        fn begin(self: &Arc<Self>) -> Option<WorkMark> {
            let mut state = lock(&self.state);
            if state.ended {
                return None;
            }
            let id = state.next;
            state.next = state.next.wrapping_add(1);
            state.running.insert(id);
            Some(WorkMark {
                id,
                end: Arc::clone(self),
            })
        }

        /// Waits, with no time limit, until the work marked `id` has finished
        /// or was dropped, or the GUI ends.
        fn wait(&self, id: u64) {
            let mut state = lock(&self.state);
            while !state.ended && state.running.contains(&id) {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// Dropped when the work it was handed on with has finished, or with the
    /// work if that never runs.
    struct WorkMark {
        id: u64,
        end: Arc<GuiEnd>,
    }

    impl Drop for WorkMark {
        fn drop(&mut self) {
            lock(&self.end.state).running.remove(&self.id);
            self.end.changed.notify_all();
        }
    }

    /// What the activator of the GUI of `own` does with a click. While this
    /// GUI holds the presence, a notice of its own instance is followed on
    /// the main thread, and the click returns once that has finished or the
    /// GUI ends. Any other is handed on as [`hand_notice_on`] does.
    pub fn on_notice_activated(
        app: &AppHandle,
        own: &InstanceNamespace,
        end: &Arc<GuiEnd>,
        invoked_args: &str,
    ) {
        let Some(launch) = read_launch(invoked_args) else {
            return;
        };
        let holds = app
            .try_state::<SingleGui>()
            .is_some_and(|gui| gui.status() == Some(GuiPresenceStatus::Holder));
        if !holds || launch.instance.as_deref() != own.id() {
            hand_to_instance(&launch);
            return;
        }
        let Some(mark) = end.begin() else {
            return;
        };
        let id = mark.id;
        let main = app.clone();
        let target = launch.target;
        let handed = app.run_on_main_thread(move || {
            follow_desktop_notice(&main, target, None);
            drop(mark);
        });
        match handed {
            Ok(()) => end.wait(id),
            Err(error) => {
                eprintln!("failed to hand a desktop notice click to the main thread: {error}");
            }
        }
    }

    /// Hands a click to the GUI of the notice's instance, which this process
    /// does not hold: to its holder, or, with none, to a GUI started for it
    /// when the instance exists. Returns once that GUI has the target or
    /// could not get it.
    pub fn hand_notice_on(invoked_args: &str) {
        if let Some(launch) = read_launch(invoked_args) {
            hand_to_instance(&launch);
        }
    }

    fn read_launch(invoked_args: &str) -> Option<DesktopNoticeLaunch> {
        let launch = DesktopNoticeLaunch::parse(invoked_args);
        if launch.is_none() {
            eprintln!("a clicked desktop notice carried no target this GUI can read");
        }
        launch
    }

    fn hand_to_instance(launch: &DesktopNoticeLaunch) {
        let Ok(namespace) = launch.namespace() else {
            return;
        };
        // Made once per click, so the gate below and the child read one data
        // location.
        let env = ReportingEnv::new(&child_env_ops(&namespace));
        let data_base = yagura_os::data_base_dir_from(env.var(OsStr::new("LOCALAPPDATA")), None);
        let may_start = may_start_instance(data_base.as_deref(), &namespace);
        let request = launch.to_launch();
        match gui_presence::hand_over_or_start(&namespace, &request, may_start, || {
            start_child(&env, &request)
        }) {
            HandOverOutcome::HandedOver(HandOver::Delivered)
            | HandOverOutcome::Started(ChildOutcome::Shown { .. }) => {}
            HandOverOutcome::NotStarted => {
                eprintln!("a clicked desktop notice belongs to an instance that does not exist");
            }
            outcome => eprintln!("a clicked desktop notice did not reach its GUI: {outcome:?}"),
        }
    }

    fn child_env_ops(namespace: &InstanceNamespace) -> Vec<EnvOp> {
        let instance = match namespace.id() {
            Some(id) => EnvOp::Set("YAGURA_INSTANCE".into(), id.into()),
            None => EnvOp::Remove("YAGURA_INSTANCE".into()),
        };
        // The child is the notice's instance: the store of the process that
        // received the click must not follow it, and a named instance
        // refuses one.
        vec![instance, EnvOp::Remove("YAGURA_STORE_DB".into())]
    }

    fn start_child(env: &ReportingEnv, launch: &str) -> Result<Box<dyn AwaitReport>, OsError> {
        let exe = std::env::current_exe()?;
        // COM starts the activator in the system directory, which the child
        // and its daemon would otherwise inherit.
        let cwd = exe
            .parent()
            .ok_or_else(|| OsError::Io(std::io::Error::other("the GUI's exe has no directory")))?;
        if let Some(fallback) = env.fallback() {
            eprintln!(
                "the GUI started for a desktop notice gets this process's environment: {} failed \
                 (os error {:?})",
                fallback.call(),
                fallback.os_error()
            );
        }
        let args = [
            OsString::from(OPEN_DESKTOP_NOTICE_ARG),
            OsString::from(launch),
        ];
        let child = gui_presence::spawn_reporting(&exe, &args, env, cwd)?;
        Ok(Box::new(child))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The values stay meaningful whatever a panicking holder left behind.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
