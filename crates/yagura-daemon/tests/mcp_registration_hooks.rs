#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration tests: a registration that owns one top-level key of a JSON
//! hooks file it shares with the user's own entries (`json_entry` keyed by
//! `{server}`).
//!
//! The registration owns the entry `yagura` of that file: it is added by
//! `Register`, taken out by `Remove`, read back by the status check, and
//! rewritten to the current form when a window opens or the rows are listed
//! while the key is there. Every case runs a vendor-neutral fixture profile
//! (`tests/fixtures/profiles/json-entry-shared-file*.toml`) with its launch
//! command swapped for the `mcp_cli_stub` fixture and `home_dir` at a
//! temporary directory, so no user's settings are ever read or written.

use crate::common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::bins::mcp_cli_stub_path;
use common::{
    Harness, approver_base_config, empty_lookup, read_response, register_approver,
    registration_cwd_in, send, unique_temp_dir, write_profile,
};
use serde_json::{Value, json};
use yagura_daemon::DaemonConfig;
use yagura_daemon::config::REPORT_EXE_NAME;
use yagura_daemon::profile::ProfileOs;
use yagura_os::program::contains_cmd_metacharacter;
use yagura_protocol::{
    ClientMessage, DaemonMessage, McpRegistrationAction, McpRegistrationState,
    McpRegistrationStatusInfo, McpRegistrationStep,
};
use yagura_test_support::ipc::Connection;

/// The row run on the daemon's own host.
const HOST_PROFILE: &str = "json-entry-shared-file";
/// The row run in WSL, which converts paths and edits the files through file tools.
const WSL_PROFILE: &str = "json-entry-shared-file-wsl";
/// The host row whose hooks file is its own (`owned_file`): removing the registration deletes it.
const OWNED_HOST_PROFILE: &str = "json-entry-owned-file";
/// The WSL row of the owned file; its `replace` tool takes the operation as `{action}`.
const OWNED_WSL_PROFILE: &str = "json-entry-owned-file-wsl";

/// The identifier the fixture is placed under.
const PLACED_ID: &str = "example-cli";

const HOOKS_FILE: &str = ".example-cli/hooks.json";
/// The owned fixtures' hooks file, named after the default instance.
const OWNED_HOOKS_FILE: &str = ".example-cli/hooks-yagura.json";
const MCP_FILE: &str = ".example-cli/mcp.json";

/// What every door of the entry carries after the daemon path: the default instance's
/// registration name, which the cases register under.
const FOR_INSTANCE: &str = " --for-instance yagura";

/// Whether `profile` is a row run in WSL, through file tools.
fn is_wsl(profile: &str) -> bool {
    profile == WSL_PROFILE || profile == OWNED_WSL_PROFILE
}

/// Whether `profile` owns its hooks file.
fn is_owned(profile: &str) -> bool {
    profile == OWNED_HOST_PROFILE || profile == OWNED_WSL_PROFILE
}

/// The command an entry runs for `event` after the daemon path and instance: the `--hook`
/// door of the profile the entry was registered from.
fn hook_call(profile: &str, event: &str) -> String {
    format!("{FOR_INSTANCE} --hook {profile} {event}")
}

/// The command the fixture `profile` registers for `event`, with `daemon` as the daemon.
fn expected_call(profile: &str, daemon: &str, event: &str) -> String {
    format!("{daemon}{}", hook_call(profile, event))
}

/// How long a stubbed CLI stays alive when a case needs a live window: a
/// window that has exited no longer has a detector to ask.
const WINDOW_ALIVE_MS: &str = "8000";

/// The vocabulary of yagura's own entry. A user's entries in the seeds below
/// never use these names, so they can be told apart by key alone.
const YAGURA_KEYS: [&str; 11] = [
    "yagura",
    "BeforeTurn",
    "SessionStart",
    "AfterTool",
    "Stop",
    "matcher",
    "hooks",
    "type",
    "command",
    "timeout",
    "enabled",
];

// =============================================================================
// Fixture: the neutral profile with its launch command swapped for the stub
// =============================================================================

struct Layout {
    hooks_file: &'static str,
    profiles_dir: PathBuf,
    home_dir: PathBuf,
    state_dir: PathBuf,
    mcp_config_dir: PathBuf,
    report_dir: PathBuf,
    bridge: PathBuf,
}

impl Layout {
    fn new(tag: &str) -> Self {
        Self::for_profile(tag, HOST_PROFILE)
    }

    /// The layout whose hooks file is the one `profile` registers.
    fn for_profile(tag: &str, profile: &str) -> Self {
        let root = unique_temp_dir(tag);
        let layout = Self {
            hooks_file: if is_owned(profile) {
                OWNED_HOOKS_FILE
            } else {
                HOOKS_FILE
            },
            profiles_dir: root.join("profiles"),
            home_dir: root.join("home"),
            state_dir: root.join("stub-state"),
            mcp_config_dir: root.join("mcp"),
            report_dir: root.join("state").join("bin"),
            bridge: root.join("bridge").join(if cfg!(windows) {
                "yagura-mcp.exe"
            } else {
                "yagura-mcp"
            }),
        };
        for dir in [
            &layout.profiles_dir,
            &layout.home_dir,
            &layout.state_dir,
            &layout.mcp_config_dir,
        ] {
            std::fs::create_dir_all(dir).expect("create fixture dir");
        }
        std::fs::write(layout.state_dir.join("registry.json"), "{}").expect("seed registry");
        layout
    }

    fn hooks_path(&self) -> PathBuf {
        self.home_dir.join(self.hooks_file)
    }

    fn mcp_path(&self) -> PathBuf {
        self.home_dir.join(MCP_FILE)
    }

    fn write_hooks(&self, text: &str) {
        let path = self.hooks_path();
        std::fs::create_dir_all(path.parent().unwrap()).expect("create config dir");
        std::fs::write(path, text).expect("write hooks file");
    }

    fn read_hooks(&self) -> String {
        std::fs::read_to_string(self.hooks_path()).expect("read hooks file")
    }

