//! Windows branch of [`crate::gui_presence`].
//!
//! The presence is a message-only window whose class and title are the key,
//! made and pumped by a thread of its own: the system destroys it with that
//! thread, whether the thread returns, is ended, or dies with the process. It
//! is made only while the claim mutex is held, so a start that holds the
//! mutex never sees another start half-way through making it.

use std::cell::{Cell, RefCell};
use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle as StdOwnedHandle};
use std::path::Path;
use std::sync::mpsc;
use std::thread::JoinHandle;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_CLASS_ALREADY_EXISTS, GetHandleInformation, HANDLE,
    HANDLE_FLAG_INHERIT, HANDLE_FLAGS, HWND, LPARAM, LRESULT, SetHandleInformation, SetLastError,
    WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0, WIN32_ERROR, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexExW, INFINITE, MUTEX_MODIFY_STATE, OpenThread, ReleaseMutex,
    SYNCHRONIZATION_SYNCHRONIZE, SetEvent, THREAD_SYNCHRONIZE, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetMessageW,
    GetWindowThreadProcessId, HWND_MESSAGE, IsWindow, MSG, MsgWaitForMultipleObjects, PM_REMOVE,
    PeekMessageW, PostMessageW, PostQuitMessage, QS_ALLINPUT, RegisterClassExW,
    RegisterWindowMessageW, SendMessageCallbackW, SendMessageW, UnregisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_COPYDATA, WM_DESTROY, WNDCLASSEXW,
};
use windows::core::{HSTRING, PCWSTR};

use super::command_line::ChildEnv;
use super::{WindowsIpc, win32_error_to_io};
use crate::gui_presence::{
    ChildOutcome, EnvFallback, GuiPresence, GuiPresenceKey, GuiPresenceOutcome, HOLD_REPORT_ARG,
    HandOver, HoldReport, Inbox, MAX_GUI_REQUEST_BYTES, RAISED_ANSWER, RaiseFn, Signal, TryHold,
    UNDELIVERED_ANSWER,
};
use crate::pty::EnvOp;
use crate::{InstanceNamespace, OsError, PeerAuth as _};

/// [`RAISED_ANSWER`] as a window's answer.
const RAISED: isize = RAISED_ANSWER as isize;
/// [`UNDELIVERED_ANSWER`] as a window's answer.
const UNDELIVERED: isize = UNDELIVERED_ANSWER as isize;
/// The holder refused a request it was handed: over the limit or not UTF-8.
/// It did not come forward.
const REFUSED: isize = b'X' as isize;
/// No answer: the holder is going, or the system dropped the request. Only
/// the end of the window's thread says the window is gone.
const NO_ANSWER: isize = 0;

/// Windows branch of [`crate::gui_presence::claim`].
pub(crate) fn claim(namespace: &InstanceNamespace) -> GuiPresenceOutcome {
    decide(namespace).unwrap_or_else(GuiPresenceOutcome::Unavailable)
}

fn decide(namespace: &InstanceNamespace) -> Result<GuiPresenceOutcome, OsError> {
    let user = WindowsIpc.current_user_id()?;
    let key = GuiPresenceKey::new(&user, namespace);
    let messages = Messages::register()?;
    let mut claim_mutex = ClaimMutex::open(&key.claim_mutex_name())?;
    loop {
        let holder = {
            let claimed = claim_mutex.take()?;
            match locate(&key, &user, &claimed)? {
                Located::Absent => {
                    let presence = hold(&key, messages, &claimed)?;
                    drop(claimed);
                    return Ok(GuiPresenceOutcome::Holder(presence));
                }
                Located::Gone => continue,
                Located::Holder(holder) => holder,
            }
        };
        match ask(&holder, messages)? {
            Asked::Delivered => return Ok(GuiPresenceOutcome::Delivered),
            Asked::Again => {}
            Asked::Unclear(error) => {
                let _claimed = claim_mutex.take()?;
                if holder.window.remains() {
                    return Err(error);
                }
            }
        }
    }
}

/// A window of the key, and the thread that owned it when it was seen.
#[derive(Clone, Copy)]
struct Seen {
    window: HWND,
    thread_id: u32,
}

impl Seen {
    /// Whether the window is still there and owned by the same thread. While a
    /// handle of that thread is open its id names no other thread.
    fn remains(self) -> bool {
        // SAFETY: the call takes a window handle by value; a destroyed window
        // only makes it return 0.
        let now = unsafe { GetWindowThreadProcessId(self.window, None) };
        now != 0 && now == self.thread_id
    }
}

