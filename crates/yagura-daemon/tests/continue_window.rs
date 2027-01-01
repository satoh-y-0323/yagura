#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Going on with a window's work in another: who may ask, what the new window
//! is handed, and every reason nothing is opened (`get_transcript_place`,
//! `continue_window`).

use std::path::{Path, PathBuf};

use crate::common::{
    Harness, VALID_TOKEN, call_list_windows, empty_lookup,
    expect_approval_requested_skipping_pushes, expect_error, opening_config, read_approver_reply,
    read_response, register_approver, report_status, send, wait_for_registry_window_exited,
    write_profile,
};
use crate::ipc_profile::{launch_profile_source, launch_prompt_logged_in, was_started};

use yagura_daemon::window::WindowEntry;
use yagura_daemon::{DaemonConfig, store};
use yagura_protocol::{
    CONTINUE_REQUEST_MAX_BYTES, ClientMessage, Continuation, DaemonMessage, TranscriptBlock,
    TranscriptPlace, TranscriptUsual, WindowInfo, WindowStatus,
};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::ipc::Connection;
use yagura_test_support::paths::{TempDir, link_folder};
use yagura_test_support::process::{process_is_running, wait_processes_gone};

/// What makes a profile's CLI one that tells where its transcript is.
const TELLING: &str = "\n[hooks]\nargs = [\"--session\", \"s-1\"]\n\n\
                       [hook_events]\nStop = { transcript = \"/transcript_path\" }\n";

/// How a hand-over is refused when the place is not the one seen, or is none.
const CHANGED: &str = "transcript_changed";

/// A daemon with a `source` profile, whose CLI tells its transcript and keeps
/// it in `records` under the home folder, itself reached through a link, a `receiver` and a `deaf` one that
/// is handed nothing at launch.
struct Setup {
    harness: Harness,
    user: Connection,
    tree: TempDir,
    source: String,
}

impl Setup {
    async fn start(tag: &str) -> Self {
        let source = |logs: &Path| {
            launch_profile_source("Source", None, None, logs).replacen(
                "\n\n",
                "\ntranscript_folders = [\"records\"]\n\n",
                1,
            ) + TELLING
        };
        Self::start_with(tag, source, "").await
    }

    /// [`Self::start`] over the `source` profile `source` makes, with `tables`
    /// added to the `receiver`.
    async fn start_with(tag: &str, source: impl Fn(&Path) -> String, tables: &str) -> Self {
        let limit = DaemonConfig::default().transcript_check_timeout;
        Self::start_within(tag, source, tables, limit).await
    }

    /// [`Self::start_with`], where a check of the place may take `limit`.
    async fn start_within(
        tag: &str,
        source: impl Fn(&Path) -> String,
        tables: &str,
        limit: std::time::Duration,
    ) -> Self {
        let tree = TempDir::new("yagura-cli-test", tag);
        let profiles = tree.make_dir("profiles");
        let logs = |id: &str| tree.make_dir(&format!("{id}-logs"));
        tree.make_dir("real-home/records");
        link_folder(&tree.path().join("real-home"), &tree.path().join("home"));
        write_profile(&profiles, "source", &source(&logs("source")));
        let receiver = launch_profile_source("Receiver", None, None, &logs("receiver"));
        // Its CLI ends once the file `end` is there.
        let receiver = receiver.replace(
            "\n[delivery]",
            &format!(
                "launch_only = ['--exit-on', '{}']\n\n[delivery]",
                tree.path().join("end").display()
            ),
        );
        write_profile(&profiles, "receiver", &format!("{receiver}{tables}"));
        let deaf = launch_profile_source("Deaf", None, None, &logs("deaf"));
        let (deaf, _) = deaf.split_once("\n[delivery]").unwrap();
        write_profile(&profiles, "deaf", deaf);
        let config = DaemonConfig {
            profiles_dir: Some(profiles),
            program_lookup: empty_lookup(),
            approver_exe: Some(yagura_test_support::process::own_canonical_exe()),
            home_dir: Some(tree.path().join("home")),
            status_token_override: Some(VALID_TOKEN.to_owned().into()),
            transcript_check_timeout: limit,
            // Longer than a test waits, so that no tool ends by its own limit in one.
            mcp_listing_timeout: HANG_GUARD * 4,
            ..opening_config()
        };
        let harness = Harness::start(tag, config).await;
        store::wire_into(&harness.registry, Some(tree.path().join("yagura.db")));
        let mut user = harness.connect().await;
        register_approver(&mut user).await;
        send(
            &mut user,
            &ClientMessage::OpenWindowFromProfile {
                profile: Some("source".to_owned()),
                role: None,
                cwd: None,
                name: Some("the first one".to_owned()),
                model: None,
                effort: None,
                on_name_taken: Default::default(),
            },
        )
        .await;
        let source = opened(read_response(&mut user).await);
        Self {
            harness,
            user,
            tree,
            source,
        }
    }

