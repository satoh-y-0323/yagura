#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The starts under test are this binary started again as its own children, so
// they are spawned directly.
#![allow(clippy::disallowed_methods)]

//! Integration test: one GUI per user and instance. The first start holds the
//! presence; a later start of the same instance is delivered to it and ends.
//!
//! Every start is a child process (this binary re-run on the fixture below), so
//! holders die for real and seconds really wait. The parent drives a child by
//! lines on its stdin and reads what it did from lines on its stdout; nothing
//! here waits for a length of time (the only bound is `HANG_GUARD`).
//!
//! Each test owns an instance named `tmp-<pid>-<n>` and, on Unix, a runtime
//! directory of its own that only its children are pointed at, so no test
//! touches the user's default instance (a Windows mutex and window class are
//! session-wide names that an environment variable cannot move).

use std::ffi::OsStr;
use std::fmt::Display;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};

use yagura_os::gui_presence::{GuiPresence, GuiPresenceOutcome, RaiseDone, RaiseFn, claim};
use yagura_os::{InstanceNamespace, resolve_instance_from};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::process::libtest_name;

const CHILD: &str = "presence_child";
const TAG: &str = "@presence ";
const ENV_INSTANCE: &str = "YAGURA_GUI_PRESENCE_INSTANCE";
const ENV_ATTACH: &str = "YAGURA_GUI_PRESENCE_ATTACH";
const ENV_RAISE: &str = "YAGURA_GUI_PRESENCE_RAISE";
const ENV_NAME: &str = "YAGURA_GUI_PRESENCE_NAME";
const ENV_LOG: &str = "YAGURA_GUI_PRESENCE_LOG";
/// The first word of the line a child says when `claim` returned.
const OUTCOMES: [&str; 3] = ["holder", "delivered", "unavailable"];

// ---------------------------------------------------------------------
// The child: one start of the GUI, steered by its stdin
// ---------------------------------------------------------------------

/// The completion marks the `silent` raise keeps for ever.
static PARKED: Mutex<Vec<RaiseDone>> = Mutex::new(Vec::new());

fn say(text: impl Display) {
    // The log first: a parent that has read the line from stdout can then rely
    // on the log already holding it.
    if let Some(log) = std::env::var_os(ENV_LOG) {
        let name = std::env::var(ENV_NAME).unwrap_or_default();
        // One write on an append-mode file: lines of different children land
        // in the order they were really said.
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(log)
            .expect("open the event log");
        file.write_all(format!("{name} {text}\n").as_bytes())
            .expect("append to the event log");
    }
    println!("{TAG}{text}");
}

/// What each raise the holder is asked for does, set by `ENV_RAISE`.
///
/// `answer`: finish at once. `silent`: keep the completion mark for ever.
/// `refuse-once`: the first cannot be sent, every later one finishes at once.
fn raise_fn(behavior: String, calls: Arc<AtomicUsize>) -> RaiseFn {
    Box::new(move |done: RaiseDone| {
        let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
        say(format!("raise-begin {n}"));
        match behavior.as_str() {
            "answer" => {
                drop(done);
                true
            }
            "silent" => {
                PARKED.lock().unwrap().push(done);
                true
            }
            "refuse-once" => {
                drop(done);
                n > 1
            }
            other => panic!("unknown raise behavior {other}"),
        }
    })
}