/// The GUI found holding the presence.
struct Reached {
    window: Seen,
    process_id: u32,
    /// Signalled when the window's thread ends, which takes the window with it.
    thread: OwnedHandle,
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: the handle is open and not used after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

enum Located {
    /// No window of this user holds the presence.
    Absent,
    /// The window seen ended while it was looked at: look again.
    Gone,
    Holder(Reached),
}

/// Looks for the window of the key that a process of `user` owns. Called
/// with the claim mutex held, so no start makes or reaches one meanwhile.
///
/// A call that fails on a window is read by whether the window is still
/// there: if it is, the presence cannot be reached; if not, it ended meanwhile.
fn locate(key: &GuiPresenceKey, user: &str, _claimed: &ClaimGuard<'_>) -> Result<Located, OsError> {
    let class = HSTRING::from(key.window_class());
    let title = HSTRING::from(key.window_title());
    let mut after = HWND(0);
    loop {
        // SAFETY: both names are NUL-terminated strings that outlive the call.
        let window = unsafe { FindWindowExW(HWND_MESSAGE, after, &class, &title) };
        if window.0 == 0 {
            return Ok(Located::Absent);
        }
        after = window;
        let mut process_id = 0u32;
        // SAFETY: writes the owner's process id into a value this owns.
        let thread_id = unsafe { GetWindowThreadProcessId(window, Some(&mut process_id)) };
        if thread_id == 0 {
            let error = io::Error::last_os_error();
            // No thread id to compare with: only the window itself tells.
            // SAFETY: the call takes a window handle by value.
            return if unsafe { IsWindow(window) }.as_bool() {
                Err(OsError::Io(error))
            } else {
                Ok(Located::Gone)
            };
        }
        let seen = Seen { window, thread_id };
        match super::process_user_sid(process_id) {
            // A window of another user that names this user's key is not
            // this user's GUI.
            Ok(owner) if owner != user => continue,
            Ok(_) => {}
            Err(error) => return gone_or(seen, error),
        }
        // SAFETY: opens a handle owned by the value made from it.
        let thread = match unsafe { OpenThread(THREAD_SYNCHRONIZE, false, thread_id) } {
            Ok(handle) => OwnedHandle(handle),
            Err(error) => return gone_or(seen, OsError::Io(win32_error_to_io(&error))),
        };
        // The id was read before the handle was opened: only a window still
        // owned by it makes the handle that window's thread.
        if !seen.remains() {
            return Ok(Located::Gone);
        }
        return Ok(Located::Holder(Reached {
            window: seen,
            process_id,
            thread,
        }));
    }
}

fn gone_or(seen: Seen, error: OsError) -> Result<Located, OsError> {
    if seen.remains() {
        Err(error)
    } else {
        Ok(Located::Gone)
    }
}

enum Asked {
    /// The holder answered: it brought its window forward or could not.
    Delivered,
    /// The holder ended first: claim again.
    Again,
    /// The request failed in a way only the window's fate explains: the
    /// error stands if the window is still there.
    Unclear(OsError),
}

/// Asks the holder to come forward and waits, with no time limit, for its
/// answer or for its window thread to end. [`NO_ANSWER`] decides nothing: the
/// wait goes on until the thread ends. Called without the claim mutex, so a
/// holder that ends meanwhile can be replaced.
fn ask(holder: &Reached, messages: Messages) -> Result<Asked, OsError> {
    if let Err(error) = crate::foreground::allow_set_foreground(holder.process_id) {
        // The holder can still flash its taskbar button instead.
        tracing::debug!(%error, "could not let the running GUI come to the front");
    }
    let attempt = ANSWER.with(|answer| {
        let attempt = answer.get().attempt.wrapping_add(1);
        answer.set(Answer {
            attempt,
            code: None,
        });
        attempt
    });
    // SAFETY: the callback reads only the attempt number it is given, never
    // memory of this frame, so it may run in any later message wait.
    let sent = unsafe {
        SendMessageCallbackW(
            holder.window.window,
            messages.raise,
            WPARAM(0),
            LPARAM(0),
            Some(on_answer),
            attempt,
        )
    };
    if let Err(error) = sent {
        return Ok(Asked::Unclear(OsError::Io(win32_error_to_io(&error))));
    }
    let handles = [holder.thread.0];
    loop {
        // SAFETY: waits on a thread handle `holder` keeps open, and on this
        // thread's own queue.
        let wait =
            unsafe { MsgWaitForMultipleObjects(Some(&handles), false, INFINITE, QS_ALLINPUT) };
        if wait == WAIT_OBJECT_0 {
            return Ok(Asked::Again);
        }
        if wait == WAIT_FAILED {
            return Err(OsError::Io(io::Error::last_os_error()));
        }
        // Emptying the queue runs the answer's callback, and leaves no old
        // input behind that would keep the next wait from waking.
        drain_queue();
        let code = ANSWER.with(|answer| {
            let answer = answer.get();
            (answer.attempt == attempt).then_some(answer.code).flatten()
        });
        match code {
            None | Some(NO_ANSWER) => {}
            Some(RAISED) => return Ok(Asked::Delivered),
            Some(UNDELIVERED) => {
                tracing::info!("the running GUI could not be brought forward");
                return Ok(Asked::Delivered);
            }
            Some(unknown) => {
                return Ok(Asked::Unclear(OsError::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("the running GUI answered with the unknown code {unknown:#x}"),
                ))));
            }
        }
    }
}

