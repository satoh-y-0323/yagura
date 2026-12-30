#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the `[mcp_registration]` tables this repository ships
//! in `profiles/*.toml` -- read from the real files, not from fixtures --
//! render each CLI's own registration command, read back each CLI's own
//! status output shape, and reach the daemon's registration listing even
//! when a placed profile predates the table.
//!
//! No real CLI is started here. The status outputs below are the shapes the
//! CLIs themselves print (captured against throwaway configuration
//! directories), fed to the pure derivation; the Grok Build rows are also run
//! end to end with their launch command swapped for the `mcp_cli_stub` fixture.

use crate::common;
use crate::common::open_request::OpenRequest;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::bins::mcp_cli_stub_path;
use common::docs::read_doc_verbatim;
use common::{
    Harness, approver_base_config, empty_lookup, read_response, register_approver,
    registration_cwd_in, send, unique_temp_dir, write_profile,
};
use serde_json::json;
use yagura_daemon::DaemonConfig;
use yagura_daemon::config::REPORT_EXE_NAME;
use yagura_daemon::mcp_registration::{
    McpRegistrationSpec, RegistrationState, RegistrationTarget, StatusObservation, StatusPlan,
    derive_status,
};
use yagura_daemon::profile::parse_profile;
use yagura_os::program::Platform;
use yagura_protocol::{
    ClientMessage, DaemonMessage, McpRegistrationAction, McpRegistrationCommand,
    McpRegistrationRow, McpRegistrationState, McpRegistrationTomlSet, McpRegistrationTomlValue,
};

// --- the shipped rows -----------------------------------------------------------

/// The bridge path a Windows host daemon would register.
const HOST_BRIDGE: &str = r"C:\Users\someone\yagura\target\yagura-mcp.exe";

/// The same bridge as WSL's own path conversion reports it.
const WSL_BRIDGE: &str = "/mnt/c/Users/someone/yagura/target/yagura-mcp.exe";

/// A bridge that is not this daemon's own.
const OTHER_HOST_BRIDGE: &str = r"C:\Users\someone\elsewhere\yagura-mcp.exe";

/// The instance a named-instance case registers for.
const INSTANCE: &str = "dev";

/// How one CLI's registration command is spelled.
#[derive(Clone, Copy)]
struct CliForm {
    /// Arguments between `mcp add` / `mcp remove` and the server name.
    scope: &'static [&'static str],
    /// Options only `mcp add` takes, after `scope`.
    add_options: &'static [&'static str],
    /// How the CLI reports a registration's state.
    status: StatusForm,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusForm {
    /// `mcp get <server> --json`, plus a settings-file edit.
    JsonCommandWithTomlSet,
    /// `mcp get <server> --json`, nothing else.
    JsonCommand,
    /// `mcp get <server>`, printed as `Prefix: value` lines.
    Lines,
    /// `mcp list --json`, the server picked out of the array by name, plus a
    /// settings-file edit.
    JsonListWithTomlSet,
}

impl StatusForm {
    /// Whether the row edits its CLI's TOML settings file after `add`.
    fn edits_toml(self) -> bool {
        matches!(
            self,
            Self::JsonCommandWithTomlSet | Self::JsonListWithTomlSet
        )
    }
}

const CLAUDE_FORM: CliForm = CliForm {
    scope: &["--scope", "user"],
    add_options: &[],
    status: StatusForm::Lines,
};

const CODEX_FORM: CliForm = CliForm {
    scope: &[],
    add_options: &[],
    status: StatusForm::JsonCommandWithTomlSet,
};

const COPILOT_FORM: CliForm = CliForm {
    scope: &[],
    // Copilot's own 180-second default would end a call before the daemon's deadlines do.
    add_options: &["--timeout", "86400000"],
    status: StatusForm::JsonCommand,
};

const GROK_FORM: CliForm = CliForm {
    scope: &[],
    add_options: &[],
    status: StatusForm::JsonListWithTomlSet,
};

/// Every shipped profile expected to carry a registration table: its id,
/// its CLI's form, and whether it runs inside WSL.
const SHIPPED_ROWS: &[(&str, CliForm, bool)] = &[
    ("claude-code", CLAUDE_FORM, false),
    ("codex-cli", CODEX_FORM, false),
    ("copilot-cli", COPILOT_FORM, false),
    ("grok-build", GROK_FORM, false),
    ("wsl-claude-code", CLAUDE_FORM, true),
    ("wsl-codex-cli", CODEX_FORM, true),
    ("wsl-copilot-cli", COPILOT_FORM, true),
    ("wsl-grok-build", GROK_FORM, true),
];

/// Shipped profiles whose CLI has no registration command, so registering
/// only writes its settings files.
const SETTINGS_ONLY_ROWS: &[&str] = &["muse-code"];

/// Shipped profiles that carry no registration and inject the bridge and the
/// hooks on every launch instead.
const INJECTED_PER_LAUNCH: &[&str] = &["wsl-muse-code"];

/// The settings file the settings-file edit targets.
const CODEX_SETTINGS_FILE: &str = ".codex/config.toml";

/// A home-relative file the WSL read tool is run on: the tool reads any file it is named.
const READ_TOOL_FILE: &str = ".example-cli/settings.json";

fn shipped_source(id: &str) -> String {
    read_doc_verbatim(&format!("../../profiles/{id}.toml"))
}

fn shipped_spec(id: &str) -> McpRegistrationSpec {
    parse_profile(id, &shipped_source(id))
        .unwrap_or_else(|_| panic!("shipped profile {id} must parse as a valid profile"))
        .mcp_registration
        .unwrap_or_else(|| panic!("shipped profile {id} must carry a [mcp_registration] table"))
}

/// The shipped profile's own `[mcp_registration]` table, untyped, for the
/// keys the parsed spec keeps private.
fn raw_registration_table(id: &str) -> toml::Table {
    let document: toml::Table =
        toml::from_str(&shipped_source(id)).expect("shipped profile must be valid TOML");
    match document.get("mcp_registration") {
        Some(toml::Value::Table(table)) => table.clone(),
        other => {
            panic!("shipped profile {id} must carry a [mcp_registration] table, got {other:?}")
        }
    }
}

/// What the shipped profile `id` has the CLI run before the bridge as its
/// server: the elements of its add between `--` and `{bridge}` (a shell
/// wrapping the bridge), none for a server that is the bridge itself.
fn server_wrapper(id: &str) -> Vec<String> {
    let add: Vec<String> = raw_registration_table(id)["add"]
        .as_array()
        .expect("the add command is an array")
        .iter()
        .map(|arg| arg.as_str().expect("an argument").to_string())
        .collect();
    let from = add
        .iter()
        .position(|arg| arg == "--")
        .expect("the add command separates the server's command with `--`");
    let to = add
        .iter()
        .position(|arg| arg == "{bridge}")
        .expect("the add command names the bridge");
    add[from + 1..to].to_vec()
}

/// The shipped profile's `[host_paths]` table, untyped, when it carries the
/// file tools (`read`, and `replace` / `absent_exit` beside it).
fn host_file_tools(id: &str) -> Option<toml::Table> {
    let document: toml::Table =
        toml::from_str(&shipped_source(id)).expect("shipped profile must be valid TOML");
    match document.get("host_paths") {
        Some(toml::Value::Table(table)) if table.contains_key("read") => Some(table.clone()),
        _ => None,
    }
}

/// Every id under `profiles/`, derived from the directory itself so a newly
/// shipped profile is judged without editing this test.
fn every_shipped_profile_id() -> Vec<String> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../profiles");
    let mut ids: Vec<String> = std::fs::read_dir(&dir)
        .expect("profiles directory must be readable")
        .map(|entry| entry.expect("profiles directory entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .map(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .expect("profile file name is UTF-8")
                .to_string()
        })
        .collect();
    ids.sort();
    ids
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn default_target() -> RegistrationTarget {
    RegistrationTarget::for_instance(None)
}

fn named_target() -> RegistrationTarget {
    RegistrationTarget::for_instance(Some(INSTANCE))
}

fn bridge_for(is_wsl: bool) -> &'static str {
    if is_wsl { WSL_BRIDGE } else { HOST_BRIDGE }
}

/// Whether a row reads or writes a settings file of its CLI's own, as
/// opposed to reading every state from the CLI's own output.
fn reads_files(spec: &McpRegistrationSpec) -> bool {
    spec.toml_set().is_some() || spec.json_entry().is_some()
}

// =============================================================================
// Which shipped profiles carry a table, and the keys each group's table has.
// =============================================================================