fn hold(presence: GuiPresence) {
    let attach_when = std::env::var(ENV_ATTACH).unwrap_or_default();
    let behavior = std::env::var(ENV_RAISE).unwrap_or_default();
    presence.on_lost(|| {
        #[cfg(unix)]
        descriptors::restore();
        say("lost");
    });
    let calls = Arc::new(AtomicUsize::new(0));
    let attach = |presence: &GuiPresence| {
        say("attaching");
        presence.attach(raise_fn(behavior.clone(), calls.clone()));
        say("attached");
    };
    let mut presence = Some(presence);
    if attach_when == "now" {
        attach(presence.as_ref().expect("not ended"));
    }
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        match line.trim() {
            "attach" => attach(presence.as_ref().expect("not ended")),
            "count" => say(format!("count {}", calls.load(Ordering::SeqCst))),
            "end" => {
                presence.take().expect("ended twice").end();
                say("ended");
            }
            // Fills the descriptor table, so the next accept fails with EMFILE.
            // The answer goes to stdout only: the log would need a descriptor.
            #[cfg(unix)]
            "exhaust" => {
                descriptors::exhaust();
                println!("{TAG}exhausted");
            }
            // Ends the thread that owns this process's GUI window; the
            // process itself keeps running.
            #[cfg(windows)]
            "kill-window" => {
                window_thread::kill_own();
                say("window-killed");
            }
            "exit" => break,
            other => panic!("unknown command {other}"),
        }
    }
}

/// The process of one start. Does nothing unless a parent test set its
/// environment, so a plain `--ignored` run is harmless.
#[test]
#[ignore = "the process of the GUI presence tests"]
fn presence_child() {
    let Some(id) = std::env::var_os(ENV_INSTANCE) else {
        return;
    };
    let namespace = resolve_instance_from(Some(&id)).expect("the instance id is valid");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("build the runtime of the GUI");
    say("claiming");
    match claim(&namespace, runtime.handle()) {
        GuiPresenceOutcome::Delivered => say("delivered"),
        GuiPresenceOutcome::Unavailable(error) => {
            say(format!("unavailable {error}"));
            // A start without the presence stays up, as the GUI does, so a
            // lock it forgot to let go would still be held.
            std::io::stdin().lock().lines().for_each(drop);
        }
        GuiPresenceOutcome::Holder(presence) => {
            say("holder");
            hold(presence);
        }
    }
}

// ---------------------------------------------------------------------
// The parent: places and children
// ---------------------------------------------------------------------

static NEXT_PLACE: AtomicU32 = AtomicU32::new(0);

/// A scratch directory under the OS temp directory, removed when the last
/// place using it is dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Creates `dir` owner-only: on Unix the directory is the runtime directory a
/// child is pointed at, which the endpoint resolution accepts only as 0700.
fn create_private_dir(dir: &Path) {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).expect("create the place's directory");
}

/// One instance (`tmp-<pid>-<n>`, at most 16 bytes) and the directory its
/// children are pointed at.
struct Place {
    id: String,
    scratch: Arc<Scratch>,
}

impl Place {
    fn new() -> Self {
        let pid = std::process::id();
        let n = NEXT_PLACE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gp{pid:x}-{n:x}"));
        create_private_dir(&dir);
        Self {
            id: Self::next_id(),
            scratch: Arc::new(Scratch(dir)),
        }
    }

    /// Another instance that shares this place's directory, as two instances
    /// of one user share the runtime directory.
    fn sibling(&self) -> Self {
        Self {
            id: Self::next_id(),
            scratch: self.scratch.clone(),
        }
    }

    fn next_id() -> String {
        let id = format!(
            "tmp-{:x}-{:x}",
            std::process::id(),
            NEXT_PLACE.fetch_add(1, Ordering::Relaxed)
        );
        assert!(id.len() <= 16, "the instance id {id} is too long");
        id
    }

    fn dir(&self) -> &Path {
        &self.scratch.0
    }

    fn namespace(&self) -> InstanceNamespace {
        resolve_instance_from(Some(OsStr::new(&self.id))).expect("the instance id is valid")
    }

    fn log(&self) -> PathBuf {
        self.dir().join("events.log")
    }

    fn read_log(&self) -> String {
        std::fs::read_to_string(self.log()).unwrap_or_default()
    }
}

/// A child start and what it has said.
struct Start {
    process: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    name: String,
    seen: Vec<String>,
}