fn drain_queue() {
    let mut message = MSG::default();
    loop {
        // SAFETY: reads this thread's own queue into a value it owns, and
        // dispatches what it just read.
        unsafe {
            if !PeekMessageW(&mut message, HWND(0), 0, 0, PM_REMOVE).as_bool() {
                return;
            }
            DispatchMessageW(&message);
        }
    }
}

/// The answer of the latest request this thread sent.
#[derive(Clone, Copy)]
struct Answer {
    attempt: usize,
    code: Option<isize>,
}

thread_local! {
    /// Lives as long as the thread, so an answer that comes after its wait
    /// gave up (even once this start became the holder) lands here and is
    /// ignored by its attempt number.
    static ANSWER: Cell<Answer> = const { Cell::new(Answer { attempt: 0, code: None }) };
}

unsafe extern "system" fn on_answer(_window: HWND, _message: u32, attempt: usize, result: LRESULT) {
    ANSWER.with(|answer| {
        if answer.get().attempt == attempt {
            answer.set(Answer {
                attempt,
                code: Some(result.0),
            });
        }
    });
}

/// The messages a holder's window understands. Registered, so a window of
/// another class that ends up with a stale handle of this one ignores them.
///
/// The raise's name and answers ([`RAISED`], [`UNDELIVERED`], and 0 when
/// going) hold across versions: a new meaning takes a new name, and the raise
/// keeps these answers.
#[derive(Clone, Copy)]
pub(crate) struct Messages {
    /// Sent by a later start: bring the main window forward, then answer.
    pub(crate) raise: u32,
    /// The `dwData` of a `WM_COPYDATA` that hands a request over: bring the
    /// main window forward with it, then answer as the raise does, or `X`.
    open: u32,
    /// Posted by [`GuiPresence`] when it ends: read the inbox.
    end: u32,
}

impl Messages {
    pub(crate) fn register() -> Result<Self, OsError> {
        Ok(Self {
            raise: register_message("yagura.gui-presence.raise")?,
            open: register_message("yagura.gui-presence.open")?,
            end: register_message("yagura.gui-presence.end")?,
        })
    }
}

fn register_message(name: &str) -> Result<u32, OsError> {
    let name = HSTRING::from(name);
    // SAFETY: `name` is a NUL-terminated string that outlives the call.
    match unsafe { RegisterWindowMessageW(&name) } {
        0 => Err(OsError::Io(io::Error::last_os_error())),
        message => Ok(message),
    }
}

/// The named mutex held while a start decides whether it makes the window.
struct ClaimMutex(HANDLE);

impl ClaimMutex {
    /// Opens the mutex `name`, creating it if no process has it open.
    ///
    /// Waiting needs `SYNCHRONIZE`; `MUTEX_MODIFY_STATE` is reserved but
    /// asked for in case a later system wants it for `ReleaseMutex`. All
    /// access is not asked for, so a mutex an elevated holder made still opens.
    fn open(name: &str) -> Result<Self, OsError> {
        let name = HSTRING::from(name);
        let access = SYNCHRONIZATION_SYNCHRONIZE | MUTEX_MODIFY_STATE;
        // SAFETY: `name` is a NUL-terminated string that outlives the call;
        // the handle returned is owned by the value made from it.
        let handle = unsafe { CreateMutexExW(None, &name, 0, access.0) }
            .map_err(|error| OsError::Io(win32_error_to_io(&error)))?;
        Ok(Self(handle))
    }

    /// Blocks until this thread owns the mutex; one whose owner died counts
    /// as taken. The guard borrows `self`, so one start cannot hold it twice
    /// at once.
    fn take(&mut self) -> Result<ClaimGuard<'_>, OsError> {
        // SAFETY: `self.0` is the mutex opened by `open`, closed only on drop.
        let wait = unsafe { WaitForSingleObject(self.0, INFINITE) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Ok(ClaimGuard {
                mutex: self.0,
                _claim: PhantomData,
            })
        } else {
            Err(OsError::Io(io::Error::last_os_error()))
        }
    }
}