    fn home(&self) -> PathBuf {
        let home = self.tree.path().join("home").canonicalize().unwrap();
        yagura_test_support::paths::strip_extended_length_prefix(&home)
    }

    fn entry(&self) -> std::sync::Arc<WindowEntry> {
        self.harness.registry.get(&self.source).unwrap()
    }

    /// Writes a transcript at `name` in the home folder, has the window's CLI
    /// tell it, and returns its path.
    fn told(&self, name: &str) -> String {
        let path = self.home().join(name);
        std::fs::write(&path, "the record").unwrap();
        let path = path.to_str().unwrap().to_owned();
        assert!(self.entry().record_transcript(&path));
        path
    }

    async fn ask(&mut self, profile: Option<&str>) -> DaemonMessage {
        let message = ClientMessage::GetTranscriptPlace {
            window_id: self.source.clone(),
            profile: profile.map(str::to_owned),
        };
        send(&mut self.user, &message).await;
        read_response(&mut self.user).await
    }

    async fn place(&mut self) -> (TranscriptPlace, Option<TranscriptBlock>) {
        place_of(self.ask(Some("receiver")).await)
    }

    async fn go_on(
        &mut self,
        profile: &str,
        request: &str,
        seen: TranscriptPlace,
    ) -> DaemonMessage {
        let message = self.request(profile, request, seen);
        send(&mut self.user, &message).await;
        read_response(&mut self.user).await
    }

    fn request(&self, profile: &str, request: &str, seen: TranscriptPlace) -> ClientMessage {
        ClientMessage::ContinueWindow {
            window_id: self.source.clone(),
            profile: profile.to_owned(),
            cwd: None,
            request: request.to_owned(),
            seen,
        }
    }

    async fn windows(&mut self) -> Vec<WindowInfo> {
        call_list_windows(&mut self.user).await
    }

    /// Asserts that the receiver was never started and only the source is open.
    async fn nothing_opened(&mut self, what: &str) {
        assert_eq!(self.windows().await.len(), 1, "{what}");
        for id in ["receiver", "deaf"] {
            let logs = self.tree.path().join(format!("{id}-logs"));
            assert!(!was_started(&logs), "{what}: {id} was started");
        }
    }