impl Start {
    /// Starts the GUI of `place`. `attach` is `now`, `never` or `line` (when
    /// the parent sends `attach`); `raise` is one of the behaviors of `raise_fn`.
    fn new(place: &Place, name: &str, attach: &str, raise: &str) -> Self {
        let mut command = Command::new(std::env::current_exe().expect("the test binary's path"));
        command
            .args([
                libtest_name(module_path!(), CHILD).as_str(),
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ENV_INSTANCE, &place.id)
            .env(ENV_ATTACH, attach)
            .env(ENV_RAISE, raise)
            .env(ENV_NAME, name)
            .env(ENV_LOG, place.log())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        // Only the child's environment points at the place; this process's
        // environment is never changed.
        #[cfg(unix)]
        command
            .env("XDG_RUNTIME_DIR", place.dir())
            .env("TMPDIR", place.dir());
        let mut process = command.spawn().expect("start the child");
        let stdin = process.stdin.take();
        let output = process.stdout.take().expect("the child's stdout");
        let (said, lines) = channel();
        std::thread::spawn(move || relay(output, &said));
        Self {
            process,
            stdin,
            lines,
            name: name.to_owned(),
            seen: Vec::new(),
        }
    }

    /// The next line the child said, within `HANG_GUARD`.
    fn line(&mut self) -> String {
        match self.lines.recv_timeout(HANG_GUARD) {
            Ok(line) => {
                self.seen.push(line.clone());
                line
            }
            Err(RecvTimeoutError::Timeout) => panic!(
                "{} said nothing within HANG_GUARD; it said {:?}",
                self.name, self.seen
            ),
            Err(RecvTimeoutError::Disconnected) => {
                panic!("{} ended; it said {:?}", self.name, self.seen)
            }
        }
    }

    /// Reads lines until one starts with `prefix`, and returns it.
    fn wait_for(&mut self, prefix: &str) -> String {
        loop {
            let line = self.line();
            if line.starts_with(prefix) {
                return line;
            }
        }
    }

    /// The first word of the line saying how `claim` ended.
    fn outcome(&mut self) -> String {
        loop {
            let line = self.line();
            if let Some(word) = outcome_word(&line) {
                return word;
            }
        }
    }

    /// The outcome if the child has already said it, without waiting.
    fn try_outcome(&mut self) -> Option<String> {
        while let Ok(line) = self.lines.try_recv() {
            self.seen.push(line.clone());
            if let Some(word) = outcome_word(&line) {
                return Some(word);
            }
        }
        None
    }

    fn say(&mut self, command: &str) {
        let stdin = self.stdin.as_mut().expect("the child's stdin is open");
        writeln!(stdin, "{command}").expect("send the command");
        stdin.flush().expect("flush the command");
    }

    fn alive(&mut self) -> bool {
        self.process.try_wait().expect("poll the child").is_none()
    }

    /// Waits for the child to end by itself.
    fn finish(&mut self) -> ExitStatus {
        self.stdin = None;
        self.process.wait().expect("wait for the child")
    }

    /// Ends the child as a crash does: no clean-up of its own runs.
    fn kill(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }

    /// The outcome of a start that must hold the presence.
    fn holds(place: &Place, name: &str, attach: &str, raise: &str) -> Self {
        let mut start = Self::new(place, name, attach, raise);
        assert_eq!(start.outcome(), "holder", "{name}: {:?}", start.seen);
        start
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        self.kill();
    }
}

fn outcome_word(line: &str) -> Option<String> {
    let word = line.split(' ').next()?;
    OUTCOMES.contains(&word).then(|| word.to_owned())
}

/// Sends each line the child tagged with [`TAG`] (libtest may print its own
/// text in front on the same line).
fn relay(output: impl std::io::Read, said: &Sender<String>) {
    for line in BufReader::new(output).lines().map_while(Result::ok) {
        if let Some(at) = line.find(TAG) {
            let _ = said.send(line[at + TAG.len()..].to_owned());
        }
    }
}

/// Starts `count` starts of `place` that attach as soon as they hold, and
/// returns them once each has said it is about to claim.
///
/// Several are started so that at least one of them has reached the holder
/// before the parent acts: the parent cannot see a start block without waiting
/// for a length of time.
fn waiting_starts(place: &Place, count: usize) -> Vec<Start> {
    let mut starts: Vec<Start> = (0..count)
        .map(|n| Start::new(place, &format!("W{n}"), "now", "answer"))
        .collect();
    for start in &mut starts {
        start.wait_for("claiming");
    }
    starts
}

/// Waits for every start to end its claim: exactly one holds, the others are
/// delivered to it and exit with 0. Returns the index of the holder.
fn exactly_one_holds(starts: &mut [Start]) -> usize {
    let mut holders = Vec::new();
    for (n, start) in starts.iter_mut().enumerate() {
        match start.outcome().as_str() {
            "holder" => holders.push(n),
            "delivered" => assert!(start.finish().success(), "{:?}", start.seen),
            other => panic!("start {n} ended as {other}: {:?}", start.seen),
        }
    }
    assert_eq!(holders.len(), 1, "holders: {holders:?}");
    holders[0]
}

/// Whether `first` is in the event log before `second`.
fn said_before(log: &str, first: &str, second: &str) -> bool {
    match (log.find(first), log.find(second)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

// ---------------------------------------------------------------------
// The scenarios that do not depend on the operating system
// ---------------------------------------------------------------------

/// A holder that attached is delivered the second start, and raises once.
#[test]
fn a_second_start_is_delivered_and_the_holder_raises_exactly_once() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "now", "answer");
    holder.wait_for("attached");
    let mut second = Start::new(&place, "S", "never", "answer");
    assert_eq!(second.outcome(), "delivered", "{:?}", second.seen);
    assert!(second.finish().success(), "a delivered start exits with 0");
    holder.say("count");
    assert_eq!(holder.wait_for("count"), "count 1");
    assert!(holder.alive(), "the holder keeps running");
}

/// Until the holder attaches there is nothing to raise, so the second start
/// is not answered; it is answered after the raise that the attach allows.
///
/// The order is read from a log all children append to, so it is exact. It
/// can only fail if the second's request reaches the holder before the attach,
/// which the parent cannot force without waiting for a length of time.
#[test]
fn a_second_start_gets_no_answer_before_the_holder_attaches() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "line", "answer");
    let mut seconds: Vec<Start> = (0..4)
        .map(|n| Start::new(&place, &format!("S{n}"), "never", "answer"))
        .collect();
    for second in &mut seconds {
        second.wait_for("claiming");
    }
    for second in &mut seconds {
        assert_eq!(
            second.try_outcome(),
            None,
            "a second was answered before the holder attached"
        );
    }
    holder.say("attach");
    holder.wait_for("attached");
    for second in &mut seconds {
        assert_eq!(second.outcome(), "delivered", "{:?}", second.seen);
    }
    let log = place.read_log();
    for n in 0..4 {
        let delivered = format!("S{n} delivered");
        assert!(said_before(&log, "H attaching", &delivered), "{log}");
        assert!(said_before(&log, "H raise-begin 1", &delivered), "{log}");
    }
}