impl Drop for ClaimMutex {
    fn drop(&mut self) {
        // SAFETY: the handle is open and not used after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Ownership of the claim mutex, released when dropped. Not `Send`: a mutex
/// is owned by the thread that took it, which alone can release it.
struct ClaimGuard<'a> {
    mutex: HANDLE,
    _claim: PhantomData<(&'a mut ClaimMutex, *const ())>,
}

impl Drop for ClaimGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: this thread owns the mutex, taken by `ClaimMutex::take`.
        let _ = unsafe { ReleaseMutex(self.mutex) };
    }
}

/// Makes the presence: starts the window thread and waits until it has made
/// the window. Called with the claim mutex held.
fn hold(
    key: &GuiPresenceKey,
    messages: Messages,
    _claimed: &ClaimGuard<'_>,
) -> Result<GuiPresence, OsError> {
    let (mut presence, inbox) = GuiPresence::new();
    let ended = inbox.end_guard();
    let names = WindowNames {
        class: HSTRING::from(key.window_class()),
        title: HSTRING::from(key.window_title()),
    };
    let (made_tx, made_rx) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("gui-presence".to_owned())
        .spawn(move || run_window(&names, messages, inbox, &made_tx))
        .map_err(OsError::Io)?;
    let window = made_rx.recv().unwrap_or_else(|_| {
        Err(OsError::Security(
            "the GUI's window thread ended before making its window".to_owned(),
        ))
    })?;
    presence.wake_with(Box::new(move || {
        // SAFETY: posts a registered message; a handle the system has since
        // given to another window only reaches one that ignores it.
        let _ = unsafe { PostMessageW(HWND(window), messages.end, WPARAM(0), LPARAM(0)) };
    }));
    std::thread::Builder::new()
        .name("gui-presence-watch".to_owned())
        .spawn(move || watch(&thread, ended))
        .map_err(OsError::Io)?;
    Ok(presence)
}

/// Waits for the window thread to end, however it ends, and then says the
/// presence ended. The thread is never joined: one ended from outside leaves
/// no result to join.
fn watch(thread: &JoinHandle<()>, ended: crate::gui_presence::PresenceEndGuard) {
    let handle = HANDLE(thread.as_raw_handle() as isize);
    // SAFETY: the handle belongs to `thread`, which outlives the wait.
    let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
    if wait != WAIT_OBJECT_0 {
        // Whether the window is still there is unknown; the GUI is told it
        // lost the presence rather than left believing it holds it.
        tracing::warn!(
            error = %io::Error::last_os_error(),
            "could not wait for the GUI's window thread"
        );
    }
    drop(ended);
}

struct WindowNames {
    class: HSTRING,
    title: HSTRING,
}

/// The window thread: makes the window, reports it through `made`, and pumps
/// its messages until the window is destroyed.
fn run_window(
    names: &WindowNames,
    messages: Messages,
    inbox: Inbox,
    made: &mpsc::Sender<Result<isize, OsError>>,
) {
    let instance = match make_window(names, messages, inbox) {
        Ok((window, instance)) => {
            let _ = made.send(Ok(window.0));
            instance
        }
        Err(error) => {
            let _ = made.send(Err(error));
            return;
        }
    };
    let mut message = MSG::default();
    loop {
        // SAFETY: reads this thread's own queue into a value it owns.
        match unsafe { GetMessageW(&mut message, HWND(0), 0, 0) }.0 {
            0 => break,
            -1 => {
                // Returning ends the thread, which destroys the window.
                tracing::warn!(
                    error = %io::Error::last_os_error(),
                    "the GUI's window thread could not read its messages"
                );
                break;
            }
            // SAFETY: dispatches a message this thread's queue just gave.
            _ => unsafe {
                DispatchMessageW(&message);
            },
        }
    }
    HOLDER.with(|holder| holder.replace(None));
    MESSAGES.with(|known| known.set(None));
    // SAFETY: the class's only window is gone; unregistering lets a later
    // claim in this process register it again.
    let _ = unsafe { UnregisterClassW(&names.class, instance) };
}

type Instance = windows::Win32::Foundation::HMODULE;

