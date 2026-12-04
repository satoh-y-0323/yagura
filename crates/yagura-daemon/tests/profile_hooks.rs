#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration tests: what a profile's `[hooks]` table may say, and what the
//! profiles this repository ships say.
//!
//! An invalid table takes its profile out of the listing with one warning,
//! the same rule `[mcp]` follows. The shipped Claude Code profiles must map
//! Claude Code's hook events to status reports as the CLI's settings format
//! expects, each door handed the window's credentials file: that is an
//! external contract, so the shipped files are read as data and their JSON is
//! decoded.

use crate::common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use common::docs::{read_doc_verbatim, without_other_instances};
use common::{Harness, empty_lookup, launch_args_logged_in, read_response, send, write_profile};
use yagura_daemon::DaemonConfig;
use yagura_daemon::profile::{ProfileOs, parse_profile};
use yagura_os::program::ProgramLookup;
use yagura_protocol::{ClientMessage, DaemonMessage, ProfileInfo};
use yagura_test_support::ipc::Connection;
use yagura_test_support::paths::TempDir;
use yagura_test_support::process::{
    COMPOSER_CONTINUATION_PREFIX, COMPOSER_MARKER, COMPOSER_SEPARATOR,
};

fn is_file(path: &Path) -> bool {
    path.is_file()
}

fn daemon_config(profiles_dir: PathBuf, config_dir: Option<&Path>) -> DaemonConfig {
    DaemonConfig {
        profiles_dir: Some(profiles_dir),
        host_os: ProfileOs::host(),
        program_lookup: empty_lookup(),
        program_is_executable: is_file,
        default_shell: None,
        mcp_config_dir: config_dir.map(Path::to_path_buf),
        ..common::approver_base_config()
    }
}

async fn call_list_profiles(client: &mut Connection) -> (Vec<ProfileInfo>, Vec<String>) {
    send(client, &ClientMessage::ListProfiles).await;
    match read_response(client).await {
        DaemonMessage::ProfileList { profiles, warnings } => (profiles, warnings),
        other => panic!("expected profile_list, got {other:?}"),
    }
}

// =============================================================================
// Rejection of an invalid [hooks] table
// =============================================================================

#[tokio::test]
async fn an_invalid_hooks_table_takes_its_profile_out_of_the_listing_with_one_warning() {
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-invalid");
    let profiles_dir = tree.make_dir("profiles");
    let head = "schema = 1\ndisplay_name = \"X\"\n\n[command]\ndefault = [\"some-program\"]\n";
    write_profile(
        &profiles_dir,
        "hooks-ok",
        &format!(
            "{head}\n[hooks]\nconfig_file = \"{{}}\"\nargs = [\"--s\", \"{{hooks_config_file}}\"]\n"
        ),
    );
    let invalid = [
        ("hooks-no-args", "[hooks]\nconfig_file = \"x\"\n"),
        (
            "hooks-unknown-key",
            "[hooks]\nargs = [\"--x\"]\nbogus = 1\n",
        ),
        (
            "hooks-unknown-placeholder",
            "[hooks]\nargs = [\"--x\", \"{nope}\"]\n",
        ),
        (
            "hooks-file-placeholder-without-file",
            "[hooks]\nargs = [\"--s\", \"{hooks_config_file}\"]\n",
        ),
    ];
    for (id, table) in invalid {
        write_profile(&profiles_dir, id, &format!("{head}\n{table}"));
    }
    let h = Harness::start("profile-hooks-invalid", daemon_config(profiles_dir, None)).await;
    let mut client = h.connect().await;

    let (profiles, warnings) = call_list_profiles(&mut client).await;

    assert!(
        profiles.iter().any(|p| p.id == "hooks-ok"),
        "a valid [hooks] table must leave its profile listed: {profiles:?}"
    );
    for (id, _) in invalid {
        assert!(
            !profiles.iter().any(|p| p.id == id),
            "{id} must be left out of the listing: {profiles:?}"
        );
        let naming: Vec<_> = warnings.iter().filter(|w| w.contains(id)).collect();
        assert_eq!(
            naming.len(),
            1,
            "{id} must produce exactly one warning: {warnings:?}"
        );
    }
}

// =============================================================================
// The shipped Claude Code profiles
// =============================================================================