/// A holder that never attached and is killed gives its place to one of the
/// starts that were waiting on it; the others are delivered to that one.
#[test]
fn killing_a_holder_that_never_attached_lets_one_waiting_second_hold() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "never", "answer");
    let mut seconds = waiting_starts(&place, 3);
    holder.kill();
    exactly_one_holds(&mut seconds);
}

/// A holder that ends cleanly and exits leaves the next start the holder.
#[test]
fn a_holder_that_ends_and_exits_leaves_the_next_start_the_holder() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "now", "answer");
    holder.wait_for("attached");
    holder.say("end");
    holder.wait_for("ended");
    holder.say("exit");
    assert!(holder.finish().success());
    let mut next = Start::new(&place, "N", "never", "answer");
    assert_eq!(next.outcome(), "holder", "{:?}", next.seen);
}

/// `end()` alone frees a start that waits on a holder whose raise never
/// finishes, with the holder's process still alive. No raise ever completes,
/// so nothing but `end()` can have freed it.
#[test]
fn ending_while_a_raise_never_finishes_frees_the_waiting_second() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "now", "silent");
    holder.wait_for("attached");
    let mut second = Start::new(&place, "S", "never", "answer");
    holder.wait_for("raise-begin 1");
    holder.say("end");
    holder.wait_for("ended");
    assert_eq!(second.outcome(), "holder", "{:?}", second.seen);
    assert!(holder.alive(), "the holder's process must outlive end()");
}