#[test]
fn every_shipped_profile_but_the_shell_and_those_injecting_per_launch_carries_a_registration_table()
{
    let ids = every_shipped_profile_id();
    assert!(
        ids.iter().any(|id| id == "shell"),
        "the shell profile must still be shipped, found {ids:?}"
    );
    for id in INJECTED_PER_LAUNCH {
        assert!(
            ids.iter().any(|shipped| shipped == id),
            "{id} must be shipped, found {ids:?}"
        );
    }
    for id in &ids {
        let profile = parse_profile(id, &shipped_source(id))
            .unwrap_or_else(|_| panic!("shipped profile {id} must parse as a valid profile"));
        if id == "shell" {
            assert!(
                profile.mcp_registration.is_none(),
                "the shell profile launches no CLI with an MCP registry of its own"
            );
        } else if INJECTED_PER_LAUNCH.contains(&id.as_str()) {
            assert!(
                profile.mcp_registration.is_none(),
                "{id} must not register: its CLI would refuse to start over a same-named server"
            );
            assert!(
                profile.mcp.is_some() && profile.hooks.is_some(),
                "{id} carries no registration, so every launch must inject the bridge and the \
                 hooks itself"
            );
        } else {
            assert!(
                profile.mcp_registration.is_some(),
                "shipped profile {id} launches a CLI that registers MCP servers, so it must carry \
                 a [mcp_registration] table"
            );
        }
    }

    let expected: BTreeSet<&str> = SHIPPED_ROWS
        .iter()
        .map(|(id, _, _)| *id)
        .chain(SETTINGS_ONLY_ROWS.iter().copied())
        .collect();
    let actual: BTreeSet<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| *id != "shell" && !INJECTED_PER_LAUNCH.contains(id))
        .collect();
    assert_eq!(
        actual, expected,
        "every shipped CLI profile must be judged by this file's per-row expectations"
    );
}

#[test]
fn host_rows_have_no_group_no_probe_and_no_file_tools() {
    for (id, form, is_wsl) in SHIPPED_ROWS {
        if *is_wsl {
            continue;
        }
        let spec = shipped_spec(id);
        assert_eq!(
            spec.group(),
            None,
            "{id} runs on the host, so it belongs to the host's own group"
        );
        assert!(
            !spec.converts_paths(),
            "{id} runs on the host, which reaches the bridge by its own path"
        );
        assert_eq!(
            spec.render_file_read(CODEX_SETTINGS_FILE),
            None,
            "{id} reads host settings files directly, not through a tool"
        );
        assert_eq!(spec.render_file_replace(CODEX_SETTINGS_FILE), None);
        assert_eq!(
            spec.toml_set().is_some(),
            form.status.edits_toml(),
            "{id}: only the CLI whose add drops hand-written keys edits its settings file"
        );
    }
}

#[test]
fn wsl_rows_carry_the_group_the_path_probe_and_the_read_tool() {
    let mut with_file_tools = Vec::new();
    for (id, form, is_wsl) in SHIPPED_ROWS {
        if !*is_wsl {
            continue;
        }
        let spec = shipped_spec(id);
        assert_eq!(
            spec.group(),
            Some("WSL"),
            "{id} must be shown in the WSL group"
        );
        assert_eq!(
            spec.render_probe(HOST_BRIDGE),
            Some(strings(&["wsl", "-e", "wslpath", "-u", HOST_BRIDGE])),
            "{id} must convert the bridge path with WSL's own tool, not a daemon-side imitation"
        );

        // A row that reads no file of its own has no use for the file tools.
        let tools = host_file_tools(id);
        if !reads_files(&spec) && tools.is_none() {
            continue;
        }
        let Some(files) = tools else {
            panic!("{id} reads settings files, so its [host_paths] must carry the read tool")
        };
        assert_eq!(
            files.get("absent_exit").and_then(toml::Value::as_integer),
            Some(3),
            "{id}: the read tool's missing-file exit must be declared"
        );
        assert!(
            spec.render_file_read(READ_TOOL_FILE).is_some(),
            "{id} must read files inside WSL with WSL's own tools"
        );
        assert_eq!(
            spec.render_file_replace(CODEX_SETTINGS_FILE).is_some(),
            spec.toml_set().is_some() || spec.json_entry().is_some(),
            "{id}: only the row that edits a settings file needs the replace tool"
        );
        assert_eq!(spec.toml_set().is_some(), form.status.edits_toml());
        with_file_tools.push(*id);
    }
    assert!(
        !with_file_tools.is_empty(),
        "at least one WSL row reads files, so the file tools are measured"
    );
}

#[test]
fn wsl_file_tools_run_inside_wsl_and_take_the_file_as_one_positional_argument() {
    // A name no script text would contain, with shell metacharacters: it must
    // arrive as its own argv element, never spliced into a script string.
    let file = ".probe dir/it's $(not run);`x`.json";
    for (id, _form, is_wsl) in SHIPPED_ROWS {
        if !*is_wsl {
            continue;
        }
        let spec = shipped_spec(id);
        let Some(read) = spec.render_file_read(file) else {
            assert!(
                !reads_files(&spec),
                "{id} reads settings files, so it must carry a read tool"
            );
            continue;
        };
        let mut rendered = vec![("read", read)];
        if let Some(replace) = spec.render_file_replace(file) {
            rendered.push(("replace", replace));
        }
        for (tool, argv) in rendered {
            assert_eq!(
                argv.first().map(String::as_str),
                Some("wsl"),
                "{id}'s {tool} tool must run inside WSL: {argv:?}"
            );
            let whole: Vec<usize> = argv
                .iter()
                .enumerate()
                .filter(|(_, arg)| arg.as_str() == file)
                .map(|(index, _)| index)
                .collect();
            assert_eq!(
                whole.len(),
                1,
                "{id}'s {tool} tool must pass the file as exactly one whole argument: {argv:?}"
            );
            let spliced = argv
                .iter()
                .filter(|arg| arg.as_str() != file && arg.contains(file))
                .count();
            assert_eq!(
                spliced, 0,
                "{id}'s {tool} tool must never splice the file into another argument: {argv:?}"
            );
        }
    }
}

// =============================================================================
// Rendering: each CLI's own registration command, for the default instance and
// a named one.
// =============================================================================

/// The canonical `add` for `form` without the bridge's `--for-instance <server>`:
/// `mcp add [scope] [options] <server> -- [wrapper ...] <bridge> --profile <id>`, the
/// wrapper being the profile's own ([`server_wrapper`]). Every flag precedes the name, as
/// each CLI's usage line has it.
fn expected_add(form: CliForm, id: &str, server: &str, bridge: &str) -> Vec<String> {
    let mut argv = strings(&["mcp", "add"]);
    argv.extend(strings(form.scope));
    argv.extend(strings(form.add_options));
    argv.push(server.to_string());
    argv.push("--".to_string());
    argv.extend(server_wrapper(id));
    argv.push(bridge.to_string());
    argv.extend(strings(&["--profile", id]));
    argv
}

fn expected_remove(form: CliForm, server: &str) -> Vec<String> {
    let mut argv = strings(&["mcp", "remove"]);
    argv.extend(strings(form.scope));
    argv.push(server.to_string());
    argv
}

/// `argv` without the one `--for-instance <server>` pair that must follow `bridge`, so
/// a bridge started in another instance's window can tell the registration is not that
/// window's.
fn without_for_instance(argv: &[String], bridge: &str, server: &str, context: &str) -> Vec<String> {
    let bridge_at = argv
        .iter()
        .position(|arg| arg == bridge)
        .unwrap_or_else(|| panic!("{context}: the bridge is registered: {argv:?}"));
    let pairs: Vec<usize> = argv
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] == "--for-instance" && pair[1] == server)
        .map(|(at, _)| at)
        .collect();
    assert!(
        pairs.len() == 1 && pairs[0] > bridge_at,
        "{context}: the bridge must be told `--for-instance {server}` once: {argv:?}"
    );
    let mut rest = argv.to_vec();
    rest.drain(pairs[0]..pairs[0] + 2);
    rest
}

#[test]
fn each_instance_renders_each_clis_canonical_add_and_remove() {
    for (id, form, is_wsl) in SHIPPED_ROWS {
        let spec = shipped_spec(id);
        let bridge = bridge_for(*is_wsl);
        for target in [default_target(), named_target()] {
            let server = target.server();
            let add = spec
                .render_add(&target, bridge)
                .unwrap_or_else(|err| panic!("{id} must render add for {server}: {err}"));
            assert_eq!(
                without_for_instance(&add, bridge, server, id),
                expected_add(*form, id, server, bridge),
                "{id}: {server} registers under its own name with no environment, so the \
                 bridge reads the window's"
            );
            assert_eq!(
                spec.render_remove(&target),
                expected_remove(*form, server),
                "{id}: remove must name the same scope add registered in"
            );
        }
    }
}