    fn hooks_value(&self) -> Value {
        parse(&self.read_hooks())
    }

    /// The daemon path the entry is expected to run for `profile`: the report
    /// folder's daemon, as the CLI's own operating system sees the path.
    fn expected_daemon(&self, profile: &str) -> String {
        let path = self.report_dir.join(REPORT_EXE_NAME);
        let path = path.to_str().expect("report path is UTF-8");
        if is_wsl(profile) {
            // The stub's `probe` stands in for the path conversion tool.
            format!("/probed{}", path.replace('\\', "/"))
        } else {
            path.to_string()
        }
    }

    /// The command the entry is expected to run for `event`.
    fn expected_command(&self, profile: &str, event: &str) -> String {
        expected_call(profile, &self.expected_daemon(profile), event)
    }
}

fn str_array(items: &[&str]) -> toml::Value {
    toml::Value::Array(
        items
            .iter()
            .map(|item| toml::Value::String((*item).to_string()))
            .collect(),
    )
}

/// The fixture `profile` with only the parts that would reach a real CLI
/// replaced: the launch command, and for the WSL row the path conversion and file
/// tools. `alive_ms` keeps every stub call (and so a launched window) alive
/// that long before it does anything.
fn fixture_profile(profile: &str, layout: &Layout, alive_ms: Option<&str>) -> String {
    let stub = mcp_cli_stub_path();
    let stub = stub.to_str().expect("stub path is UTF-8");
    let home = layout.home_dir.to_str().expect("home is UTF-8");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/profiles")
        .join(format!("{profile}.toml"));
    let mut root: toml::Table = std::fs::read_to_string(&fixture)
        .unwrap_or_else(|err| panic!("read the fixture {}: {err}", fixture.display()))
        .parse()
        .expect("the fixture profile is TOML");
    let mut command = toml::Table::new();
    command.insert("default".into(), str_array(&[stub]));
    root.insert("command".into(), toml::Value::Table(command));

    if is_wsl(profile) {
        let fixture_tools = root
            .get("host_paths")
            .and_then(toml::Value::as_table)
            .filter(|tools| tools.contains_key("read"))
            .expect("the WSL row edits its settings through file tools");
        let mut host_paths = toml::Table::new();
        if let Some(absent_exit) = fixture_tools.get("absent_exit") {
            host_paths.insert("absent_exit".into(), absent_exit.clone());
        }
        host_paths.insert("convert".into(), str_array(&[stub, "probe", "{path}"]));
        let file_arg = format!("{home}/{{file}}");
        host_paths.insert(
            "read".into(),
            str_array(&[stub, "file-read", file_arg.as_str()]),
        );
        // A fixture that spells `{action}` hands it to the stand-in, which deletes on `delete`.
        let takes_action = fixture_tools
            .get("replace")
            .and_then(toml::Value::as_array)
            .is_some_and(|argv| argv.iter().any(|arg| arg.as_str() == Some("{action}")));
        let mut replace = vec![stub, "file-replace", file_arg.as_str()];
        if takes_action {
            replace.push("{action}");
        }
        host_paths.insert("replace".into(), str_array(&replace));
        root.insert("host_paths".into(), toml::Value::Table(host_paths));
    }

    let mut env = toml::Table::new();
    let mcp_path = layout.mcp_path();
    let mut pairs = vec![
        (
            "MCP_CLI_STUB_STATE_DIR",
            layout.state_dir.to_str().expect("UTF-8").to_string(),
        ),
        (
            "MCP_CLI_STUB_JSON_CONFIG_PATH",
            mcp_path.to_str().expect("UTF-8").to_string(),
        ),
    ];
    if let Some(ms) = alive_ms {
        pairs.push(("MCP_CLI_STUB_DELAY_MS", ms.to_string()));
    }
    for (key, value) in pairs {
        env.insert(key.into(), toml::Value::String(value));
    }
    root.insert("env".into(), toml::Value::Table(env));
    toml::to_string(&root).expect("serialize the fixture profile")
}

fn is_file(path: &Path) -> bool {
    path.is_file()
}

fn place_profile(profile: &str, layout: &Layout, alive_ms: Option<&str>) {
    write_profile(
        &layout.profiles_dir,
        PLACED_ID,
        &fixture_profile(profile, layout, alive_ms),
    );
}

async fn start(tag: &str, profile: &str, layout: &Layout) -> Harness {
    start_with(tag, profile, layout, hooks_config(layout)).await
}

async fn start_with(tag: &str, profile: &str, layout: &Layout, config: DaemonConfig) -> Harness {
    place_profile(profile, layout, None);
    Harness::start(tag, config).await
}

fn hooks_config(layout: &Layout) -> DaemonConfig {
    DaemonConfig {
        profiles_dir: Some(layout.profiles_dir.clone()),
        home_dir: Some(layout.home_dir.clone()),
        registration_cwd: registration_cwd_in(layout.home_dir.parent().expect("home has a parent")),
        instance_id: None,
        mcp_bridge: Some(layout.bridge.clone()),
        mcp_config_dir: Some(layout.mcp_config_dir.clone()),
        report_dir: Some(layout.report_dir.clone()),
        mcp_registration_timeout: Duration::from_secs(20),
        mcp_registration_max_output_bytes: 1 << 20,
        mcp_registration_status_max_concurrent: 2,
        host_os: ProfileOs::host(),
        program_lookup: empty_lookup(),
        program_is_executable: is_file,
        default_shell: None,
        ..approver_base_config()
    }
}

async fn approver_connection(h: &Harness) -> Connection {
    let mut client = h.connect().await;
    register_approver(&mut client).await;
    client
}

/// The steps of a registration change, for a failure message: which step
/// failed (the last one), how it ran, how it exited and what it printed.
struct Steps(Vec<McpRegistrationStep>);

impl std::fmt::Display for Steps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "the steps that ran, the failed one last:")?;
        for step in &self.0 {
            writeln!(
                f,
                "  argv {:?}, exit code {:?}, output {:?}",
                step.argv, step.exit_code, step.output
            )?;
        }
        Ok(())
    }
}

