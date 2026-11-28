//! One GUI per user and instance: the first start holds the presence, and a
//! later start of the same instance asks it to come forward and ends.
//!
//! The presence is one resource the operating system ends with the process
//! that holds it, made only while a short procedure lock is held, so no start
//! ever has to guess what state another one is in.
//!
//! Each name puts `.gui.` after the instance's directory name. An instance
//! identifier cannot hold `.`, so no other instance's names can be spelled
//! from these, however its identifier extends this one's. The Unix socket
//! and lock files of the GUI are resolved by
//! `platform_unix::resolve_gui_endpoint_with`.

use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{InstanceNamespace, OsError};

/// Decides whether this start of the GUI of `namespace` holds the presence.
///
/// Waits, with no time limit, while another start of the same instance is
/// deciding, and for the answer of a holder that has not attached yet.
/// On Unix `runtime` runs the holder's side once this start holds the
/// presence; Windows runs it on a thread of its own.
///
/// # Panics
///
/// On Unix, panics when called from within an asynchronous execution
/// context, as [`tokio::runtime::Handle::block_on`] does.
#[must_use]
pub fn claim(
    namespace: &InstanceNamespace,
    runtime: &tokio::runtime::Handle,
) -> GuiPresenceOutcome {
    #[cfg(windows)]
    {
        let _ = runtime;
        crate::platform_windows::gui_presence::claim(namespace)
    }
    #[cfg(not(windows))]
    crate::platform_unix::gui_presence::claim(namespace, runtime)
}

/// How a start of the GUI ended its [`claim`].
pub enum GuiPresenceOutcome {
    /// This start holds the presence and goes on as the instance's GUI.
    Holder(GuiPresence),
    /// The holder was asked to come forward (whether or not it could); this
    /// start ends with exit code 0.
    Delivered,
    /// The presence cannot be decided. This start goes on as a GUI without
    /// it and tells the user.
    Unavailable(OsError),
}

/// What the holder runs, once per request, to bring its main window forward.
///
/// It must hand the work on (to the main thread) and return without waiting
/// for it: `true` when it was handed on, `false` when it could not be. The
/// [`RaiseDone`] it is given is dropped once the work has finished. The
/// second argument is the request a `hand_over` carried, `None` for a later
/// start of the GUI (and always on Unix).
pub type RaiseFn = Box<dyn Fn(RaiseDone, Option<String>) -> bool + Send + Sync + 'static>;

/// The mark that one bringing forward has finished: dropping it says so.
///
/// Kept for ever, it leaves that request unanswered.
pub struct RaiseDone {
    request: u64,
    inbox: UnboundedSender<Signal>,
}

impl Drop for RaiseDone {
    fn drop(&mut self) {
        // A holder that already ended has no one left to tell.
        let _ = self.inbox.send(Signal::RaiseDone(self.request));
    }
}

/// The holder's answer to a later start that brought its main window
/// forward. The answers are the same byte on every system and hold across
/// versions: a new meaning takes a new code.
pub(crate) const RAISED_ANSWER: u8 = b'R';
/// The holder's answer to a later start when it could not bring its main
/// window forward for it; it still holds the presence.
pub(crate) const UNDELIVERED_ANSWER: u8 = b'U';

/// What the GUI tells the side of the holder that answers other starts.
pub(crate) enum Signal {
    /// The main window exists and can be brought forward by this.
    Attach(RaiseFn),
    /// The bringing forward of this request finished.
    RaiseDone(u64),
    /// The GUI is ending: give the presence up.
    Exit,
}

/// The presence of the instance's GUI, held by this process.
///
/// Dropping it gives the presence up, as [`GuiPresence::end`] does.
pub struct GuiPresence {
    inbox: UnboundedSender<Signal>,
    state: Arc<PresenceState>,
    /// Set where the side that answers other starts reads its inbox only
    /// when woken.
    wake: Option<Box<dyn Fn() + Send + Sync>>,
}

impl GuiPresence {
    /// A presence and the inbox of the side that answers other starts.
    pub(crate) fn new() -> (Self, Inbox) {
        let (sender, receiver) = unbounded_channel();
        let state = Arc::new(PresenceState {
            end: Mutex::new(End::Running { on_lost: None }),
        });
        let presence = Self {
            inbox: sender.clone(),
            state: state.clone(),
            wake: None,
        };
        let inbox = Inbox {
            receiver,
            sender,
            state,
        };
        (presence, inbox)
    }