#[test]
fn copilot_turns_every_other_instances_server_off_by_name_at_launch() {
    for id in ["copilot-cli", "wsl-copilot-cli"] {
        let spec = shipped_spec(id);
        let deny = spec
            .deny()
            .unwrap_or_else(|| panic!("{id}: a deny table turns the other instances off"));
        assert_eq!(
            deny.render_args(&strings(&["yagura", "yagura-dev"])),
            strings(&[
                "--disable-mcp-server",
                "yagura",
                "--disable-mcp-server",
                "yagura-dev",
            ]),
            "{id}: each other instance's server is turned off by its own name"
        );
    }
}

#[test]
fn each_row_reads_its_status_the_way_its_cli_reports_it() {
    for (id, form, _is_wsl) in SHIPPED_ROWS {
        let spec = shipped_spec(id);
        let expected = match form.status {
            StatusForm::JsonCommandWithTomlSet | StatusForm::JsonCommand => {
                StatusPlan::Run(strings(&["mcp", "get", "yagura", "--json"]))
            }
            StatusForm::Lines => StatusPlan::Run(strings(&["mcp", "get", "yagura"])),
            StatusForm::JsonListWithTomlSet => StatusPlan::Run(strings(&["mcp", "list", "--json"])),
        };
        assert_eq!(spec.render_status(&default_target()), expected, "{id}");
    }
}

#[test]
fn the_settings_file_edit_sets_the_tool_timeout_in_the_servers_own_table() {
    for (id, form, _is_wsl) in SHIPPED_ROWS {
        if form.status != StatusForm::JsonCommandWithTomlSet {
            continue;
        }
        let spec = shipped_spec(id);
        let toml_set = spec
            .toml_set()
            .unwrap_or_else(|| panic!("{id} must edit its settings file after add"));
        assert_eq!(toml_set.file(), CODEX_SETTINGS_FILE, "{id}");
        assert_eq!(
            toml_set.table(&named_target()),
            strings(&["mcp_servers", "yagura-dev"]),
            "{id}: the edit targets the table add just created for this server"
        );
        let mut expected = toml::Table::new();
        expected.insert("tool_timeout_sec".to_string(), toml::Value::Integer(86400));
        expected.insert("env_vars".to_string(), string_array(&codex_env_vars(id)));
        assert_eq!(
            toml_set.values(),
            &expected,
            "{id}: the CLI's own 60-second default would end a call before the daemon's \
             deadlines do, and the CLI hands its server only the variables named here"
        );
    }
}

// =============================================================================
// Reading back: the CLIs' own status output shapes derive the right state.
// =============================================================================

fn exited(code: i32, stdout: &str, stderr: &str) -> StatusObservation {
    StatusObservation::Exited {
        code: Some(code),
        stdout: stdout.as_bytes().to_vec(),
        stderr: stderr.as_bytes().to_vec(),
    }
}

/// The variables a Codex row's registration has the CLI hand its server: what a window
/// sets for the bridge, and for the WSL row the variable naming what crosses into Windows.
fn codex_env_vars(id: &str) -> Vec<&'static str> {
    let mut names = vec![
        "YAGURA_WINDOW_SERVER",
        "YAGURA_INSTANCE",
        "YAGURA_MCP_BRIDGE",
        "YAGURA_WINDOW_HOST",
    ];
    if id.starts_with("wsl-") {
        names.push("WSLENV");
    }
    names
}

/// The arguments the shipped row `id` registers after `bridge` for the default instance.
fn registered_args(id: &str, bridge: &str) -> Vec<String> {
    let add = shipped_spec(id)
        .render_add(&default_target(), bridge)
        .unwrap_or_else(|err| panic!("{id} must render add: {err}"));
    let at = add
        .iter()
        .position(|arg| arg == bridge)
        .unwrap_or_else(|| panic!("{id}: the bridge is registered: {add:?}"));
    add[at + 1..].to_vec()
}

/// What `mcp get <server> --json` prints for a server registered for the profile `id`,
/// handing the server `env_vars`.
fn json_command_status(
    id: &str,
    command: &str,
    tool_timeout: serde_json::Value,
    env_vars: &[&str],
) -> String {
    let bridge = bridge_for(id.starts_with("wsl-"));
    json!({
        "name": "yagura",
        "enabled": true,
        "disabled_reason": null,
        "transport": {
            "type": "stdio",
            "command": command,
            "args": registered_args(id, bridge),
            "env": null,
            "env_vars": env_vars,
            "cwd": null
        },
        "startup_timeout_sec": null,
        "tool_timeout_sec": tool_timeout
    })
    .to_string()
}

/// What `mcp get <server>` prints for a server registered for the profile `id`, line by
/// line. It exits 0 even when the server cannot be reached.
fn lines_status(id: &str, scope: &str, command: &str) -> String {
    let args = registered_args(id, bridge_for(id.starts_with("wsl-"))).join(" ");
    format!(
        "yagura:\n  Scope: {scope}\n  Status: \u{2718} Failed to connect\n  Type: stdio\n  \
         Command: {command}\n  Args: {args}\n  Environment:\n\nTo remove this server, \
         run: mcp remove \"yagura\" -s user\n"
    )
}

struct Derived {
    state: RegistrationState,
    differs_in: Vec<String>,
}

fn derive(id: &str, observed: &StatusObservation, bridge: &str) -> Derived {
    let derived = derive_status(
        &shipped_spec(id),
        observed,
        &default_target(),
        bridge,
        Platform::Windows,
    );
    Derived {
        state: derived.state,
        differs_in: derived.differs_in,
    }
}

fn assert_state(id: &str, case: &str, derived: &Derived, expected: RegistrationState) {
    assert_eq!(
        derived.state, expected,
        "{id} ({case}): differs_in = {:?}",
        derived.differs_in
    );
}

#[test]
fn the_json_command_form_reads_not_registered_registered_and_differs() {
    for id in ["codex-cli", "wsl-codex-cli"] {
        let is_wsl = id.starts_with("wsl-");
        let bridge = bridge_for(is_wsl);
        let other = if is_wsl {
            "/mnt/c/Users/someone/elsewhere/yagura-mcp.exe"
        } else {
            OTHER_HOST_BRIDGE
        };

        let absent = exited(1, "", "Error: No MCP server named 'yagura' found.\n");
        assert_state(
            id,
            "not registered",
            &derive(id, &absent, bridge),
            RegistrationState::NotRegistered,
        );

        let env_vars = codex_env_vars(id);
        let registered = exited(
            0,
            &json_command_status(id, bridge, json!(86400.0), &env_vars),
            "",
        );
        assert_state(
            id,
            "registered, the timeout read back as a float",
            &derive(id, &registered, bridge),
            RegistrationState::Registered,
        );

        let other_bridge = exited(
            0,
            &json_command_status(id, other, json!(86400.0), &env_vars),
            "",
        );
        let derived = derive(id, &other_bridge, bridge);
        assert_state(id, "another bridge", &derived, RegistrationState::Differs);
        assert_eq!(derived.differs_in, strings(&["command"]), "{id}");

        let default_timeout = exited(
            0,
            &json_command_status(id, bridge, json!(60.0), &env_vars),
            "",
        );
        let derived = derive(id, &default_timeout, bridge);
        assert_state(
            id,
            "the CLI's default timeout",
            &derived,
            RegistrationState::Differs,
        );
        assert_eq!(derived.differs_in, strings(&["tool_timeout_sec"]), "{id}");

        // Without the variables named, the server never sees the window it runs in.
        let no_env_vars = exited(0, &json_command_status(id, bridge, json!(86400.0), &[]), "");
        let derived = derive(id, &no_env_vars, bridge);
        assert_state(
            id,
            "no variables handed to the server",
            &derived,
            RegistrationState::Differs,
        );
        assert_eq!(derived.differs_in, strings(&["env_vars"]), "{id}");
    }
}

#[test]
fn the_lines_form_reads_not_registered_registered_and_differs() {
    for id in ["claude-code", "wsl-claude-code"] {
        let is_wsl = id.starts_with("wsl-");
        let bridge = bridge_for(is_wsl);
        let other = if is_wsl {
            "/mnt/c/Users/someone/elsewhere/yagura-mcp.exe"
        } else {
            OTHER_HOST_BRIDGE
        };
        let user_scope = "User config (available in all your projects)";

        let absent = exited(
            1,
            "",
            "No MCP server named \"yagura\". Run `claude mcp add` to add one.\n",
        );
        assert_state(
            id,
            "not registered",
            &derive(id, &absent, bridge),
            RegistrationState::NotRegistered,
        );

        let registered = exited(0, &lines_status(id, user_scope, bridge), "");
        assert_state(
            id,
            "registered in the user scope, unreachable or not",
            &derive(id, &registered, bridge),
            RegistrationState::Registered,
        );

        let other_bridge = exited(0, &lines_status(id, user_scope, other), "");
        let derived = derive(id, &other_bridge, bridge);
        assert_state(id, "another bridge", &derived, RegistrationState::Differs);
        assert_eq!(derived.differs_in, strings(&["command"]), "{id}");

        let project_scope = exited(
            0,
            &lines_status(id, "Project config (shared via .mcp.json)", bridge),
            "",
        );
        let derived = derive(id, &project_scope, bridge);
        assert_state(
            id,
            "registered in another scope",
            &derived,
            RegistrationState::Differs,
        );
        assert_eq!(derived.differs_in, strings(&["Scope"]), "{id}");
    }
}