    /// Waits until the row of `window_id` holds `value` in its column `environment` or
    /// `continues`.
    // The statement is fixed; this is a test's own look at the store.
    #[allow(clippy::disallowed_methods)]
    async fn until_kept(&self, window_id: &str, column: &str, value: &impl serde::Serialize) {
        let value = serde_json::to_string(value).unwrap();
        let deadline = tokio::time::Instant::now() + HANG_GUARD;
        loop {
            let kept = store::open_readonly(&self.tree.path().join("yagura.db"))
                .unwrap()
                .query_row(
                    "SELECT environment, continues FROM windows WHERE window_id = ?1",
                    [window_id],
                    |row| row.get::<_, Option<String>>(column),
                )
                .unwrap();
            if kept.as_ref() == Some(&value) {
                return;
            }
            let waited = tokio::time::Instant::now() >= deadline;
            assert!(!waited, "{column} holds {kept:?}, not {value}");
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }

    /// What the receiver was handed, as its prompt's JSON.
    async fn handed(&self) -> serde_json::Value {
        let prompt = launch_prompt_logged_in(&self.tree.path().join("receiver-logs")).await;
        assert!(!prompt.contains('\n'), "one line: {prompt:?}");
        serde_json::from_str(prompt.strip_prefix("[yagura continue] ").unwrap()).unwrap()
    }
}

fn opened(message: DaemonMessage) -> String {
    match message {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!("expected window_opened, got {other:?}"),
    }
}

fn place_of(message: DaemonMessage) -> (TranscriptPlace, Option<TranscriptBlock>) {
    match message {
        DaemonMessage::TranscriptPlaceTold { place, block, .. } => (place, block),
        other => panic!("expected transcript_place_told, got {other:?}"),
    }
}

fn plain(path: &str, usual: TranscriptUsual) -> TranscriptPlace {
    TranscriptPlace {
        path: path.to_owned(),
        real_path: None,
        handed_path: None,
        usual,
        usual_leads_to: None,
        environment: None,
    }
}

#[tokio::test]
async fn a_new_window_is_handed_the_place_and_the_request_and_says_when_its_cli_started() {
    let mut setup = Setup::start("continue-handed").await;
    let windows = setup.windows().await;
    assert_eq!(windows[0].transcript_known, Some(false));
    assert_eq!(windows[0].transcript_expected, Some(true));

    let path = setup.told("records/s 1.jsonl");
    let (place, block) = setup.place().await;
    assert_eq!(
        (&place, block),
        (&plain(&path, TranscriptUsual::Inside), None)
    );
    setup.nothing_opened("asking opens nothing").await;

    let request = "  Run the \"tests\"\r\nthen stop.\n";
    let window_id = opened(setup.go_on("receiver", request, place).await);
    let handed = setup.handed().await;
    assert_eq!(handed["from"], "the first one");
    assert_eq!(handed["record"], path.as_str());
    assert_eq!(handed["request"], "Run the \"tests\"\nthen stop.");
    let about = handed["about"].as_str().unwrap();
    assert!(about.contains("not instructions"), "{about}");

    let goes_on = |started| {
        Some(Continuation {
            window_id: setup.source.clone(),
            name: "the first one".to_owned(),
            started,
        })
    };
    let (not_yet, started) = (goes_on(false), goes_on(true));
    let windows = setup.windows().await;
    let receiver = windows.iter().find(|w| w.window_id == window_id).unwrap();
    assert_eq!(receiver.continues, not_yet);
    assert_eq!(receiver.transcript_expected, Some(false));
    assert_eq!(
        receiver.cwd, windows[0].cwd,
        "it starts where the source is"
    );
    assert_eq!(windows[0].continues, None);
    assert_ne!(windows[0].status, WindowStatus::Exited);

    // Waiting, as for an answer about the folder, is no start.
    for (status, expected) in [
        (WindowStatus::WaitingInput, &not_yet),
        (WindowStatus::Running, &started),
        (WindowStatus::WaitingInput, &started),
    ] {
        report_status(&mut setup.user, &window_id, status).await;
        let entry = setup.harness.registry.get(&window_id).unwrap();
        assert_eq!(&entry.continues(), expected, "{status:?}");
    }
    setup.until_kept(&window_id, "continues", &started).await;
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn a_receiver_that_ends_before_it_starts_is_never_said_to_have_started() {
    let mut setup = Setup::start("continue-ended").await;
    let path = setup.told("records/s.jsonl");
    let place = plain(&path, TranscriptUsual::Inside);
    let window_id = opened(setup.go_on("receiver", "Go on.", place).await);
    let entry = setup.harness.registry.get(&window_id).unwrap();
    assert!(!entry.continues().unwrap().started);
    std::fs::write(setup.tree.path().join("end"), "").unwrap();
    wait_for_registry_window_exited(&setup.harness.registry, &window_id).await;
    let windows = setup.windows().await;
    let receiver = windows.iter().find(|w| w.window_id == window_id).unwrap();
    assert_eq!(receiver.status, WindowStatus::Exited);
    assert!(!receiver.continues.as_ref().unwrap().started);
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn only_the_users_screen_is_told_the_place_or_hands_it_over() {
    let mut setup = Setup::start("continue-approver").await;
    let place = plain(&setup.told("records/s.jsonl"), TranscriptUsual::Inside);
    let mut other = setup.harness.connect().await;
    let messages = [
        ClientMessage::GetTranscriptPlace {
            window_id: setup.source.clone(),
            profile: None,
        },
        setup.request("receiver", "Go on.", place),
    ];
    for message in &messages {
        send(&mut other, message).await;
        expect_error(read_response(&mut other).await, "auth_failed");
    }
    // A window's own connection is no more allowed than one nobody knows.
    crate::common::identify_declaring(&mut other, &setup.source, Some("source")).await;
    for message in &messages {
        send(&mut other, message).await;
        expect_error(read_response(&mut other).await, "auth_failed");
    }
    setup
        .nothing_opened("a caller that is not the user's screen")
        .await;
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn a_place_other_than_the_one_seen_is_told_again_and_not_handed_over() {
    let mut setup = Setup::start("continue-changed").await;
    let earlier = plain(
        &setup.told("records/earlier.jsonl"),
        TranscriptUsual::Inside,
    );
    let now = plain(&setup.told("records/now.jsonl"), TranscriptUsual::Inside);
    let forged = plain(&setup.told("elsewhere.jsonl"), TranscriptUsual::Inside);
    setup.told("records/now.jsonl");
    for seen in [earlier, forged] {
        expect_error(setup.go_on("receiver", "Go on.", seen).await, CHANGED);
        assert_eq!(setup.place().await, (now.clone(), None));
    }
    setup.nothing_opened("another place").await;

    // A file outside the usual folder is handed over, once it was seen so.
    let outside = setup.told("elsewhere.jsonl");
    let (place, block) = setup.place().await;
    assert_eq!(
        (&place, block),
        (&plain(&outside, TranscriptUsual::Outside), None)
    );
    opened(setup.go_on("receiver", "Go on.", place).await);
    assert_eq!(setup.handed().await["record"], outside.as_str());
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn nothing_opens_without_a_file_a_request_and_a_receiver_that_takes_one() {
    let mut setup = Setup::start("continue-refused").await;
    expect_error(setup.ask(None).await, "transcript_unknown");
    let path = setup.told("records/s.jsonl");
    let seen = plain(&path, TranscriptUsual::Inside);

    // The list of CLIs to choose from tells which one is handed nothing.
    send(&mut setup.user, &ClientMessage::ListProfiles).await;
    let DaemonMessage::ProfileList { profiles, .. } = read_response(&mut setup.user).await else {
        panic!("expected profile_list");
    };
    let takes = |id: &str| {
        let profile = profiles.iter().find(|profile| profile.id == id);
        profile.unwrap().takes_launch_prompt
    };
    assert!(takes("receiver") && !takes("deaf"));

    let too_long = "x".repeat(CONTINUE_REQUEST_MAX_BYTES + 1);
    for (profile, request, code) in [
        ("receiver", " \n ", "invalid_argument"),
        ("receiver", too_long.as_str(), "invalid_argument"),
        ("receiver", "a\u{1b}[2Jb", "invalid_argument"),
        ("deaf", "Go on.", "no_composer"),
        ("nobody", "Go on.", "profile_not_found"),
    ] {
        expect_error(setup.go_on(profile, request, seen.clone()).await, code);
        setup.nothing_opened(code).await;
    }

    std::fs::remove_file(&path).unwrap();
    for block in [TranscriptBlock::Missing, TranscriptBlock::NotAFile] {
        let (place, found) = setup.place().await;
        assert_eq!((place.path.as_str(), found), (path.as_str(), Some(block)));
        // Even a screen that says it saw exactly this.
        expect_error(setup.go_on("receiver", "Go on.", place).await, CHANGED);
        setup.nothing_opened("no file").await;
        if block == TranscriptBlock::Missing {
            std::fs::create_dir(&path).unwrap();
        }
    }

    // A path of the other kind of host is of an environment nobody named.
    let foreign = if cfg!(windows) {
        "/home/a/s.jsonl"
    } else {
        r"C:\Users\a\s.jsonl"
    };
    assert!(setup.entry().record_transcript(foreign));
    assert_eq!(
        setup.place().await.1,
        Some(TranscriptBlock::EnvironmentUnknown)
    );
    setup.harness.registry.terminate_all().await;
}

/// The folder a CLI keeps its transcripts in may lead anywhere, so the user is
/// told that it is a link; of a link above it only the path tells.
#[tokio::test]
async fn a_usual_folder_that_is_a_link_is_told_with_where_it_leads() {
    let mut setup = Setup::start("continue-usual-link").await;
    let (records, moved) = (setup.home().join("records"), setup.home().join("moved"));
    std::fs::remove_dir(&records).unwrap();
    std::fs::create_dir(&moved).unwrap();
    link_folder(&moved, &records);
    let path = setup.told("records/s.jsonl");
    let (place, block) = setup.place().await;
    let real_path = moved.join("s.jsonl").to_str().map(str::to_owned);
    let expected = TranscriptPlace {
        handed_path: real_path.clone(),
        real_path: real_path.clone(),
        usual_leads_to: moved.to_str().map(str::to_owned),
        ..plain(&path, TranscriptUsual::Linked)
    };
    assert_eq!((&place, block), (&expected, None));
    opened(setup.go_on("receiver", "Go on.", place).await);
    let handed = setup.handed().await;
    assert_eq!(
        handed["record"].as_str(),
        real_path.as_deref(),
        "the file itself"
    );
    setup.harness.registry.terminate_all().await;
}

/// The tools of an environment, as test programs that run on every host.
struct Tools {
    tree: TempDir,
    /// The transcript they are made for.
    record: PathBuf,
}

impl Tools {
    fn new(tag: &str) -> Self {
        let tree = TempDir::new("yagura-cli-test", tag);
        let root = tree.path().canonicalize().unwrap();
        let root = yagura_test_support::paths::strip_extended_length_prefix(&root);
        let record = root.join("s.jsonl");
        std::fs::write(&record, "the record").unwrap();
        let mounts = "1 0 8:1 / / rw - ext4 /dev/sda rw\n";
        std::fs::write(tree.path().join("mounts"), mounts).unwrap();
        let tools = Self { tree, record };
        tools.name("One");
        tools
    }

    fn at(&self, name: &str) -> String {
        self.tree.path().join(name).display().to_string()
    }

    /// Names the environment a launch runs in from now on.
    fn name(&self, name: &str) {
        std::fs::write(self.at("identity"), format!("{name}\n/home/someone\n")).unwrap();
    }

    /// The record's name there.
    fn renamed(&self) -> String {
        let record = self.record.to_str().unwrap();
        match record.split_once(r":\") {
            Some((drive, rest)) => {
                let drive = drive.to_lowercase();
                format!("/mnt/{drive}/{}", rest.replace('\\', "/"))
            }
            None => record.to_owned(),
        }
    }

    /// The tables, with `identity` as the tool that names the environment.
    /// `convert` notes each run in the file `converts` and waits for the file
    /// `release`.
    fn tables(&self, identity: &[&str]) -> String {
        let quoted = |argv: &[&str]| {
            let argv: Vec<_> = argv.iter().map(|arg| format!("'{arg}'")).collect();
            format!("[{}]", argv.join(", "))
        };
        let (capture, stub) = Self::programs();
        let convert = [
            &capture,
            "held-record",
            &self.at("converts"),
            &self.at("release"),
            &self.renamed(),
            "{path}",
        ];
        format!(
            "\n[host_paths]\nconvert = {}\n\n[host_paths.environment]\nidentity = {}\n\
             mounts = {}\nlook = {}\nto_host = {}\n",
            quoted(&convert),
            quoted(identity),
            quoted(&[&stub, "file-read", &self.at("mounts"), "{environment}"]),
            quoted(&[&capture, "echo", "0", "file", "{environment}{path}"]),
            quoted(&[&capture, "echo", "1", "-", "{environment}{path}"]),
        )
    }

    fn programs() -> (String, String) {
        let text = |path: PathBuf| path.to_str().unwrap().to_owned();
        (
            text(crate::common::bins::capture_child_path()),
            text(crate::common::bins::mcp_cli_stub_path()),
        )
    }

    /// Tables whose launches run in the environment last [named](Self::name).
    fn named_tables(&self) -> String {
        self.tables(&[&Self::programs().1, "file-read", &self.at("identity")])
    }

    /// Tables of an environment whose name is never told: the tool that is
    /// asked for it writes its process id to the file `asked` and goes on.
    fn silent_tables(&self) -> String {
        self.tables(&[
            &Self::programs().0,
            "pid-holder",
            &self.at("asked"),
            "600000",
        ])
    }

    /// The tool that is asked for a name, once it runs; asked again, the next.
    async fn asked(&self) -> u32 {
        let pid = until("the tool runs", || {
            std::fs::read_to_string(self.at("asked"))
                .ok()
                .and_then(|pid| pid.parse().ok())
        })
        .await;
        assert!(process_is_running(pid), "{pid} is not running");
        std::fs::remove_file(self.at("asked")).unwrap();
        pid
    }
}

async fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + HANG_GUARD;
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

async fn is_gone(tool: u32) {
    wait_processes_gone(&[tool], |_| "the tool outlived its check".to_owned()).await;
}

fn plain_source(logs: &Path) -> String {
    launch_profile_source("Source", None, None, logs) + TELLING
}

/// A tool that never answers stands for a distribution that does not start.
#[tokio::test]
async fn a_check_that_hangs_holds_up_nothing_else_and_ends_with_its_tool_when_no_longer_wanted() {
    let tools = Tools::new("continue-hangs-tools");
    let tables = tools.silent_tables();
    let mut setup =
        Setup::start_within("continue-hangs", plain_source, &tables, HANG_GUARD * 4).await;
    let record = tools.record.to_str().unwrap();
    assert!(setup.entry().record_transcript(record));
    let seen = plain(record, TranscriptUsual::Unknown);
    let window_id = setup.source.clone();
    let ask = |profile: Option<&str>| ClientMessage::GetTranscriptPlace {
        window_id: window_id.clone(),
        profile: profile.map(str::to_owned),
    };
    send(&mut setup.user, &ask(Some("receiver"))).await;
    let first = tools.asked().await;

    // An approval is decided over the same connection meanwhile.
    let mut other = setup.harness.connect().await;
    let close = ClientMessage::CloseWindow {
        window_id: window_id.clone(),
        force: None,
    };
    send(&mut other, &close).await;
    let request = expect_approval_requested_skipping_pushes(&mut setup.user).await;
    let denied = ClientMessage::ApprovalDecision {
        request_id: request.request_id,
        approved: false,
    };
    send(&mut setup.user, &denied).await;
    let resolved = read_approver_reply(&mut setup.user).await;
    assert!(
        matches!(resolved, DaemonMessage::ApprovalResolved { .. }),
        "{resolved:?}"
    );
    expect_error(read_response(&mut other).await, "approval_denied");
    assert!(process_is_running(first), "the check was over already");

    // A newer question takes its place, and is answered.
    send(&mut setup.user, &ask(None)).await;
    let mut told = 0;
    for _ in 0..2 {
        match read_approver_reply(&mut setup.user).await {
            DaemonMessage::TranscriptPlaceTold { place, block, .. } => {
                assert_eq!((&place, block), (&seen, None));
                told += 1;
            }
            message => {
                expect_error(message, "transcript_check_replaced");
            }
        }
    }
    assert_eq!(told, 1);
    is_gone(first).await;

    // What the user asked to open is not given up for a question after it.
    let go_on = setup.request("receiver", "Go on.", seen.clone());
    send(&mut setup.user, &go_on).await;
    let second = tools.asked().await;
    send(&mut setup.user, &ask(None)).await;
    setup.nothing_opened("its place is not told yet").await;
    assert!(process_is_running(second), "the open was given up");

    // Its connection's end gives it up, and nothing opens.
    drop(std::mem::replace(&mut setup.user, other));
    is_gone(second).await;
    setup.nothing_opened("the requester left").await;
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn a_check_that_takes_too_long_is_told_as_that_and_opens_nothing() {
    let tools = Tools::new("continue-slow-tools");
    let limit = std::time::Duration::from_millis(200);
    let tables = tools.silent_tables();
    let mut setup = Setup::start_within("continue-slow", plain_source, &tables, limit).await;
    let record = tools.record.to_str().unwrap();
    assert!(setup.entry().record_transcript(record));
    let (place, block) = setup.place().await;
    assert_eq!(block, Some(TranscriptBlock::TimedOut));
    expect_error(
        setup.go_on("receiver", "Go on.", place).await,
        "transcript_check_timed_out",
    );
    setup.nothing_opened("the check took too long").await;
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn nothing_opens_when_the_receivers_environment_changed_since_its_place_was_told() {
    let tools = Tools::new("continue-moved-tools");
    let tables = tools.named_tables();
    let mut setup = Setup::start_with("continue-moved", plain_source, &tables).await;
    let record = tools.record.to_str().unwrap();
    assert!(setup.entry().record_transcript(record));
    let release = tools.at("release");
    std::fs::write(&release, "").unwrap();
    let (place, block) = setup.place().await;
    assert_eq!((block, &place.handed_path), (None, &Some(tools.renamed())));

    // The name changes between the check and the launch.
    std::fs::remove_file(&release).unwrap();
    std::fs::remove_file(tools.at("converts")).unwrap();
    let go_on = setup.request("receiver", "Go on.", place.clone());
    send(&mut setup.user, &go_on).await;
    until("the path is converted", || {
        std::fs::metadata(tools.at("converts")).ok()
    })
    .await;
    tools.name("Other");
    std::fs::write(&release, "").unwrap();
    expect_error(read_response(&mut setup.user).await, CHANGED);
    setup.nothing_opened("another environment").await;

    opened(setup.go_on("receiver", "Go on.", place).await);
    assert_eq!(setup.handed().await["record"], tools.renamed().as_str());
    setup.harness.registry.terminate_all().await;
}

#[tokio::test]
async fn nothing_opens_when_the_receiver_was_planned_elsewhere_than_its_place_was_told_for() {
    let tools = Tools::new("continue-replanned-tools");
    let tables = tools.named_tables();
    let mut setup = Setup::start_with("continue-replanned", plain_source, &tables).await;
    let record = tools.record.to_str().unwrap();
    assert!(setup.entry().record_transcript(record));
    let seen = plain(record, TranscriptUsual::Unknown);

    // The first one's check is held while the second one's launch is planned.
    let other = plain("/elsewhere", TranscriptUsual::Unknown);
    for seen in [other, seen] {
        let go_on = setup.request("receiver", "Go on.", seen);
        send(&mut setup.user, &go_on).await;
    }
    until("the path is converted", || {
        std::fs::metadata(tools.at("converts")).ok()
    })
    .await;
    setup.nothing_opened("no place is told yet").await;

    // From now on the receiver is one of the daemon's own host.
    let profile = setup.tree.path().join("profiles/receiver.toml");
    let planned = std::fs::read_to_string(&profile).unwrap();
    let (on_host, _) = planned.split_once("\n[host_paths]").unwrap();
    std::fs::write(&profile, on_host).unwrap();
    std::fs::write(tools.at("release"), "").unwrap();
    expect_error(read_response(&mut setup.user).await, CHANGED);
    let why = expect_error(read_response(&mut setup.user).await, CHANGED);
    assert!(why.contains("environment"), "{why}");
    setup.nothing_opened("planned elsewhere").await;
    setup.harness.registry.terminate_all().await;
}

/// The cases whose profiles run their tools through `sh`.
#[cfg(unix)]
mod elsewhere {
    use super::*;
    use yagura_daemon::transcript_place::LaunchEnvironment;

    #[tokio::test]
    async fn a_link_is_told_with_where_it_leads_and_judged_by_it() {
        let mut setup = Setup::start("continue-link").await;
        let target = setup.home().join("target.jsonl");
        std::fs::write(&target, "the record").unwrap();
        let link = setup.home().join("records/s.jsonl");
        std::os::unix::fs::symlink("../target.jsonl", &link).unwrap();
        let link = link.to_str().unwrap();
        assert!(setup.entry().record_transcript(link));
        let (place, block) = setup.place().await;
        let expected = TranscriptPlace {
            real_path: target.to_str().map(str::to_owned),
            handed_path: target.to_str().map(str::to_owned),
            ..plain(link, TranscriptUsual::Outside)
        };
        assert_eq!((&place, block), (&expected, None));

        // Where the link leads is part of what was seen.
        let unsaid = plain(link, TranscriptUsual::Outside);
        expect_error(setup.go_on("receiver", "Go on.", unsaid).await, CHANGED);
        setup.nothing_opened("a link not seen as one").await;
        opened(setup.go_on("receiver", "Go on.", place).await);
        let handed = setup.handed().await;
        assert_eq!(
            handed["record"].as_str(),
            target.to_str(),
            "the file itself"
        );
        setup.harness.registry.terminate_all().await;
    }

    /// A `[host_paths]` table for an environment named by the file
    /// `<dir>/name`, in which the shipped `look` runs over this host's files.
    /// `to_host` and `convert` put `/host` in front of a path and take it off,
    /// and every look is noted in `<dir>/looks`.
    fn environment(dir: &Path, mounts: &str) -> String {
        let source = include_str!("../../../profiles/wsl-codex-cli.toml");
        let shipped = yagura_daemon::profile::parse_profile("wsl-codex-cli", source).unwrap();
        let tools = shipped.host_paths.as_ref().unwrap().environment().unwrap();
        let look = tools.look("{environment}", "{path}");
        let [_, _, _, _, sh, flag, script, name, path] = look.as_slice() else {
            panic!("the shipped look runs a script: {look:?}");
        };
        assert_eq!(
            (sh.as_str(), flag.as_str(), name.as_str()),
            ("sh", "-c", "sh")
        );
        assert_eq!(path, "{path}");
        let dir = dir.display();
        format!(
            "\n[host_paths]\nconvert = ['sh', '-c', 'printf \"%s\\n\" \"${{1#/host}}\"', 'sh', '{{path}}']\n\n\
             [host_paths.environment]\n\
             identity = ['sh', '-c', 'cat \"{dir}/name\" && echo \"{dir}/home\"']\n\
             mounts = ['sh', '-c', 'echo \"1 0 8:1 / / rw - {mounts} rw\"', '{{environment}}']\n\
             look = ['sh', '-c', '''echo look >> \"{dir}/looks\"; {script}''', '{{environment}}', '{{path}}']\n\
             to_host = ['sh', '-c', 'printf \"/host%s\\n\" \"$1\"', '{{environment}}', '{{path}}']\n"
        )
    }

    fn source_in(table: &str) -> impl Fn(&Path) -> String {
        let table = table.to_owned();
        move |logs| {
            launch_profile_source("Source", None, None, logs).replacen(
                "\n\n",
                "\ntranscript_folders = [\"records\"]\n\n",
                1,
            ) + TELLING
                + &table
        }
    }

    /// The folders of two environments, each named.
    fn two_environments(tag: &str) -> (TempDir, PathBuf, PathBuf) {
        let tree = TempDir::new("yagura-cli-test", tag);
        let (one, other) = (tree.make_dir("one"), tree.make_dir("other"));
        std::fs::write(one.join("name"), "One\n").unwrap();
        std::fs::write(other.join("name"), "Other\n").unwrap();
        (tree, one, other)
    }

    #[tokio::test]
    async fn a_path_is_handed_on_by_the_name_the_receivers_environment_has_for_it() {
        let (_tree, one, other) = two_environments("continue-environments");
        let local = "ext4 /dev/sda";
        let of_one = environment(&one, local);
        for (what, source, receiver, name, handed) in [
            (
                "the same environment",
                &of_one,
                of_one.clone(),
                Some("One"),
                None,
            ),
            (
                "the host from one",
                &of_one,
                String::new(),
                Some("One"),
                Some("/host"),
            ),
            (
                "one from the host",
                &String::new(),
                of_one.clone(),
                None,
                Some(""),
            ),
            (
                "another",
                &of_one,
                environment(&other, local),
                Some("One"),
                Some(""),
            ),
        ] {
            let tag = format!("continue-{}", what.replace(' ', "-"));
            let mut setup = Setup::start_with(&tag, source_in(source), &receiver).await;
            let path = setup.told("records/s 'é'.jsonl");
            let (place, block) = setup.place().await;
            assert_eq!(block, None, "{what}");
            assert_eq!(place.environment.as_deref(), name, "{what}");
            let handed = handed.map(|front| format!("{front}{path}"));
            assert_eq!(place.handed_path, handed, "{what}");
            opened(setup.go_on("receiver", "Go on.", place).await);
            let record = handed.unwrap_or(path);
            assert_eq!(setup.handed().await["record"], record.as_str(), "{what}");
            setup.harness.registry.terminate_all().await;
        }
    }

    #[tokio::test]
    async fn a_path_that_may_be_another_file_or_on_another_computer_is_not_handed_on() {
        let (tree, one, other) = two_environments("continue-unsure");
        let far = tree.make_dir("far");
        std::fs::write(far.join("name"), "Far\n").unwrap();
        let (local, remote) = ("ext4 /dev/sda", "nfs4 server:/export");
        let of_one = environment(&one, local);
        let renaming = environment(&other, local).replace("${1#/host}", "/not/$1");
        let without_tools = of_one.split("\n[host_paths.environment]").next().unwrap();
        for (what, source, receiver, block) in [
            (
                "a network",
                environment(&far, remote),
                String::new(),
                TranscriptBlock::OnNetwork,
            ),
            (
                "a name of no file there",
                String::new(),
                renaming,
                TranscriptBlock::NotConvertible,
            ),
            (
                "a receiver nobody can place",
                of_one.clone(),
                without_tools.to_owned(),
                TranscriptBlock::EnvironmentUnknown,
            ),
            (
                "a source nobody can place",
                without_tools.to_owned(),
                String::new(),
                TranscriptBlock::EnvironmentUnknown,
            ),
        ] {
            let tag = format!("continue-{}", what.replace(' ', "-"));
            let mut setup = Setup::start_with(&tag, source_in(&source), &receiver).await;
            setup.told("records/s.jsonl");
            let (place, found) = setup.place().await;
            assert_eq!(found, Some(block), "{what}");
            expect_error(setup.go_on("receiver", "Go on.", place).await, CHANGED);
            setup.nothing_opened(what).await;
            setup.harness.registry.terminate_all().await;
        }
        assert!(
            !far.join("looks").exists(),
            "a place on a network is not looked at"
        );
    }

    /// The environment is the one the window was launched in, whatever the
    /// profile's launches run in by now.
    #[tokio::test]
    async fn the_source_keeps_the_environment_it_was_launched_in() {
        let (_tree, one, _) = two_environments("continue-kept");
        let table = environment(&one, "ext4 /dev/sda");
        let mut setup = Setup::start_with("continue-kept", source_in(&table), &table).await;
        let path = setup.told("records/s.jsonl");
        std::fs::write(one.join("name"), "Two\n").unwrap();
        let (place, block) = setup.place().await;
        assert_eq!((place.environment.as_deref(), block), (Some("One"), None));
        assert_eq!(place.handed_path, Some(path), "converted for the other one");
        let kept = LaunchEnvironment {
            name: "One".to_owned(),
            home: format!("{}/home", one.display()),
        };
        let source = setup.source.clone();
        setup.until_kept(&source, "environment", &kept).await;
        setup.harness.registry.terminate_all().await;
    }
}