fn shipped_table(id: &str, name: &str) -> toml::Table {
    let source = read_doc_verbatim(&format!("../../profiles/{id}.toml"));
    let profile = parse_profile(id, &source)
        .unwrap_or_else(|err| panic!("bundled profile {id} must still parse: {err}"));
    let mut root: toml::Table = source.parse().expect("bundled profile is TOML");
    let mut table = match root.remove(name) {
        Some(toml::Value::Table(table)) => table,
        other => panic!("{id} must ship a [{name}] table, got {other:?}"),
    };
    // The texts as the profile resolves them (its time placeholders filled), not as written,
    // for a launch with no other instance to turn off.
    if let (Some(spec), "hooks") = (&profile.hooks, name) {
        table.insert(
            "args".to_string(),
            toml::Value::Array(
                spec.args
                    .iter()
                    .map(|arg| toml::Value::String(without_other_instances(arg)))
                    .collect(),
            ),
        );
        if let Some(content) = &spec.config_file {
            table.insert(
                "config_file".to_string(),
                toml::Value::String(without_other_instances(content)),
            );
        }
    }
    table
}

fn shipped_hooks_table(id: &str) -> toml::Table {
    shipped_table(id, "hooks")
}

/// The placeholder the shipped hook commands carry for the window's credentials file.
const CREDENTIALS_FILE: &str = "{credentials_file}";

/// A hook command running `program` with `door`, handed the credentials file
/// single-quoted, since the CLI runs the command through a shell.
fn hook_command(program: &str, credentials: &str, door: &str) -> String {
    format!("{program} --credentials '{credentials}' {door}")
}

/// Every hook of an event in a Claude Code `hooks` settings document, across all of its
/// groups, checking the document's shape on the way.
fn hooks_by_event(document: &str) -> BTreeMap<String, Vec<serde_json::Value>> {
    let value: serde_json::Value =
        serde_json::from_str(document).expect("the hooks settings must be valid JSON");
    let hooks = value["hooks"]
        .as_object()
        .expect("a top-level hooks object");
    assert_eq!(
        value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["deniedMcpServers", "hooks"]),
        "exactly the hooks and the denied servers keys: {value}"
    );
    let mut out = BTreeMap::new();
    for (event, groups) in hooks {
        let mut found = Vec::new();
        for group in groups
            .as_array()
            .expect("an event maps to an array of groups")
        {
            for hook in group["hooks"].as_array().expect("a group carries hooks") {
                assert_eq!(hook["type"], "command", "{event}: {hook}");
                assert!(hook["command"].is_string(), "{event}: {hook}");
                found.push(hook.clone());
            }
        }
        out.insert(event.clone(), found);
    }
    out
}

/// Each event's hook commands, sorted so the order the groups are written in is not part of
/// the contract.
fn commands_by_event(document: &str) -> BTreeMap<String, Vec<String>> {
    hooks_by_event(document)
        .into_iter()
        .map(|(event, hooks)| {
            let mut commands: Vec<String> = hooks
                .iter()
                .map(|hook| hook["command"].as_str().unwrap().to_string())
                .collect();
            commands.sort();
            (event, commands)
        })
        .collect()
}

/// The hooks the shipped profiles inject: the `--hook` door of each event `[hook_events]`
/// names (the status reports, the start of a turn's take, and the stops of `[interrupt]`),
/// the doors a window's CLI reads its inbox through (start-up context, and a wait that the
/// daemon answers when something arrives for a waiting CLI), the wait its wake file starts
/// again, and the answers that hand the CLI the wake file to watch without asking the
/// daemon (at start-up, and again whenever the CLI changes directory).
fn expected_commands(
    program: &str,
    profile: &str,
    credentials: &str,
) -> BTreeMap<String, Vec<String>> {
    let report =
        |event: &str| hook_command(program, credentials, &format!("--hook {profile} {event}"));
    let door = |name: &str| hook_command(program, credentials, &format!("--deliver-{name}"));
    let answer =
        |event: &str| hook_command(program, credentials, &format!("--print-answer {event}"));
    let mut expected: BTreeMap<String, Vec<String>> = [
        ("PreToolUse", vec![report("PreToolUse")]),
        ("PostToolUse", vec![report("PostToolUse")]),
        ("PermissionRequest", vec![report("PermissionRequest")]),
        ("StopFailure", vec![report("StopFailure")]),
        ("UserPromptSubmit", vec![report("UserPromptSubmit")]),
        (
            "SessionStart",
            vec![door("context"), door("wait"), answer("SessionStart")],
        ),
        ("CwdChanged", vec![answer("CwdChanged")]),
        ("FileChanged", vec![door("wait")]),
        ("Stop", vec![report("Stop"), door("wait")]),
    ]
    .into_iter()
    .map(|(event, commands)| (event.to_string(), commands))
    .collect();
    for commands in expected.values_mut() {
        commands.sort();
    }
    expected
}