    /// Runs `wake` after telling the answering side that the GUI ends.
    #[cfg(windows)]
    pub(crate) fn wake_with(&mut self, wake: Box<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    /// Hands over how to bring the main window forward, once it exists.
    /// Requests that came before are answered after it.
    pub fn attach(&self, raise: RaiseFn) {
        // Once the presence is lost nothing is left to answer.
        let _ = self.inbox.send(Signal::Attach(raise));
    }

    /// Gives the presence up without waiting: a start waiting on this one
    /// goes on to hold it, while this process may keep running.
    pub fn end(self) {
        drop(self);
    }

    /// Runs `notify` once if the presence ends other than by
    /// [`GuiPresence::end`]; at once if it already has. Never after `end`.
    pub fn on_lost(&self, notify: impl FnOnce() + Send + 'static) {
        self.state.on_lost(Box::new(notify));
    }
}

impl Drop for GuiPresence {
    fn drop(&mut self) {
        self.state.mark_ended();
        let _ = self.inbox.send(Signal::Exit);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}

/// Where the side of the holder that answers other starts receives
/// [`Signal`]s.
pub(crate) struct Inbox {
    receiver: UnboundedReceiver<Signal>,
    sender: UnboundedSender<Signal>,
    state: Arc<PresenceState>,
}

impl Inbox {
    /// The next signal. Never `None` while this inbox lives, as it keeps a
    /// sender of its own for [`Inbox::raise_done`].
    #[cfg(not(windows))]
    pub(crate) async fn recv(&mut self) -> Option<Signal> {
        self.receiver.recv().await
    }

    /// The next signal, for a thread outside any asynchronous context.
    #[cfg(windows)]
    pub(crate) fn blocking_recv(&mut self) -> Option<Signal> {
        self.receiver.blocking_recv()
    }

    /// The next signal if one is already waiting.
    #[cfg(windows)]
    pub(crate) fn try_recv(&mut self) -> Option<Signal> {
        self.receiver.try_recv().ok()
    }

    /// The mark of request `request`, for the [`RaiseFn`].
    pub(crate) fn raise_done(&self, request: u64) -> RaiseDone {
        RaiseDone {
            request,
            inbox: self.sender.clone(),
        }
    }

    /// A guard that, once dropped, says the presence ended; as lost unless
    /// [`GuiPresence::end`] came first. The side that holds the presence's
    /// resource drops it right after letting the resource go.
    pub(crate) fn end_guard(&self) -> PresenceEndGuard {
        PresenceEndGuard {
            state: self.state.clone(),
        }
    }
}

/// See [`Inbox::end_guard`].
pub(crate) struct PresenceEndGuard {
    state: Arc<PresenceState>,
}

impl Drop for PresenceEndGuard {
    fn drop(&mut self) {
        self.state.report_lost();
    }
}

type LostFn = Box<dyn FnOnce() + Send + 'static>;

struct PresenceState {
    end: Mutex<End>,
}

/// How far the presence is from its end. Only [`End::Running`] can become
/// lost, so an end that `GuiPresence::end` asked for is never reported lost.
enum End {
    Running { on_lost: Option<LostFn> },
    Ended,
    Lost { reported: bool },
}

impl PresenceState {
    fn lock(&self) -> std::sync::MutexGuard<'_, End> {
        // The state stays meaningful whatever a panicking holder left behind.
        self.end.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn mark_ended(&self) {
        let mut end = self.lock();
        if matches!(*end, End::Running { .. }) {
            *end = End::Ended;
        }
    }

    fn report_lost(&self) {
        let notify = {
            let mut end = self.lock();
            match std::mem::replace(&mut *end, End::Lost { reported: false }) {
                End::Running {
                    on_lost: Some(notify),
                } => {
                    *end = End::Lost { reported: true };
                    Some(notify)
                }
                End::Running { on_lost: None } => None,
                settled => {
                    *end = settled;
                    None
                }
            }
        };
        if let Some(notify) = notify {
            notify();
        }
    }