impl Steps {
    /// Every step's argv and output as one text, to look for a phrase or an argument.
    fn text(&self) -> String {
        self.0
            .iter()
            .map(|step| format!("{:?} {}", step.argv, step.output))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Runs a registration change and returns its result's error, status and steps.
async fn run_action(
    client: &mut Connection,
    action: McpRegistrationAction,
    request_id: u64,
) -> (Option<String>, McpRegistrationStatusInfo, Steps) {
    send(
        client,
        &ClientMessage::RunMcpRegistration {
            profile: PLACED_ID.to_string(),
            action,
            request_id,
        },
    )
    .await;
    match read_response(client).await {
        DaemonMessage::McpRegistrationRequested { .. } => {}
        other => panic!("expected mcp_registration_requested, got {other:?}"),
    }
    match read_response(client).await {
        DaemonMessage::McpRegistrationResult {
            error,
            status,
            steps,
            ..
        } => (error, status, Steps(steps)),
        other => panic!("expected mcp_registration_result, got {other:?}"),
    }
}

/// The state a fresh listing reports for the one profile.
async fn listed_state(client: &mut Connection, request_id: u64) -> McpRegistrationState {
    listed_status(client, request_id).await.state
}

/// The status a fresh listing pushes for the one profile.
async fn listed_status(client: &mut Connection, request_id: u64) -> McpRegistrationStatusInfo {
    send(client, &ClientMessage::ListMcpRegistrations { request_id }).await;
    match read_response(client).await {
        DaemonMessage::McpRegistrationsListed { rows, .. } => {
            assert_eq!(rows.len(), 1, "{rows:?}");
        }
        other => panic!("expected mcp_registrations_listed, got {other:?}"),
    }
    match read_response(client).await {
        DaemonMessage::McpRegistrationStatus { status, .. } => status,
        other => panic!("expected mcp_registration_status, got {other:?}"),
    }
}

// =============================================================================
// Reading the edited file
// =============================================================================

/// A user's hooks file: keys deliberately neither sorted nor grouped, so an
/// edit that rebuilds the document through a sorted map is visible.
const SEED_HOOKS: &str = "{\n\
  \"zeta\": {\"on_stop\": [{\"run\": \"/bin/zeta\", \"wait\": 5}], \"active\": false},\n\
  \"alpha\": {\"b_second\": 1, \"a_first\": [3, 2, 1]},\n\
  \"mid\": \"plain\"\n\
}\n";

fn parse(text: &str) -> Value {
    serde_json::from_str(text)
        .unwrap_or_else(|err| panic!("the file must stay valid JSON: {err}\n{text}"))
}

/// Every object key of `text`, in the order they are written. serde_json's
/// map here is sorted, so only the text itself can show an order.
fn key_sequence(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut keys = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '"' {
            i += 1;
            continue;
        }
        let mut literal = String::new();
        i += 1;
        while i < chars.len() && chars[i] != '"' {
            if chars[i] == '\\' && i + 1 < chars.len() {
                i += 1;
            }
            literal.push(chars[i]);
            i += 1;
        }
        i += 1;
        let mut j = i;
        while j < chars.len() && chars[j].is_whitespace() {
            j += 1;
        }
        if chars.get(j) == Some(&':') {
            keys.push(literal);
        }
    }
    keys
}

fn without_yagura_vocabulary(keys: Vec<String>) -> Vec<String> {
    keys.into_iter()
        .filter(|key| !YAGURA_KEYS.contains(&key.as_str()))
        .collect()
}

fn object_without_yagura(value: &Value) -> Value {
    let mut copy = value.clone();
    copy.as_object_mut().expect("an object").remove("yagura");
    copy
}

fn keys_of(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect()
}

fn set_of(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn assert_handler(handler: &Value, command: &str, context: &str) {
    assert_eq!(
        keys_of(handler),
        set_of(&["type", "command", "timeout"]),
        "{context}: handler keys: {handler}"
    );
    assert_eq!(handler["type"], "command", "{context}");
    assert_eq!(handler["command"], command, "{context}");
    assert!(
        handler["timeout"].as_u64().is_some_and(|secs| secs > 0),
        "{context}: a positive timeout in seconds: {handler}"
    );
}

/// The shape the fixture's entry takes: one call of the profile's `--hook` door per event,
/// as the profile's entry template writes them, the after-tool event wrapped in a matcher
/// group. Nothing else is written.
fn assert_yagura_entry(file: &Value, profile: &str, daemon: &str) {
    let entry = file
        .get("yagura")
        .unwrap_or_else(|| panic!("the file has a yagura entry: {file}"));
    assert_eq!(
        keys_of(entry),
        set_of(&["BeforeTurn", "AfterTool", "SessionStart", "Stop"]),
        "the running events, the start-up door and the stop are used: {entry}"
    );
    let call = |event: &str| expected_call(profile, daemon, event);
    let pre = entry["BeforeTurn"].as_array().expect("an array");
    assert_eq!(pre.len(), 1, "{entry}");
    assert_handler(&pre[0], &call("BeforeTurn"), "BeforeTurn");

    let start = entry["SessionStart"].as_array().expect("an array");
    assert_eq!(start.len(), 1, "{entry}");
    assert_handler(&start[0], &call("SessionStart"), "SessionStart");

    let stop = entry["Stop"].as_array().expect("an array");
    assert_eq!(stop.len(), 1, "{entry}");
    assert_handler(&stop[0], &call("Stop"), "Stop");

    let post = entry["AfterTool"].as_array().expect("an array");
    assert_eq!(post.len(), 1, "{entry}");
    assert_eq!(
        keys_of(&post[0]),
        set_of(&["matcher", "hooks"]),
        "AfterTool is wrapped in a matcher group: {entry}"
    );
    assert_eq!(post[0]["matcher"], "*", "{entry}");
    let handlers = post[0]["hooks"].as_array().expect("an array");
    assert_eq!(handlers.len(), 1, "{entry}");
    assert_handler(&handlers[0], &call("AfterTool"), "AfterTool");
}

fn write_value(layout: &Layout, value: &Value) {
    layout.write_hooks(&serde_json::to_string_pretty(value).expect("serialize"));
}

// =============================================================================
// Registration writes, keeps and removes the entry
// =============================================================================

async fn register_then_remove_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;
    let original = parse(SEED_HOOKS);
    let original_keys = key_sequence(SEED_HOOKS);

    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");

    let registered_text = layout.read_hooks();
    let registered = parse(&registered_text);
    assert_yagura_entry(&registered, profile, &layout.expected_daemon(profile));
    assert_eq!(
        object_without_yagura(&registered),
        original,
        "the user's own entries keep their content"
    );
    assert_eq!(
        without_yagura_vocabulary(key_sequence(&registered_text)),
        original_keys,
        "the user's own entries keep the order they were written in:\n{registered_text}"
    );
    assert_eq!(
        key_sequence(&registered_text)
            .iter()
            .filter(|key| key.as_str() == "yagura")
            .count(),
        1
    );

    let (error, status, steps) = run_action(&mut approver, McpRegistrationAction::Remove, 2).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(
        status.state,
        McpRegistrationState::NotRegistered,
        "{status:?}"
    );

    let removed_text = layout.read_hooks();
    assert_eq!(parse(&removed_text), original, "only yagura's entry goes");
    assert_eq!(
        key_sequence(&removed_text),
        original_keys,
        "the user's order is still as written after removal:\n{removed_text}"
    );
}

#[tokio::test]
async fn registering_the_host_row_adds_only_its_entry_and_removing_takes_only_that_away() {
    register_then_remove_case(HOST_PROFILE, "json-entry-hooks-host").await;
}

#[tokio::test]
async fn registering_the_wsl_row_adds_only_its_entry_and_removing_takes_only_that_away() {
    register_then_remove_case(WSL_PROFILE, "json-entry-hooks-wsl").await;
}

async fn creates_the_file_case(profile: &str, tag: &str) {
    let layout = Layout::for_profile(tag, profile);
    assert!(!layout.hooks_path().exists(), "the case starts without it");
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;

    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");
    let created = layout.hooks_value();
    assert_eq!(keys_of(&created), set_of(&["yagura"]));
    assert_yagura_entry(&created, profile, &layout.expected_daemon(profile));

    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Remove, 2).await;
    assert_eq!(error, None, "{steps}");
    if is_owned(profile) {
        assert!(
            !layout.hooks_path().exists(),
            "an owned file left holding nothing is deleted: {}",
            layout.hooks_path().display()
        );
        assert!(steps.text().contains("then deleted"), "{steps}");
    } else if layout.hooks_path().exists() {
        assert!(
            layout
                .hooks_value()
                .as_object()
                .is_some_and(serde_json::Map::is_empty),
            "nothing of yagura's is left behind"
        );
    }
}