fn make_window(
    names: &WindowNames,
    messages: Messages,
    inbox: Inbox,
) -> Result<(HWND, Instance), OsError> {
    // SAFETY: asks for the handle of this process's own executable.
    let instance = unsafe { GetModuleHandleW(PCWSTR::null()) }
        .map_err(|error| OsError::Io(win32_error_to_io(&error)))?;
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>())
            .map_err(|_| OsError::Security("WNDCLASSEXW does not fit its size".to_owned()))?,
        lpfnWndProc: Some(window_proc),
        hInstance: instance.into(),
        lpszClassName: PCWSTR(names.class.as_ptr()),
        ..Default::default()
    };
    // SAFETY: `class` and the name it points at outlive the call.
    if unsafe { RegisterClassExW(&class) } == 0 {
        let error = io::Error::last_os_error();
        // Left registered by a window thread of this process that was ended
        // from outside; it names the same procedure.
        let already = i32::try_from(ERROR_CLASS_ALREADY_EXISTS.0).ok();
        if error.raw_os_error() != already {
            return Err(OsError::Io(error));
        }
    }
    MESSAGES.with(|known| known.set(Some(messages)));
    HOLDER.with(|holder| {
        holder.replace(Some(Holder {
            inbox,
            raise: None,
            last_request: 0,
        }))
    });
    // SAFETY: the class was registered above by this thread's module; the
    // window belongs to this thread, which alone destroys it.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &names.class,
            &names.title,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            instance,
            None,
        )
    };
    if window.0 == 0 {
        let error = io::Error::last_os_error();
        HOLDER.with(|holder| holder.replace(None));
        MESSAGES.with(|known| known.set(None));
        // SAFETY: no window of the class exists.
        let _ = unsafe { UnregisterClassW(&names.class, instance) };
        return Err(OsError::Io(error));
    }
    Ok((window, instance))
}

thread_local! {
    /// The holder's side, owned by the window thread.
    static HOLDER: RefCell<Option<Holder>> = const { RefCell::new(None) };
    /// Readable while `HOLDER` is borrowed, so a raise that reaches a nested
    /// call is still answered and never with [`NO_ANSWER`].
    static MESSAGES: Cell<Option<Messages>> = const { Cell::new(None) };
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let reply = match MESSAGES.with(Cell::get) {
        None => Reply::NotOurs,
        // Borrowed only while a message is answered, so the messages that
        // destroying the window sends find it free or fall through.
        Some(messages) => HOLDER.with(|holder| match holder.try_borrow_mut() {
            Ok(mut holder) => holder.as_mut().map_or(Reply::NotOurs, |holder| {
                holder.on_message(message, lparam, messages)
            }),
            Err(_) if message == messages.raise || opened(message, lparam, messages).is_some() => {
                Reply::Answer(UNDELIVERED)
            }
            Err(_) => Reply::NotOurs,
        }),
    };
    match reply {
        Reply::Answer(code) => LRESULT(code),
        Reply::End => {
            // SAFETY: the window belongs to this thread.
            if let Err(error) = unsafe { DestroyWindow(window) } {
                // Ending the thread frees the window all the same.
                tracing::warn!(%error, "could not destroy the GUI's presence window");
                // SAFETY: posts a quit message to this thread's own queue.
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(NO_ANSWER)
        }
        Reply::NotOurs => {
            if message == WM_DESTROY {
                // SAFETY: posts a quit message to this thread's own queue.
                unsafe { PostQuitMessage(0) };
            }
            // SAFETY: passes the window procedure's own arguments on unchanged.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
    }
}

enum Reply {
    Answer(isize),
    /// Destroy the window and end its thread, answering [`NO_ANSWER`].
    End,
    NotOurs,
}

/// The side of the holder that answers other starts.
struct Holder {
    inbox: Inbox,
    /// Set once the main window exists.
    raise: Option<RaiseFn>,
    last_request: u64,
}

/// What one signal from the GUI means here.
enum Taken {
    Ended,
    Done(u64),
    Other,
}

impl Holder {
    fn on_message(&mut self, message: u32, lparam: LPARAM, messages: Messages) -> Reply {
        if message == messages.raise {
            self.on_raise(None)
        } else if let Some(data) = opened(message, lparam, messages) {
            match request_of(data) {
                Some(request) => self.on_raise(Some(request)),
                None => Reply::Answer(REFUSED),
            }
        } else if message == messages.end {
            // Only the inbox says the GUI ended; the message only wakes this
            // thread to read it.
            if self.take_pending() {
                Reply::End
            } else {
                Reply::NotOurs
            }
        } else {
            Reply::NotOurs
        }
    }

    /// Brings the main window forward once, with `request` if one was handed
    /// over, and answers when it has finished, waiting first for the window to
    /// exist. The GUI ending ends either wait.
    fn on_raise(&mut self, handed_over: Option<String>) -> Reply {
        if self.take_pending() {
            return Reply::End;
        }
        while self.raise.is_none() {
            let signal = self.inbox.blocking_recv();
            if let Taken::Ended = self.take(signal) {
                return Reply::End;
            }
        }
        self.last_request += 1;
        let request = self.last_request;
        let handed = self
            .raise
            .as_ref()
            .is_some_and(|raise| raise(self.inbox.raise_done(request), handed_over));
        if !handed {
            tracing::warn!("the GUI could not hand bringing its window forward to the main thread");
            return Reply::Answer(UNDELIVERED);
        }
        loop {
            let signal = self.inbox.blocking_recv();
            match self.take(signal) {
                Taken::Ended => return Reply::End,
                // A mark of an earlier request is stale.
                Taken::Done(done) if done == request => return Reply::Answer(RAISED),
                Taken::Done(_) | Taken::Other => {}
            }
        }
    }

    /// Takes in the signals already waiting; `true` if the GUI has ended.
    fn take_pending(&mut self) -> bool {
        while let Some(signal) = self.inbox.try_recv() {
            if let Taken::Ended = self.take(Some(signal)) {
                return true;
            }
        }
        false
    }

    fn take(&mut self, signal: Option<Signal>) -> Taken {
        match signal {
            Some(Signal::Attach(raise)) => {
                self.raise = Some(raise);
                Taken::Other
            }
            Some(Signal::RaiseDone(request)) => Taken::Done(request),
            Some(Signal::Exit) | None => Taken::Ended,
        }
    }
}

/// The `WM_COPYDATA` of a handed-over request, if `message` is one.
fn opened(message: u32, lparam: LPARAM, messages: Messages) -> Option<COPYDATASTRUCT> {
    if message != WM_COPYDATA || lparam.0 == 0 {
        return None;
    }
    // SAFETY: for `WM_COPYDATA` the system passes a `COPYDATASTRUCT` it keeps
    // valid until the window procedure returns; it is copied out here.
    let data = unsafe { *(lparam.0 as *const COPYDATASTRUCT) };
    (data.dwData == messages.open as usize).then_some(data)
}

/// The request `data` carries, or `None` when it is over
/// [`MAX_GUI_REQUEST_BYTES`] or not UTF-8.
fn request_of(data: COPYDATASTRUCT) -> Option<String> {
    let length = usize::try_from(data.cbData).ok()?;
    if length > MAX_GUI_REQUEST_BYTES {
        return None;
    }
    if length == 0 {
        return Some(String::new());
    }
    if data.lpData.is_null() {
        return None;
    }
    // SAFETY: the system copied `cbData` bytes to `lpData` for this window
    // procedure call, valid until it returns; they are copied out here.
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), length) };
    String::from_utf8(bytes.to_vec()).ok()
}