// =============================================================================
// A placed profile that predates the table still gets its row, from the
// shipped table of the same id, launched the way the placed file says.
// =============================================================================

/// How long the listing may take before the case gives up.
const REPLY_TIMEOUT: Duration = Duration::from_secs(20);

/// A launcher no real executable is named, so no row here can ever run.
const PLACED_LAUNCHER: &str = "yagura-bundled-registration-test-nonexistent-launcher";

/// A placed profile with the given id's launch argv of its own and no
/// registration table. `[command]` is laid over the shipped one key by key,
/// so it names every key a shipped profile may launch with on the host.
fn placed_profile_without_table(display_name: &str) -> String {
    format!(
        "schema = 1\ndisplay_name = \"{display_name}\"\n\n[command]\ndefault = \
         [\"{PLACED_LAUNCHER}\"]\nwindows = [\"{PLACED_LAUNCHER}\"]\n"
    )
}

fn placed_argv(rendered: &[&str]) -> Vec<String> {
    let mut argv = strings(&[PLACED_LAUNCHER]);
    argv.extend(strings(rendered));
    argv
}

fn row_of<'a>(rows: &'a [McpRegistrationRow], profile: &str) -> &'a McpRegistrationRow {
    rows.iter()
        .find(|row| row.profile == profile)
        .unwrap_or_else(|| panic!("no row was listed for {profile}: {rows:?}"))
}

#[tokio::test]
async fn a_placed_profile_without_the_table_is_listed_with_the_shipped_table_and_its_own_launch() {
    let root = unique_temp_dir("bundled-mcpreg-placed");
    let profiles_dir = root.join("profiles");
    let home_dir = root.join("home");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    std::fs::create_dir_all(&home_dir).expect("create home dir");
    write_profile(
        &profiles_dir,
        "codex-cli",
        &placed_profile_without_table("Placed Host Row"),
    );
    write_profile(
        &profiles_dir,
        "wsl-copilot-cli",
        &placed_profile_without_table("Placed Wsl Row"),
    );
    // Control: a placed profile no shipped profile shares an id with gets
    // no row, so the rows above can only have come from the shipped tables.
    write_profile(
        &profiles_dir,
        "not-a-shipped-id",
        &placed_profile_without_table("Unshipped Row"),
    );

    // No bridge: the listing reads no status, so no child is started.
    let config = DaemonConfig {
        profiles_dir: Some(profiles_dir),
        bundled_profiles: true,
        home_dir: Some(home_dir),
        registration_cwd: registration_cwd_in(&root),
        instance_id: None,
        mcp_bridge: None,
        ..approver_base_config()
    };
    let h = Harness::start("bundled-mcpreg-placed", config).await;
    let mut client = h.connect().await;
    register_approver(&mut client).await;
    send(
        &mut client,
        &ClientMessage::ListMcpRegistrations { request_id: 7 },
    )
    .await;
    let rows = match read_response(&mut client).await {
        DaemonMessage::McpRegistrationsListed {
            request_id,
            bridge,
            rows,
            running,
        } => {
            assert_eq!(request_id, 7);
            assert_eq!(bridge, None);
            assert_eq!(running, None, "no change runs");
            rows
        }
        other => panic!("expected mcp_registrations_listed, got {other:?}"),
    };

    assert!(
        rows.iter().all(|row| row.profile != "not-a-shipped-id"),
        "a placed profile with no table and no shipped counterpart has nothing to register: \
         {rows:?}"
    );

    let host = row_of(&rows, "codex-cli");
    assert_eq!(host.display_name, "Placed Host Row");
    assert_eq!(host.group, None);
    let host_add = host.add.as_ref().expect("the host row has an add command");
    assert_eq!(host_add.program_at, 0);
    assert_eq!(
        without_for_instance(&host_add.argv, "{bridge}", "yagura", "codex-cli"),
        placed_argv(&[
            "mcp",
            "add",
            "yagura",
            "--",
            "{bridge}",
            "--profile",
            "codex-cli"
        ]),
        "the shipped table renders after the placed profile's own launch argv"
    );
    assert_eq!(
        host.remove,
        Some(McpRegistrationCommand {
            argv: placed_argv(&["mcp", "remove", "yagura"]),
            program_at: 0,
        })
    );
    assert_eq!(
        host.toml_set,
        Some(McpRegistrationTomlSet {
            file: CODEX_SETTINGS_FILE.to_string(),
            table: strings(&["mcp_servers", "yagura"]),
            values: vec![
                McpRegistrationTomlValue {
                    key: "env_vars".to_string(),
                    value: string_array(&codex_env_vars("codex-cli")).to_string(),
                },
                McpRegistrationTomlValue {
                    key: "tool_timeout_sec".to_string(),
                    value: "86400".to_string(),
                },
            ],
        })
    );

    let wsl = row_of(&rows, "wsl-copilot-cli");
    assert_eq!(wsl.display_name, "Placed Wsl Row");
    assert_eq!(wsl.group.as_deref(), Some("WSL"));
    let wsl_add = wsl.add.as_ref().expect("the WSL row has an add command");
    assert_eq!(
        without_for_instance(&wsl_add.argv, "{bridge}", "yagura", "wsl-copilot-cli"),
        placed_argv(&[
            "mcp",
            "add",
            "--timeout",
            "86400000",
            "yagura",
            "--",
            "{bridge}",
            "--profile",
            "wsl-copilot-cli"
        ])
    );
    assert_eq!(wsl.toml_set, None);

    h.registry.terminate_all().await;
}

// =============================================================================
// Muse Code: no registration command; on Windows registering writes the
// bridge and the hooks into a test home's settings files, the hooks acting only
// inside a window. On Linux and macOS a launch passes both, so nothing is
// registered.
// =============================================================================

const MUSE_SETTINGS_FILE: &str = ".config/muse/settings.json";
const MUSE_HOOKS_FILE: &str = ".config/muse/yagura-managed-hooks.json";

/// Every string held under a `command` key anywhere in `value`.
fn hook_commands(value: &serde_json::Value, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                match item {
                    serde_json::Value::String(command) if key == "command" => {
                        found.push(command.clone());
                    }
                    other => hook_commands(other, found),
                }
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                hook_commands(item, found);
            }
        }
        _ => {}
    }
}

fn read_json(path: &std::path::Path) -> serde_json::Value {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|err| panic!("{} is JSON ({err}): {text}", path.display()))
}

#[test]
fn muse_code_reads_its_status_from_its_settings_file_directly() {
    let spec = shipped_spec("muse-code");
    assert_eq!(
        spec.render_status(&default_target()),
        StatusPlan::ReadFile {
            file: MUSE_SETTINGS_FILE.to_string()
        }
    );
    assert_eq!(
        spec.render_file_read(MUSE_SETTINGS_FILE),
        None,
        "muse-code runs on the host and reads the file itself"
    );
}