#[tokio::test]
async fn registering_the_host_row_creates_a_missing_hooks_file() {
    creates_the_file_case(HOST_PROFILE, "json-entry-hooks-create-host").await;
}

/// The file holds commands a CLI will run, so a new one is the owner's alone.
#[cfg(unix)]
#[tokio::test]
async fn a_newly_created_hooks_file_is_readable_and_writable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let layout = Layout::new("json-entry-hooks-create-mode");
    let h = start("json-entry-hooks-create-mode", HOST_PROFILE, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;

    assert_eq!(error, None, "{steps}");
    let mode = std::fs::metadata(layout.hooks_path())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "mode was {mode:o}");
}

#[tokio::test]
async fn registering_the_wsl_row_creates_a_missing_hooks_file() {
    creates_the_file_case(WSL_PROFILE, "json-entry-hooks-create-wsl").await;
}

#[tokio::test]
async fn removing_the_host_row_deletes_the_owned_hooks_file_it_created() {
    creates_the_file_case(OWNED_HOST_PROFILE, "json-entry-hooks-owned-host").await;
}

#[tokio::test]
async fn removing_the_wsl_row_deletes_the_owned_hooks_file_it_created() {
    creates_the_file_case(OWNED_WSL_PROFILE, "json-entry-hooks-owned-wsl").await;
}

/// An Update takes the entry out and writes it again, so the file passes through an empty
/// object; only a Remove deletes, so no step deletes and the file ends holding the entry.
async fn update_keeps_the_owned_file_case(profile: &str, tag: &str) {
    let layout = Layout::for_profile(tag, profile);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");

    let (error, status, steps) = run_action(&mut approver, McpRegistrationAction::Update, 2).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");
    let text = steps.text();
    for phrase in [
        "then deleted",
        "could not be deleted",
        "whether it was deleted",
    ] {
        assert!(!text.contains(phrase), "an Update deletes nothing: {steps}");
    }
    assert!(
        !steps
            .0
            .iter()
            .any(|step| step.argv.iter().any(|arg| arg == "delete")),
        "no step asks a tool to delete: {steps}"
    );
    assert_yagura_entry(
        &layout.hooks_value(),
        profile,
        &layout.expected_daemon(profile),
    );
}

#[tokio::test]
async fn updating_the_host_row_keeps_its_owned_hooks_file() {
    update_keeps_the_owned_file_case(OWNED_HOST_PROFILE, "json-entry-hooks-update-host").await;
}

#[tokio::test]
async fn updating_the_wsl_row_keeps_its_owned_hooks_file() {
    update_keeps_the_owned_file_case(OWNED_WSL_PROFILE, "json-entry-hooks-update-wsl").await;
}

/// Starts the owned WSL row with its placed profile edited by `edit`, to give its file tools
/// a shape the fixtures do not have.
async fn start_owned_wsl_edited(
    tag: &str,
    layout: &Layout,
    edit: impl FnOnce(&mut toml::Table),
) -> Harness {
    let mut root: toml::Table = fixture_profile(OWNED_WSL_PROFILE, layout, None)
        .parse()
        .expect("the placed profile is TOML");
    edit(&mut root);
    write_profile(
        &layout.profiles_dir,
        PLACED_ID,
        &toml::to_string(&root).expect("serialize the edited profile"),
    );
    Harness::start(tag, hooks_config(layout)).await
}

