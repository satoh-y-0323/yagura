#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: a launch profile's top-level `[mcp_registration]` table
//! -- the data that tells the daemon how to register its own MCP bridge with
//! a CLI -- is read, validated, and falls back to the shipped profile's table
//! when the placed profile has none.
//!
//! Profiles here use a neutral CLI name: the mechanism must not know any
//! vendor, so nothing in these fixtures names one.

use yagura_daemon::DaemonConfig;
use yagura_daemon::mcp_registration::{McpRegistrationSpec, RegistrationTarget, StatusPlan};
use yagura_daemon::profile::{
    InjectionSpecError, Profile, ProfileParseError, list_profiles, parse_profile,
};
use yagura_test_support::paths::TempDir;

const HEADER: &str =
    "schema = 1\ndisplay_name = \"Neutral Cli\"\n\n[command]\ndefault = [\"neutral-cli\"]\n\n";

/// A host row whose status is a JSON document, with a settings-file edit.
const JSON_TABLE: &str = r#"[mcp_registration]
add = ["mcp", "add", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "{server}"]

[mcp_registration.status]
args = ["mcp", "get", "{server}", "--json"]
format = "json"
command = "/transport/command"
args_pointer = "/transport/args"
absent = "No MCP server named"

[mcp_registration.toml_set]
file = ".neutral/config.toml"
table = ["mcp_servers", "{server}"]
values = { tool_timeout_sec = 86400 }
confirm = { tool_timeout_sec = "/tool_timeout_sec" }
"#;

/// A host row whose status is a set of `Prefix: value` lines.
const LINES_TABLE: &str = r#"[mcp_registration]
add = ["mcp", "add", "--scope", "user", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "--scope", "user", "{server}"]

[mcp_registration.status]
args = ["mcp", "get", "{server}"]
format = "lines"
command = "Command:"
require = { "Scope:" = "User" }
absent = "No MCP server named"
"#;

/// A host row whose status is read from a JSON settings file, not a command.
const FILE_TABLE: &str = r#"[mcp_registration]
add = ["mcp", "add", "{server}", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "{server}"]

[mcp_registration.status]
file = ".neutral/mcp_config.json"
format = "json"
command = "/mcpServers/{server}/command"
"#;

/// A row inside another environment: the bridge path comes from a probe, and
/// files are read and written through that environment's own tools.
const FOREIGN_TABLE: &str = r#"[host_paths]
convert = ["wsl", "-e", "wslpath", "-u", "{path}"]

[mcp_registration]
group = "WSL"
add = ["mcp", "add", "{server}", "--", "{bridge}", "--for-instance", "{server}"]
remove = ["mcp", "remove", "{server}"]
files = { read = ["wsl", "-e", "sh", "-c", "[ -e \"$HOME/$1\" ] || exit 3; cat \"$HOME/$1\"", "sh", "{file}"], replace = ["wsl", "-e", "sh", "-c", "cat > \"$HOME/$1\"", "sh", "{file}"], absent_exit = 3 }

[mcp_registration.status]
args = ["mcp", "get", "{server}", "--json"]
format = "json"
command = "/transport/command"
absent = "No MCP server named"

[mcp_registration.toml_set]
file = ".neutral/config.toml"
table = ["mcp_servers", "{server}"]
values = { tool_timeout_sec = 86400 }
confirm = { tool_timeout_sec = "/tool_timeout_sec" }
"#;

const BRIDGE: &str = r"C:\Tools\yagura\yagura-mcp.exe";

fn document(table: &str) -> String {
    let mut source = HEADER.to_string();
    source.push_str(table);
    source
}

fn parse(id: &str, table: &str) -> Result<Profile, ProfileParseError> {
    parse_profile(id, &document(table))
}

