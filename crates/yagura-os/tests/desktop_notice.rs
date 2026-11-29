#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The activator under test is reached by this binary started again as its own
// children, so they are spawned directly.
#![allow(clippy::disallowed_methods)]

//! Integration test: the Windows desktop notice. The toast XML and the two
//! pure gates are called directly; the COM activator runs in child processes
//! (this binary re-run on the fixture below), because registering a class and
//! the COM server count are process-wide and a call from the registering
//! process itself fails to impersonate. Each run uses a CLSID of its own that
//! lives only in the running class table: nothing is written to the registry
//! or to a shortcut. The parent drives the children by lines on their stdin
//! and stdout; nothing here waits for a length of time (the only bound is
//! `HANG_GUARD`).

use std::fmt::Display;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};

use windows_062::Data::Xml::Dom::XmlDocument;
use windows_062::core::{GUID, HSTRING};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::process::libtest_name;

// ---------------------------------------------------------------------
// The toast XML: user text never changes the document's shape
// ---------------------------------------------------------------------

/// Text that would end an attribute, start an element, open an entity or end
/// a CDATA section if it were pasted into the XML.
const HOSTILE_TITLE: &str = "a<b>&amp;\"c\" ]]> <text>x</text>";
const HOSTILE_BODY: &str = "</binding><text a=\"1\">&lt;]]>&\"'";
const LAUNCH: &str = r#"{"instance":"tmp-a\"<&>","target":{"kind":"window","window_id":"w]]>"}}"#;

fn read_back(xml: &str) -> XmlDocument {
    let document = XmlDocument::new().expect("create an XML document");
    document
        .LoadXml(&HSTRING::from(xml))
        .unwrap_or_else(|error| panic!("the toast XML does not parse ({error}): {xml}"));
    document
}

fn count(document: &XmlDocument, xpath: &str) -> u32 {
    document
        .SelectNodes(&HSTRING::from(xpath))
        .expect("select nodes")
        .Length()
        .expect("the node count")
}

fn texts(document: &XmlDocument) -> Vec<String> {
    let nodes = document
        .SelectNodes(&HSTRING::from("/toast/visual/binding/text"))
        .expect("select the texts");
    (0..nodes.Length().expect("the text count"))
        .map(|n| {
            nodes
                .Item(n)
                .expect("a text node")
                .InnerText()
                .expect("its text")
                .to_string()
        })
        .collect()
}

/// On the COM route the title and the body come back as two texts exactly as
/// given, `launch` is the value given, and no element was added.
#[test]
fn the_com_route_xml_keeps_the_text_and_the_launch_as_given() {
    use yagura_os::desktop_notice::{NoticeRoute, notice_xml};

    let xml = notice_xml(NoticeRoute::Com, HOSTILE_TITLE, HOSTILE_BODY, LAUNCH)
        .expect("build the toast XML");
    let document = read_back(&xml);
    assert_eq!(texts(&document), [HOSTILE_TITLE, HOSTILE_BODY], "{xml}");
    let toast = document.DocumentElement().expect("the root element");
    assert_eq!(toast.TagName().expect("the root's name"), "toast", "{xml}");
    assert_eq!(count(&document, "/toast/@launch"), 1, "{xml}");
    assert_eq!(
        toast
            .GetAttribute(&HSTRING::from("launch"))
            .expect("the launch attribute"),
        LAUNCH,
        "{xml}"
    );
    // toast, visual, binding and the two texts.
    assert_eq!(count(&document, "//*"), 5, "{xml}");
    assert_eq!(
        count(&document, "/toast/visual/binding[@template='ToastGeneric']"),
        1,
        "{xml}"
    );
}