/// Windows branch of [`crate::gui_presence::hand_over`].
pub(crate) fn hand_over(namespace: &InstanceNamespace, request: &str) -> HandOver {
    if request.len() > MAX_GUI_REQUEST_BYTES {
        return HandOver::Refused;
    }
    send_request(namespace, request).unwrap_or_else(HandOver::Unavailable)
}

fn send_request(namespace: &InstanceNamespace, request: &str) -> Result<HandOver, OsError> {
    let user = WindowsIpc.current_user_id()?;
    let key = GuiPresenceKey::new(&user, namespace);
    let messages = Messages::register()?;
    let mut claim_mutex = ClaimMutex::open(&key.claim_mutex_name())?;
    let data = COPYDATASTRUCT {
        dwData: messages.open as usize,
        cbData: u32::try_from(request.len())
            .map_err(|_| OsError::Security("a request does not fit WM_COPYDATA".to_owned()))?,
        lpData: request.as_ptr().cast_mut().cast::<c_void>(),
    };
    let denied = i32::try_from(ERROR_ACCESS_DENIED.0).ok();
    loop {
        let holder = {
            let claimed = claim_mutex.take()?;
            match locate(&key, &user, &claimed)? {
                Located::Absent => return Ok(HandOver::Absent),
                Located::Gone => continue,
                Located::Holder(holder) => holder,
            }
        };
        if let Err(error) = crate::foreground::allow_set_foreground(holder.process_id) {
            // The holder can still flash its taskbar button instead.
            tracing::debug!(%error, "could not let the running GUI come to the front");
        }
        // SAFETY: `data` points at `request`, which outlives the call; the
        // system copies both into the holder before its procedure runs.
        let answer = unsafe {
            SetLastError(WIN32_ERROR(0));
            SendMessageW(
                holder.window.window,
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(std::ptr::from_ref(&data) as isize),
            )
        };
        let error = io::Error::last_os_error();
        match answer.0 {
            RAISED => return Ok(HandOver::Delivered),
            UNDELIVERED => {
                tracing::info!("the running GUI did nothing with the request handed over");
                return Ok(HandOver::Undelivered);
            }
            REFUSED => {
                tracing::info!("the running GUI refused the request handed over");
                return Ok(HandOver::Refused);
            }
            // User Interface Privilege Isolation dropped the request.
            NO_ANSWER if error.raw_os_error() == denied => return Err(OsError::Io(error)),
            // Going, or gone while answering: look again once its thread ended.
            NO_ANSWER => wait_for_thread_end(&holder)?,
            unknown => {
                return Err(OsError::Io(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("the running GUI answered with the unknown code {unknown:#x}"),
                )));
            }
        }
    }
}