/// Registers, then removes, and returns the Remove's steps; the emptied file is left for the
/// caller to look at.
async fn remove_the_owned_wsl_row(h: &Harness) -> Steps {
    let mut approver = approver_connection(h).await;
    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    let (error, status, steps) = run_action(&mut approver, McpRegistrationAction::Remove, 2).await;
    assert_eq!(
        error, None,
        "a file left in place is not a failure: {steps}"
    );
    assert_eq!(
        status.state,
        McpRegistrationState::NotRegistered,
        "{status:?}"
    );
    steps
}

fn assert_left_empty_and_not_reported_deleted(layout: &Layout, steps: &Steps) {
    assert!(
        !steps.text().contains("then deleted"),
        "a file that is still there is not reported deleted: {steps}"
    );
    assert_eq!(
        layout.hooks_value(),
        json!({}),
        "the file stays, holding what Remove wrote"
    );
}

/// A replace tool that does not take `{action}` cannot be asked to delete, so the file stays
/// and the step says so.
#[tokio::test]
async fn removing_a_row_whose_replace_tool_cannot_delete_leaves_the_file_and_says_so() {
    let tag = "json-entry-hooks-owned-no-delete-tool";
    let layout = Layout::for_profile(tag, OWNED_WSL_PROFILE);
    let h = start_owned_wsl_edited(tag, &layout, |root| {
        let replace = root
            .get_mut("host_paths")
            .and_then(toml::Value::as_table_mut)
            .and_then(|tools| tools.get_mut("replace"))
            .and_then(toml::Value::as_array_mut)
            .expect("the WSL row has a replace tool");
        replace.retain(|arg| arg.as_str() != Some("{action}"));
    })
    .await;

    let steps = remove_the_owned_wsl_row(&h).await;

    assert_left_empty_and_not_reported_deleted(&layout, &steps);
    assert!(
        steps
            .text()
            .contains("stays, since the profile's replace tool cannot delete it"),
        "{steps}"
    );
}

/// A delete tool that exits `0` and leaves the file is found out by reading the file again.
#[tokio::test]
async fn removing_a_row_whose_delete_tool_leaves_the_file_says_it_could_not_be_deleted() {
    let tag = "json-entry-hooks-owned-delete-keeps";
    let layout = Layout::for_profile(tag, OWNED_WSL_PROFILE);
    let h = start_owned_wsl_edited(tag, &layout, |root| {
        root.get_mut("env")
            .and_then(toml::Value::as_table_mut)
            .expect("the placed profile has an env table")
            .insert(
                "MCP_CLI_STUB_DELETE_KEEPS_FILE".into(),
                toml::Value::String("1".into()),
            );
    })
    .await;

    let steps = remove_the_owned_wsl_row(&h).await;

    assert_left_empty_and_not_reported_deleted(&layout, &steps);
    assert!(
        steps
            .text()
            .contains("holds nothing else but could not be deleted"),
        "{steps}"
    );
}

/// A hooks file that is a link is the user's arrangement: the link stays and the file it
/// points to is left holding what Remove wrote.
#[cfg(unix)]
#[tokio::test]
async fn removing_the_owned_row_does_not_delete_a_hooks_file_that_is_a_symlink() {
    let tag = "json-entry-hooks-owned-symlink";
    let layout = Layout::for_profile(tag, OWNED_HOST_PROFILE);
    let target = layout.home_dir.join("dotfiles").join("hooks.json");
    std::fs::create_dir_all(target.parent().unwrap()).expect("create the target dir");
    std::fs::write(&target, "{}\n").expect("write the target");
    std::fs::create_dir_all(layout.hooks_path().parent().unwrap()).expect("create config dir");
    std::os::unix::fs::symlink(&target, layout.hooks_path()).expect("symlink");
    let h = start(tag, OWNED_HOST_PROFILE, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");

    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Remove, 2).await;
    assert_eq!(
        error, None,
        "a link left in place is not a failure: {steps}"
    );
    assert!(
        std::fs::symlink_metadata(layout.hooks_path())
            .expect("the link is still there")
            .file_type()
            .is_symlink()
    );
    assert_eq!(parse(&std::fs::read_to_string(&target).unwrap()), json!({}));
}

async fn replaces_a_stale_entry_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    let mut seed = parse(SEED_HOOKS);
    seed["yagura"] = json!({
        "BeforeTurn": [{"type": "command", "command": "/old/place/yagura-daemon", "timeout": 1}]
    });
    write_value(&layout, &seed);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;

    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");
    let registered = layout.hooks_value();
    assert_yagura_entry(&registered, profile, &layout.expected_daemon(profile));
    assert_eq!(object_without_yagura(&registered), parse(SEED_HOOKS));
}

#[tokio::test]
async fn registering_replaces_an_older_yagura_entry_of_the_host_row() {
    replaces_a_stale_entry_case(HOST_PROFILE, "json-entry-hooks-stale-host").await;
}

#[tokio::test]
async fn registering_replaces_an_older_yagura_entry_of_the_wsl_row() {
    replaces_a_stale_entry_case(WSL_PROFILE, "json-entry-hooks-stale-wsl").await;
}

async fn broken_file_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    let broken = "{ \"zeta\": [1, 2,\n  not json at all";
    layout.write_hooks(broken);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, status, _) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;

    assert!(
        error.is_some(),
        "a hooks file that is not JSON must fail the registration: {status:?}"
    );
    assert_ne!(status.state, McpRegistrationState::Registered, "{status:?}");
    assert_eq!(
        layout.read_hooks(),
        broken,
        "a file that cannot be edited safely is left byte for byte as it was"
    );
}

#[tokio::test]
async fn a_hooks_file_that_is_not_json_fails_the_host_registration_and_is_left_as_it_was() {
    broken_file_case(HOST_PROFILE, "json-entry-hooks-broken-host").await;
}