#[tokio::test]
async fn registering_muse_code_writes_the_bridge_and_window_only_hooks_into_the_home_on_windows_alone()
 {
    for (os, tag, prefix, suffix) in [
        (
            yagura_daemon::profile::ProfileOs::Windows,
            "bundled-mcpreg-muse-win",
            "if defined YAGURA_WINDOW_ID (set NoDefaultCurrentDirectoryInExePath=1& ",
            ")",
        ),
        (
            yagura_daemon::profile::ProfileOs::Linux,
            "bundled-mcpreg-muse-linux",
            "",
            "",
        ),
    ] {
        let root = unique_temp_dir(tag);
        let profiles_dir = root.join("profiles");
        let home_dir = root.join("home");
        std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
        std::fs::create_dir_all(&home_dir).expect("create home dir");
        let bridge = root.join("bridge").join("yagura-mcp.exe");
        let bridge_str = bridge.to_str().expect("bridge path is UTF-8").to_string();
        let config = DaemonConfig {
            profiles_dir: Some(profiles_dir),
            bundled_profiles: true,
            home_dir: Some(home_dir.clone()),
            registration_cwd: registration_cwd_in(&root),
            instance_id: None,
            mcp_bridge: Some(bridge),
            report_dir: Some(root.join("report")),
            host_os: os,
            ..approver_base_config()
        };
        let h = Harness::start(tag, config).await;
        let mut client = h.connect().await;
        register_approver(&mut client).await;

        send(
            &mut client,
            &ClientMessage::ListMcpRegistrations { request_id: 1 },
        )
        .await;
        let rows = match read_response(&mut client).await {
            DaemonMessage::McpRegistrationsListed { rows, .. } => rows,
            other => panic!("expected mcp_registrations_listed, got {other:?}"),
        };
        // The listing is followed by one status push per row; drain them so
        // the next read is the registration's own answer.
        for _ in 0..rows.len() {
            match read_response(&mut client).await {
                DaemonMessage::McpRegistrationStatus { request_id: 1, .. } => {}
                other => panic!("expected mcp_registration_status, got {other:?}"),
            }
        }
        if os != yagura_daemon::profile::ProfileOs::Windows {
            assert!(
                rows.iter().all(|row| row.profile != "muse-code"),
                "{os:?}: a launch passes muse-code's bridge and hooks, so it has nothing to                  register: {rows:?}"
            );
            h.registry.terminate_all().await;
            continue;
        }
        let row = row_of(&rows, "muse-code");
        assert_eq!(row.group, None, "{os:?}: muse-code runs on the host");
        assert_eq!(row.add, None, "{os:?}: Muse has no registration command");
        assert_eq!(row.remove, None, "{os:?}");
        assert!(
            rows.iter().all(|row| row.profile != "wsl-muse-code"),
            "{os:?}: wsl-muse-code injects per launch and has nothing to register: {rows:?}"
        );

        send(
            &mut client,
            &ClientMessage::RunMcpRegistration {
                profile: "muse-code".to_string(),
                action: McpRegistrationAction::Register,
                request_id: 2,
            },
        )
        .await;
        match read_response(&mut client).await {
            DaemonMessage::McpRegistrationRequested { request_id: 2, .. } => {}
            other => panic!("expected mcp_registration_requested, got {other:?}"),
        }
        let (steps, error, status) = match read_response(&mut client).await {
            DaemonMessage::McpRegistrationResult {
                request_id: 2,
                steps,
                error,
                status,
                ..
            } => (steps, error, status),
            other => panic!("expected mcp_registration_result, got {other:?}"),
        };
        assert_eq!(error, None, "{os:?}: {steps:?}");
        assert!(
            steps.iter().all(|step| step.argv.is_empty()),
            "{os:?}: registering runs no command, only file edits: {steps:?}"
        );
        assert_eq!(
            status.state,
            McpRegistrationState::Registered,
            "{os:?}: {status:?}"
        );

        let settings = read_json(&home_dir.join(MUSE_SETTINGS_FILE));
        assert_eq!(
            settings
                .pointer("/mcpServers/yagura/command")
                .and_then(serde_json::Value::as_str),
            Some(bridge_str.as_str()),
            "{os:?}: {settings}"
        );
        let args: Vec<&str> = settings
            .pointer("/mcpServers/yagura/args")
            .and_then(serde_json::Value::as_array)
            .unwrap_or_else(|| panic!("{os:?}: the bridge's arguments: {settings}"))
            .iter()
            .map(|arg| arg.as_str().expect("an argument"))
            .collect();
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--for-instance", "yagura"]),
            "{os:?}: the bridge is told which instance's registration it is: {args:?}"
        );
        assert_eq!(
            settings.pointer("/mcpServers/yagura/env"),
            Some(&json!({
                "YAGURA_WINDOW_ID": "${YAGURA_WINDOW_ID:-}",
                "YAGURA_STATUS_TOKEN": "${YAGURA_STATUS_TOKEN:-}",
                "YAGURA_WINDOW_SERVER": "${YAGURA_WINDOW_SERVER:-}",
                "YAGURA_INSTANCE": "${YAGURA_INSTANCE:-}",
            })),
            "{os:?}: every variable is the window's own, none pinned by value: {settings}"
        );
        assert_eq!(
            settings.pointer("/managed_hooks_path"),
            Some(&json!("yagura-managed-hooks.json")),
            "{os:?}: {settings}"
        );
        assert_eq!(
            settings.pointer("/managed_hooks_env_vars"),
            Some(&json!([
                "YAGURA_WINDOW_ID",
                "YAGURA_STATUS_TOKEN",
                "YAGURA_INSTANCE"
            ])),
            "{os:?}: the hooks receive the window's variables and nothing else: {settings}"
        );

        let hooks = read_json(&home_dir.join(MUSE_HOOKS_FILE));
        let mut commands = Vec::new();
        hook_commands(
            hooks
                .pointer("/hooks")
                .unwrap_or_else(|| panic!("{os:?}: no /hooks in {hooks}")),
            &mut commands,
        );
        assert!(!commands.is_empty(), "{os:?}: {hooks}");
        for command in &commands {
            assert!(
                command.starts_with(prefix) && command.ends_with(suffix),
                "{os:?}: outside a window the hook must do nothing, before any program is \
                 looked up: {command}"
            );
        }
        assert_eq!(
            hooks.pointer("/hooks/Notification/0/matcher"),
            Some(&json!("question_prompt")),
            "{os:?}: only a question's notification runs the hook: {hooks}"
        );

        // A registration written before a hook was added gets it with the next listing.
        let mut older = hooks.clone();
        older["hooks"]
            .as_object_mut()
            .expect("the hooks are an object")
            .remove("Notification")
            .expect("the registration writes the notification hook");
        std::fs::write(home_dir.join(MUSE_HOOKS_FILE), older.to_string())
            .expect("write the older hooks file");
        send(
            &mut client,
            &ClientMessage::ListMcpRegistrations { request_id: 3 },
        )
        .await;
        let listed = loop {
            match read_response(&mut client).await {
                DaemonMessage::McpRegistrationStatus {
                    request_id: 3,
                    status,
                } if status.profile == "muse-code" => break status,
                _ => {}
            }
        };
        assert_eq!(
            listed.state,
            McpRegistrationState::Registered,
            "{os:?}: {listed:?}"
        );
        assert_eq!(read_json(&home_dir.join(MUSE_HOOKS_FILE)), hooks, "{os:?}");

        h.registry.terminate_all().await;
    }
}

// =============================================================================
// Grok Build: the shipped tables run end to end against the `mcp_cli_stub`
// fixture standing in for `grok`, so a wrong pointer or path in the profile
// shows as a registration that does not read back as registered.
// =============================================================================

const GROK_SETTINGS_FILE: &str = ".grok/config.toml";
const GROK_HOOKS_FILE: &str = ".grok/hooks/yagura.json";

/// The id the fixture profile is placed under, so no shipped table is laid
/// under it.
const GROK_PLACED_ID: &str = "grok";

/// The id of the Codex CLI fixture row, placed under a name no shipped profile has.
const CODEX_PLACED_ID: &str = "codex";

fn string_array(items: &[&str]) -> toml::Value {
    toml::Value::Array(
        items
            .iter()
            .map(|item| toml::Value::String((*item).to_string()))
            .collect(),
    )
}

/// The shipped `profile` with only what would reach the real CLI replaced:
/// the launch command, the environment (the stub's own variables), and for
/// the WSL row the path conversion and file tools.
fn grok_fixture_profile(profile: &str, home: &Path, state: &Path) -> String {
    let stub = mcp_cli_stub_path();
    let stub = stub.to_str().expect("stub path is UTF-8");
    let home_str = home.to_str().expect("home is UTF-8");
    let mut root: toml::Table = shipped_source(profile)
        .parse()
        .expect("the shipped profile is TOML");
    let mut command = toml::Table::new();
    command.insert("default".into(), string_array(&[stub]));
    root.insert("command".into(), toml::Value::Table(command));

    if profile.starts_with("wsl-") {
        let absent_exit = root
            .get("host_paths")
            .and_then(|tools| tools.get("absent_exit"))
            .cloned()
            .expect("the WSL row declares its read tool's missing-file exit");
        let file_arg = format!("{home_str}/{{file}}");
        let mut host_paths = toml::Table::new();
        host_paths.insert("absent_exit".into(), absent_exit);
        host_paths.insert("convert".into(), string_array(&[stub, "probe", "{path}"]));
        host_paths.insert("read".into(), string_array(&[stub, "file-read", &file_arg]));
        host_paths.insert(
            "replace".into(),
            string_array(&[stub, "file-replace", &file_arg, "{action}"]),
        );
        root.insert("host_paths".into(), toml::Value::Table(host_paths));
    }

    let settings = home.join(GROK_SETTINGS_FILE);
    let mut env = toml::Table::new();
    for (key, value) in [
        ("MCP_CLI_STUB_STATE_DIR", state.to_str().expect("UTF-8")),
        (
            "MCP_CLI_STUB_TOML_TABLE_PATH",
            settings.to_str().expect("UTF-8"),
        ),
        ("MCP_CLI_STUB_LIST_SHAPE", "flat"),
    ] {
        env.insert(key.into(), toml::Value::String(value.to_string()));
    }
    root.insert("env".into(), toml::Value::Table(env));
    toml::to_string(&root).expect("serialize the fixture profile")
}

fn is_file(path: &Path) -> bool {
    path.is_file()
}