#[test]
fn claude_code_ships_hooks_that_report_turn_start_approval_and_end() {
    let hooks = shipped_hooks_table("claude-code");
    let args: Vec<&str> = hooks["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(|v| v.as_str().expect("string arg"))
        .collect();
    assert_eq!(args, ["--settings", "{hooks_config_file}"]);
    let document = hooks["config_file"].as_str().expect("config_file");
    assert_eq!(
        commands_by_event(document),
        expected_commands("yagura-daemon", "claude-code", CREDENTIALS_FILE)
    );
}

#[test]
fn wsl_claude_code_ships_the_same_mapping_calling_the_windows_executable() {
    let hooks = shipped_hooks_table("wsl-claude-code");
    assert!(
        hooks.get("config_file").is_none(),
        "a Windows path is unreadable from the WSL CLI, so the JSON must be inline"
    );
    let args: Vec<&str> = hooks["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(|v| v.as_str().expect("string arg"))
        .collect();
    assert_eq!(args.len(), 2, "{args:?}");
    assert_eq!(args[0], "--settings");
    assert_eq!(
        commands_by_event(args[1]),
        expected_commands("yagura-daemon.exe", "wsl-claude-code", CREDENTIALS_FILE)
    );
}

/// The settings document each shipped Claude Code profile injects: a file for the host
/// profile, inline in the arguments for the WSL one.
fn shipped_documents() -> [(&'static str, &'static str, String); 2] {
    let host = shipped_hooks_table("claude-code");
    let wsl = shipped_hooks_table("wsl-claude-code");
    [
        (
            "claude-code",
            "yagura-daemon",
            host["config_file"]
                .as_str()
                .expect("config_file")
                .to_string(),
        ),
        (
            "wsl-claude-code",
            "yagura-daemon.exe",
            wsl["args"].as_array().expect("args")[1]
                .as_str()
                .expect("inline settings")
                .to_string(),
        ),
    ]
}

/// The profile's wake timeout, as the hook that waits must carry it.
const WAKE_TIMEOUT_SECS: u64 = 86_400;

/// The file the daemon writes to ask a window's CLI to wait again: the group that starts the
/// wait on its change matches it alone.
const WAKE_FILE_MATCHER: &str = "yagura_wake";

#[test]
fn the_hook_that_waits_for_the_daemon_is_asynchronous_and_outlives_a_long_idle() {
    for (id, program, document) in shipped_documents() {
        let wait = hook_command(program, CREDENTIALS_FILE, "--deliver-wait");
        let by_event = hooks_by_event(&document);
        for event in ["SessionStart", "Stop", "FileChanged"] {
            let hooks = by_event
                .get(event)
                .unwrap_or_else(|| panic!("{id}: {event} ships no hook: {by_event:?}"));
            let waits: Vec<_> = hooks
                .iter()
                .filter(|hook| hook["command"] == wait.as_str())
                .collect();
            assert_eq!(waits.len(), 1, "{id}: {event} carries one wait: {hooks:?}");
            let hook = waits[0];
            assert_eq!(
                hook["asyncRewake"],
                serde_json::Value::Bool(true),
                "{id}: {event}: Claude Code wakes an idle session from a background hook that                  exits with 2: {hook}"
            );
            assert_eq!(
                hook["timeout"].as_u64(),
                Some(WAKE_TIMEOUT_SECS),
                "{id}: {event}: the hook outlives the default timeout: {hook}"
            );
        }
        let settings: serde_json::Value =
            serde_json::from_str(&document).expect("the hooks settings must be valid JSON");
        let matchers: Vec<&serde_json::Value> = settings["hooks"]["FileChanged"]
            .as_array()
            .unwrap_or_else(|| panic!("{id}: FileChanged maps to an array of groups"))
            .iter()
            .filter(|group| {
                group["hooks"]
                    .as_array()
                    .is_some_and(|hooks| hooks.iter().any(|hook| hook["command"] == wait.as_str()))
            })
            .map(|group| &group["matcher"])
            .collect();
        assert_eq!(
            matchers,
            [&serde_json::Value::String(WAKE_FILE_MATCHER.to_string())],
            "{id}: the wait a changed file starts is started by the wake file alone"
        );
    }
}

#[test]
fn the_hooks_that_answer_at_once_are_not_asynchronous() {
    for (id, program, document) in shipped_documents() {
        let wait = hook_command(program, CREDENTIALS_FILE, "--deliver-wait");
        let doors = [
            hook_command(program, CREDENTIALS_FILE, "--deliver-context"),
            hook_command(
                program,
                CREDENTIALS_FILE,
                &format!("--hook {id} UserPromptSubmit"),
            ),
        ];
        let mut doors_seen = 0;
        for (event, hooks) in hooks_by_event(&document) {
            for hook in hooks {
                if hook["command"] == wait.as_str() {
                    continue;
                }
                doors_seen += doors
                    .iter()
                    .filter(|door| hook["command"] == door.as_str())
                    .count();
                assert!(
                    hook.get("asyncRewake").is_none()
                        && hook.get("async") != Some(&serde_json::Value::Bool(true)),
                    "{id}: {event}: a hook whose output Claude Code reads must run in the                      foreground: {hook}"
                );
            }
        }
        assert_eq!(
            doors_seen, 2,
            "{id}: both doors that print into the session are shipped"
        );
    }
}

/// The extra arguments a launch's command ends with, drawn from the command written
/// before them.
type Padding = Box<dyn Fn(&[String]) -> Vec<String> + Send + Sync>;

/// How a `hook_child` window is launched besides its profile's tables.
struct LaunchSetup {
    /// The command's `argv[0]` as the profile writes it.
    program: String,
    /// The arguments the command ends with.
    padding: Padding,
    /// Where the daemon looks a bare program name up.
    program_lookup: ProgramLookup,
    /// The name of the daemon's settings directory under the test's tree.
    config_dir_name: &'static str,
}

impl LaunchSetup {
    /// The built `hook_child` by its full path, nothing after its own arguments.
    fn built() -> Self {
        Self {
            program: env!("CARGO_BIN_EXE_hook_child").to_string(),
            padding: Box::new(|_| Vec::new()),
            program_lookup: empty_lookup(),
            config_dir_name: "mcp",
        }
    }
}

/// The command of a profile running `hook_child` as `setup` writes it, which logs its
/// argv under `logs` and stays alive (a launch window's settings go with its child).
fn hook_child_command(setup: &LaunchSetup, logs: &Path) -> Vec<String> {
    let mut command = vec![
        setup.program.clone(),
        COMPOSER_MARKER.to_string(),
        COMPOSER_SEPARATOR.to_string(),
        COMPOSER_CONTINUATION_PREFIX.to_string(),
        "0".to_string(),
        "-".to_string(),
        "--log".to_string(),
        logs.display().to_string(),
    ];
    let padding = (setup.padding)(&command);
    command.extend(padding);
    command
}

/// A profile whose command is `command`, followed by `tables`.
fn hook_child_profile_source(command: &[String], tables: &str) -> String {
    let command = command
        .iter()
        .map(|element| format!("'{element}'"))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "schema = 1\ndisplay_name = \"Hook Child\"\n\n[command]\ndefault = [{command}]\n{tables}"
    )
}

/// The credentials file `command` hands its door, single-quoted after the program.
fn quoted_credentials_file(command: &str) -> &str {
    command
        .strip_prefix("yagura-daemon --credentials '")
        .and_then(|rest| rest.split_once('\''))
        .map(|(location, _)| location)
        .unwrap_or_else(|| {
            panic!("the command must hand a single-quoted credentials file: {command}")
        })
}

#[tokio::test]
async fn the_shipped_claude_code_hooks_table_is_written_out_when_a_window_opens() {
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-shipped-live");
    let profiles_dir = tree.make_dir("profiles");
    let config_dir = tree.make_dir("mcp");
    let logs = tree.make_dir("logs");
    let mut root = toml::Table::new();
    root.insert(
        "credentials".to_string(),
        toml::Value::Table(shipped_table("claude-code", "credentials")),
    );
    root.insert(
        "hooks".to_string(),
        toml::Value::Table(shipped_hooks_table("claude-code")),
    );
    write_profile(
        &profiles_dir,
        "hook-child",
        &hook_child_profile_source(
            &hook_child_command(&LaunchSetup::built(), &logs),
            &format!("\n{}", toml::to_string(&root).unwrap()),
        ),
    );
    let h = Harness::start(
        "profile-hooks-shipped-live",
        daemon_config(profiles_dir, Some(&config_dir)),
    )
    .await;
    let mut client = h.connect().await;
    send(
        &mut client,
        &ClientMessage::OpenWindowFromProfile {
            profile: "hook-child".to_string(),
            cwd: None,
            name: None,
            model: None,
            effort: None,
            on_name_taken: Default::default(),
        },
    )
    .await;
    match read_response(&mut client).await {
        DaemonMessage::WindowOpened { .. } => {}
        other => panic!("expected window_opened, got {other:?}"),
    }
    let args = launch_args_logged_in(&logs).await;
    let at = args
        .iter()
        .position(|arg| arg == "--settings")
        .unwrap_or_else(|| panic!("the window was not handed --settings; argv: {args:?}"));
    let written = std::fs::read_to_string(&args[at + 1])
        .unwrap_or_else(|err| panic!("the settings file must exist: {err}"));

    let by_event = commands_by_event(&written);
    let mut locations: Vec<&str> = by_event
        .values()
        .flatten()
        .map(|command| quoted_credentials_file(command))
        .collect();
    locations.sort_unstable();
    locations.dedup();
    assert_eq!(
        locations.len(),
        1,
        "every command must name the window's one credentials file: {locations:?}"
    );
    assert!(
        Path::new(locations[0]).is_file(),
        "the credentials file the commands name must exist: {}",
        locations[0]
    );
    assert_eq!(
        by_event,
        expected_commands("yagura-daemon", "claude-code", locations[0])
    );
    h.registry.terminate_all().await;
}

#[test]
fn profiles_without_a_hooks_table_keep_none() {
    let id = "shell";
    let source = read_doc_verbatim(&format!("../../profiles/{id}.toml"));
    let root: toml::Table = source.parse().expect("bundled profile is TOML");
    assert!(
        root.get("hooks").is_none(),
        "{id} must not ship a [hooks] table"
    );
}

// =============================================================================
// The bridges of the other instances a launch turns off
// =============================================================================

/// What a window's launch handed its CLI after `--settings`, for a `hook_child` profile
/// carrying `tables`, opened on a daemon of instance `instance_id` whose data base
/// directory is `data_base`: the settings file's content when `from_file`, else the
/// argument itself.
pub(crate) async fn settings_handed_at_launch(
    label: &str,
    tables: &str,
    instance_id: Option<&str>,
    data_base: &Path,
    from_file: bool,
) -> String {
    settings_handed_with(
        label,
        tables,
        instance_id,
        data_base,
        from_file,
        LaunchSetup::built(),
    )
    .await
}

/// [`settings_handed_at_launch`] for a window launched as `setup` says. The CLI reads
/// the last `--settings` only, so the launch must hand it exactly one.
async fn settings_handed_with(
    label: &str,
    tables: &str,
    instance_id: Option<&str>,
    data_base: &Path,
    from_file: bool,
    setup: LaunchSetup,
) -> String {
    let window = open_hook_child_window(label, tables, instance_id, data_base, setup).await;
    let h = window.h;
    let args = window.args;
    assert_eq!(
        args.iter().filter(|arg| *arg == "--settings").count(),
        1,
        "the CLI reads the last --settings only, so the launch hands exactly one: {args:?}"
    );
    let at = args
        .iter()
        .position(|arg| arg == "--settings")
        .unwrap_or_else(|| panic!("the window was not handed --settings; argv: {args:?}"));
    let settings = if from_file {
        std::fs::read_to_string(&args[at + 1])
            .unwrap_or_else(|err| panic!("the settings file must exist: {err}"))
    } else {
        args[at + 1].clone()
    };
    h.registry.terminate_all().await;
    settings
}

/// A window opened from a `hook_child` profile carrying `tables`, launched as a
/// [`LaunchSetup`] says, on a daemon of instance `instance_id` whose data base directory
/// is `data_base`, with the argv its child logged.
struct HookChildWindow {
    _tree: TempDir,
    h: Harness,
    logs: PathBuf,
    /// The command the profile wrote.
    // Read only by the Windows launch-length test.
    #[cfg_attr(not(windows), allow(dead_code))]
    command: Vec<String>,
    args: Vec<String>,
}

async fn open_hook_child_window(
    label: &str,
    tables: &str,
    instance_id: Option<&str>,
    data_base: &Path,
    setup: LaunchSetup,
) -> HookChildWindow {
    let tree = TempDir::new("yagura-cli-test", label);
    let profiles_dir = tree.make_dir("profiles");
    let config_dir = tree.make_dir(setup.config_dir_name);
    let logs = tree.make_dir("logs");
    let command = hook_child_command(&setup, &logs);
    write_profile(
        &profiles_dir,
        "hook-child",
        &hook_child_profile_source(&command, tables),
    );
    let config = DaemonConfig {
        instance_id: instance_id.map(str::to_string),
        data_base_dir: Some(data_base.to_path_buf()),
        program_lookup: setup.program_lookup,
        ..daemon_config(profiles_dir, Some(&config_dir))
    };
    let h = Harness::start(label, config).await;
    let mut client = h.connect().await;
    send(
        &mut client,
        &ClientMessage::OpenWindowFromProfile {
            profile: "hook-child".to_string(),
            cwd: None,
            name: None,
            model: None,
            effort: None,
            on_name_taken: Default::default(),
        },
    )
    .await;
    match read_response(&mut client).await {
        DaemonMessage::WindowOpened { .. } => {}
        other => panic!("expected window_opened, got {other:?}"),
    }
    let args = launch_args_logged_in(&logs).await;
    HookChildWindow {
        _tree: tree,
        h,
        logs,
        command,
        args,
    }
}

/// The name `instance_dir` gives `id`'s instance (`None`: the default one) under `base`.
pub(crate) fn make_instance_dir(base: &Path, id: Option<&str>) {
    let namespace = yagura_os::resolve_instance_from(id.map(std::ffi::OsStr::new))
        .expect("the identifier must resolve");
    std::fs::create_dir(yagura_os::instance_dir(base, &namespace)).unwrap();
}

/// The names `document` turns off, sorted, each checked to be one element of the
/// `{"serverName": <name>}` form.
pub(crate) fn denied_server_names(document: &serde_json::Value) -> Vec<String> {
    let mut names: Vec<String> = document["deniedMcpServers"]
        .as_array()
        .unwrap_or_else(|| panic!("deniedMcpServers must be an array: {document}"))
        .iter()
        .map(|item| {
            let object = item
                .as_object()
                .unwrap_or_else(|| panic!("each denied item is an object: {item}"));
            assert_eq!(object.len(), 1, "an item names one server only: {item}");
            object["serverName"]
                .as_str()
                .unwrap_or_else(|| panic!("serverName is a string: {item}"))
                .to_string()
        })
        .collect();
    names.sort();
    names
}

/// A launch-mode profile whose settings file holds its hooks and the bridges it turns
/// off, each one written the way the profile's `deny` table spells it; a launch its
/// hooks are left out of carries the bridges in settings of their own.
const DENYING_TABLES: &str = r#"
[credentials]
mode = "launch"

[hooks]
config_file = '{"hooks":{"Stop":[{"hooks":[{"type":"command","command":"probe Stop"}]}]},"deniedMcpServers":{denied_bridges}}'
args = ["--settings", "{hooks_config_file}"]

[mcp_registration]
add = ["mcp", "add", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "{server}"]

[mcp_registration.status]
args = ["mcp", "get", "{server}"]
format = "lines"
command = "Command:"
absent = "No MCP server named"

[mcp_registration.deny]
item = '{"serverName":"{server}"}'
without_hooks = ["--settings", '{"deniedMcpServers":{denied_bridges}}']
"#;

fn denying_hooks() -> serde_json::Value {
    serde_json::json!({"Stop": [{"hooks": [{"type": "command", "command": "probe Stop"}]}]})
}

#[tokio::test]
async fn a_launch_turns_off_every_other_instances_bridge_by_name_keeping_its_hooks() {
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-deny-others");
    let base = tree.make_dir("data");
    make_instance_dir(&base, Some("tmp-other"));
    make_instance_dir(&base, Some("tmp-keep"));
    let default_dir = yagura_os::instance_dir(
        Path::new(""),
        &yagura_os::resolve_instance_from(None).unwrap(),
    );
    let default_name = default_dir.to_str().unwrap();
    for name in [format!("{default_name}-Bad"), "other-app".to_string()] {
        std::fs::create_dir(base.join(name)).unwrap();
    }

    let written = settings_handed_at_launch(
        "profile-hooks-deny-others",
        DENYING_TABLES,
        Some("tmp-keep"),
        &base,
        true,
    )
    .await;

    let document: serde_json::Value = serde_json::from_str(&written)
        .unwrap_or_else(|err| panic!("the settings must be one JSON document: {err}: {written}"));
    assert_eq!(document["hooks"], denying_hooks(), "{document}");
    assert_eq!(
        document.as_object().unwrap().len(),
        2,
        "the hooks and the denied servers only: {document}"
    );
    assert_eq!(
        denied_server_names(&document),
        ["yagura", "yagura-tmp-other"],
        "the default instance's name always, the other instance's, never the window's own \
         nor a name no instance directory carries"
    );
}

#[tokio::test]
async fn with_no_other_instance_the_settings_stay_one_json_document() {
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-deny-none");
    let base = tree.make_dir("data");

    let written =
        settings_handed_at_launch("profile-hooks-deny-none", DENYING_TABLES, None, &base, true)
            .await;

    let document: serde_json::Value = serde_json::from_str(&written)
        .unwrap_or_else(|err| panic!("the settings must be one JSON document: {err}: {written}"));
    assert_eq!(document["hooks"], denying_hooks(), "{document}");
    assert_eq!(
        document["deniedMcpServers"],
        serde_json::json!([]),
        "the default instance's own window turns nothing off: {document}"
    );
}

#[tokio::test]
async fn a_launch_its_hooks_are_left_out_of_still_turns_off_every_other_instances_bridge() {
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-deny-without-hooks");
    let base = tree.make_dir("data");
    make_instance_dir(&base, Some("tmp-other"));
    make_instance_dir(&base, Some("tmp-keep"));
    // Hooks that name the credentials file make a launch-credentials window, and a
    // settings directory whose path holds a quote leaves that file no usable name, so the
    // hooks are planned and then left out of the launch.
    let tables = DENYING_TABLES.replace("probe Stop", "probe {credentials_file} Stop");
    let setup = LaunchSetup {
        config_dir_name: "mcp'quoted",
        ..LaunchSetup::built()
    };

    let handed = settings_handed_with(
        "profile-hooks-deny-without-hooks",
        &tables,
        Some("tmp-keep"),
        &base,
        false,
        setup,
    )
    .await;

    let document: serde_json::Value = serde_json::from_str(&handed)
        .unwrap_or_else(|err| panic!("the settings must be one JSON document: {err}: {handed}"));
    assert_eq!(
        document
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["deniedMcpServers"],
        "the hooks are left out, the denied servers are not: {document}"
    );
    assert_eq!(
        denied_server_names(&document),
        ["yagura", "yagura-tmp-other"],
        "the default instance's name always, the other instance's, never the window's own"
    );
}

/// A profile whose CLI turns a server off by a launch argument, one pair per server.
const DENYING_ARGS_TABLES: &str = r#"
[mcp_registration]
add = ["mcp", "add", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "{server}"]

[mcp_registration.status]
args = ["mcp", "get", "{server}"]
format = "lines"
command = "Command:"
absent = "No MCP server named"

[mcp_registration.deny]
args = ["--turn-off", "{server}"]
"#;

/// How many times the `hook_child` CLI logged a start under `logs`.
fn starts_logged_in(logs: &Path) -> usize {
    std::fs::read_to_string(logs.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|line| line["event"] == "argv")
        .count()
}

#[tokio::test]
async fn a_launch_turns_off_every_other_instances_bridge_by_its_arguments_without_running_the_cli()
{
    let tree = TempDir::new("yagura-cli-test", "profile-hooks-deny-args");
    let base = tree.make_dir("data");
    make_instance_dir(&base, Some("tmp-other"));
    make_instance_dir(&base, Some("tmp-keep"));
    let default_dir = yagura_os::instance_dir(
        Path::new(""),
        &yagura_os::resolve_instance_from(None).unwrap(),
    );
    let default_name = default_dir.to_str().unwrap();
    for name in [format!("{default_name}-Bad"), "other-app".to_string()] {
        std::fs::create_dir(base.join(name)).unwrap();
    }

    let window = open_hook_child_window(
        "profile-hooks-deny-args",
        DENYING_ARGS_TABLES,
        Some("tmp-keep"),
        &base,
        LaunchSetup::built(),
    )
    .await;
    let starts = starts_logged_in(&window.logs);
    window.h.registry.terminate_all().await;

    let mut turned_off: Vec<&str> = window
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--turn-off")
        .map(|pair| pair[1].as_str())
        .collect();
    turned_off.sort_unstable();
    assert_eq!(
        turned_off,
        ["yagura", "yagura-tmp-other"],
        "one argument pair per other instance, from the instances alone: {:?}",
        window.args
    );
    assert_eq!(
        window
            .args
            .iter()
            .filter(|arg| *arg == "--turn-off")
            .count(),
        2,
        "{:?}",
        window.args
    );
    assert_eq!(
        starts, 1,
        "the CLI starts only as the window, never to list its registrations"
    );
}

/// The arguments a `DENYING_ARGS_TABLES` launch of instance `tmp-keep` turns the other
/// instances' bridges off with, beside `tmp-other`'s.
#[cfg(windows)]
const TURN_OFF_WORDS: [&str; 4] = ["--turn-off", "yagura", "--turn-off", "yagura-tmp-other"];

/// The length of the command line `words` start with when none of them needs quotes:
/// each word's UTF-16 length, and one space between two words.
#[cfg(windows)]
fn unquoted_line_chars(words: &[String]) -> usize {
    for word in words {
        assert!(
            !word.is_empty()
                && !word
                    .chars()
                    .any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"')),
            "the length is added up for words that need no quotes: {word:?}"
        );
    }
    words
        .iter()
        .map(|word| word.encode_utf16().count())
        .sum::<usize>()
        + words.len()
        - 1
}

/// Padding that brings the command line of `written` (with `program` started in place of
/// its first word, and the turn-off arguments after it) to `target` characters: short
/// words, and one that makes up the rest.
#[cfg(windows)]
fn padding_to(target: usize, program: String) -> Padding {
    Box::new(move |written: &[String]| {
        let mut words: Vec<String> = std::iter::once(program.clone())
            .chain(written[1..].iter().cloned())
            .collect();
        words.extend(TURN_OFF_WORDS.map(str::to_string));
        let rest = target - unquoted_line_chars(&words);
        // Each short word takes 31 characters with its space; the last one at least 2.
        let short = (rest - 2) / 31;
        let mut padding: Vec<String> = (0..short).map(|i| format!("pad{i:027}")).collect();
        padding.push("x".repeat(rest - short * 31 - 1));
        padding
    })
}

/// A launch of `DENYING_ARGS_TABLES` whose command line, with the arguments that turn the
/// other instances' bridges off, is `target` characters long: the window, and the
/// `program` the start names first.
#[cfg(windows)]
async fn open_launch_of_length(label: &str, target: usize) -> (HookChildWindow, TempDir) {
    let tree = TempDir::new("yagura-cli-test", label);
    let base = tree.make_dir("data");
    make_instance_dir(&base, Some("tmp-other"));
    make_instance_dir(&base, Some("tmp-keep"));
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_hook_child"))
        .parent()
        .expect("the built fixture has a directory")
        .to_path_buf();
    let program = bin_dir
        .join("hook_child.exe")
        .to_string_lossy()
        .into_owned();
    let setup = LaunchSetup {
        program: "hook_child".to_string(),
        padding: padding_to(target, program.clone()),
        program_lookup: ProgramLookup {
            path_dirs: vec![bin_dir],
            extra_bin_dirs: Vec::new(),
            windows_comspec: None,
        },
        ..LaunchSetup::built()
    };
    let window =
        open_hook_child_window(label, DENYING_ARGS_TABLES, Some("tmp-keep"), &base, setup).await;
    let started: Vec<String> = std::iter::once(program)
        .chain(window.command[1..].iter().cloned())
        .chain(TURN_OFF_WORDS.map(str::to_string))
        .collect();
    assert_eq!(
        unquoted_line_chars(&started),
        target,
        "the launch is set up to start with a command line of {target} characters"
    );
    (window, tree)
}

/// The padding `command` ends with: what follows the fixture's log directory.
#[cfg(windows)]
fn padding_of(command: &[String]) -> &[String] {
    let log = command
        .iter()
        .position(|word| word == "--log")
        .expect("the fixture's command names its log directory");
    &command[log + 2..]
}

/// Whether `args` carries `padding` whole and in order.
#[cfg(windows)]
fn carries_padding(args: &[String], padding: &[String]) -> bool {
    args.windows(padding.len()).any(|run| run == padding)
}

#[cfg(windows)]
#[tokio::test]
async fn a_launch_keeps_its_turn_off_arguments_exactly_while_its_start_takes_them() {
    let (window, _tree) = open_launch_of_length("profile-hooks-length-fits", 32_766).await;
    window.h.registry.terminate_all().await;
    let padding = padding_of(&window.command);
    let mut turned_off: Vec<&str> = window
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--turn-off")
        .map(|pair| pair[1].as_str())
        .collect();
    turned_off.sort_unstable();
    assert_eq!(
        turned_off,
        ["yagura", "yagura-tmp-other"],
        "a command line of 32766 characters starts, so the arguments stay"
    );
    assert_eq!(
        window
            .args
            .iter()
            .filter(|arg| *arg == "--turn-off")
            .count(),
        2
    );
    assert!(
        carries_padding(&window.args, padding),
        "the command reaches the CLI whole"
    );

    let (window, _tree) = open_launch_of_length("profile-hooks-length-over", 32_767).await;
    window.h.registry.terminate_all().await;
    let padding = padding_of(&window.command);
    assert!(
        !window.args.iter().any(|arg| arg == "--turn-off"),
        "a command line of 32767 characters does not start, so the arguments are left out \
         and the window opens: {} arguments",
        window.args.len()
    );
    assert!(
        carries_padding(&window.args, padding),
        "the command reaches the CLI whole"
    );
}