#[tokio::test]
async fn a_hooks_file_that_is_not_json_fails_the_wsl_registration_and_is_left_as_it_was() {
    broken_file_case(WSL_PROFILE, "json-entry-hooks-broken-wsl").await;
}

// =============================================================================
// The command is the report folder's daemon, written so no shell reinterprets it
// =============================================================================

#[tokio::test]
async fn the_entry_runs_the_report_folders_daemon_by_an_absolute_path_free_of_shell_characters() {
    for (profile, tag) in [
        (HOST_PROFILE, "json-entry-hooks-cmd-host"),
        (WSL_PROFILE, "json-entry-hooks-cmd-wsl"),
    ] {
        let layout = Layout::new(tag);
        let h = start(tag, profile, &layout).await;
        let mut approver = approver_connection(&h).await;
        let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
        assert_eq!(error, None, "{profile}: {steps}");

        let file = layout.hooks_value();
        let command = file["yagura"]["BeforeTurn"][0]["command"]
            .as_str()
            .expect("a command string")
            .to_string();
        assert_eq!(
            command,
            layout.expected_command(profile, "BeforeTurn"),
            "{profile}"
        );
        let door = file["yagura"]["SessionStart"][0]["command"]
            .as_str()
            .expect("a command string");
        assert!(
            door.starts_with(command.split(" --").next().unwrap())
                && !contains_cmd_metacharacter(door)
                && !door.contains('"'),
            "{profile}: {door:?} runs the same daemon and needs no quoting"
        );
        assert!(
            !contains_cmd_metacharacter(&command) && !command.contains('"'),
            "{profile}: {command:?} must not need quoting"
        );
        if profile == WSL_PROFILE {
            assert!(
                command.starts_with('/'),
                "{profile}: a path on the Linux side: {command:?}"
            );
        } else {
            assert!(
                Path::new(&command).is_absolute(),
                "{profile}: {command:?} must not depend on PATH"
            );
        }
        let raw = layout.read_hooks();
        if cfg!(windows) && profile == HOST_PROFILE {
            assert!(
                raw.contains("\\\\"),
                "backslashes are escaped in the JSON text: {raw}"
            );
        }
    }
}

// =============================================================================
// The registration state includes the entry
// =============================================================================

type Tamper = Box<dyn Fn(&Layout, &mut Value)>;

async fn state_follows_entry_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;
    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");
    let registered_text = layout.read_hooks();
    assert_eq!(
        listed_state(&mut approver, 2).await,
        McpRegistrationState::Registered
    );

    // Without this instance's own key there is nothing the user agreed to have rewritten.
    let mut gone = parse(&registered_text);
    gone.as_object_mut().unwrap().remove("yagura");
    write_value(&layout, &gone);
    let gone_text = layout.read_hooks();
    assert_ne!(
        listed_state(&mut approver, 3).await,
        McpRegistrationState::Registered,
        "the yagura entry is gone, so the row is not registered"
    );
    assert_eq!(
        layout.read_hooks(),
        gone_text,
        "a file without this instance's key is not written"
    );
    layout.write_hooks(&registered_text);
    assert_eq!(
        listed_state(&mut approver, 4).await,
        McpRegistrationState::Registered,
        "restoring the file restores the state"
    );

    // The key is there, so whatever its entry holds is rewritten to the current form.
    let tampers: Vec<(&str, Tamper)> = vec![
        (
            "the command points at another daemon",
            Box::new(|_, file| {
                let other = "/elsewhere/yagura-daemon";
                file["yagura"]["BeforeTurn"][0]["command"] = json!(other);
                file["yagura"]["AfterTool"][0]["hooks"][0]["command"] = json!(other);
            }),
        ),
        (
            "BeforeTurn is missing",
            Box::new(|_, file| {
                file["yagura"].as_object_mut().unwrap().remove("BeforeTurn");
            }),
        ),
        (
            "AfterTool is missing",
            Box::new(|_, file| {
                file["yagura"].as_object_mut().unwrap().remove("AfterTool");
            }),
        ),
        (
            "SessionStart is missing",
            Box::new(|_, file| {
                file["yagura"]
                    .as_object_mut()
                    .unwrap()
                    .remove("SessionStart");
            }),
        ),
        (
            "BeforeTurn still holds the two handlers of the older form",
            Box::new(|_, file| {
                let older = file["yagura"]["BeforeTurn"][0].clone();
                file["yagura"]["BeforeTurn"]
                    .as_array_mut()
                    .unwrap()
                    .push(older);
            }),
        ),
        (
            "the start-up door points at another daemon",
            Box::new(|_, file| {
                file["yagura"]["SessionStart"][0]["command"] =
                    json!("/elsewhere/yagura-daemon --deliver-context");
            }),
        ),
        (
            "only one of the two commands differs",
            Box::new(|_, file| {
                file["yagura"]["AfterTool"][0]["hooks"][0]["command"] =
                    json!("/elsewhere/yagura-daemon");
            }),
        ),
    ];
    for (round, (what, tamper)) in (5u64..).zip(tampers) {
        let mut file = parse(&registered_text);
        tamper(&layout, &mut file);
        write_value(&layout, &file);
        let status = listed_status(&mut approver, round * 10).await;
        let rewritten = layout.hooks_value();
        assert_yagura_entry(&rewritten, profile, &layout.expected_daemon(profile));
        assert_eq!(
            object_without_yagura(&rewritten),
            parse(SEED_HOOKS),
            "{what}: the user's own entries are left as they were"
        );
        assert_eq!(
            status.state,
            McpRegistrationState::Registered,
            "{what}: the listing rewrote the entry, so the row is registered: {status:?}"
        );
    }

    std::fs::remove_file(layout.hooks_path()).expect("remove the hooks file");
    assert_ne!(
        listed_state(&mut approver, 100).await,
        McpRegistrationState::Registered,
        "no hooks file"
    );
    layout.write_hooks(&registered_text);
    layout.write_hooks("not json");
    assert_ne!(
        listed_state(&mut approver, 101).await,
        McpRegistrationState::Registered,
        "a hooks file that is not JSON"
    );
}