/// `end()` alone frees the starts that wait on a holder that never attached,
/// with the holder's process still alive: one of them holds.
#[test]
fn ending_before_the_attach_frees_the_waiting_seconds() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "never", "answer");
    let mut seconds = waiting_starts(&place, 3);
    holder.say("end");
    holder.wait_for("ended");
    exactly_one_holds(&mut seconds);
    assert!(holder.alive(), "the holder's process must outlive end()");
}

/// Starts that begin together give exactly one holder; the rest are delivered
/// to it and exit with 0.
#[test]
fn simultaneous_starts_give_exactly_one_holder() {
    let place = Place::new();
    let mut starts: Vec<Start> = (0..6)
        .map(|n| Start::new(&place, &format!("C{n}"), "now", "answer"))
        .collect();
    let holder = exactly_one_holds(&mut starts);
    assert!(starts[holder].alive());
}

/// Two instances of one user, in the one runtime directory, each have a
/// holder; each second start reaches the holder of its own instance.
#[test]
fn two_named_instances_each_keep_their_own_holder() {
    let first = Place::new();
    let second = first.sibling();
    let mut holder_a = Start::holds(&first, "Ha", "now", "answer");
    let mut holder_b = Start::holds(&second, "Hb", "now", "answer");
    holder_a.wait_for("attached");
    holder_b.wait_for("attached");

    let mut start_a = Start::new(&first, "Sa", "never", "answer");
    assert_eq!(start_a.outcome(), "delivered", "{:?}", start_a.seen);
    assert!(start_a.finish().success());
    holder_a.say("count");
    assert_eq!(holder_a.wait_for("count"), "count 1");
    holder_b.say("count");
    assert_eq!(holder_b.wait_for("count"), "count 0");

    let mut start_b = Start::new(&second, "Sb", "never", "answer");
    assert_eq!(start_b.outcome(), "delivered", "{:?}", start_b.seen);
    assert!(start_b.finish().success());
    holder_a.say("count");
    assert_eq!(holder_a.wait_for("count"), "count 1");
    holder_b.say("count");
    assert_eq!(holder_b.wait_for("count"), "count 1");
}

/// A holder that answers with a value no start knows ends a start as
/// unavailable, and the starts after it, while the first is still running,
/// reach the same branch rather than blocking on a procedure lock the first
/// one never let go.
#[test]
fn an_unknown_answer_ends_a_start_as_unavailable_and_blocks_no_later_one() {
    let place = Place::new();
    let _holder = fake_holder::answering_unknown(&place);
    // The first stays up while the later ones start.
    let mut starts = Vec::new();
    for name in ["S1", "S2", "S3"] {
        let mut start = Start::new(&place, name, "never", "answer");
        assert_eq!(start.outcome(), "unavailable", "{name}: {:?}", start.seen);
        starts.push(start);
    }
    for start in &mut starts {
        assert!(start.finish().success(), "{:?}", start.seen);
    }
}