/// On the in-process routes the toast carries no `launch` (a click on its body
/// would otherwise arrive as an action), and the text is still kept as given.
#[test]
fn the_in_process_routes_xml_has_no_launch() {
    use yagura_os::desktop_notice::{NoticeRoute, notice_xml};

    for route in [NoticeRoute::OwnInProcess, NoticeRoute::PowerShellInProcess] {
        let xml =
            notice_xml(route, HOSTILE_TITLE, HOSTILE_BODY, LAUNCH).expect("build the toast XML");
        let document = read_back(&xml);
        assert_eq!(count(&document, "/toast/@launch"), 0, "{route:?}: {xml}");
        assert_eq!(
            texts(&document),
            [HOSTILE_TITLE, HOSTILE_BODY],
            "{route:?}: {xml}"
        );
        assert_eq!(count(&document, "//*"), 5, "{route:?}: {xml}");
    }
}

/// A window's name may hold U+FFFE or U+FFFF, which XML cannot hold; the toast
/// writes them out as `\u{XXXX}` and its notice is still built, while every
/// character XML can hold, up to U+FFFD and past U+FFFF, stays as given.
#[test]
fn a_character_xml_cannot_hold_is_written_out_and_the_rest_stay() {
    use yagura_os::desktop_notice::{NoticeRoute, notice_xml};

    for (title, written) in [
        ("a\u{FFFF}b", r"a\u{FFFF}b"),
        ("a\u{FFFE}b", r"a\u{FFFE}b"),
        ("a\u{FFFD}\u{1F600}b", "a\u{FFFD}\u{1F600}b"),
    ] {
        let xml = notice_xml(NoticeRoute::Com, title, "Needs approval", LAUNCH)
            .unwrap_or_else(|error| panic!("build the toast XML for {title:?}: {error}"));
        assert!(
            !xml.contains(['\u{FFFE}', '\u{FFFF}']),
            "the raw character is in the XML: {xml}"
        );
        assert_eq!(
            texts(&read_back(&xml)),
            [written, "Needs approval"],
            "{xml}"
        );
    }
}

// ---------------------------------------------------------------------
// The route: which AUMID a notice is shown under and how its click comes back
// ---------------------------------------------------------------------

const EXE: &str = r"C:\Program Files\yagura\yagura.exe";
const OTHER_EXE: &str = r"C:\Program Files\yagura-old\yagura.exe";

/// A CLSID that is not the activator's.
const OTHER_CLSID: GUID = GUID::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);

mod route {
    use super::{EXE, OTHER_CLSID, OTHER_EXE};
    use std::path::PathBuf;
    use yagura_os::desktop_notice::{
        NOTICE_ACTIVATOR_CLSID, NoticeRoute, NoticeRouteFacts, NoticeShortcut,
    };

    /// The value the installer writes under LocalServer32.
    pub fn installed_local_server() -> Option<String> {
        Some(format!("\"{EXE}\" --notice-activator"))
    }

    /// A Start menu shortcut to this exe with yagura's AUMID and the
    /// activator's CLSID.
    pub fn full_shortcut() -> NoticeShortcut {
        NoticeShortcut {
            target: PathBuf::from(EXE),
            app_user_model_id: Some(yagura_os::APP_IDENTIFIER.to_owned()),
            toast_activator_clsid: Some(NOTICE_ACTIVATOR_CLSID),
        }
    }

    pub fn decide(local_server: Option<String>, shortcut: Option<NoticeShortcut>) -> NoticeRoute {
        NoticeRoute::decide(&NoticeRouteFacts {
            current_exe: PathBuf::from(EXE),
            local_server,
            shortcut,
        })
    }

    pub fn other_exe_shortcut() -> NoticeShortcut {
        NoticeShortcut {
            target: PathBuf::from(OTHER_EXE),
            ..full_shortcut()
        }
    }

    pub fn other_clsid() -> Option<windows_062::core::GUID> {
        Some(OTHER_CLSID)
    }
}