fn wait_for_thread_end(holder: &Reached) -> Result<(), OsError> {
    // SAFETY: waits on a thread handle `holder` keeps open.
    if unsafe { WaitForSingleObject(holder.thread.0, INFINITE) } == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err(OsError::Io(io::Error::last_os_error()))
    }
}

/// Windows branch of [`crate::gui_presence::try_hold`].
pub(crate) fn try_hold(namespace: &InstanceNamespace) -> TryHold {
    hold_unless_held(namespace).unwrap_or_else(TryHold::Unavailable)
}

fn hold_unless_held(namespace: &InstanceNamespace) -> Result<TryHold, OsError> {
    let user = WindowsIpc.current_user_id()?;
    let key = GuiPresenceKey::new(&user, namespace);
    let messages = Messages::register()?;
    let mut claim_mutex = ClaimMutex::open(&key.claim_mutex_name())?;
    loop {
        let claimed = claim_mutex.take()?;
        match locate(&key, &user, &claimed)? {
            Located::Absent => {
                let presence = hold(&key, messages, &claimed)?;
                drop(claimed);
                return Ok(TryHold::Held(presence));
            }
            Located::Gone => {}
            Located::Holder(_) => return Ok(TryHold::HeldElsewhere),
        }
    }
}

/// The environment of a child [`spawn_reporting`] starts: the user's default
/// environment, as the operating system builds it from the user's profile,
/// with the caller's operations applied.
///
/// When that environment cannot be made, it falls back to the base of a
/// window's child (this process's own environment overlaid with the
/// persistent variables), with the same operations applied, and keeps why.
pub struct ReportingEnv {
    env: ChildEnv,
    fallback: Option<EnvFallback>,
}

impl ReportingEnv {
    /// The user's default environment with `ops` applied in order, or the
    /// fallback base with them when it cannot be made. Never fails: see
    /// [`ReportingEnv::fallback`].
    #[must_use]
    pub fn new(ops: &[EnvOp]) -> Self {
        let (env, fallback) =
            ChildEnv::compose(ChildEnv::user_default(), ChildEnv::window_base, ops);
        Self { env, fallback }
    }

    /// Why the user's default environment could not be made, when it was
    /// not and the fallback base was used.
    #[must_use]
    pub fn fallback(&self) -> Option<&EnvFallback> {
        self.fallback.as_ref()
    }

    /// The value of `name`, compared without regard to case.
    #[must_use]
    pub fn var(&self, name: &OsStr) -> Option<&OsStr> {
        self.env.get(name)
    }
}

impl std::fmt::Debug for ReportingEnv {
    /// Shows how many variables there are, never a name or a value.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let vars = self.env.to_block().ok().map(|block| {
            block
                .split(|&unit| unit == 0)
                .take_while(|entry| !entry.is_empty())
                .count()
        });
        f.debug_struct("ReportingEnv")
            .field("vars", &vars)
            .field("fallback", &self.fallback)
            .finish()
    }
}

/// The reports a child can make, in the order of its events.
const REPORTS: [HoldReport; 3] = [
    HoldReport::Shown { held: true },
    HoldReport::Shown { held: false },
    HoldReport::HeldElsewhere,
];

fn raw(handle: &StdOwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle() as isize)
}

/// A child [`spawn_reporting`] started, and the events it reports through.
pub struct ReportedChild {
    process: StdOwnedHandle,
    events: [StdOwnedHandle; 3],
}

impl ReportedChild {
    /// Waits, with no time limit, until the child reports or ends; a child
    /// that ends first ended without reporting. A wait the system cannot do
    /// is taken as that end too, so the child is not started again.
    #[must_use]
    pub fn wait(self) -> ChildOutcome {
        let handles = [
            raw(&self.events[0]),
            raw(&self.events[1]),
            raw(&self.events[2]),
            raw(&self.process),
        ];
        // SAFETY: waits on handles `self` keeps open for the call.
        let wait = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let signalled = wait.0.wrapping_sub(WAIT_OBJECT_0.0);
        match usize::try_from(signalled)
            .ok()
            .and_then(|at| REPORTS.get(at))
        {
            Some(HoldReport::Shown { held }) => ChildOutcome::Shown { held: *held },
            Some(HoldReport::HeldElsewhere) => ChildOutcome::HeldElsewhere,
            None => {
                if wait == WAIT_FAILED {
                    tracing::warn!(
                        error = %io::Error::last_os_error(),
                        "could not wait for the started GUI's report"
                    );
                }
                ChildOutcome::EndedWithoutReport
            }
        }
    }
}

impl crate::gui_presence::AwaitReport for ReportedChild {
    fn wait(self: Box<Self>) -> ChildOutcome {
        ReportedChild::wait(*self)
    }
}