/// A raise that cannot be sent ends the start that asked for it with 0, and
/// leaves the holder holding: the next start is delivered to the same holder.
///
/// What this cannot show is that a request which arrives while a failed send
/// is under way is answered by the next raise rather than as undelivered: the
/// parent has no event telling it such a request is queued at the holder, and
/// whether one is accepted during the send depends on where the holder calls
/// the raise, so the case is not written here.
#[test]
fn an_undelivered_raise_ends_its_start_and_the_holder_keeps_the_presence() {
    let place = Place::new();
    let mut holder = Start::holds(&place, "H", "now", "refuse-once");
    holder.wait_for("attached");
    for (name, count) in [("S1", 1), ("S2", 2), ("S3", 3)] {
        let mut start = Start::new(&place, name, "never", "answer");
        assert_eq!(start.outcome(), "delivered", "{name}: {:?}", start.seen);
        assert!(start.finish().success(), "{name}: {:?}", start.seen);
        holder.say("count");
        assert_eq!(holder.wait_for("count"), format!("count {count}"));
        assert!(holder.alive());
    }
}

// ---------------------------------------------------------------------
// A holder that is not ours: answers with a value nobody knows
// ---------------------------------------------------------------------

#[cfg(unix)]
mod fake_holder {
    use yagura_os::platform_unix::{UnixIpc, resolve_gui_endpoint_with};
    use yagura_os::{IpcTransport as _, PeerAuth as _};

    use super::Place;

    /// A byte no start has a meaning for.
    const UNKNOWN_ANSWER: u8 = 0xA5;

    /// A listener on the GUI's real socket, bound the way a GUI binds it, that
    /// writes [`UNKNOWN_ANSWER`] to everyone who connects.
    pub struct FakeHolder {
        _runtime: tokio::runtime::Runtime,
    }

    pub fn answering_unknown(place: &Place) -> FakeHolder {
        let ipc = UnixIpc;
        let user = ipc.current_user_id().expect("the user id");
        let endpoint = resolve_gui_endpoint_with(
            &user,
            Some(place.dir().as_os_str()),
            place.dir(),
            &place.namespace(),
        )
        .expect("the GUI endpoint resolves");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("build the fake holder's runtime");
        let security = ipc.endpoint_security().expect("the socket security");
        let mut listener = runtime
            .block_on(ipc.bind(endpoint.socket(), security))
            .expect("bind the GUI's socket");
        runtime.spawn(async move {
            use tokio::io::AsyncWriteExt as _;
            while let Ok(mut connection) = ipc.accept(&mut listener).await {
                let _ = connection.write_all(&[UNKNOWN_ANSWER]).await;
            }
        });
        FakeHolder { _runtime: runtime }
    }
}

