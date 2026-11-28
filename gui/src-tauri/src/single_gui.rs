//! The GUI's side of one GUI per instance: whether this process holds the
//! instance's GUI presence, and the presence itself while it does.
//!
//! The presence is decided by `yagura_os::gui_presence::claim` before the
//! Tauri application is built; this module only keeps what that decided.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tauri::AppHandle;
use yagura_os::gui_presence::{GuiPresence, RaiseDone, RaiseFn};
use yagura_os::{InstanceNamespace, OsError};

use crate::attention::DesktopNoticeTarget;
use crate::foreground::{bring_main_forward, follow_desktop_notice};

/// Whether this GUI holds its instance's presence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuiPresenceStatus {
    /// This GUI is its instance's only GUI; a later start brings it forward.
    Holder,
    /// The presence could not be decided at start-up, so another GUI of the
    /// same instance may run beside this one.
    // Not in the design: the reason is kept as the error's text, since an
    // `OsError` cannot be cloned into a snapshot.
    Unavailable {
        /// Why it could not be decided.
        reason: String,
    },
    /// The presence ended while this GUI kept running.
    Lost,
}

/// The presence of this GUI and what is known about it, kept as managed state.
pub struct SingleGui {
    status: Arc<Mutex<Option<GuiPresenceStatus>>>,
    presence: Mutex<Option<GuiPresence>>,
}

impl SingleGui {
    /// The state of a GUI that holds `presence`. Its status turns
    /// [`GuiPresenceStatus::Lost`] if the presence ends other than by
    /// [`SingleGui::end`].
    #[must_use]
    pub fn holder(presence: GuiPresence) -> Self {
        let status = Arc::new(Mutex::new(Some(GuiPresenceStatus::Holder)));
        let lost = Arc::clone(&status);
        presence.on_lost(move || {
            *lock(&lost) = Some(GuiPresenceStatus::Lost);
        });
        Self {
            status,
            presence: Mutex::new(Some(presence)),
        }
    }

    /// The state of a GUI whose presence could not be decided.
    #[must_use]
    pub fn unavailable(error: &OsError) -> Self {
        Self::with_status(Some(GuiPresenceStatus::Unavailable {
            reason: error.to_string(),
        }))
    }

    /// The state of a GUI that resolved no instance and so never asked for
    /// the presence; the recovery state already reports why.
    #[must_use]
    pub fn without_instance() -> Self {
        Self::with_status(None)
    }

    fn with_status(status: Option<GuiPresenceStatus>) -> Self {
        Self {
            status: Arc::new(Mutex::new(status)),
            presence: Mutex::new(None),
        }
    }

    /// The status, or `None` when the instance was not resolved.
    #[must_use]
    pub fn status(&self) -> Option<GuiPresenceStatus> {
        lock(&self.status).clone()
    }

    /// Hands over how to bring the main window forward, once it exists.
    pub fn attach(&self, raise: RaiseFn) {
        if let Some(presence) = lock(&self.presence).as_ref() {
            presence.attach(raise);
        }
    }

    /// Gives the presence up as the GUI ends, without waiting.
    pub fn end(&self) {
        if let Some(presence) = lock(&self.presence).take() {
            presence.end();
        }
    }
}

/// How the presence brings the main window forward: the work is handed to
/// the main thread, and `true` says it was handed. The mark is dropped once
/// the work has finished, or with the work if it could not be handed.
///
/// A request a Windows notice's click carried is followed as
/// [`follow_desktop_notice`] does when it is a notice of `own`, this GUI's
/// instance; any other request only brings the main window forward.
pub fn raise_on_main_thread(app: AppHandle, own: Option<InstanceNamespace>) -> RaiseFn {
    Box::new(move |done: RaiseDone, request: Option<String>| {
        #[cfg(windows)]
        let target = request
            .as_deref()
            .and_then(|request| own_notice(request, own.as_ref()));
        #[cfg(not(windows))]
        let target: Option<DesktopNoticeTarget> = {
            let _ = (&request, &own);
            None
        };
        let main = app.clone();
        let handed = app.run_on_main_thread(move || {
            match target {
                Some(target) => follow_desktop_notice(&main, target, None),
                None => bring_main_forward(&main, None),
            }
            drop(done);
        });
        if let Err(error) = &handed {
            eprintln!(
                "failed to hand bringing the main window forward to the main thread: {error}"
            );
        }
        handed.is_ok()
    })
}

/// The target of `request` when it is a notice launch of `own`.
#[cfg(windows)]
fn own_notice(request: &str, own: Option<&InstanceNamespace>) -> Option<DesktopNoticeTarget> {
    let launch = crate::attention::DesktopNoticeLaunch::parse(request);
    match (launch, own) {
        (Some(launch), Some(own)) if launch.instance.as_deref() == own.id() => Some(launch.target),
        _ => {
            eprintln!("a request handed to this GUI is not a desktop notice of its instance");
            None
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // The values stay meaningful whatever a panicking holder left behind.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