/// Runs a registration change and returns the state its result reads back.
async fn run_grok_action(
    client: &mut yagura_test_support::ipc::Connection,
    action: McpRegistrationAction,
    request_id: u64,
) -> McpRegistrationState {
    send(
        client,
        &ClientMessage::RunMcpRegistration {
            profile: GROK_PLACED_ID.to_string(),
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
        } => {
            assert_eq!(error, None, "{steps:?}");
            status.state
        }
        other => panic!("expected mcp_registration_result, got {other:?}"),
    }
}

async fn grok_register_then_remove_case(profile: &str, tag: &str) {
    let root = unique_temp_dir(tag);
    let profiles_dir = root.join("profiles");
    let home = root.join("home");
    let state = root.join("stub-state");
    let report_dir = root.join("state").join("bin");
    for dir in [&profiles_dir, &home, &state] {
        std::fs::create_dir_all(dir).expect("create fixture dir");
    }
    std::fs::write(state.join("registry.json"), "{}").expect("seed registry");
    write_profile(
        &profiles_dir,
        GROK_PLACED_ID,
        &grok_fixture_profile(profile, &home, &state),
    );

    let config = DaemonConfig {
        profiles_dir: Some(profiles_dir),
        home_dir: Some(home.clone()),
        registration_cwd: registration_cwd_in(&root),
        instance_id: None,
        mcp_bridge: Some(root.join("bridge").join("yagura-mcp.exe")),
        report_dir: Some(report_dir.clone()),
        mcp_registration_timeout: REPLY_TIMEOUT,
        host_os: yagura_daemon::profile::ProfileOs::host(),
        program_lookup: empty_lookup(),
        program_is_executable: is_file,
        default_shell: None,
        ..approver_base_config()
    };
    let h = Harness::start(tag, config).await;
    let mut client = h.connect().await;
    register_approver(&mut client).await;

    assert_eq!(
        run_grok_action(&mut client, McpRegistrationAction::Register, 1).await,
        McpRegistrationState::Registered,
        "{profile}: the shipped status, settings edit and hooks file must read back as registered"
    );

    let daemon = report_dir.join(REPORT_EXE_NAME);
    let daemon = daemon.to_str().expect("report path is UTF-8");
    let daemon = if profile.starts_with("wsl-") {
        // The stub's `probe` stands in for `wslpath -u`.
        format!("/probed{}", daemon.replace('\\', "/"))
    } else {
        daemon.to_string()
    };
    let hooks = read_json(&home.join(GROK_HOOKS_FILE));
    let mut commands = Vec::new();
    hook_commands(
        hooks
            .pointer("/hooks")
            .unwrap_or_else(|| panic!("{profile}: no /hooks in {hooks}")),
        &mut commands,
    );
    assert!(!commands.is_empty(), "{profile}: {hooks}");
    assert!(
        commands.iter().all(|command| *command == daemon),
        "{profile}: every handler runs this daemon by its absolute path: {commands:?}"
    );
    let settings: toml::Table = std::fs::read_to_string(home.join(GROK_SETTINGS_FILE))
        .expect("read the settings file")
        .parse()
        .expect("the settings file stays TOML");
    assert_eq!(
        settings
            .get("mcp_servers")
            .and_then(|servers| servers.get("yagura"))
            .and_then(|server| server.get("tool_timeout_sec")),
        Some(&toml::Value::Integer(86400)),
        "{profile}: {settings}"
    );

    assert_eq!(
        run_grok_action(&mut client, McpRegistrationAction::Remove, 2).await,
        McpRegistrationState::NotRegistered,
        "{profile}"
    );
    assert!(
        !home.join(GROK_HOOKS_FILE).exists(),
        "{profile}: the hooks file held only this instance's entry, so removing it deletes the file"
    );

    h.registry.terminate_all().await;
}

#[tokio::test]
async fn registering_grok_build_reads_back_registered_and_removing_reads_back_not_registered() {
    grok_register_then_remove_case("grok-build", "bundled-mcpreg-grok-host").await;
}

#[tokio::test]
async fn registering_wsl_grok_build_reads_back_registered_and_removing_reads_back_not_registered() {
    grok_register_then_remove_case("wsl-grok-build", "bundled-mcpreg-grok-wsl").await;
}

// =============================================================================
// Grok Build: without this instance's own key nothing is rewritten
// =============================================================================

/// Marks the status read's argv, so its runs are told apart from the window's own start.
const STATUS_READ_MARK: &str = "--status-read";

struct GrokScene {
    home: PathBuf,
    bridge: PathBuf,
    state: PathBuf,
    log: PathBuf,
    h: Harness,
}

/// The host Grok Build fixture, with its status read marked and every stub call logged.
async fn grok_scene(tag: &str) -> GrokScene {
    let root = unique_temp_dir(tag);
    let profiles_dir = root.join("profiles");
    let home = root.join("home");
    let state = root.join("stub-state");
    let log = root.join("stub.log");
    let bridge = root.join("bridge").join("yagura-mcp.exe");
    for dir in [&profiles_dir, &home, &state] {
        std::fs::create_dir_all(dir).expect("create fixture dir");
    }
    std::fs::write(state.join("registry.json"), "{}").expect("seed registry");
    let mut profile: toml::Table = grok_fixture_profile("grok-build", &home, &state)
        .parse()
        .expect("the fixture profile is TOML");
    let registration = profile
        .get_mut("mcp_registration")
        .and_then(toml::Value::as_table_mut)
        .expect("a registration table");
    let status = registration
        .get_mut("status")
        .and_then(toml::Value::as_table_mut)
        .expect("a status table");
    status.insert(
        "args".into(),
        string_array(&["mcp", "list", "--json", STATUS_READ_MARK]),
    );
    profile
        .get_mut("env")
        .and_then(toml::Value::as_table_mut)
        .expect("an env table")
        .insert(
            "MCP_CLI_STUB_LOG".into(),
            toml::Value::String(log.to_str().expect("UTF-8").to_string()),
        );
    write_profile(
        &profiles_dir,
        GROK_PLACED_ID,
        &toml::to_string(&profile).expect("serialize the fixture profile"),
    );

    let config = DaemonConfig {
        profiles_dir: Some(profiles_dir),
        home_dir: Some(home.clone()),
        registration_cwd: registration_cwd_in(&root),
        instance_id: None,
        mcp_bridge: Some(bridge.clone()),
        report_dir: Some(root.join("state").join("bin")),
        mcp_registration_timeout: REPLY_TIMEOUT,
        host_os: yagura_daemon::profile::ProfileOs::host(),
        program_lookup: empty_lookup(),
        program_is_executable: is_file,
        default_shell: None,
        ..approver_base_config()
    };
    let h = Harness::start(tag, config).await;
    GrokScene {
        home,
        bridge,
        state,
        log,
        h,
    }
}

/// How many times the stub ran with the status read's argv.
fn status_reads(log: &Path) -> usize {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(STATUS_READ_MARK))
        .count()
}

/// Opens a window from the fixture and tells whether its hooks reach it.
async fn grok_window_keeps_hooks(
    scene: &GrokScene,
    client: &mut yagura_test_support::ipc::Connection,
) -> bool {
    send(client, &OpenRequest::profile(GROK_PLACED_ID).message()).await;
    let window_id = match read_response(client).await {
        DaemonMessage::WindowOpened { window_id, .. } => window_id,
        other => panic!("expected window_opened, got {other:?}"),
    };
    scene
        .h
        .registry
        .get(&window_id)
        .expect("the window is listed")
        .delivers()
}

/// Lists the rows and waits for the fixture row's status.
async fn grok_listed_state(
    client: &mut yagura_test_support::ipc::Connection,
    request_id: u64,
) -> McpRegistrationState {
    send(client, &ClientMessage::ListMcpRegistrations { request_id }).await;
    match read_response(client).await {
        DaemonMessage::McpRegistrationsListed { .. } => {}
        other => panic!("expected mcp_registrations_listed, got {other:?}"),
    }
    loop {
        match read_response(client).await {
            DaemonMessage::McpRegistrationStatus { status, .. }
                if status.profile == GROK_PLACED_ID =>
            {
                return status.state;
            }
            DaemonMessage::McpRegistrationStatus { .. } => {}
            other => panic!("expected mcp_registration_status, got {other:?}"),
        }
    }
}

fn file_bytes(path: &Path) -> Option<Vec<u8>> {
    std::fs::read(path).ok()
}