    fn on_lost(&self, notify: LostFn) {
        let notify = {
            let mut end = self.lock();
            match &mut *end {
                End::Running { on_lost } => {
                    *on_lost = Some(notify);
                    None
                }
                End::Lost { reported } if !*reported => {
                    *reported = true;
                    Some(notify)
                }
                End::Ended | End::Lost { .. } => None,
            }
        };
        if let Some(notify) = notify {
            notify();
        }
    }
}

/// The names of the GUI of one instance for one user: the window class and
/// title, and the mutex taken while deciding which GUI holds them.
///
/// A plain value: building one creates no operating-system resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiPresenceKey {
    /// Invariant: `{dir_name}.gui.{user_id}`.
    window_name: String,
}

impl GuiPresenceKey {
    /// The key of the GUI of `namespace` for `user_id`, which on Windows is
    /// the user's SID.
    #[must_use]
    pub fn new(user_id: &str, namespace: &InstanceNamespace) -> Self {
        Self {
            window_name: format!("{}.gui.{user_id}", namespace.dir_name()),
        }
    }

    /// The class name of the GUI's message window.
    #[must_use]
    pub fn window_class(&self) -> &str {
        &self.window_name
    }

    /// The title of the GUI's message window, the same as its class name.
    #[must_use]
    pub fn window_title(&self) -> &str {
        &self.window_name
    }