#[cfg(windows)]
mod fake_holder {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
        PostMessageW, PostQuitMessage, RegisterClassExW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP,
        WM_CLOSE, WM_DESTROY, WNDCLASSEXW,
    };
    use windows::core::{HSTRING, PCWSTR};
    use yagura_os::PeerAuth as _;
    use yagura_os::PlatformIpc;
    use yagura_os::gui_presence::GuiPresenceKey;

    use super::Place;

    /// A value no start has a meaning for.
    const UNKNOWN_ANSWER: isize = 0x5A5A;

    unsafe extern "system" fn window_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message >= WM_APP {
            return LRESULT(UNKNOWN_ANSWER);
        }
        if message == WM_DESTROY {
            // SAFETY: only posts a quit message to this thread's own queue.
            unsafe { PostQuitMessage(0) };
        }
        // SAFETY: passes the window procedure's own arguments on unchanged.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    /// A message-only window with the GUI's class and title, on its own thread,
    /// that answers every message of the application range with
    /// [`UNKNOWN_ANSWER`].
    pub struct FakeHolder {
        window: isize,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    pub fn answering_unknown(place: &Place) -> FakeHolder {
        let user = PlatformIpc::default().current_user_id().expect("the SID");
        let key = GuiPresenceKey::new(&user, &place.namespace());
        let name = HSTRING::from(key.window_class());
        let (created, window) = std::sync::mpsc::channel::<isize>();
        let thread = std::thread::spawn(move || {
            // SAFETY: registers a class and creates a window that belong to
            // this thread, then runs this thread's own message loop.
            unsafe {
                let instance = GetModuleHandleW(PCWSTR::null()).expect("the module handle");
                let class = WNDCLASSEXW {
                    cbSize: u32::try_from(std::mem::size_of::<WNDCLASSEXW>()).expect("size"),
                    lpfnWndProc: Some(window_proc),
                    hInstance: instance.into(),
                    lpszClassName: PCWSTR(name.as_ptr()),
                    ..Default::default()
                };
                assert_ne!(RegisterClassExW(&class), 0, "register the window class");
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    &name,
                    &name,
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    None,
                    instance,
                    None,
                );
                assert_ne!(hwnd.0, 0, "create the window");
                created.send(hwnd.0).expect("report the window");
                let mut message = MSG::default();
                while GetMessageW(&mut message, HWND(0), 0, 0).as_bool() {
                    DispatchMessageW(&message);
                }
            }
        });
        FakeHolder {
            window: window.recv().expect("the window was created"),
            thread: Some(thread),
        }
    }

    impl Drop for FakeHolder {
        fn drop(&mut self) {
            // SAFETY: posts a close request to a window of this process.
            let _ = unsafe { PostMessageW(HWND(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

// ---------------------------------------------------------------------
// The scenarios of Unix
// ---------------------------------------------------------------------

/// The holder's descriptor limit, lowered so that no descriptor is free.
#[cfg(unix)]
mod descriptors {
    use std::sync::Mutex;

    static SAVED: Mutex<Option<libc::rlimit>> = Mutex::new(None);

    /// Lowers the soft limit to the lowest free descriptor: every descriptor
    /// below it is open, so the next one any thread asks for fails with EMFILE.
    pub fn exhaust() {
        // SAFETY: duplicates stdin and closes the duplicate at once; only
        // learns the lowest free descriptor number.
        let lowest_free = unsafe {
            let probe = libc::dup(0);
            assert!(probe >= 0, "dup stdin");
            libc::close(probe);
            probe
        };
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        // SAFETY: writes the current limit into a value this function owns.
        assert_eq!(
            unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) },
            0
        );
        *SAVED.lock().unwrap() = Some(limit);
        let lowered = libc::rlimit {
            rlim_cur: libc::rlim_t::try_from(lowest_free).expect("a descriptor number"),
            rlim_max: limit.rlim_max,
        };
        // SAFETY: changes only this fixture process's own descriptor limit.
        assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &lowered) }, 0);
    }

    /// Gives back the limit [`exhaust`] lowered, if it did.
    pub fn restore() {
        if let Some(limit) = SAVED.lock().unwrap().take() {
            // SAFETY: changes only this fixture process's own descriptor limit.
            assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) }, 0);
        }
    }
}

#[cfg(unix)]
mod unix_scenes {
    use std::os::unix::net::UnixStream;

    use yagura_os::platform_unix::{EndpointCreation, UnixIpc, resolve_endpoint_with};
    use yagura_os::{IpcTransport as _, PeerAuth as _};

    use super::{Place, Start};

    /// An accept that fails for want of a descriptor ends the presence: the
    /// holder is told it lost it and keeps running, and the start whose
    /// connection it could not accept becomes the holder.
    #[test]
    fn an_accept_error_reports_the_presence_lost_and_the_next_start_holds() {
        let place = Place::new();
        let mut holder = Start::holds(&place, "H", "now", "answer");
        holder.wait_for("attached");
        holder.say("exhaust");
        holder.wait_for("exhausted");
        let mut next = Start::new(&place, "N", "never", "answer");
        holder.wait_for("lost");
        assert_eq!(next.outcome(), "holder", "{:?}", next.seen);
        assert!(holder.alive(), "the GUI keeps running without the presence");
    }