#[tokio::test]
async fn without_this_instances_key_neither_a_window_nor_the_listing_writes_or_reads_the_status() {
    let scene = grok_scene("bundled-mcpreg-grok-no-key").await;
    // The CLI holds the bridge, but this instance's hooks file has none of its keys.
    let bridge = scene.bridge.to_str().expect("UTF-8");
    std::fs::write(
        scene.state.join("registry.json"),
        json!({ "yagura": { "command": bridge, "args": [], "env": {} } }).to_string(),
    )
    .expect("seed registry");
    let hooks_dir = scene.home.join(".grok/hooks");
    std::fs::create_dir_all(&hooks_dir).expect("create hooks dir");
    let own = hooks_dir.join("yagura.json");
    let other = hooks_dir.join("dev.json");
    let settings = scene.home.join(GROK_SETTINGS_FILE);
    std::fs::write(&own, "{\n  \"mine\": {\"kept\": true}\n}\n").expect("seed own file");
    std::fs::write(&other, "{\"hooks\": {\"Stop\": []}}\n").expect("seed other file");
    std::fs::write(&settings, "# mine\nmodel = \"x\"\n").expect("seed settings");
    let before: Vec<_> = [&own, &other, &settings]
        .iter()
        .map(|path| file_bytes(path))
        .collect();
    let mut client = scene.h.connect().await;
    register_approver(&mut client).await;

    assert!(
        !grok_window_keeps_hooks(&scene, &mut client).await,
        "the window opens without hooks"
    );
    assert_eq!(
        status_reads(&scene.log),
        0,
        "opening a window starts no status read"
    );
    let after_open: Vec<_> = [&own, &other, &settings]
        .iter()
        .map(|path| file_bytes(path))
        .collect();
    assert_eq!(after_open, before, "opening a window writes nothing");

    grok_listed_state(&mut client, 1).await;
    let after_listing: Vec<_> = [&own, &other, &settings]
        .iter()
        .map(|path| file_bytes(path))
        .collect();
    assert_eq!(after_listing, before, "listing writes nothing");
    assert!(
        status_reads(&scene.log) > 0,
        "the listing's own status read is logged, so the count above can see one"
    );

    scene.h.registry.terminate_all().await;
}

#[tokio::test]
async fn after_register_then_remove_neither_a_window_nor_the_listing_writes_the_files() {
    let scene = grok_scene("bundled-mcpreg-grok-removed").await;
    let mut client = scene.h.connect().await;
    register_approver(&mut client).await;
    assert_eq!(
        run_grok_action(&mut client, McpRegistrationAction::Register, 1).await,
        McpRegistrationState::Registered
    );
    assert_eq!(
        run_grok_action(&mut client, McpRegistrationAction::Remove, 2).await,
        McpRegistrationState::NotRegistered
    );
    let hooks = scene.home.join(GROK_HOOKS_FILE);
    let settings = scene.home.join(GROK_SETTINGS_FILE);
    let before = (file_bytes(&hooks), file_bytes(&settings));

    assert!(
        !grok_window_keeps_hooks(&scene, &mut client).await,
        "the window opens without hooks"
    );
    assert_eq!(
        (file_bytes(&hooks), file_bytes(&settings)),
        before,
        "opening a window writes nothing"
    );
    grok_listed_state(&mut client, 3).await;
    assert_eq!(
        (file_bytes(&hooks), file_bytes(&settings)),
        before,
        "listing writes nothing"
    );

    scene.h.registry.terminate_all().await;
}

// =============================================================================
// The WSL file tools themselves: run on a Unix host with the leading `wsl`
// invocation dropped, against a temporary home.
// =============================================================================

// The WSL rows' shell pieces only ever run inside WSL, on Linux.
#[cfg(target_os = "linux")]
mod wsl_file_tools {
    use std::ffi::OsString;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;
    use std::time::Duration;

    use yagura_daemon::child_env::ChildBaseEnv;
    use yagura_daemon::pty::{CaptureChildEnv, spawn_one_shot};
    use yagura_os::{CaptureLimits, CaptureOutcome};

    use super::{
        CODEX_SETTINGS_FILE, GROK_HOOKS_FILE, READ_TOOL_FILE, host_file_tools, shipped_spec,
    };
    use crate::common::unique_temp_dir;

    /// Far above a shell snippet's run time, so it only bounds a hang.
    const TOOL_TIMEOUT: Duration = Duration::from_secs(20);

    /// `argv` without its leading `wsl` invocation (`wsl`, then `-e`,
    /// `--exec` or `--` when present): what WSL itself runs inside the
    /// distribution.
    fn inside_wsl(argv: Vec<String>) -> Vec<String> {
        assert_eq!(argv.first().map(String::as_str), Some("wsl"), "{argv:?}");
        let mut rest: Vec<String> = argv.into_iter().skip(1).collect();
        if matches!(
            rest.first().map(String::as_str),
            Some("-e" | "--exec" | "--")
        ) {
            rest.remove(0);
        }
        rest
    }

    struct Ran {
        code: Option<i32>,
        stdout: Vec<u8>,
    }

    async fn run_with_home(argv: Vec<String>, home: &Path, stdin: Option<Vec<u8>>) -> Ran {
        let overlay: Vec<(OsString, OsString)> =
            vec![(OsString::from("HOME"), home.as_os_str().to_os_string())];
        let child = spawn_one_shot(
            inside_wsl(argv),
            None,
            CaptureChildEnv::Based {
                base: ChildBaseEnv::default(),
                overlay,
            },
            stdin,
        )
        .await
        .expect("the tool's shell must start");
        match child.collect(CaptureLimits {
            timeout: TOOL_TIMEOUT,
            max_output_bytes: 1 << 20,
        }) {
            CaptureOutcome::Exited { code, stdout, .. } => Ran { code, stdout },
            other => panic!("the tool must exit on its own, got {other:?}"),
        }
    }

    fn absent_exit(id: &str) -> i32 {
        let exit = host_file_tools(id)
            .and_then(|tools| tools.get("absent_exit").and_then(toml::Value::as_integer))
            .unwrap_or_else(|| panic!("{id} must declare host_paths.absent_exit"));
        i32::try_from(exit).expect("an exit code fits in i32")
    }

    /// The WSL rows that carry file tools; a row that reads every state from
    /// its CLI's own output has none. Never empty, so a case over them measures something.
    fn wsl_ids() -> Vec<&'static str> {
        let ids: Vec<&'static str> = super::SHIPPED_ROWS
            .iter()
            .filter(|(id, _, is_wsl)| {
                *is_wsl && shipped_spec(id).render_file_read(READ_TOOL_FILE).is_some()
            })
            .map(|(id, _, _)| *id)
            .collect();
        assert!(!ids.is_empty(), "at least one WSL row carries file tools");
        ids
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .expect("read dir")
            .map(|entry| {
                entry
                    .expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn the_read_tool_prints_a_home_relative_file_and_exits_with_the_declared_code_when_it_is_missing()
     {
        for id in wsl_ids() {
            let spec = shipped_spec(id);
            let home = unique_temp_dir("bundled-mcpreg-read");
            let argv = spec
                .render_file_read(READ_TOOL_FILE)
                .expect("a WSL row carries a read tool");

            let missing = run_with_home(argv.clone(), &home, None).await;
            assert_eq!(
                missing.code,
                Some(absent_exit(id)),
                "{id}: a missing file must be told apart from every other failure"
            );

            let path = home.join(READ_TOOL_FILE);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
            let content = b"{\"mcpServers\":{}}\n\xe2\x9c\x94 kept byte for byte\r\n";
            std::fs::write(&path, content).expect("write settings");
            let present = run_with_home(argv, &home, None).await;
            assert_eq!(present.code, Some(0), "{id}");
            assert_eq!(
                present.stdout, content,
                "{id}: the read tool must print the file resolved against $HOME, unchanged"
            );
        }
    }

    #[tokio::test]
    async fn the_replace_tool_keeps_the_mode_leaves_no_temporary_file_and_follows_a_symlink() {
        let id = "wsl-codex-cli";
        let spec = shipped_spec(id);
        let argv = spec
            .render_file_replace(CODEX_SETTINGS_FILE)
            .expect("the settings-editing WSL row carries a replace tool");

        // A regular file, readable by its owner alone.
        let home = unique_temp_dir("bundled-mcpreg-replace");
        let path = home.join(CODEX_SETTINGS_FILE);
        let dir = path.parent().expect("parent").to_path_buf();
        std::fs::create_dir_all(&dir).expect("create dir");
        std::fs::write(&path, "old = 1\n").expect("write settings");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let ran = run_with_home(argv.clone(), &home, Some(b"new = 2\n".to_vec())).await;
        assert_eq!(ran.code, Some(0), "{id}");
        assert_eq!(std::fs::read(&path).expect("read back"), b"new = 2\n");
        assert_eq!(
            std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777,
            0o600,
            "{id}: other servers' secrets may live in this file, so its mode must not widen"
        );
        assert_eq!(
            entries(&dir),
            vec!["config.toml".to_string()],
            "{id}: the temporary file must be renamed over the original, not left behind"
        );

        // A symlink into a dotfiles directory.
        let home = unique_temp_dir("bundled-mcpreg-replace-link");
        let real_dir = home.join("dotfiles");
        std::fs::create_dir_all(&real_dir).expect("create dotfiles");
        let real = real_dir.join("codex-config.toml");
        std::fs::write(&real, "old = 1\n").expect("write real");
        // Neither a fresh temporary file's mode nor the default umask's, so
        // only copying the original's mode keeps it.
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).expect("chmod");
        let link = home.join(CODEX_SETTINGS_FILE);
        std::fs::create_dir_all(link.parent().expect("parent")).expect("create dir");
        symlink(&real, &link).expect("symlink");
        let ran = run_with_home(argv.clone(), &home, Some(b"new = 2\n".to_vec())).await;
        assert_eq!(ran.code, Some(0), "{id}");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("lstat")
                .file_type()
                .is_symlink(),
            "{id}: a dotfiles-managed link must stay a link"
        );
        assert_eq!(std::fs::read_link(&link).expect("readlink"), real);
        assert_eq!(std::fs::read(&real).expect("read real"), b"new = 2\n");
        assert_eq!(
            std::fs::metadata(&real).expect("stat").permissions().mode() & 0o777,
            0o640,
            "{id}: the link's target keeps its own mode"
        );
        assert_eq!(entries(&real_dir), vec!["codex-config.toml".to_string()]);

        // No file: nothing is created.
        let home = unique_temp_dir("bundled-mcpreg-replace-none");
        // The directory exists, so only the tool itself can refuse.
        std::fs::create_dir_all(home.join(CODEX_SETTINGS_FILE).parent().expect("parent"))
            .expect("create dir");
        let ran = run_with_home(argv, &home, Some(b"new = 2\n".to_vec())).await;
        assert_ne!(
            ran.code,
            Some(0),
            "{id}: a missing settings file means the CLI reads another one, so it must not be \
             created"
        );
        assert!(
            !home.join(CODEX_SETTINGS_FILE).exists(),
            "{id}: the replace tool must not create the settings file"
        );
    }