/// Row 1: a shortcut to this exe with our AUMID and CLSID, and LocalServer32
/// naming this exe, is the COM route, however the value is quoted or cased.
#[test]
fn a_full_shortcut_and_our_local_server_is_the_com_route() {
    use yagura_os::desktop_notice::NoticeRoute;

    for local_server in [
        format!("\"{EXE}\" --notice-activator"),
        format!("\"{EXE}\""),
        format!("\"{}\" --notice-activator", EXE.to_uppercase()),
        format!("\"{}\" --notice-activator", EXE.to_lowercase()),
    ] {
        assert_eq!(
            route::decide(Some(local_server.clone()), Some(route::full_shortcut())),
            NoticeRoute::Com,
            "LocalServer32 = {local_server}"
        );
    }
}

/// Row 2: our shortcut without the activator's CLSID shows under our AUMID
/// and takes the click in process, whatever LocalServer32 says.
#[test]
fn our_shortcut_without_our_clsid_is_the_own_in_process_route() {
    use yagura_os::desktop_notice::{NoticeRoute, NoticeShortcut};

    for clsid in [None, route::other_clsid()] {
        for local_server in [route::installed_local_server(), None] {
            let shortcut = NoticeShortcut {
                toast_activator_clsid: clsid,
                ..route::full_shortcut()
            };
            assert_eq!(
                route::decide(local_server.clone(), Some(shortcut)),
                NoticeRoute::OwnInProcess,
                "CLSID {clsid:?}, LocalServer32 {local_server:?}"
            );
        }
    }
}

/// Row 3: our full shortcut while LocalServer32 is missing or names another
/// exe shows under our AUMID and takes the click in process.
#[test]
fn our_full_shortcut_without_our_local_server_is_the_own_in_process_route() {
    use yagura_os::desktop_notice::NoticeRoute;

    for local_server in [
        None,
        Some(format!("\"{OTHER_EXE}\" --notice-activator")),
        Some(format!("\"{EXE}.old\" --notice-activator")),
    ] {
        assert_eq!(
            route::decide(local_server.clone(), Some(route::full_shortcut())),
            NoticeRoute::OwnInProcess,
            "LocalServer32 {local_server:?}"
        );
    }
}