#[tokio::test]
async fn the_host_row_is_registered_while_its_hooks_entry_holds_or_the_listing_rewrites_it() {
    state_follows_entry_case(HOST_PROFILE, "json-entry-state-host").await;
}

#[tokio::test]
async fn the_wsl_row_is_registered_while_its_hooks_entry_holds_or_the_listing_rewrites_it() {
    state_follows_entry_case(WSL_PROFILE, "json-entry-state-wsl").await;
}

async fn missing_hooks_file_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, profile, &layout).await;
    let mut approver = approver_connection(&h).await;
    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");

    std::fs::remove_file(layout.hooks_path()).expect("remove the hooks file");
    let status = listed_status(&mut approver, 2).await;
    assert_eq!(
        status.state,
        McpRegistrationState::Differs,
        "{profile}: a missing hooks file is a missing entry, not an unreadable file: {status:?}"
    );
    assert_eq!(status.differs_in, vec!["yagura".to_string()], "{profile}");
}

#[tokio::test]
async fn the_host_row_differs_in_its_entry_once_the_hooks_file_is_gone() {
    missing_hooks_file_case(HOST_PROFILE, "json-entry-missing-hooks-host").await;
}

#[tokio::test]
async fn the_wsl_row_differs_in_its_entry_once_the_read_tool_reports_the_hooks_file_absent() {
    missing_hooks_file_case(WSL_PROFILE, "json-entry-missing-hooks-wsl").await;
}

#[tokio::test]
async fn without_a_report_folder_the_entry_cannot_be_written_and_the_row_differs_in_it() {
    let tag = "json-entry-hooks-no-report-folder";
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let config = DaemonConfig {
        report_dir: None,
        ..hooks_config(&layout)
    };
    let h = start_with(tag, HOST_PROFILE, &layout, config).await;
    let mut approver = approver_connection(&h).await;

    let (error, _, _) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert!(
        error.is_some(),
        "no daemon path can be written into the hooks file"
    );
    assert_eq!(
        layout.read_hooks(),
        SEED_HOOKS,
        "the hooks file is left as it was"
    );
    let status = listed_status(&mut approver, 2).await;
    assert_eq!(
        status.state,
        McpRegistrationState::Differs,
        "the CLI holds the bridge but the entry can never hold: {status:?}"
    );
    assert_eq!(status.differs_in, vec!["yagura".to_string()]);
}

#[tokio::test]
async fn a_report_folder_whose_path_holds_a_space_is_written_by_a_spaceless_name_or_refused() {
    let tag = "json-entry-hooks-report-folder-space";
    let mut layout = Layout::new(tag);
    // A space would split the command a shell runs, and the CLI escapes any quotes.
    layout.report_dir = layout.home_dir.with_file_name("report folder").join("bin");
    std::fs::create_dir_all(&layout.report_dir).expect("create the report folder");
    let daemon = layout.report_dir.join(REPORT_EXE_NAME);
    std::fs::write(&daemon, b"stand-in daemon").expect("place the report daemon");
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, HOST_PROFILE, &layout).await;
    let mut approver = approver_connection(&h).await;

    let (error, status, steps) =
        run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    match yagura_os::spaceless_path(&daemon) {
        Ok(spaceless) => {
            assert_eq!(
                error, None,
                "a daemon with a spaceless name is registered: {steps}"
            );
            let command = layout.hooks_value()["yagura"]["BeforeTurn"][0]["command"]
                .as_str()
                .expect("a command string")
                .to_string();
            assert_eq!(
                command,
                format!("{spaceless}{}", hook_call(HOST_PROFILE, "BeforeTurn"))
            );
            assert!(!spaceless.contains(' '), "{spaceless:?}");
            assert_eq!(
                status.state,
                McpRegistrationState::Registered,
                "the entry is read back by the name it was written with: {status:?}"
            );
            assert_eq!(
                listed_state(&mut approver, 2).await,
                McpRegistrationState::Registered
            );
        }
        Err(refusal) => {
            let error = error.expect("a daemon path with no spaceless name is refused");
            assert!(
                error.contains(&refusal.to_string()),
                "the refusal says why: {error:?}"
            );
            assert_eq!(
                layout.read_hooks(),
                SEED_HOOKS,
                "the hooks file is left as it was"
            );
        }
    }
}

#[tokio::test]
async fn removing_fails_when_the_hooks_file_exists_but_cannot_be_read() {
    let tag = "json-entry-hooks-remove-unreadable";
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, HOST_PROFILE, &layout).await;
    let mut approver = approver_connection(&h).await;
    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");

    // A directory where the file belongs: present, but not readable as a file.
    std::fs::remove_file(layout.hooks_path()).expect("remove the hooks file");
    std::fs::create_dir(layout.hooks_path()).expect("create a directory at the hooks path");
    let (error, _, _) = run_action(&mut approver, McpRegistrationAction::Remove, 2).await;
    assert!(
        error.is_some(),
        "an unreadable hooks file is not a file that is already gone"
    );
    assert!(layout.hooks_path().is_dir());
}

// =============================================================================
// A window is expected to report while the entry is complete or can be rewritten
// =============================================================================

async fn open_window(client: &mut Connection) -> String {
    send(
        client,
        &ClientMessage::OpenWindowFromProfile {
            profile: PLACED_ID.to_string(),
            cwd: None,
            name: None,
            model: None,
            effort: None,
            on_name_taken: Default::default(),
        },
    )
    .await;
    match read_response(client).await {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!("expected window_opened, got {other:?}"),
    }
}

/// Opens a window from the profile with a CLI that stays alive for a while,
/// and reports whether the daemon expects it to send status reports. The
/// expectation is settled before the open is answered, so it is read once.
async fn window_expects_reports(
    h: &Harness,
    client: &mut Connection,
    profile: &str,
    layout: &Layout,
) -> bool {
    place_profile(profile, layout, Some(WINDOW_ALIVE_MS));
    let window_id = open_window(client).await;
    let entry = h.registry.get(&window_id).expect("the window is listed");
    let expected = entry.reports_expected();
    assert!(
        entry.has_detector(),
        "the window must still be running for the answer to mean anything"
    );
    place_profile(profile, layout, None);
    expected
}