    /// The session-local name of the mutex held while a GUI decides whether
    /// it holds the window: `Local\{window class}.claim`.
    #[must_use]
    pub fn claim_mutex_name(&self) -> String {
        format!(r"Local\{}.claim", self.window_name)
    }
}

#[cfg(windows)]
pub use crate::platform_windows::gui_presence::{
    HoldReporter, ReportedChild, ReportingEnv, spawn_reporting,
};

/// The largest request, in bytes, [`hand_over`] sends and a holder accepts.
#[cfg(windows)]
pub const MAX_GUI_REQUEST_BYTES: usize = 4096;

/// The start of the argument [`spawn_reporting`] appends to a child's
/// arguments, read back by [`HoldReporter::from_args`].
#[cfg(windows)]
pub const HOLD_REPORT_ARG: &str = "--hold-report=";

/// Whether `arg` is the report channel [`spawn_reporting`] appends, well
/// formed or not.
#[cfg(windows)]
#[must_use]
pub fn is_hold_report_arg(arg: &std::ffi::OsStr) -> bool {
    hold_report_values(arg).is_some()
}

/// What follows [`HOLD_REPORT_ARG`] in `arg`, `None` when `arg` does not
/// start with it or is not UTF-8.
#[cfg(windows)]
pub(crate) fn hold_report_values(arg: &std::ffi::OsStr) -> Option<&str> {
    arg.to_str()?.strip_prefix(HOLD_REPORT_ARG)
}

/// How a [`hand_over`] ended.
#[cfg(windows)]
#[derive(Debug)]
pub enum HandOver {
    /// The holder took the request and finished what it does with it.
    Delivered,
    /// The holder did nothing with the request: its main thread could not be
    /// handed the work, or its window thread was busy with another request.
    Undelivered,
    /// The request was over [`MAX_GUI_REQUEST_BYTES`] or not UTF-8; it was
    /// not sent, or the holder refused it without coming forward.
    Refused,
    /// No GUI holds the instance's presence.
    Absent,
    /// The holder cannot be reached, as when it runs at a higher integrity
    /// level.
    Unavailable(OsError),
}

/// Hands `request` to the GUI holding the presence of `namespace`, allowing
/// it to come to the front first, and waits, with no time limit, until it
/// has finished with it. A holder going away meanwhile is waited out and
/// looked for again.
///
/// Never makes the presence: with no holder it returns [`HandOver::Absent`].
/// The failures are [`HandOver::Refused`] for a request over
/// [`MAX_GUI_REQUEST_BYTES`] and [`HandOver::Unavailable`] when the user,
/// the claim mutex or the holder's window cannot be reached.
#[cfg(windows)]
#[must_use]
pub fn hand_over(namespace: &InstanceNamespace, request: &str) -> HandOver {
    crate::platform_windows::gui_presence::hand_over(namespace, request)
}

/// How a [`try_hold`] ended.
#[cfg(windows)]
pub enum TryHold {
    /// This process now holds the presence.
    Held(GuiPresence),
    /// Another GUI holds it; it was not asked anything.
    HeldElsewhere,
    /// The presence cannot be decided.
    Unavailable(OsError),
}

/// Holds the presence of `namespace` unless another GUI holds it, which,
/// unlike [`claim`], is never asked to come forward.
///
/// Waits, with no time limit, while another start of the same instance is
/// deciding. The failure is [`TryHold::Unavailable`] when the user, the claim
/// mutex or a window found cannot be read, or the presence cannot be made.
#[cfg(windows)]
#[must_use]
pub fn try_hold(namespace: &InstanceNamespace) -> TryHold {
    crate::platform_windows::gui_presence::try_hold(namespace)
}

/// How a child started to show the GUI ended, as it reported it.
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildOutcome {
    /// It showed its main window and brought it forward; `held` says whether
    /// it holds the presence.
    Shown {
        /// Whether the child holds the presence.
        held: bool,
    },
    /// Another GUI held the presence, so the child ended without showing.
    HeldElsewhere,
    /// It ended without reporting anything.
    EndedWithoutReport,
}

/// What a child reports through its [`HoldReporter`].
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldReport {
    /// See [`ChildOutcome::Shown`].
    Shown {
        /// Whether the child holds the presence.
        held: bool,
    },
    /// See [`ChildOutcome::HeldElsewhere`].
    HeldElsewhere,
}

/// A started child whose report can be waited for.
#[cfg(windows)]
pub trait AwaitReport {
    /// Waits, with no time limit, for the child's report or its end.
    fn wait(self: Box<Self>) -> ChildOutcome;
}

/// How a [`hand_over_or_start`] ended.
#[cfg(windows)]
#[derive(Debug)]
pub enum HandOverOutcome {
    /// A holder was found; this is how its [`hand_over`] ended (never
    /// [`HandOver::Absent`]).
    HandedOver(HandOver),
    /// No GUI held the presence and no child may be started.
    NotStarted,
    /// A child was started and ended so ([`ChildOutcome::Shown`] or
    /// [`ChildOutcome::EndedWithoutReport`]).
    Started(ChildOutcome),
    /// The child could not be started; it is not started again.
    StartFailed(OsError),
}

/// Hands `request` to the holder of `namespace`; with none, and only when
/// `may_start`, has `start` start a child that shows the GUI itself and waits
/// for its report. A child that reports another holder makes this look for
/// that holder again, which then gets `request` from this process.
///
/// No wait has a time limit: each turn ends with a GUI starting or ending.
/// A child that cannot be started or ends without a report is not started
/// again, so a program that cannot come up is not started for ever. The
/// failures are in the outcome: [`HandOverOutcome::HandedOver`] with
/// [`HandOver::Unavailable`] or [`HandOver::Refused`], and
/// [`HandOverOutcome::StartFailed`].
#[cfg(windows)]
pub fn hand_over_or_start(
    namespace: &InstanceNamespace,
    request: &str,
    may_start: bool,
    mut start: impl FnMut() -> Result<Box<dyn AwaitReport>, OsError>,
) -> HandOverOutcome {
    loop {
        match hand_over(namespace, request) {
            HandOver::Absent => {}
            handed => return HandOverOutcome::HandedOver(handed),
        }
        if !may_start {
            return HandOverOutcome::NotStarted;
        }
        let child = match start() {
            Ok(child) => child,
            Err(error) => return HandOverOutcome::StartFailed(error),
        };
        match child.wait() {
            ChildOutcome::HeldElsewhere => {}
            ended => return HandOverOutcome::Started(ended),
        }
    }
}

/// Why a child's environment fell back from the user's default one: the
/// call that failed and the operating system's error number.
///
/// It carries neither a name nor a value of any variable, so whatever
/// records it cannot leak the environment.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFallback {
    call: &'static str,
    os_error: Option<i32>,
}

#[cfg(windows)]
impl EnvFallback {
    pub(crate) fn new(call: &'static str, os_error: Option<i32>) -> Self {
        Self { call, os_error }
    }

    /// The name of the call that failed, such as `CreateEnvironmentBlock`.
    #[must_use]
    pub fn call(&self) -> &'static str {
        self.call
    }

    /// The operating system's error number of the failure, `None` when the
    /// block it returned could not be read.
    #[must_use]
    pub fn os_error(&self) -> Option<i32> {
        self.os_error
    }
}