/// Row 4: without a shortcut that points at this exe under our AUMID, the
/// notice shows under PowerShell's AUMID and takes the click in process,
/// whatever LocalServer32 says.
#[test]
fn no_shortcut_of_ours_is_the_powershell_in_process_route() {
    use yagura_os::desktop_notice::{NoticeRoute, NoticeShortcut};

    let foreign_aumid = NoticeShortcut {
        app_user_model_id: Some("Some.Other.App".to_owned()),
        ..route::full_shortcut()
    };
    let no_aumid = NoticeShortcut {
        app_user_model_id: None,
        ..route::full_shortcut()
    };
    for shortcut in [
        None,
        Some(route::other_exe_shortcut()),
        Some(foreign_aumid),
        Some(no_aumid),
    ] {
        for local_server in [route::installed_local_server(), None] {
            assert_eq!(
                route::decide(local_server.clone(), shortcut.clone()),
                NoticeRoute::PowerShellInProcess,
                "shortcut {shortcut:?}, LocalServer32 {local_server:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------
// The gates: who may call Activate, and who may register at all
// ---------------------------------------------------------------------

const OWN_SID: &str = "S-1-5-21-1000-2000-3000-1001";
const OTHER_SID: &str = "S-1-5-21-1000-2000-3000-1002";
/// `SECURITY_MANDATORY_MEDIUM_RID`, the level of every click measured.
const MEDIUM: u32 = 0x2000;
const LOW: u32 = 0x1000;
const HIGH: u32 = 0x3000;

/// Only the same user, at medium integrity or above, outside an AppContainer,
/// is let through; medium itself is.
#[test]
fn caller_allowed_takes_only_the_same_user_at_medium_or_above_outside_an_app_container() {
    use yagura_os::desktop_notice::{CallerFacts, caller_allowed};

    let caller = |user_sid: &str, integrity_rid: u32, app_container: bool| CallerFacts {
        user_sid: user_sid.to_owned(),
        integrity_rid,
        app_container,
    };
    for (facts, allowed) in [
        (caller(OWN_SID, MEDIUM, false), true),
        (caller(OWN_SID, HIGH, false), true),
        (caller(OWN_SID, MEDIUM - 1, false), false),
        (caller(OWN_SID, LOW, false), false),
        (caller(OTHER_SID, MEDIUM, false), false),
        (caller(OWN_SID, MEDIUM, true), false),
    ] {
        assert_eq!(caller_allowed(Some(&facts), OWN_SID), allowed, "{facts:?}");
    }
    assert!(
        !caller_allowed(None, OWN_SID),
        "a caller whose token cannot be read is refused"
    );
}

/// A process below medium integrity does not register the class at all.
#[test]
fn may_register_needs_medium_integrity_or_above() {
    use yagura_os::desktop_notice::may_register;

    assert!(may_register(MEDIUM));
    assert!(may_register(HIGH));
    assert!(!may_register(LOW));
    assert!(!may_register(MEDIUM - 1));
}

// ---------------------------------------------------------------------
// Whether the system shows yagura's notices, read from ToastNotifier.Setting
// ---------------------------------------------------------------------

/// Under yagura's own AUMID each way the system blocks notices is its own
/// availability, so the user is told the reason that holds.
#[test]
fn each_block_under_our_aumid_is_its_own_availability() {
    use windows_062::UI::Notifications::NotificationSetting;
    use yagura_os::desktop_notice::{
        DesktopNoticeAvailability, NoticeRoute, availability_from_setting,
    };

    for route in [NoticeRoute::Com, NoticeRoute::OwnInProcess] {
        let read = |setting| availability_from_setting(route, Some(setting));
        assert_eq!(
            read(NotificationSetting::Enabled),
            DesktopNoticeAvailability::Available,
            "{route:?}"
        );
        assert_eq!(
            read(NotificationSetting::DisabledForApplication),
            DesktopNoticeAvailability::BlockedForApp,
            "{route:?}"
        );
        assert_eq!(
            read(NotificationSetting::DisabledForUser),
            DesktopNoticeAvailability::BlockedForUser,
            "{route:?}"
        );
        assert_eq!(
            read(NotificationSetting::DisabledByGroupPolicy),
            DesktopNoticeAvailability::BlockedByPolicy,
            "{route:?}"
        );
    }
}

/// A setting that is not one of the blocks, one this build does not know, or
/// one that could not be read never says the notices are blocked.
#[test]
fn a_setting_it_cannot_name_or_read_is_unknown() {
    use windows_062::UI::Notifications::NotificationSetting;
    use yagura_os::desktop_notice::{
        DesktopNoticeAvailability, NoticeRoute, availability_from_setting,
    };

    for route in [
        NoticeRoute::Com,
        NoticeRoute::OwnInProcess,
        NoticeRoute::PowerShellInProcess,
    ] {
        for setting in [
            Some(NotificationSetting::DisabledByManifest),
            Some(NotificationSetting(99)),
            Some(NotificationSetting(-1)),
            None,
        ] {
            assert_eq!(
                availability_from_setting(route, setting),
                DesktopNoticeAvailability::Unknown,
                "{route:?} {setting:?}"
            );
        }
    }
}

/// Under PowerShell's AUMID the per-app switch is PowerShell's, and the
/// system's list shows no row of yagura's to turn on, so that block is not
/// reported as yagura's; the blocks that hold for every app still are.
#[test]
fn under_powershells_aumid_only_the_blocks_for_every_app_are_reported() {
    use windows_062::UI::Notifications::NotificationSetting;
    use yagura_os::desktop_notice::{
        DesktopNoticeAvailability, NoticeRoute, availability_from_setting,
    };

    let read = |setting| availability_from_setting(NoticeRoute::PowerShellInProcess, Some(setting));
    assert_eq!(
        read(NotificationSetting::Enabled),
        DesktopNoticeAvailability::Available
    );
    assert_eq!(
        read(NotificationSetting::DisabledForApplication),
        DesktopNoticeAvailability::Unknown
    );
    assert_eq!(
        read(NotificationSetting::DisabledForUser),
        DesktopNoticeAvailability::BlockedForUser
    );
    assert_eq!(
        read(NotificationSetting::DisabledByGroupPolicy),
        DesktopNoticeAvailability::BlockedByPolicy
    );
}

// ---------------------------------------------------------------------
// The activator: the children
// ---------------------------------------------------------------------

const CHILD: &str = "notice_child";
const TAG: &str = "@notice ";
const ENV_ROLE: &str = "YAGURA_DESKTOP_NOTICE_ROLE";
const ENV_CLSID: &str = "YAGURA_DESKTOP_NOTICE_CLSID";
const ENV_ARGS: &str = "YAGURA_DESKTOP_NOTICE_ARGS";
const ENV_NAME: &str = "YAGURA_DESKTOP_NOTICE_NAME";
const ENV_LOG: &str = "YAGURA_DESKTOP_NOTICE_LOG";
/// What the shell would pass as `invokedArgs`: a launch with quotes, markup
/// and text outside ASCII.
const INVOKED_ARGS: &str =
    r#"{"instance":"tmp-x","target":{"kind":"window","window_id":"窓 \"<1>\""}}"#;

fn say(text: impl Display) {
    // The log first: a parent that has read the line from stdout can then rely
    // on the log already holding it.
    if let Some(log) = std::env::var_os(ENV_LOG) {
        let name = std::env::var(ENV_NAME).unwrap_or_default();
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

fn clsid_from_env() -> GUID {
    let text = std::env::var(ENV_CLSID).expect("the CLSID");
    GUID::from_u128(u128::from_str_radix(&text, 16).expect("a hex CLSID"))
}

fn stdin_lines() -> impl Iterator<Item = String> {
    std::io::stdin().lock().lines().map_while(Result::ok)
}

mod roles {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use windows_062::Win32::System::Com::{
        CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows_062::Win32::UI::Notifications::INotificationActivationCallback;
    use windows_062::core::HSTRING;
    use yagura_os::desktop_notice::{NoticeActivator, NoticeHandler};

    use super::{ENV_ARGS, clsid_from_env, say, stdin_lines};

    /// The holder GUI's activator: the handler says what it got, then stays
    /// in until the parent sends `finish`. Only this thread reads stdin.
    pub fn holder() {
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let finished = Mutex::new(finished);
        let handler: NoticeHandler = Arc::new(move |args: &str| {
            counted.fetch_add(1, Ordering::SeqCst);
            say(format!("handler-begin {args}"));
            finished
                .lock()
                .unwrap()
                .recv()
                .expect("the parent sends finish");
            say("handler-end");
        });
        let activator = match NoticeActivator::register(&clsid_from_env(), handler) {
            Ok(activator) => activator,
            Err(error) => {
                say(format!("register-failed {error}"));
                return;
            }
        };
        say("registered");
        for line in stdin_lines() {
            match line.trim() {
                "finish" => finish.send(()).expect("the handler waits"),
                "self-call" => say(format!("self-call {}", call_own_class())),
                "end" => break,
                other => panic!("unknown command {other}"),
            }
        }
        activator.end();
        say(format!("ended calls={}", calls.load(Ordering::SeqCst)));
    }

    /// Creates this process's own class and calls Activate on it, from a
    /// thread of its own: a caller that cannot be impersonated.
    fn call_own_class() -> String {
        std::thread::spawn(|| {
            // SAFETY: joins this fixture thread to the process's multithreaded
            // apartment.
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
                .ok()
                .expect("enter the MTA");
            // SAFETY: plain COM activation of a local server.
            let created: windows_062::core::Result<INotificationActivationCallback> =
                unsafe { CoCreateInstance(&clsid_from_env(), None, CLSCTX_LOCAL_SERVER) };
            let callback = match created {
                Ok(callback) => callback,
                Err(error) => return format!("create-failed {:#010x}", error.code().0),
            };
            // SAFETY: both strings are NUL-terminated HSTRINGs that outlive the call.
            let result = unsafe {
                callback.Activate(
                    &HSTRING::from(yagura_os::APP_IDENTIFIER),
                    &HSTRING::from("self"),
                    &[],
                )
            };
            match result {
                Ok(()) => "ok".to_owned(),
                Err(error) => format!("err {:#010x}", error.code().0),
            }
        })
        .join()
        .expect("the self call")
    }

    /// The process COM starts: serves until every object it made is released.
    pub fn server() {
        let handler: NoticeHandler = Arc::new(|args: &str| say(format!("handler-begin {args}")));
        let served =
            NoticeActivator::serve_until_released(&clsid_from_env(), handler, || say("registered"));
        match served {
            Ok(()) => say("served ok"),
            Err(error) => say(format!("served err {error}")),
        }
    }

    /// Another process that creates the class as the shell does, and calls
    /// Activate unless `ENV_ARGS` is unset. `ping` on stdin is answered from
    /// another thread with whether Activate has returned.
    pub fn caller() {
        // SAFETY: joins this fixture thread to the process's multithreaded
        // apartment; the process ends without leaving it.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .expect("enter the MTA");
        let returned = Arc::new(AtomicBool::new(false));
        let seen = returned.clone();
        std::thread::spawn(move || {
            for line in stdin_lines() {
                if line.trim() == "ping" {
                    say(format!("pong returned={}", seen.load(Ordering::SeqCst)));
                }
            }
        });
        // SAFETY: plain COM activation of a local server.
        let created: windows_062::core::Result<INotificationActivationCallback> =
            unsafe { CoCreateInstance(&clsid_from_env(), None, CLSCTX_LOCAL_SERVER) };
        let callback = match created {
            Ok(callback) => callback,
            Err(error) => {
                say(format!("create-failed {error}"));
                return;
            }
        };
        say("created");
        if let Ok(args) = std::env::var(ENV_ARGS) {
            say("activating");
            // SAFETY: both strings are NUL-terminated HSTRINGs that outlive the call.
            let result = unsafe {
                callback.Activate(
                    &HSTRING::from(yagura_os::APP_IDENTIFIER),
                    &HSTRING::from(args.as_str()),
                    &[],
                )
            };
            returned.store(true, Ordering::SeqCst);
            match result {
                Ok(()) => say("activate-returned ok"),
                Err(error) => say(format!("activate-returned err {error}")),
            }
        }
        drop(callback);
        say("released");
    }
}

/// The process of one activator role. Does nothing unless a parent test set
/// its environment, so a plain `--ignored` run is harmless.
#[test]
#[ignore = "the process of the desktop notice activator tests"]
fn notice_child() {
    match std::env::var(ENV_ROLE).as_deref() {
        Ok("holder") => roles::holder(),
        Ok("server") => roles::server(),
        Ok("caller") => roles::caller(),
        _ => {}
    }
}

// ---------------------------------------------------------------------
// The activator: the parent
// ---------------------------------------------------------------------

static NEXT_PLACE: AtomicU32 = AtomicU32::new(0);

/// A scratch directory under the OS temp directory for the event log, and a
/// CLSID no other run uses.
struct Place {
    dir: PathBuf,
    clsid: GUID,
}

impl Place {
    fn new() -> Self {
        let n = NEXT_PLACE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dn{:x}-{n:x}", std::process::id()));
        std::fs::create_dir(&dir).expect("create the place's directory");
        Self {
            dir,
            clsid: GUID::new().expect("a fresh CLSID"),
        }
    }

    fn log(&self) -> PathBuf {
        self.dir.join("events.log")
    }

    fn read_log(&self) -> String {
        std::fs::read_to_string(self.log()).unwrap_or_default()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A child and what it has said.
struct Fixture {
    process: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    name: String,
    seen: Vec<String>,
}

impl Fixture {
    fn new(place: &Place, name: &str, role: &str, args: Option<&str>) -> Self {
        let mut command = Command::new(std::env::current_exe().expect("the test binary's path"));
        command
            .args([
                libtest_name(module_path!(), CHILD).as_str(),
                "--exact",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(ENV_ROLE, role)
            .env(ENV_CLSID, format!("{:032x}", place.clsid.to_u128()))
            .env(ENV_NAME, name)
            .env(ENV_LOG, place.log())
            .env_remove(ENV_ARGS)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(args) = args {
            command.env(ENV_ARGS, args);
        }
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

    fn say(&mut self, command: &str) {
        let stdin = self.stdin.as_mut().expect("the child's stdin is open");
        writeln!(stdin, "{command}").expect("send the command");
        stdin.flush().expect("flush the command");
    }

    /// Waits for the child to end by itself; reached only after it said its
    /// last line, so the wait is bounded by that line's `HANG_GUARD`.
    fn finish(&mut self) -> bool {
        self.stdin = None;
        self.process.wait().expect("wait for the child").success()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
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

fn said_before(log: &str, first: &str, second: &str) -> bool {
    match (log.find(first), log.find(second)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

fn assert_registered(fixture: &mut Fixture) {
    let line = fixture.line();
    assert_eq!(line, "registered", "{}: {:?}", fixture.name, fixture.seen);
}

/// Another process's Activate reaches the registered handler with the same
/// string, passes the caller check, and returns only after the handler ended;
/// a call from the registering process itself is refused.
#[test]
fn another_process_activate_reaches_the_handler_and_returns_after_it() {
    let place = Place::new();
    let mut holder = Fixture::new(&place, "A", "holder", None);
    assert_registered(&mut holder);
    let mut caller = Fixture::new(&place, "B", "caller", Some(INVOKED_ARGS));
    assert_eq!(caller.wait_for("created"), "created", "{:?}", caller.seen);
    assert_eq!(
        holder.wait_for("handler-begin"),
        format!("handler-begin {INVOKED_ARGS}"),
        "{:?}",
        holder.seen
    );
    caller.say("ping");
    assert_eq!(
        caller.wait_for("pong"),
        "pong returned=false",
        "Activate returned while the handler was still running"
    );
    holder.say("finish");
    holder.wait_for("handler-end");
    assert_eq!(caller.wait_for("activate-returned"), "activate-returned ok");
    caller.wait_for("released");
    assert!(caller.finish(), "{:?}", caller.seen);
    let log = place.read_log();
    assert!(
        said_before(&log, "A handler-end", "B activate-returned"),
        "{log}"
    );
    // A call from the registering process itself cannot be impersonated, so
    // the caller check refuses it before the handler.
    holder.say("self-call");
    assert_eq!(
        holder.wait_for("self-call"),
        "self-call err 0x80070005",
        "{:?}",
        holder.seen
    );
    holder.say("end");
    assert_eq!(
        holder.wait_for("ended"),
        "ended calls=1",
        "{:?}",
        holder.seen
    );
    assert!(holder.finish(), "{:?}", holder.seen);
}

/// The process COM starts returns from serving, and ends, once the one object
/// another process created is released, though Activate never came.
#[test]
fn serving_returns_when_the_object_is_released_without_an_activate() {
    let place = Place::new();
    let mut server = Fixture::new(&place, "A", "server", None);
    assert_registered(&mut server);
    let mut caller = Fixture::new(&place, "B", "caller", None);
    assert_eq!(caller.wait_for("created"), "created", "{:?}", caller.seen);
    caller.wait_for("released");
    assert!(caller.finish(), "{:?}", caller.seen);
    assert_eq!(server.wait_for("served"), "served ok", "{:?}", server.seen);
    assert!(
        server.finish(),
        "the serving process ends: {:?}",
        server.seen
    );
    assert!(
        !place.read_log().contains("A handler-begin"),
        "{}",
        place.read_log()
    );
}