    /// The daemon of the instance whose id is this instance's id followed by
    /// `-gui`, listening in the runtime directory both share, does not keep
    /// this instance's GUI from holding, and is left listening.
    #[test]
    fn a_daemon_of_the_instance_named_with_a_gui_suffix_leaves_the_gui_holding() {
        let base = Place::new();
        let gui = Place {
            id: format!("tmp-{:x}", std::process::id()),
            scratch: base.scratch.clone(),
        };
        let daemon_id = format!("{}-gui", gui.id);
        let daemon_namespace =
            yagura_os::resolve_instance_from(Some(std::ffi::OsStr::new(&daemon_id)))
                .expect("the daemon's instance id is valid");

        let ipc = UnixIpc;
        let user = ipc.current_user_id().expect("the user id");
        let daemon_socket = resolve_endpoint_with(
            &user,
            Some(gui.dir().as_os_str()),
            gui.dir(),
            EndpointCreation::CreateIfMissing,
            &daemon_namespace,
        )
        .expect("the daemon's endpoint resolves");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build the daemon's runtime");
        let security = ipc.endpoint_security().expect("the socket security");
        let _daemon = runtime
            .block_on(ipc.bind(&daemon_socket, security))
            .expect("bind the daemon's socket");

        let mut start = Start::new(&gui, "G", "never", "answer");
        assert_eq!(start.outcome(), "holder", "{:?}", start.seen);
        assert!(
            UnixStream::connect(&daemon_socket).is_ok(),
            "the daemon's socket {daemon_socket} still listens"
        );
    }
}

// ---------------------------------------------------------------------
// The scenarios of Windows
// ---------------------------------------------------------------------

#[cfg(windows)]
mod window_thread {
    use windows::Win32::Foundation::{CloseHandle, HWND};
    use windows::Win32::System::Threading::{OpenThread, THREAD_TERMINATE, TerminateThread};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE,
    };
    use windows::core::{HSTRING, PCWSTR};
    use yagura_os::PeerAuth as _;
    use yagura_os::PlatformIpc;
    use yagura_os::gui_presence::GuiPresenceKey;
    use yagura_os::resolve_instance_from;

    /// Terminates the thread that owns this process's GUI window, found the
    /// way a second start finds it (by the class of the key), without ending
    /// the process or telling the presence anything.
    pub fn kill_own() {
        let id = std::env::var_os(super::ENV_INSTANCE).unwrap_or_default();
        let namespace = resolve_instance_from(Some(&id)).expect("the instance id is valid");
        let user = PlatformIpc::default().current_user_id().expect("the SID");
        let class = HSTRING::from(GuiPresenceKey::new(&user, &namespace).window_class());
        // SAFETY: looks a window up by class, reads which thread owns it, and
        // terminates that thread of this very process; the handle opened for
        // it is closed again.
        unsafe {
            let window = FindWindowExW(HWND_MESSAGE, HWND(0), &class, PCWSTR::null());
            assert_ne!(window.0, 0, "the holder's window exists");
            let mut process = 0u32;
            let thread_id = GetWindowThreadProcessId(window, Some(&mut process));
            assert_eq!(process, std::process::id(), "the window is this process's");
            let thread = OpenThread(THREAD_TERMINATE, false, thread_id).expect("open the thread");
            TerminateThread(thread, 0).expect("terminate the window thread");
            CloseHandle(thread).expect("close the thread handle");
        }
    }
}

#[cfg(windows)]
mod windows_scenes {
    use super::{Place, Start};

    /// A holder whose window thread alone has ended, with the holder's
    /// process still running, frees the start that waits on its raise: the
    /// wait is on the window's thread, not on the process.
    #[test]
    fn a_holder_whose_window_thread_ended_frees_the_waiting_second() {
        let place = Place::new();
        // The raise never finishes, so only the window thread's end can free
        // the second.
        let mut holder = Start::holds(&place, "H", "now", "silent");
        holder.wait_for("attached");
        let mut second = Start::new(&place, "S", "never", "answer");
        holder.wait_for("raise-begin 1");
        holder.say("kill-window");
        holder.wait_for("window-killed");
        assert_eq!(second.outcome(), "holder", "{:?}", second.seen);
        holder.wait_for("lost");
        assert!(
            holder.alive(),
            "the holder's process must outlive its window"
        );
    }
}