async fn expectation_follows_entry_case(profile: &str, tag: &str) {
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, profile, &layout).await;
    let mut client = approver_connection(&h).await;

    assert!(
        !window_expects_reports(&h, &mut client, profile, &layout).await,
        "nothing is registered, so no report is to be expected"
    );

    let (error, status, steps) = run_action(&mut client, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");
    let registered_text = layout.read_hooks();
    assert!(
        window_expects_reports(&h, &mut client, profile, &layout).await,
        "the entry is in place, so the CLI will run it"
    );

    let mut incomplete = parse(&registered_text);
    incomplete["yagura"]
        .as_object_mut()
        .unwrap()
        .remove("AfterTool");
    write_value(&layout, &incomplete);
    assert!(
        window_keeps_hooks(&h, &mut client).await,
        "this instance's incomplete entry is rewritten at launch, so the window keeps its hooks"
    );
    assert_yagura_entry(
        &layout.hooks_value(),
        profile,
        &layout.expected_daemon(profile),
    );

    layout.write_hooks(&registered_text);
    assert!(
        window_expects_reports(&h, &mut client, profile, &layout).await,
        "restoring the entry restores the expectation"
    );

    // The expectation rests on the hooks entry alone: the MCP registration
    // being gone does not take it away.
    std::fs::remove_file(layout.mcp_path()).expect("remove the MCP settings file");
    assert!(
        window_expects_reports(&h, &mut client, profile, &layout).await,
        "the hooks entry is complete whatever the MCP registration says"
    );

    std::fs::remove_file(layout.hooks_path()).expect("remove the hooks file");
    assert!(
        !window_expects_reports(&h, &mut client, profile, &layout).await,
        "without the file there is no hook to wait for"
    );
}

#[tokio::test]
async fn a_host_window_is_expected_to_report_only_while_its_entry_is_complete_or_rewritten() {
    expectation_follows_entry_case(HOST_PROFILE, "json-entry-expect-host").await;
}

#[tokio::test]
async fn a_wsl_window_is_expected_to_report_only_while_its_entry_is_complete_or_rewritten() {
    expectation_follows_entry_case(WSL_PROFILE, "json-entry-expect-wsl").await;
}

/// Opens a window from the profile as placed now and tells whether its hooks reach it, from
/// the route settled at launch: unlike a live detector, it outlasts a CLI that exits at once.
async fn window_keeps_hooks(h: &Harness, client: &mut Connection) -> bool {
    let window_id = open_window(client).await;
    h.registry
        .get(&window_id)
        .expect("the window is listed")
        .delivers()
}

// =============================================================================
// An out-of-date entry of this instance is rewritten without the user's Update
// =============================================================================

/// The registered file as an older yagura wrote it: the same events, naming no instance.
fn older_form(registered_text: &str) -> String {
    let older = registered_text.replace(FOR_INSTANCE, "");
    assert_ne!(older, registered_text, "the older form must differ");
    older
}

#[tokio::test]
async fn opening_a_window_rewrites_this_instances_out_of_date_entry_and_the_window_keeps_its_hooks()
{
    let tag = "json-entry-rewrite-open";
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, HOST_PROFILE, &layout).await;
    let mut client = approver_connection(&h).await;
    let (error, _, steps) = run_action(&mut client, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    layout.write_hooks(&older_form(&layout.read_hooks()));

    place_profile(HOST_PROFILE, &layout, Some(WINDOW_ALIVE_MS));
    let window_id = open_window(&mut client).await;

    let rewritten = layout.hooks_value();
    assert_yagura_entry(
        &rewritten,
        HOST_PROFILE,
        &layout.expected_daemon(HOST_PROFILE),
    );
    assert_eq!(
        object_without_yagura(&rewritten),
        parse(SEED_HOOKS),
        "the user's own entries are left as they were"
    );
    let entry = h.registry.get(&window_id).expect("the window is listed");
    assert!(entry.delivers(), "the window takes delivery");
    assert!(entry.reports_expected(), "the window is expected to report");
}

#[tokio::test]
async fn listing_rewrites_this_instances_out_of_date_entry_and_still_shows_a_bridge_that_differs() {
    let tag = "json-entry-rewrite-list";
    let layout = Layout::new(tag);
    layout.write_hooks(SEED_HOOKS);
    let h = start(tag, HOST_PROFILE, &layout).await;
    let mut approver = approver_connection(&h).await;
    let (error, _, steps) = run_action(&mut approver, McpRegistrationAction::Register, 1).await;
    assert_eq!(error, None, "{steps}");
    let older = older_form(&layout.read_hooks());

    layout.write_hooks(&older);
    let status = listed_status(&mut approver, 2).await;
    let rewritten = layout.hooks_value();
    assert_yagura_entry(
        &rewritten,
        HOST_PROFILE,
        &layout.expected_daemon(HOST_PROFILE),
    );
    assert_eq!(object_without_yagura(&rewritten), parse(SEED_HOOKS));
    assert_eq!(status.state, McpRegistrationState::Registered, "{status:?}");

    // Rewriting the hooks does not hide that the MCP registration points elsewhere.
    let mut mcp: Value = parse(&std::fs::read_to_string(layout.mcp_path()).expect("read"));
    mcp["mcpServers"]["yagura"]["command"] = json!("/elsewhere/yagura-mcp");
    std::fs::write(layout.mcp_path(), mcp.to_string()).expect("write the MCP settings");
    layout.write_hooks(&older);
    let status = listed_status(&mut approver, 3).await;
    assert_yagura_entry(
        &layout.hooks_value(),
        HOST_PROFILE,
        &layout.expected_daemon(HOST_PROFILE),
    );
    assert_eq!(status.state, McpRegistrationState::Differs, "{status:?}");
    assert_eq!(status.differs_in, vec!["command".to_string()], "{status:?}");
}