    #[tokio::test]
    async fn the_delete_argv_removes_a_regular_file_accepts_a_missing_one_and_refuses_a_symlink() {
        let id = "wsl-grok-build";
        let argv = shipped_spec(id)
            .render_file_delete(GROK_HOOKS_FILE)
            .expect("the shipped replace tool can delete");
        let stdin = || Some(b"{}\n".to_vec());

        // A regular file is deleted.
        let home = unique_temp_dir("bundled-mcpreg-delete");
        let path = home.join(GROK_HOOKS_FILE);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
        std::fs::write(&path, "{}\n").expect("write hooks");
        let ran = run_with_home(argv.clone(), &home, stdin()).await;
        assert_eq!(ran.code, Some(0), "{id}");
        assert!(!path.exists(), "{id}: the file is gone");

        // A file that is not there is already what was asked for.
        let ran = run_with_home(argv.clone(), &home, stdin()).await;
        assert_eq!(
            ran.code,
            Some(0),
            "{id}: nothing to delete is not a failure"
        );

        // A symlink is the user's arrangement: it and its target stay.
        let home = unique_temp_dir("bundled-mcpreg-delete-link");
        let real_dir = home.join("dotfiles");
        std::fs::create_dir_all(&real_dir).expect("create dotfiles");
        let real = real_dir.join("hooks.json");
        std::fs::write(&real, "{}\n").expect("write real");
        let link = home.join(GROK_HOOKS_FILE);
        std::fs::create_dir_all(link.parent().expect("parent")).expect("create dir");
        symlink(&real, &link).expect("symlink");
        let ran = run_with_home(argv, &home, stdin()).await;
        assert_ne!(ran.code, Some(0), "{id}: a link is not deleted");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("lstat")
                .file_type()
                .is_symlink(),
            "{id}: the link stays"
        );
        assert_eq!(std::fs::read(&real).expect("read real"), b"{}\n");
    }
}

// =============================================================================
// Grok Build: while the daemon's copy cannot be placed, naming it is refused
// =============================================================================

/// A real daemon whose report folder cannot be made (a regular file stands in its place),
/// asked as the approver to register and then remove the shipped Grok Build row against the
/// `mcp_cli_stub` fixture. Everything the registration reads or writes is under the sandbox:
/// the daemon's home is given as `HOME`/`USERPROFILE`, and the fixture profile names the
/// stub's registry and settings file by absolute path inside the same home.
#[tokio::test]
async fn registering_a_row_that_names_the_daemon_is_refused_while_its_copy_cannot_be_placed_but_removal_is_not()
 {
    let sandbox = common::real_daemon::Sandbox::new("bundled-mcpreg-unplaced");
    let home = sandbox.tree.make_dir("reg-home");
    let state = sandbox.tree.make_dir("stub-state");
    std::fs::write(state.join("registry.json"), "{}").expect("seed registry");
    write_profile(
        &sandbox.profiles_dir,
        GROK_PLACED_ID,
        &grok_fixture_profile("grok-build", &home, &state),
    );
    // The shipped Codex CLI row, whose table does not name the daemon, launched by a program
    // that does not exist so that no CLI runs for it.
    let mut codex: toml::Table = shipped_source("codex-cli")
        .parse()
        .expect("the shipped profile is TOML");
    let mut command = toml::Table::new();
    command.insert("default".into(), string_array(&[PLACED_LAUNCHER]));
    codex.insert("command".into(), toml::Value::Table(command));
    write_profile(
        &sandbox.profiles_dir,
        CODEX_PLACED_ID,
        &toml::to_string(&codex).expect("serialize the fixture profile"),
    );
    let report_dir = sandbox.report_dir();
    std::fs::create_dir_all(report_dir.parent().expect("an instance root")).unwrap();
    std::fs::write(&report_dir, b"in the way").unwrap();
    let settings = home.join(GROK_SETTINGS_FILE);
    let hooks = home.join(GROK_HOOKS_FILE);
    let codex_settings = home.join(CODEX_SETTINGS_FILE);
    for path in [
        &home,
        &state,
        &report_dir,
        &settings,
        &hooks,
        &codex_settings,
    ] {
        assert!(
            path.starts_with(sandbox.tree.path()),
            "{} must be inside the sandbox before anything runs",
            path.display()
        );
    }
    let home_text = home.to_str().expect("UTF-8");
    let exe = std::env::current_exe().expect("the test executable");
    let mut daemon = sandbox
        .start_from_with_args(
            &[("HOME", home_text), ("USERPROFILE", home_text)],
            &["--approver-exe", exe.to_str().expect("UTF-8")],
        )
        .await;
    register_approver(&mut daemon.client).await;

    send(
        &mut daemon.client,
        &ClientMessage::RunMcpRegistration {
            profile: GROK_PLACED_ID.to_string(),
            action: McpRegistrationAction::Register,
            request_id: 1,
        },
    )
    .await;
    let answer = read_response(&mut daemon.client).await;
    let ran = matches!(answer, DaemonMessage::McpRegistrationRequested { .. });
    let outcome = if ran {
        Some(read_response(&mut daemon.client).await)
    } else {
        None
    };
    assert!(
        !ran,
        "registering a row that names the daemon must be refused while its copy is not in \
        place; it ran and ended with {outcome:?}"
    );
    assert!(
        matches!(&answer, DaemonMessage::Error { code, .. } if code == "invalid_state"),
        "the refusal is an invalid_state error: {answer:?}"
    );
    assert!(
        !settings.exists() && !hooks.exists(),
        "a refused registration writes nothing: settings {}, hooks {}",
        settings.exists(),
        hooks.exists()
    );
    assert_eq!(
        std::fs::read_to_string(state.join("registry.json")).unwrap(),
        "{}",
        "a refused registration reaches no CLI"
    );

    send(
        &mut daemon.client,
        &ClientMessage::RunMcpRegistration {
            profile: GROK_PLACED_ID.to_string(),
            action: McpRegistrationAction::Remove,
            request_id: 2,
        },
    )
    .await;
    let removal = read_response(&mut daemon.client).await;
    assert!(
        matches!(removal, DaemonMessage::McpRegistrationRequested { .. }),
        "removing is never refused for want of the daemon's copy: {removal:?}"
    );
    let _ = read_response(&mut daemon.client).await;

    // A row that does not name the daemon needs no copy of it, so the same daemon accepts it.
    send(
        &mut daemon.client,
        &ClientMessage::RunMcpRegistration {
            profile: CODEX_PLACED_ID.to_string(),
            action: McpRegistrationAction::Register,
            request_id: 3,
        },
    )
    .await;
    let other = read_response(&mut daemon.client).await;
    assert!(
        matches!(other, DaemonMessage::McpRegistrationRequested { .. }),
        "registering a row that does not name the daemon is not refused for want of its copy: \
        {other:?}"
    );
    let _ = read_response(&mut daemon.client).await;
}