/// Starts `program` with `args` in `env` and `cwd`, with [`HOLD_REPORT_ARG`]
/// appended as its last argument, through which it reports with a
/// [`HoldReporter`]. It inherits only those events and the `NUL` device as
/// its standard handles, and runs outside any job, so it outlives this
/// process.
///
/// # Errors
///
/// [`OsError::Io`] when the events cannot be made or the process cannot be
/// created: the program cannot be resolved, the command line or environment
/// block cannot be built, `NUL` cannot be opened, or `CreateProcessW` fails.
pub fn spawn_reporting(
    program: &Path,
    args: &[OsString],
    env: &ReportingEnv,
    cwd: &Path,
) -> Result<ReportedChild, OsError> {
    let events = [new_event()?, new_event()?, new_event()?];
    // Only these copies are inheritable, and they are closed once the child
    // has its own, so a process started meanwhile cannot take the events.
    let inherit = events
        .iter()
        .map(super::spawn::inheritable_duplicate)
        .collect::<io::Result<Vec<_>>>()
        .map_err(OsError::Io)?;
    let values: Vec<String> = inherit
        .iter()
        .map(|handle| (handle.as_raw_handle() as usize).to_string())
        .collect();
    let mut report_arg = OsString::from(HOLD_REPORT_ARG);
    report_arg.push(values.join(","));
    let mut argv = args.to_vec();
    argv.push(report_arg);
    let process =
        super::spawn::spawn_with_handles(program.as_os_str(), &argv, &env.env, cwd, inherit)
            .map_err(OsError::Io)?;
    Ok(ReportedChild { process, events })
}

/// A manual-reset event, unsignalled and uninheritable.
fn new_event() -> Result<StdOwnedHandle, OsError> {
    // SAFETY: makes an unnamed event whose handle is given exactly one owner.
    unsafe {
        let event = CreateEventW(None, true, false, PCWSTR::null())
            .map_err(|error| OsError::Io(win32_error_to_io(&error)))?;
        Ok(StdOwnedHandle::from_raw_handle(event.0 as *mut c_void))
    }
}

/// The side of a child [`spawn_reporting`] started that reports to its
/// starter.
pub struct HoldReporter {
    events: [StdOwnedHandle; 3],
}

impl HoldReporter {
    /// The reporter `args` (the whole of this process's arguments) carries in
    /// its last element, which must start with [`HOLD_REPORT_ARG`]; no other
    /// element is read. `None` when it does not, or its handles are not three
    /// distinct inherited ones.
    ///
    /// Takes the handles as this process's own and stops them being
    /// inherited further. Call it before this process opens inheritable
    /// handles of its own.
    #[must_use]
    pub fn from_args(args: &[OsString]) -> Option<Self> {
        let values = crate::gui_presence::hold_report_values(args.last()?)?;
        let mut parsed = values.split(',').map(|value| value.parse::<usize>().ok());
        let handles = [parsed.next()??, parsed.next()??, parsed.next()??];
        if parsed.next().is_some()
            || handles[0] == handles[1]
            || handles[0] == handles[2]
            || handles[1] == handles[2]
            || !handles.iter().all(|&value| is_inherited(value))
        {
            return None;
        }
        // SAFETY: each value is a distinct open handle this process inherited
        // from its starter, which passed it to be owned here alone.
        let events =
            handles.map(|value| unsafe { StdOwnedHandle::from_raw_handle(value as *mut c_void) });
        for event in &events {
            // SAFETY: changes only the inherit flag of a handle owned here.
            let _ =
                unsafe { SetHandleInformation(raw(event), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) };
        }
        Some(Self { events })
    }

    /// Tells the starter `report`, ending its wait, and closes the events.
    pub fn report(self, report: HoldReport) {
        let Some((_, event)) = REPORTS
            .iter()
            .zip(&self.events)
            .find(|(each, _)| **each == report)
        else {
            tracing::warn!(
                ?report,
                "a report has no event to the process that started this GUI"
            );
            return;
        };
        // SAFETY: signals an event `self` keeps open.
        if let Err(error) = unsafe { SetEvent(raw(event)) } {
            tracing::warn!(%error, "could not report to the process that started this GUI");
        }
    }
}

/// Whether `value` is an open handle of this process marked inheritable, as
/// the handles a starter lets its child inherit are.
fn is_inherited(value: usize) -> bool {
    let mut flags = 0u32;
    // SAFETY: only reads the flags of the handle value into a value this owns;
    // a value that names no handle makes the call fail.
    unsafe { GetHandleInformation(HANDLE(value as isize), &mut flags) }.is_ok()
        && flags & HANDLE_FLAG_INHERIT.0 != 0
}