fn spec_of(id: &str, table: &str) -> McpRegistrationSpec {
    parse(id, table)
        .unwrap_or_else(|err| panic!("{id} must parse: {err:?}"))
        .mcp_registration
        .unwrap_or_else(|| panic!("{id} must carry a registration table"))
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn default_target() -> RegistrationTarget {
    RegistrationTarget::for_instance(None)
}

/// `JSON_TABLE` with a `deny` table drawing each server as `item`.
fn denying(item: &str) -> String {
    format!("{JSON_TABLE}\n[mcp_registration.deny]\nitem = '{item}'\n")
}

/// A `[hooks]` table whose settings turn off the bridges `{denied_bridges}` names.
const DENYING_HOOKS: &str = r#"[hooks]
config_file = '{"deniedMcpServers":{denied_bridges}}'
args = ["--settings", "{hooks_config_file}"]

"#;

fn assert_rejected(id: &str, table: &str) {
    let result = parse(id, table);
    assert!(
        matches!(result, Err(ProfileParseError::InvalidMcpRegistration(_))),
        "{id}: a broken registration table must exclude the profile with the registration \
         variant, got {result:?}"
    );
}

// ---------------------------------------------------------------------
// Reading the table
// ---------------------------------------------------------------------

#[test]
fn a_profile_without_a_registration_table_has_none() {
    let profile = parse("no-registration", "").expect("a plain profile must parse");
    assert!(profile.mcp_registration.is_none());
}

#[test]
fn a_json_status_table_with_a_settings_edit_is_read_into_the_spec() {
    let spec = spec_of("json-row", JSON_TABLE);
    let target = default_target();

    assert_eq!(spec.group(), None, "a host row names no group");
    assert_eq!(
        spec.render_add(&target, BRIDGE).expect("default instance"),
        strings(&[
            "mcp",
            "add",
            "yagura",
            "--",
            BRIDGE,
            "--for-instance",
            "yagura"
        ])
    );
    assert_eq!(
        spec.render_add(&RegistrationTarget::for_instance(Some("dev")), BRIDGE)
            .expect("a named instance"),
        strings(&[
            "mcp",
            "add",
            "yagura-dev",
            "--",
            BRIDGE,
            "--for-instance",
            "yagura-dev"
        ]),
        "a named instance is named to its bridge, with no environment of its own"
    );
    let status: StatusPlan = spec.render_status(&target);
    match status {
        StatusPlan::Run(args) => {
            assert_eq!(args, strings(&["mcp", "get", "yagura", "--json"]));
        }
        other => panic!("a status with args must run a command, got {other:?}"),
    }
    let toml_set = spec
        .toml_set()
        .expect("the settings edit table must be kept");
    assert_eq!(toml_set.file(), ".neutral/config.toml");
    assert_eq!(toml_set.table(&target), strings(&["mcp_servers", "yagura"]));
    assert_eq!(
        toml_set.values().get("tool_timeout_sec"),
        Some(&toml::Value::Integer(86400))
    );
    assert_eq!(spec.render_probe(BRIDGE), None, "a host row has no probe");
    assert_eq!(spec.render_file_read(".neutral/config.toml"), None);
}

#[test]
fn a_lines_status_table_is_read_into_the_spec() {
    let spec = spec_of("lines-row", LINES_TABLE);
    let target = default_target();
    assert_eq!(
        spec.render_remove(&target),
        strings(&["mcp", "remove", "--scope", "user", "yagura"])
    );
    assert!(spec.toml_set().is_none(), "no settings edit was written");
}

#[test]
fn a_file_status_table_is_read_as_a_file_to_read_rather_than_a_command() {
    let spec = spec_of("file-row", FILE_TABLE);
    let status: StatusPlan = spec.render_status(&default_target());
    match status {
        StatusPlan::ReadFile { file } => assert_eq!(file, ".neutral/mcp_config.json"),
        other => panic!("a status with a file must read that file, got {other:?}"),
    }
}

#[test]
fn a_foreign_environment_table_keeps_its_group_probe_and_file_tools() {
    let spec = spec_of("foreign-row", FOREIGN_TABLE);
    assert_eq!(spec.group(), Some("WSL"));
    assert_eq!(
        spec.render_probe(BRIDGE),
        Some(strings(&["wsl", "-e", "wslpath", "-u", BRIDGE]))
    );
    let read: Vec<String> = spec
        .render_file_read(".neutral/config.toml")
        .expect("the table has a read tool");
    assert_eq!(
        read.last().map(String::as_str),
        Some(".neutral/config.toml")
    );
    assert_eq!(
        read[..read.len() - 1],
        strings(&[
            "wsl",
            "-e",
            "sh",
            "-c",
            "[ -e \"$HOME/$1\" ] || exit 3; cat \"$HOME/$1\"",
            "sh"
        ])[..],
        "the file goes in as a positional argument, never into the script text"
    );
    let replace: Vec<String> = spec
        .render_file_replace(".neutral/config.toml")
        .expect("the table has a replace tool");
    assert_eq!(
        replace.last().map(String::as_str),
        Some(".neutral/config.toml")
    );
}

#[test]
fn a_foreign_file_table_may_have_a_read_tool_without_a_replace_tool() {
    let table = FILE_TABLE.replace(
        "remove = [\"mcp\", \"remove\", \"{server}\"]\n",
        "remove = [\"mcp\", \"remove\", \"{server}\"]\ngroup = \"WSL\"\nfiles = { read = \
         [\"wsl\", \"-e\", \"sh\", \"-c\", \"cat \\\"$HOME/$1\\\"\", \"sh\", \"{file}\"], \
         absent_exit = 3 }\n",
    );
    let table = format!(
        "[host_paths]\nconvert = [\"wsl\", \"-e\", \"wslpath\", \"-u\", \"{{path}}\"]\n\n{table}"
    );
    let spec = spec_of("foreign-file-row", &table);
    assert!(spec.render_file_read(".neutral/mcp_config.json").is_some());
    assert_eq!(spec.render_file_replace(".neutral/mcp_config.json"), None);
}

#[test]
fn a_cli_side_environment_reference_passes_through_verbatim() {
    let table = JSON_TABLE.replace("\"--\", \"{bridge}\", ", "\"${HOME}/bin\", \"{bridge}\", ");
    let spec = spec_of("dollar-brace", &table);
    assert_eq!(
        spec.render_add(&default_target(), BRIDGE)
            .expect("default instance"),
        strings(&[
            "mcp",
            "add",
            "yagura",
            "${HOME}/bin",
            BRIDGE,
            "--for-instance",
            "yagura"
        ])
    );
}

#[test]
fn registration_keys_placed_inside_the_mcp_table_still_exclude_the_profile() {
    let result = parse(
        "mcp-with-add",
        "[mcp]\nargs = [\"--flag\"]\nadd = [\"mcp\", \"add\", \"{server}\"]\n",
    );
    assert!(
        matches!(result, Err(ProfileParseError::Toml(_))),
        "the [mcp] table keeps refusing a key it does not know, got {result:?}"
    );
}

// ---------------------------------------------------------------------
// Excluding a broken table
// ---------------------------------------------------------------------

#[test]
fn a_table_missing_add_remove_or_status_is_rejected() {
    assert_rejected(
        "missing-add",
        &JSON_TABLE.replace(
            "add = [\"mcp\", \"add\", \"{server}\", \"--\", \"{bridge}\", \"--for-instance\", \
             \"{server}\"]\n",
            "",
        ),
    );
    assert_rejected(
        "missing-remove",
        &JSON_TABLE.replace("remove = [\"mcp\", \"remove\", \"{server}\"]\n", ""),
    );
    assert_rejected(
        "missing-status",
        "[mcp_registration]\nadd = [\"mcp\", \"add\", \"{server}\", \"{bridge}\"]\nremove = \
         [\"mcp\", \"remove\", \"{server}\"]\n",
    );
}

#[test]
fn a_status_format_the_mechanism_does_not_read_is_rejected() {
    assert_rejected(
        "unknown-format",
        &JSON_TABLE.replace("format = \"json\"", "format = \"yaml\""),
    );
}

#[test]
fn a_pointer_outside_the_json_pointer_syntax_is_rejected() {
    assert_rejected(
        "bad-command-pointer",
        &JSON_TABLE.replace(
            "command = \"/transport/command\"",
            "command = \"transport/command\"",
        ),
    );
    assert_rejected(
        "bad-args-pointer",
        &JSON_TABLE.replace(
            "args_pointer = \"/transport/args\"",
            "args_pointer = \"transport/args\"",
        ),
    );
    assert_rejected(
        "bad-confirm-pointer",
        &JSON_TABLE.replace(
            "confirm = { tool_timeout_sec = \"/tool_timeout_sec\" }",
            "confirm = { tool_timeout_sec = \"tool_timeout_sec\" }",
        ),
    );
}

#[test]
fn a_placeholder_the_mechanism_does_not_render_is_rejected() {
    assert_rejected(
        "unknown-in-add",
        &JSON_TABLE.replace("\"--\", \"{bridge}\", ", "\"{nope}\", \"{bridge}\", "),
    );
    assert_rejected(
        "unknown-in-status",
        &JSON_TABLE.replace(
            "args = [\"mcp\", \"get\", \"{server}\", \"--json\"]",
            "args = [\"mcp\", \"get\", \"{nope}\", \"--json\"]",
        ),
    );
    assert_rejected(
        "unknown-in-deny",
        &denying(r#"{"serverName":"{server}","x":"{nope}"}"#),
    );
}

#[test]
fn a_deny_table_that_does_not_draw_each_server_by_one_item_or_one_args_list_is_rejected() {
    let spec = spec_of("deny-named", &denying(r#"{"serverName":"{server}"}"#));
    let deny = spec
        .deny()
        .expect("a deny table naming {server} in one JSON value");
    assert_eq!(
        deny.render(&strings(&["a", "b"])),
        r#"[{"serverName":"a"},{"serverName":"b"}]"#
    );

    assert_rejected("deny-no-server", &denying(r#"{"serverName":"yagura"}"#));
    assert_rejected("deny-not-json", &denying(r#"{"serverName":{server}}"#));

    let deny_table = |body: &str| format!("{JSON_TABLE}\n[mcp_registration.deny]\n{body}\n");
    parse(
        "deny-args",
        &deny_table(r#"args = ["--turn-off", "{server}"]"#),
    )
    .unwrap_or_else(|err| panic!("an args list naming {{server}} is a deny table: {err:?}"));

    assert_rejected(
        "deny-item-and-args",
        &deny_table(
            r#"item = '{"serverName":"{server}"}'
args = ["--turn-off", "{server}"]"#,
        ),
    );
    assert_rejected("deny-neither", &deny_table(""));
    assert_rejected(
        "deny-args-no-server",
        &deny_table(r#"args = ["--turn-off", "yagura"]"#),
    );

    let item = r#"item = '{"serverName":"{server}"}'"#;
    let args = r#"args = ["--turn-off", "{server}"]"#;
    let list = r#"
[mcp_registration.list]
args = ["mcp", "list", "--json"]
items = ""
name = "/name"
command = "/transport/command"
disable = ["-c", "mcp_servers.{server}.enabled=false"]
"#;
    parse("list-beside-item", &format!("{}{list}", deny_table(item)))
        .unwrap_or_else(|err| panic!("a list beside an item deny table is read: {err:?}"));
    assert_rejected("list-beside-args", &format!("{}{list}", deny_table(args)));

    let without_hooks = |arg: &str| format!("without_hooks = [\"--settings\", '{arg}']");
    parse(
        "without-hooks-beside-item",
        &deny_table(&format!(
            "{item}
{}",
            without_hooks(r#"{"deniedMcpServers":{denied_bridges}}"#)
        )),
    )
    .unwrap_or_else(|err| panic!("without_hooks beside an item is read: {err:?}"));
    assert_rejected(
        "without-hooks-beside-args",
        &deny_table(&format!(
            "{args}
{}",
            without_hooks(r#"{"deniedMcpServers":{denied_bridges}}"#)
        )),
    );
    assert_rejected(
        "without-hooks-no-denied-bridges",
        &deny_table(&format!(
            "{item}
{}",
            without_hooks(r#"{"deniedMcpServers":[]}"#)
        )),
    );
    assert_rejected(
        "without-hooks-other-placeholder",
        &deny_table(&format!(
            "{item}
{}",
            without_hooks(r#"{"deniedMcpServers":{denied_bridges},"x":"{server}"}"#)
        )),
    );
}

#[test]
fn hooks_and_the_deny_table_must_agree_on_denied_bridges() {
    let with_deny = format!("{DENYING_HOOKS}{}", denying(r#""{server}""#));
    parse("denied-with-deny", &with_deny)
        .unwrap_or_else(|err| panic!("a deny table draws {{denied_bridges}}: {err:?}"));

    let result = parse(
        "denied-without-deny",
        &format!("{DENYING_HOOKS}{JSON_TABLE}"),
    );
    assert!(
        matches!(
            result,
            Err(ProfileParseError::InvalidHooks(
                InjectionSpecError::DeniedBridgesNeedDeny
            ))
        ),
        "with no deny table nothing could fill {{denied_bridges}}, got {result:?}"
    );

    let result = parse(
        "denied-beside-args-deny",
        &format!(
            "{DENYING_HOOKS}{JSON_TABLE}
[mcp_registration.deny]
args = [\"--turn-off\", \"{{server}}\"]
"
        ),
    );
    assert!(
        matches!(
            result,
            Err(ProfileParseError::InvalidHooks(
                InjectionSpecError::DeniedBridgesNeedDeny
            ))
        ),
        "an args deny table draws no {{denied_bridges}}, got {result:?}"
    );

    let unspelling_hooks = r#"[hooks]
config_file = '{"hooks":{}}'
args = ["--settings", "{hooks_config_file}"]

"#;
    let without_hooks = format!(
        "{}without_hooks = [\"--settings\", '{{\"deniedMcpServers\":{{denied_bridges}}}}']
",
        denying(r#""{server}""#)
    );
    parse(
        "unspelt-without-without-hooks",
        &format!("{unspelling_hooks}{}", denying(r#""{server}""#)),
    )
    .unwrap_or_else(|err| panic!("hooks need not spell bridges no without_hooks needs: {err:?}"));
    let result = parse(
        "unspelt-beside-without-hooks",
        &format!("{unspelling_hooks}{without_hooks}"),
    );
    assert!(
        matches!(
            result,
            Err(ProfileParseError::InvalidHooks(
                InjectionSpecError::DeniedBridgesUnspelt
            ))
        ),
        "hooks that stay must turn off the bridges without_hooks would, got {result:?}"
    );
}

/// [`JSON_TABLE`] as a registration table was written while a named instance's
/// environment rode on the command.
const ENVIRONMENT_TABLE: &str = r#"[mcp_registration]
add = ["mcp", "add", "{server}", "{env_args}", "--", "{bridge}"]
remove = ["mcp", "remove", "{server}"]
env_arg = ["--env", "{env}"]

[mcp_registration.status]
args = ["mcp", "get", "{server}", "--json"]
format = "json"
command = "/transport/command"
args_pointer = "/transport/args"
absent = "No MCP server named"
"#;

#[test]
// `profile::list_profiles` is the listing the rejection must reach.
#[allow(clippy::disallowed_methods)]
fn a_table_that_still_carries_the_environment_on_the_command_leaves_the_profile_out_with_a_warning()
{
    // No key may be kept and silently mean nothing: a table pinning the
    // instance would keep naming it in another instance's window.
    let remove = "remove = [\"mcp\", \"remove\", \"{server}\"]\n";
    for (id, table) in [
        ("whole-environment-table", ENVIRONMENT_TABLE.to_string()),
        (
            "env-arg",
            JSON_TABLE.replace(
                remove,
                &format!("{remove}env_arg = [\"--env\", \"{{env}}\"]\n"),
            ),
        ),
        (
            "env-forward",
            FOREIGN_TABLE.replace(
                remove,
                &format!("{remove}env_forward = {{ name = \"WSLENV\", separator = \":\" }}\n"),
            ),
        ),
        (
            "env-args",
            JSON_TABLE.replace(
                "\"{server}\", \"--\"",
                "\"{server}\", \"{env_args}\", \"--\"",
            ),
        ),
        (
            "partial-env-args",
            JSON_TABLE.replace(
                "\"{server}\", \"--\"",
                "\"{server}\", \"x{env_args}\", \"--\"",
            ),
        ),
        (
            "env-in-add",
            JSON_TABLE.replace("\"--\", \"{bridge}\", ", "\"{env}\", \"{bridge}\", "),
        ),
    ] {
        assert_ne!(table, JSON_TABLE, "{id}: the fixture must change the table");
        assert_ne!(
            table, FOREIGN_TABLE,
            "{id}: the fixture must change the table"
        );
        assert_rejected(id, &table);
    }

    let tree = TempDir::new("yagura-registration-environment", "listing");
    let dir = tree.make_dir("profiles");
    std::fs::write(dir.join("old-row.toml"), document(ENVIRONMENT_TABLE)).expect("write old row");
    std::fs::write(dir.join("new-row.toml"), document(JSON_TABLE)).expect("write new row");
    let config = DaemonConfig {
        profiles_dir: Some(dir),
        default_shell: None,
        detection_dir: None,
        ..DaemonConfig::default()
    };

    let listing = list_profiles(&config);
    let ids: Vec<&str> = listing
        .profiles
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert!(ids.contains(&"new-row"), "{ids:?}");
    assert!(
        !ids.contains(&"old-row"),
        "a table that still pins the instance must leave the profile out: {ids:?}"
    );
    assert_eq!(
        listing
            .warnings
            .iter()
            .filter(|line| line.contains("old-row"))
            .count(),
        1,
        "the profile left out is named once: {:?}",
        listing.warnings
    );
}

#[test]
fn file_outside_the_file_tools_is_rejected() {
    assert_rejected(
        "file-in-add",
        &JSON_TABLE.replace("\"--\", \"{bridge}\", ", "\"{file}\", \"{bridge}\", "),
    );
}

#[test]
fn a_settings_file_that_climbs_out_of_home_or_is_absolute_is_rejected() {
    for (id, file) in [
        ("parent-file", "../.neutral/config.toml"),
        ("nested-parent-file", ".neutral/../../config.toml"),
        ("unix-absolute-file", "/etc/neutral/config.toml"),
        (
            "windows-absolute-file",
            "C:\\\\Users\\\\someone\\\\config.toml",
        ),
    ] {
        assert_rejected(
            id,
            &JSON_TABLE.replace(
                "file = \".neutral/config.toml\"",
                &format!("file = \"{file}\""),
            ),
        );
    }
    assert_rejected(
        "parent-status-file",
        &FILE_TABLE.replace(
            "file = \".neutral/mcp_config.json\"",
            "file = \"../mcp_config.json\"",
        ),
    );
}

/// [`FILE_TABLE`] with a JSON settings-file entry whose value names the
/// daemon several levels down: an object holding an array of objects.
fn json_entry_table(file: &str, command: &str) -> String {
    format!(
        "{FILE_TABLE}\n[mcp_registration.json_entry]\nfile = \"{file}\"\n\n\
         [mcp_registration.json_entry.entries.\"{{server}}\"]\n\
         Before = [{{ type = \"command\", command = \"{command}\" }}]\n"
    )
}

#[test]
fn a_json_entry_naming_only_the_daemon_inside_a_home_relative_file_is_read() {
    let spec = spec_of(
        "json-entry",
        &json_entry_table(".neutral/hooks.json", "{daemon} --emit-status running"),
    );
    assert!(spec.json_entry().is_some());
}

#[test]
fn a_json_entry_value_naming_a_placeholder_it_does_not_know_is_rejected() {
    // Nested inside an object and an array, so every level of the walk is crossed.
    assert_rejected(
        "json-entry-unknown",
        &json_entry_table(".neutral/hooks.json", "{nosuch} --emit-status running"),
    );
}

#[test]
fn a_json_entry_file_that_climbs_out_of_home_is_rejected() {
    assert_rejected(
        "json-entry-parent-file",
        &json_entry_table("../hooks.json", "{daemon} --emit-status running"),
    );
}

#[test]
fn a_group_heading_carrying_a_control_or_bidi_character_is_rejected() {
    for (id, group) in [
        ("control-group", "WS\\u0007L"),
        ("bidi-group", "WS\\u202EL"),
    ] {
        assert_rejected(
            id,
            &FOREIGN_TABLE.replace("group = \"WSL\"", &format!("group = \"{group}\"")),
        );
    }
}

#[test]
fn an_unknown_key_anywhere_in_the_table_is_rejected() {
    // A misspelt key must not silently mean "not set".
    assert_rejected(
        "unknown-top-key",
        &JSON_TABLE.replace("[mcp_registration]\n", "[mcp_registration]\nbogus = 1\n"),
    );
    assert_rejected(
        "unknown-status-key",
        &JSON_TABLE.replace(
            "[mcp_registration.status]\n",
            "[mcp_registration.status]\nbogus = 1\n",
        ),
    );
    assert_rejected(
        "unknown-toml-set-key",
        &JSON_TABLE.replace(
            "[mcp_registration.toml_set]\n",
            "[mcp_registration.toml_set]\nbogus = 1\n",
        ),
    );
    assert_rejected(
        "unknown-files-key",
        &FOREIGN_TABLE.replace("absent_exit = 3 }", "absent_exit = 3, bogus = 1 }"),
    );
}

#[test]
fn the_rejection_reads_as_a_fixed_phrase_that_quotes_nothing_from_the_document() {
    let table = JSON_TABLE.replace(
        "\"--\", \"{bridge}\", ",
        "\"{nope}\", \"SECRET-TOKEN-VALUE\", \"{bridge}\", ",
    );
    let err = parse("secret-row", &table).expect_err("an unknown placeholder must be refused");
    assert!(matches!(err, ProfileParseError::InvalidMcpRegistration(_)));
    assert_eq!(err.to_string(), "invalid mcp registration table");
}
