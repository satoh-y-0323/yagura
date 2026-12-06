#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// `profile::list_profiles` is called directly: it is the unit under test.
#![allow(clippy::disallowed_methods)]

//! Integration test: a launch profile's `[delivery]` table -- how the daemon hands text to
//! that profile's CLI without typing it into the composer.
//!
//! The table is read like every other profile table: an unknown key, a value of the wrong
//! type or outside its domain, and a template slot nothing fills each take the whole
//! profile out of the listing with one warning. The profiles this repository ships are read
//! as data and measured through what `parse_profile` returns, so a shipped table that stops
//! parsing, or one that drifts from what the CLI needs, fails here.
//!
//! Availability is decided against a lookup handed in through the configuration, never
//! against the machine running the suite, and the operating system is a value in the
//! configuration: the Windows and the Unix rules are both measured on whichever host runs
//! this binary.

use crate::common;
use crate::common::bins::argv_probe_path;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::bundled_profiles::{bundled_profile_ids, shipped_hook_commands};
use common::docs::read_doc_verbatim;
use common::{Harness, approver_base_config, write_profile};
use yagura_daemon::DaemonConfig;
use yagura_daemon::OpenWindowRequest;
use yagura_daemon::inbox::{DEFAULT_WAKE_EXIT, DoorOutputs, OutputForm};
use yagura_daemon::profile::{
    LaunchOptionValues, Profile, ProfileOs, list_profiles, parse_profile, resolve_launch,
    unavailability, unavailable_reason,
};
use yagura_daemon::profile_delivery::{ProfileDelivery, WakeMode, launch_prompt_injection};
use yagura_daemon::profile_hook_events::HookDeliver;
use yagura_daemon::window::{CliInjection, InjectionKind, WindowProvenance};
use yagura_os::program::ProgramLookup;
use yagura_protocol::{DeliveryStream, ProfileGuidance, ProfileUnavailableKind};
use yagura_test_support::paths::TempDir;

// --- fixtures ---------------------------------------------------------------

/// A profile document with `before_command` (top-level keys and tables) placed ahead of its
/// `[command]` table, so a bare `key = value` fragment stays top-level.
fn source_with(before_command: &str) -> String {
    format!(
        "schema = 1\ndisplay_name = \"Delivery\"\n\n{before_command}\n[command]\ndefault = \
         [\"some-program\"]\n"
    )
}

fn parse_with(before_command: &str) -> Result<Profile, yagura_daemon::profile::ProfileParseError> {
    parse_profile("delivery", &source_with(before_command))
}

fn delivery_of(before_command: &str) -> ProfileDelivery {
    parse_with(before_command)
        .unwrap_or_else(|err| panic!("{before_command:?} should be accepted, got {err:?}"))
        .delivery
        .unwrap_or_else(|| panic!("{before_command:?} declares a [delivery] table"))
}

/// The output of a profile whose `output` is one string: every door prints the same way.
fn every_door(form: OutputForm) -> DoorOutputs {
    DoorOutputs::all(&form)
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_string()).collect()
}

fn shipped(id: &str) -> Profile {
    let source = read_doc_verbatim(&format!("../../profiles/{id}.toml"));
    parse_profile(id, &source)
        .unwrap_or_else(|err| panic!("shipped profile {id} must parse as a valid profile: {err}"))
}

fn shipped_delivery(id: &str) -> ProfileDelivery {
    shipped(id)
        .delivery
        .unwrap_or_else(|| panic!("shipped profile {id} must declare a [delivery] table"))
}

// =============================================================================
// reading the table
// =============================================================================

#[test]
fn a_profile_without_a_delivery_table_declares_no_delivery() {
    assert!(parse_with("").unwrap().delivery.is_none());
}

#[tokio::test]
async fn an_empty_delivery_table_takes_the_documented_defaults() {
    let delivery = delivery_of("[delivery]\n");

    assert_eq!(delivery.output, every_door(OutputForm::Plain));
    assert_eq!(delivery.wake, WakeMode::None);
    assert_eq!(delivery.wake_stream, DeliveryStream::Stderr);
    assert_eq!(delivery.wake_exit, DEFAULT_WAKE_EXIT);
    assert_eq!(delivery.launch_prompt, None);

    // One answer carries 10000 bytes, from the profile's table and from the daemon's own
    // configuration alike.
    let (h, mut client) = crate::inbox::start("delivery-default-limit", |config| {
        config.chat_intro = String::new();
    })
    .await;
    let from_profile = crate::inbox::delivering_window(&h, &mut client, delivery).await;
    let daemons_own = h.open_idle_window(&mut client).await;
    for id in [&from_profile, &daemons_own] {
        crate::inbox::assert_takes_in_up_to(&h, id, 10_000, 0);
        let wide = h
            .registry
            .get(id)
            .expect("window exists")
            .inbox()
            .deposit(yagura_daemon::inbox::Parcel::new("wide", "あ".repeat(3334)));
        assert_eq!(wide.len(), 1, "3334 characters are 10002 bytes");
    }
}

#[test]
fn every_key_of_the_table_is_read_with_the_value_it_was_given() {
    let delivery = delivery_of(
        "[delivery]\n\
         output = '{\"v\":{text}}'\n\
         max_bytes = 777\n\
         wake = \"command\"\n\
         wake_args = [\"queue\", \"--thread\", \"{session}\", \"--message\", \"{text}\"]\n\
         wake_stream = \"stdout\"\n\
         wake_exit = 3\n\
         launch_prompt = [\"-i\", \"{prompt}\"]\n",
    );

    assert_eq!(
        delivery.output,
        every_door(OutputForm::Template("{\"v\":{text}}".into()))
    );
    assert_eq!(
        delivery.wake,
        WakeMode::Command(strings(&[
            "queue",
            "--thread",
            "{session}",
            "--message",
            "{text}"
        ]))
    );
    assert_eq!(delivery.wake_stream, DeliveryStream::Stdout);
    assert_eq!(delivery.wake_exit, 3);
    assert_eq!(delivery.launch_prompt, Some(strings(&["-i", "{prompt}"])));
}

#[tokio::test]
async fn the_limit_is_max_bytes_and_an_older_max_chars_is_read_as_it_with_a_warning() {
    let (h, mut client) = crate::inbox::start("delivery-max-bytes", |config| {
        config.chat_intro = String::new();
    })
    .await;
    // (what, the table, the limit one answer has)
    for (what, table, limit) in [
        ("max_bytes", "[delivery]\nmax_bytes = 777\n", 777),
        ("max_chars alone", "[delivery]\nmax_chars = 50\n", 50),
        (
            "max_chars beside max_bytes",
            "[delivery]\nmax_chars = 50\nmax_bytes = 70\n",
            70,
        ),
    ] {
        let profile =
            parse_with(table).unwrap_or_else(|err| panic!("{what}: accepted, got {err:?}"));
        if table.contains("max_chars") && !table.contains("max_bytes") {
            assert!(
                profile.warnings.iter().any(|w| w.contains("max_bytes")),
                "{what}: the older key is reported, naming the one to write: {:?}",
                profile.warnings
            );
        }
        let delivery = profile
            .delivery
            .unwrap_or_else(|| panic!("{what}: declares a [delivery] table"));
        let id = crate::inbox::delivering_window(&h, &mut client, delivery).await;
        crate::inbox::assert_takes_in_up_to(&h, &id, limit, 0);
    }
}

#[test]
fn a_top_level_shim_guidance_is_read_with_every_part_it_was_given_and_needs_only_its_text() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-guidance-read");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);

    for (top, expected) in [
        (
            "shim_guidance = { text = \"Install the standalone build:\", command = \"get it | run\", \
             url = \"https://example.test/install\" }\n",
            guidance(
                "Install the standalone build:",
                Some("get it | run"),
                Some("https://example.test/install"),
            ),
        ),
        (
            "shim_guidance = { text = \"Use the native build.\" }\n",
            guidance("Use the native build.", None, None),
        ),
        (
            "[shim_guidance]\ntext = \"Read the notes.\"\nurl = \"https://example.test/notes\"\n",
            guidance("Read the notes.", None, Some("https://example.test/notes")),
        ),
    ] {
        let found = unavailability(&shim_profile(top, WAKE_COMMAND), &config)
            .unwrap_or_else(|| panic!("{top:?}: a wake by command through a shim is unusable"));
        assert_eq!(found.guidance, Some(expected), "{top:?}");
    }
}

#[test]
fn the_three_ways_to_wake_a_waiting_cli_are_all_readable() {
    assert_eq!(
        delivery_of("[delivery]\nwake = \"none\"\n").wake,
        WakeMode::None
    );
    assert_eq!(
        delivery_of("[delivery]\nwake = \"wait\"\n").wake,
        WakeMode::Wait
    );
    assert_eq!(
        delivery_of("[delivery]\nwake = \"command\"\nwake_args = [\"go\", \"{text}\"]\n").wake,
        WakeMode::Command(strings(&["go", "{text}"]))
    );
}

#[test]
fn the_edges_of_each_value_domain_are_accepted() {
    for (what, fragment) in [
        ("max_bytes of one", "[delivery]\nmax_bytes = 1\n"),
        ("wake_exit of zero", "[delivery]\nwake_exit = 0\n"),
        ("wake_exit of 255", "[delivery]\nwake_exit = 255\n"),
        ("the plain output form", "[delivery]\noutput = \"plain\"\n"),
        (
            "a template with the text twice",
            "[delivery]\noutput = '{\"a\":{text},\"b\":{text}}'\n",
        ),
        (
            "stderr as the wake stream",
            "[delivery]\nwake_stream = \"stderr\"\n",
        ),
        (
            "a guidance url with a path, a query and a fragment",
            "shim_guidance = { text = \"t\", url = \"https://a.test/b?c=d#e\" }\n",
        ),
    ] {
        parse_with(fragment)
            .unwrap_or_else(|err| panic!("{what}: should be accepted, got {err:?}"));
    }
}

#[test]
fn a_table_that_breaks_a_rule_takes_its_profile_out_of_the_reading() {
    let cases: [(&str, &str); 37] = [
        ("an unknown key", "[delivery]\nbogus = 1\n"),
        ("a delivery that is not a table", "delivery = 1\n"),
        ("max_bytes as a string", "[delivery]\nmax_bytes = \"10\"\n"),
        ("max_bytes of zero", "[delivery]\nmax_bytes = 0\n"),
        ("a negative max_bytes", "[delivery]\nmax_bytes = -5\n"),
        (
            "an output that is neither plain nor a template",
            "[delivery]\noutput = \"xml\"\n",
        ),
        (
            "a template with a slot nothing fills",
            "[delivery]\noutput = '{\"a\":{text},\"b\":{session}}'\n",
        ),
        (
            "a template that is not JSON once the text is in",
            "[delivery]\noutput = '{\"a\":{text}'\n",
        ),
        ("an unknown wake mode", "[delivery]\nwake = \"poll\"\n"),
        ("wake as a number", "[delivery]\nwake = 1\n"),
        (
            "wake command without its arguments",
            "[delivery]\nwake = \"command\"\n",
        ),
        (
            "wake arguments without the command mode",
            "[delivery]\nwake = \"wait\"\nwake_args = [\"go\", \"{text}\"]\n",
        ),
        (
            "a wake argument slot nothing fills",
            "[delivery]\nwake = \"command\"\nwake_args = [\"go\", \"{nope}\", \"{text}\"]\n",
        ),
        (
            "wake arguments that never carry the text",
            "[delivery]\nwake = \"command\"\nwake_args = [\"go\", \"{session}\"]\n",
        ),
        (
            "an unknown wake stream",
            "[delivery]\nwake_stream = \"stdin\"\n",
        ),
        ("a wake exit above 255", "[delivery]\nwake_exit = 256\n"),
        ("a negative wake exit", "[delivery]\nwake_exit = -1\n"),
        ("a wake exit as a string", "[delivery]\nwake_exit = \"2\"\n"),
        (
            "a wake timeout, which the hook command carries",
            "[delivery]\nwake_timeout_secs = 86400\n",
        ),
        (
            "a session pointer, which the hook command carries",
            "[delivery]\nsession_pointer = \"/session_id\"\n",
        ),
        (
            "a launch prompt that is not a list",
            "[delivery]\nlaunch_prompt = \"x\"\n",
        ),
        (
            "a launch prompt slot nothing fills",
            "[delivery]\nlaunch_prompt = [\"--\", \"{nope}\"]\n",
        ),
        (
            "a launch prompt that never carries the prompt",
            "[delivery]\nlaunch_prompt = [\"--\"]\n",
        ),
        (
            "a launch prompt with an empty element",
            "[delivery]\nlaunch_prompt = [\"\", \"{prompt}\"]\n",
        ),
        (
            "a shim guidance inside the delivery table, which moved to the top level",
            "[delivery]\nshim_guidance = { text = \"t\" }\n",
        ),
        ("a shim guidance that is a number", "shim_guidance = 5\n"),
        (
            "a shim guidance that is a bare string",
            "shim_guidance = \"Use the native build.\"\n",
        ),
        (
            "a shim guidance without its text",
            "shim_guidance = { command = \"get it\" }\n",
        ),
        (
            "a shim guidance with an empty text",
            "shim_guidance = { text = \" \" }\n",
        ),
        (
            "a shim guidance with an empty command",
            "shim_guidance = { text = \"t\", command = \"\" }\n",
        ),
        (
            "a shim guidance with a key nothing reads",
            "shim_guidance = { text = \"t\", link = \"https://a.test\" }\n",
        ),
        (
            "a shim guidance command that is not a string",
            "shim_guidance = { text = \"t\", command = [\"a\"] }\n",
        ),
        (
            "a shim guidance url that is not https",
            "shim_guidance = { text = \"t\", url = \"http://a.test\" }\n",
        ),
        (
            "a shim guidance url that runs script",
            "shim_guidance = { text = \"t\", url = \"javascript:alert(1)\" }\n",
        ),
        (
            "a shim guidance url with no host",
            "shim_guidance = { text = \"t\", url = \"https://\" }\n",
        ),
        (
            "a shim guidance url with a space in it",
            "shim_guidance = { text = \"t\", url = \"https://a.test/b c\" }\n",
        ),
        (
            "a shim guidance text with a control character",
            "shim_guidance = { text = \"a\\u001bb\" }\n",
        ),
    ];
    for (what, fragment) in cases {
        assert!(
            parse_with(fragment).is_err(),
            "{what}: the profile must not be accepted"
        );
    }
}

const CONTEXT_FORM: &str = r#"{"door":"context","t":{text}}"#;
const TAKE_FORM: &str = r#"{"door":"take","t":{text}}"#;
const WAIT_FORM: &str = r#"{"door":"wait","t":{text}}"#;

#[test]
fn an_output_table_gives_each_door_its_own_form_and_a_door_it_leaves_out_prints_plain() {
    let delivery = delivery_of(&format!(
        "[delivery.output]\ncontext = '{CONTEXT_FORM}'\ntake = '{TAKE_FORM}'\n"
    ));
    assert_eq!(
        delivery.output,
        DoorOutputs {
            context: OutputForm::Template(CONTEXT_FORM.into()),
            take: OutputForm::Template(TAKE_FORM.into()),
            wait: OutputForm::Plain,
            block: OutputForm::Plain,
        }
    );

    let every = delivery_of(&format!(
        "[delivery.output]\ncontext = \"plain\"\ntake = '{TAKE_FORM}'\nwait = '{WAIT_FORM}'\n"
    ));
    assert_eq!(
        every.output,
        DoorOutputs {
            context: OutputForm::Plain,
            take: OutputForm::Template(TAKE_FORM.into()),
            wait: OutputForm::Template(WAIT_FORM.into()),
            block: OutputForm::Plain,
        }
    );
    assert_eq!(
        every.spec().output,
        every.output,
        "a window answers at each door with the form its profile gave that door"
    );

    for (what, fragment) in [
        (
            "a door that does not exist",
            "[delivery.output]\nreport = \"plain\"\n".to_string(),
        ),
        (
            "a door form that is neither plain nor a template",
            "[delivery.output]\ncontext = \"xml\"\n".to_string(),
        ),
        (
            "a door template with a slot nothing fills",
            "[delivery.output]\ntake = '{\"a\":{text},\"b\":{session}}'\n".to_string(),
        ),
        (
            "a door template that is not JSON once the text is in",
            "[delivery.output]\nwait = '{\"a\":{text}'\n".to_string(),
        ),
        (
            "a door form that is not a string",
            "[delivery.output]\ntake = 1\n".to_string(),
        ),
    ] {
        assert!(
            parse_with(&fragment).is_err(),
            "{what}: the profile must not be accepted"
        );
    }
}

#[test]
fn an_invalid_delivery_table_leaves_its_profile_out_of_the_listing_with_one_warning() {
    let tree = TempDir::new("yagura-cli-test", "delivery-invalid-listing");
    let profiles_dir = tree.make_dir("profiles");
    write_profile(
        &profiles_dir,
        "delivery-ok",
        &source_with("[delivery]\nmax_bytes = 100\n"),
    );
    let invalid = [
        ("delivery-unknown-key", "[delivery]\nbogus = 1\n"),
        ("delivery-bad-range", "[delivery]\nmax_bytes = 0\n"),
        (
            "delivery-unknown-slot",
            "[delivery]\nlaunch_prompt = [\"{nope}\"]\n",
        ),
        (
            "delivery-secret",
            "shim_guidance = { text = \"SECRET-TOKEN-XYZ\" }\n[delivery]\nbogus = 1\n",
        ),
    ];
    for (id, fragment) in invalid {
        write_profile(&profiles_dir, id, &source_with(fragment));
    }
    let config = config_with(Some(profiles_dir), lookup_nothing(), ProfileOs::host());

    let listing = list_profiles(&config);

    assert!(
        listing
            .profiles
            .iter()
            .any(|entry| entry.id == "delivery-ok"),
        "a valid table leaves its profile listed: {:?}",
        listing.profiles
    );
    for (id, _) in invalid {
        assert!(
            !listing.profiles.iter().any(|entry| entry.id == id),
            "{id} must be left out of the listing"
        );
        let naming: Vec<_> = listing.warnings.iter().filter(|w| w.contains(id)).collect();
        assert_eq!(
            naming.len(),
            1,
            "{id} must produce one warning: {:?}",
            listing.warnings
        );
    }
    assert!(
        listing
            .warnings
            .iter()
            .all(|w| !w.contains("SECRET-TOKEN-XYZ")),
        "a warning never quotes the document: {:?}",
        listing.warnings
    );
}

// =============================================================================
// the profiles this repository ships
// =============================================================================

#[test]
fn the_claude_code_profiles_wake_a_waiting_cli_through_a_wait() {
    for id in ["claude-code", "wsl-claude-code"] {
        let delivery = shipped_delivery(id);
        assert_eq!(delivery.wake, WakeMode::Wait, "{id}");
        assert_eq!(delivery.wake_stream, DeliveryStream::Stderr, "{id}");
        assert_eq!(delivery.wake_exit, 2, "{id}");
        assert_eq!(
            delivery.launch_prompt,
            Some(strings(&["--", "{prompt}"])),
            "{id}: the prompt follows `--` because the MCP config flag takes several values"
        );
    }
}

#[test]
fn the_codex_profiles_wake_a_waiting_cli_by_queueing_a_message_on_its_session() {
    for id in ["codex-cli", "wsl-codex-cli"] {
        let delivery = shipped_delivery(id);
        assert_eq!(
            delivery.wake,
            WakeMode::Command(strings(&[
                "queue",
                "--thread",
                "{session}",
                "--message",
                "{text}"
            ])),
            "{id}"
        );
        assert_eq!(delivery.launch_prompt, Some(strings(&["{prompt}"])), "{id}");
    }
}

#[test]
fn the_host_codex_profile_says_how_to_get_a_build_that_is_not_a_windows_shim() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shipped-codex-shim");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/codex.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);

    let found = unavailability(&shipped("codex-cli"), &config)
        .expect("a wake by command through codex.cmd is unusable");
    assert_eq!(
        found.guidance,
        Some(guidance(
            "Install the standalone Codex from a new PowerShell window, then restart yagura:",
            Some(
                r#"powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 | iex""#
            ),
            Some("https://learn.chatgpt.com/docs/codex/cli.md"),
        )),
        "the text, the command to copy and the page are carried apart"
    );
}

#[test]
fn the_shell_profile_declares_no_delivery() {
    assert!(shipped("shell").delivery.is_none());
}

/// The doors a CLI's hook answers through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Door {
    Context,
    Take,
    Wait,
    Block,
}

/// How a CLI reads the answer of a hook: where the text sits in the JSON it prints, and
/// whether the answer must also name the event the hook ran for.
struct CliForm {
    text: &'static str,
    names_event: bool,
}

/// The CLI's documented form for the shipped profile `id` (`wsl-` versions share it).
fn cli_form(id: &str) -> Option<CliForm> {
    let (text, names_event) = match id.strip_prefix("wsl-").unwrap_or(id) {
        "codex-cli" | "claude-code" | "muse-code" => {
            ("/hookSpecificOutput/additionalContext", true)
        }
        "grok-build" => ("/hookSpecificOutput/additionalContext", false),
        "copilot-cli" => ("/additionalContext", false),
        _ => return None,
    };
    Some(CliForm { text, names_event })
}

/// The bodies every wired door is measured with: yagura's own shape (it opens with `[`,
/// holds a line break and quotes) and one that is itself a JSON object.
const DOOR_BODIES: [&str; 3] = [
    "[yagura role] r: read it with get_role.",
    r#"{"continue":false}"#,
    "[yagura chat] {\"body\":\"a\nb \\\"q\\\"\"}",
];

/// The doors the profile's hooks call, each with the event name its hook is registered
/// under and whether the door names that event to the form (`--hook`) or not (`--deliver-*`).
fn wired_doors(profile: &Profile) -> BTreeSet<(Door, String, bool)> {
    let mut doors = BTreeSet::new();
    for lines in shipped_hook_commands(profile) {
        for (event, line) in lines {
            let tokens: Vec<&str> = line
                .split(|c: char| c.is_whitespace() || c == ')')
                .filter(|token| !token.is_empty())
                .collect();
            for (at, token) in tokens.iter().enumerate() {
                match *token {
                    "--deliver-context" => {
                        doors.insert((Door::Context, event.clone(), false));
                    }
                    "--deliver-take" => {
                        doors.insert((Door::Take, event.clone(), false));
                    }
                    "--deliver-wait" => {
                        doors.insert((Door::Wait, event.clone(), false));
                    }
                    "--hook" => {
                        let Some(name) = tokens.get(at + 2) else {
                            continue;
                        };
                        let deliver = profile
                            .hook_events
                            .as_ref()
                            .and_then(|events| events.get(name))
                            .and_then(|event| event.deliver.as_ref());
                        let door = match deliver {
                            Some(HookDeliver::Context) => Door::Context,
                            Some(HookDeliver::Take) => Door::Take,
                            Some(HookDeliver::Block) => Door::Block,
                            _ => continue,
                        };
                        doors.insert((door, (*name).to_string(), true));
                    }
                    _ => {}
                }
            }
        }
    }
    doors
}

/// Everything a wired door of `profile` prints that its CLI would not read as the text.
fn wired_door_failures(id: &str, profile: &Profile) -> Vec<String> {
    let mut failures = Vec::new();
    let Some(delivery) = &profile.delivery else {
        return failures;
    };
    let Some(cli) = cli_form(id) else {
        failures.push(format!("{id}: the CLI's form is not in the table"));
        return failures;
    };
    let doors = wired_doors(profile);
    if doors.is_empty() {
        failures.push(format!("{id}: no hook of it calls a door that prints"));
    }
    let spec = delivery.spec();
    for (door, event, names_event) in doors {
        let outputs = if names_event {
            spec.for_event(&event).output
        } else {
            spec.output.clone()
        };
        let form = match door {
            Door::Context => &outputs.context,
            Door::Take => &outputs.take,
            Door::Wait => &outputs.wait,
            Door::Block => &outputs.block,
        };
        let on_stdout = door != Door::Wait || delivery.wake_stream == DeliveryStream::Stdout;
        for body in DOOR_BODIES {
            let at = format!("{id} {door:?} on {event} with {body:?}");
            let printed = form.render(body);
            if !on_stdout {
                if printed != body {
                    failures.push(format!(
                        "{at}: a stderr wait prints the text itself, got {printed:?}"
                    ));
                }
                continue;
            }
            let json = match serde_json::from_str::<serde_json::Value>(&printed) {
                Ok(json) if json.is_object() => json,
                _ => {
                    failures.push(format!("{at}: not a JSON object: {printed:?}"));
                    continue;
                }
            };
            if door == Door::Block {
                if json.pointer("/decision") != Some(&serde_json::json!("block")) {
                    failures.push(format!("{at}: /decision is not \"block\": {printed:?}"));
                }
                if json.pointer("/reason") != Some(&serde_json::json!(body)) {
                    failures.push(format!("{at}: /reason is not the text: {printed:?}"));
                }
                continue;
            }
            if json.pointer(cli.text) != Some(&serde_json::json!(body)) {
                failures.push(format!("{at}: {} is not the text: {printed:?}", cli.text));
            }
            let named = json
                .pointer("/hookSpecificOutput/hookEventName")
                .or_else(|| json.pointer("/hookEventName"));
            match named {
                Some(name) if name.as_str() == Some(event.as_str()) => {}
                Some(name) => {
                    failures.push(format!("{at}: hookEventName is {name}, not {event:?}"));
                }
                None if cli.names_event => failures.push(format!("{at}: hookEventName is missing")),
                None => {}
            }
        }
    }
    failures
}

/// What [`wired_door_failures`] finds in the shipped profile `id` once the one line of its
/// source that starts with `line_start` is edited by `edit` (`None`: the text it looks for
/// is not on the line). `Err` when the edit does not apply or the result is not a profile.
fn failures_after_edit(
    id: &str,
    line_start: &str,
    edit: impl Fn(&str) -> Option<String>,
) -> Result<Vec<String>, String> {
    let source = read_doc_verbatim(&format!("../../profiles/{id}.toml"));
    let mut edited = String::new();
    let mut applied = false;
    for line in source.split_inclusive('\n') {
        if !applied && line.starts_with(line_start) {
            let Some(replacement) = edit(line) else {
                return Err(format!(
                    "{id}: the line `{line_start}` lacks the text to edit"
                ));
            };
            edited.push_str(&replacement);
            applied = true;
        } else {
            edited.push_str(line);
        }
    }
    if !applied {
        return Err(format!("{id}: no line starts with `{line_start}`"));
    }
    let profile = parse_profile(id, &edited)
        .map_err(|err| format!("{id}: the edited source is not a profile: {err}"))?;
    Ok(wired_door_failures(id, &profile))
}

#[test]
fn every_door_a_shipped_hook_calls_prints_the_form_its_cli_reads() {
    let mut failures = Vec::new();
    for id in bundled_profile_ids() {
        let profile = shipped(&id);
        if profile.delivery.is_some() {
            failures.extend(wired_door_failures(&id, &profile));
        }
    }

    // The check must still find what it is for: each edit breaks one thing in a copy of a
    // shipped source, and the check has to report it.
    let edits: [(&str, Result<Vec<String>, String>); 3] = [
        (
            "codex-cli without its take form",
            failures_after_edit("codex-cli", "take = ", |_| Some(String::new())),
        ),
        (
            "claude-code naming no event in its context form",
            failures_after_edit("claude-code", "context = ", |line| {
                let from = r#""hookEventName":"SessionStart""#;
                line.contains(from)
                    .then(|| line.replace(from, r#""hookEventName":{event}"#))
            }),
        ),
        (
            "codex-cli with the wrong key for its context text",
            failures_after_edit("codex-cli", "context = ", |line| {
                let from = r#""additionalContext""#;
                line.contains(from)
                    .then(|| line.replace(from, r#""additionalContexts""#))
            }),
        ),
    ];
    for (what, found) in edits {
        match found {
            Ok(found) if found.is_empty() => {
                failures.push(format!("the check finds nothing in {what}"));
            }
            Ok(_) => {}
            Err(why) => failures.push(format!("the edit for {what} did not apply: {why}")),
        }
    }

    assert!(
        failures.is_empty(),
        "{} problems:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// Every number a `[hooks]` argument gives as `additionalContextLimit=`.
fn context_limits_in(hooks: Option<&toml::Value>) -> Vec<usize> {
    const KEY: &str = "additionalContextLimit=";
    let args = hooks
        .and_then(|hooks| hooks.get("args"))
        .and_then(toml::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    args.iter()
        .filter_map(toml::Value::as_str)
        .flat_map(|arg| {
            arg.match_indices(KEY)
                .map(move |(at, _)| &arg[at + KEY.len()..])
        })
        .map(|rest| {
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            digits
                .parse()
                .unwrap_or_else(|err| panic!("{rest:?} is not a limit: {err}"))
        })
        .collect()
}

#[tokio::test]
async fn each_shipped_window_carries_the_bytes_its_own_profile_declares() {
    // The widest form a shipped profile prints in adds this much around the text.
    const SLACK: usize = 256;
    let (h, mut client) = crate::inbox::start("delivery-shipped-limits", |config| {
        config.chat_intro = String::new();
    })
    .await;
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profiles");
    let mut checked = 0;
    for file in std::fs::read_dir(&dir).expect("the shipped profiles directory reads") {
        let path = file.expect("a directory entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let id = path.file_stem().and_then(|s| s.to_str()).expect("UTF-8");
        let profile = shipped(id);
        let Some(delivery) = profile.delivery.clone() else {
            continue;
        };
        let document: toml::Table = read_doc_verbatim(&format!("../../profiles/{id}.toml"))
            .parse()
            .unwrap_or_else(|err| panic!("{id}: {err}"));
        let table = document["delivery"].as_table().expect("a table");
        assert!(
            !table.contains_key("max_chars") && profile.warnings.is_empty(),
            "{id}: a shipped profile is read with no warning: {:?}",
            profile.warnings
        );
        let limit = table.get("max_bytes").map_or(10_000, |value| {
            value
                .as_integer()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_else(|| panic!("{id}: max_bytes is a count"))
        });
        for hook_limit in context_limits_in(document.get("hooks")) {
            assert_eq!(
                hook_limit, limit,
                "{id}: what a hook may carry is the table's own limit"
            );
        }
        let window = crate::inbox::delivering_window(&h, &mut client, delivery).await;
        crate::inbox::assert_takes_in_up_to(&h, &window, limit, SLACK);
        checked += 1;
    }
    assert!(checked > 0, "no shipped profile declares delivery");
}

// =============================================================================
// availability
// =============================================================================

fn file_exists(path: &Path) -> bool {
    path.is_file()
}

fn lookup_nothing() -> ProgramLookup {
    ProgramLookup {
        path_dirs: Vec::new(),
        extra_bin_dirs: Vec::new(),
        windows_comspec: None,
    }
}

fn lookup_in(dir: &Path) -> ProgramLookup {
    ProgramLookup {
        path_dirs: vec![dir.to_path_buf()],
        extra_bin_dirs: Vec::new(),
        windows_comspec: Some(PathBuf::from("cmd.exe")),
    }
}

fn config_with(
    profiles_dir: Option<PathBuf>,
    lookup: ProgramLookup,
    host_os: ProfileOs,
) -> DaemonConfig {
    DaemonConfig {
        profiles_dir,
        host_os,
        program_lookup: lookup,
        program_is_executable: file_exists,
        default_shell: None,
        detection_dir: None,
        ..DaemonConfig::default()
    }
}

const WAKE_COMMAND: &str = "wake = \"command\"\nwake_args = [\"queue\", \"{text}\"]\n";

fn profile_running(program: &str, delivery_lines: &str) -> Profile {
    profile_source_running(program, "", delivery_lines)
}

/// A `shimmed` profile with `top_level` (top-level keys or tables) ahead of its `[command]`.
fn shim_profile(top_level: &str, delivery_lines: &str) -> Profile {
    profile_source_running("shimmed", top_level, delivery_lines)
}

fn profile_source_running(program: &str, top_level: &str, delivery_lines: &str) -> Profile {
    parse_profile(
        "shimmed",
        &format!(
            "schema = 1\ndisplay_name = \"Shimmed\"\n{top_level}\n[command]\ndefault = [\"{program}\"]\n\n\
             [delivery]\n{delivery_lines}"
        ),
    )
    .expect("the profile is valid")
}

fn guidance(text: &str, command: Option<&str>, url: Option<&str>) -> ProfileGuidance {
    ProfileGuidance {
        text: text.to_string(),
        command: command.map(str::to_string),
        url: url.map(str::to_string),
    }
}

/// A `shim_guidance` inline table holding `guidance`'s fields.
fn guidance_line(guidance: &ProfileGuidance) -> String {
    let mut fields = vec![format!("text = \"{}\"", guidance.text)];
    if let Some(command) = &guidance.command {
        fields.push(format!("command = \"{command}\""));
    }
    if let Some(url) = &guidance.url {
        fields.push(format!("url = \"{url}\""));
    }
    format!("shim_guidance = {{ {} }}\n", fields.join(", "))
}

fn guided_profile(guidance: &ProfileGuidance) -> Profile {
    shim_profile(&guidance_line(guidance), WAKE_COMMAND)
}

/// What follows `sentence` in `reason`, after checking that `reason` starts with it.
fn after_sentence<'a>(reason: &'a str, sentence: &str) -> &'a str {
    reason
        .strip_prefix(sentence)
        .unwrap_or_else(|| panic!("{reason:?} must start with the core's sentence {sentence:?}"))
}

/// Whether `parts` appear in `text` in this order, none overlapping the next.
fn in_order(text: &str, parts: &[&str]) -> bool {
    let mut rest = text;
    for part in parts {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

#[test]
fn a_command_wake_profile_that_resolves_to_a_windows_shim_is_unavailable() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-unavailable");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    tree.write_file("bin/batched.bat", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);

    for program in ["shimmed", "batched"] {
        let profile = profile_running(program, WAKE_COMMAND);
        let reason = unavailable_reason(&profile, &config);
        assert!(
            reason.is_some(),
            "{program}: a message cannot be queued through a shim, so the profile is unusable"
        );
    }
}

#[test]
fn the_reason_is_a_fixed_sentence_followed_by_every_part_of_the_profiles_own_guidance() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-reason");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);
    let guidance_a = guidance(
        "Guidance A: install the other build:",
        Some("fetch-a | run-a"),
        Some("https://a.test/install"),
    );
    let guidance_b = guidance("Guidance B, a different text.", None, None);

    let reason_bare = unavailable_reason(&profile_running("shimmed", WAKE_COMMAND), &config)
        .expect("unavailable");
    let reason_a = unavailable_reason(&guided_profile(&guidance_a), &config).expect("unavailable");
    let reason_b = unavailable_reason(&guided_profile(&guidance_b), &config).expect("unavailable");

    let sentence = reason_bare.as_str();
    assert!(
        in_order(
            after_sentence(&reason_a, sentence),
            &[
                "Guidance A: install the other build:",
                "fetch-a | run-a",
                "https://a.test/install"
            ]
        ),
        "a reader of the reason alone (list_profiles over MCP) still gets the text, the \
         command and the page, in that order: {reason_a:?}"
    );
    assert!(
        after_sentence(&reason_b, sentence).contains("Guidance B, a different text."),
        "{reason_b:?}"
    );
    assert!(
        sentence.contains(".cmd") && sentence.contains(".bat") && sentence.contains("Windows"),
        "the sentence says what cannot be used: {sentence:?}"
    );
    let lowered = sentence.to_lowercase();
    for foreign in ["http", "codex", "claude", "npm", "install"] {
        assert!(
            !lowered.contains(foreign),
            "the core's sentence names no vendor, URL or remedy ({foreign}): {sentence:?}"
        );
    }
}

#[test]
fn the_shim_reason_is_listed_beside_the_entry_and_matches_the_availability_flag() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-listing");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let profiles_dir = tree.make_dir("profiles");
    let declared = guidance(
        "Use the native build:",
        Some("get-native"),
        Some("https://a.test/native"),
    );
    write_profile(
        &profiles_dir,
        "shimmed",
        &format!(
            "schema = 1\ndisplay_name = \"Shimmed\"\n{}\n[command]\ndefault = [\"shimmed\"]\n\n\
             [delivery]\n{WAKE_COMMAND}",
            guidance_line(&declared)
        ),
    );
    let config = config_with(Some(profiles_dir), lookup_in(&bin), ProfileOs::Windows);

    let listing = list_profiles(&config);

    let entry = listing
        .profiles
        .iter()
        .find(|entry| entry.id == "shimmed")
        .expect("the profile is listed");
    assert!(!entry.available);
    let reason = entry.unavailable_reason.as_deref().expect("a reason");
    assert!(
        in_order(
            reason,
            &[
                "Use the native build:",
                "get-native",
                "https://a.test/native"
            ]
        ),
        "{reason:?}"
    );
    assert_eq!(
        entry.unavailable_kind,
        Some(ProfileUnavailableKind::NeedsNativeProgram)
    );
    assert_eq!(
        entry.unavailable_guidance,
        Some(declared),
        "the guidance is carried on its own, so a reader can show the text, copy the command \
         and open the page without taking the reason apart"
    );
}

#[test]
fn the_shim_unavailability_carries_its_kind_and_the_profiles_guidance_alone() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-kind");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);
    let declared = guidance(
        "Install the standalone build: see the profile notes.",
        None,
        None,
    );

    let guided = guided_profile(&declared);
    let found = unavailability(&guided, &config).expect("unavailable");
    assert_eq!(found.kind, ProfileUnavailableKind::NeedsNativeProgram);
    assert_eq!(found.guidance, Some(declared));
    assert_eq!(Some(found.reason), unavailable_reason(&guided, &config));

    let bare = profile_running("shimmed", WAKE_COMMAND);
    let found = unavailability(&bare, &config).expect("unavailable");
    assert_eq!(found.kind, ProfileUnavailableKind::NeedsNativeProgram);
    assert_eq!(
        found.guidance, None,
        "a profile that declares no guidance has none to carry"
    );
}

#[test]
fn a_profile_that_only_declares_a_launch_prompt_stays_usable_through_a_shim() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-launch-prompt");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);

    for lines in [
        "launch_prompt = [\"{prompt}\"]\n",
        "wake = \"wait\"\n",
        "wake = \"none\"\n",
        "",
    ] {
        assert_eq!(
            unavailable_reason(&profile_running("shimmed", lines), &config),
            None,
            "{lines:?}: only a wake by command needs a program that is not a shim"
        );
    }
}

#[test]
fn a_profile_without_a_delivery_table_is_unaffected_by_the_shim_rule() {
    let tree = TempDir::new("yagura-cli-test", "delivery-shim-no-table");
    let bin = tree.make_dir("bin");
    tree.write_file("bin/shimmed.cmd", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);
    let profile = parse_profile(
        "plain",
        "schema = 1\ndisplay_name = \"Plain\"\n\n[command]\ndefault = [\"shimmed\"]\n",
    )
    .unwrap();

    assert_eq!(unavailable_reason(&profile, &config), None);
}

#[test]
fn a_command_wake_profile_that_resolves_to_a_native_program_is_usable() {
    let tree = TempDir::new("yagura-cli-test", "delivery-native");
    let windows_bin = tree.make_dir("winbin");
    tree.write_file("winbin/native.exe", "");
    let unix_bin = tree.make_dir("unixbin");
    tree.write_file("unixbin/native", "");
    let profile = profile_running("native", WAKE_COMMAND);

    assert_eq!(
        unavailable_reason(
            &profile,
            &config_with(None, lookup_in(&windows_bin), ProfileOs::Windows)
        ),
        None,
        "an .exe starts as it is"
    );
    for os in [ProfileOs::Linux, ProfileOs::MacOs] {
        assert_eq!(
            unavailable_reason(&profile, &config_with(None, lookup_in(&unix_bin), os)),
            None,
            "{os:?}: nothing is a shim off Windows"
        );
    }
}

#[test]
fn a_program_that_is_not_found_keeps_the_not_found_reason_whatever_the_delivery_says() {
    let tree = TempDir::new("yagura-cli-test", "delivery-not-found");
    let bin = tree.make_dir("bin");
    let with_wake = profile_running("missing", WAKE_COMMAND);
    let without = profile_running("missing", "");
    let config = config_with(None, lookup_in(&bin), ProfileOs::Windows);

    let reason = unavailable_reason(&with_wake, &config).expect("not found");
    assert_eq!(Some(reason), unavailable_reason(&without, &config));
}

// =============================================================================
// the launch prompt is an argument of the spawn only
// =============================================================================

#[test]
fn a_launch_carries_the_profiles_delivery_and_its_argv_never_holds_the_prompt_template() {
    let tree = TempDir::new("yagura-cli-test", "delivery-launch-argv");
    let profiles_dir = tree.make_dir("profiles");
    write_profile(
        &profiles_dir,
        "prompted",
        "schema = 1\ndisplay_name = \"Prompted\"\n\n[command]\ndefault = [\"prog\", \"--own\"]\n\n\
         [model]\nargs = [\"--model\", \"{value}\"]\n\n[delivery]\nlaunch_prompt = [\"--\", \"{prompt}\"]\n",
    );
    let config = config_with(Some(profiles_dir), lookup_nothing(), ProfileOs::host());

    let launch = resolve_launch(
        &config,
        "prompted",
        None,
        None,
        &LaunchOptionValues {
            model: Some("m1".into()),
            effort: None,
        },
    )
    .expect("the profile launches");

    assert_eq!(
        launch.argv,
        strings(&["prog", "--own", "--model", "m1"]),
        "the recorded argv is the profile's, then the launch options, and nothing of the prompt"
    );
    assert_eq!(
        launch
            .delivery
            .as_ref()
            .and_then(|d| d.launch_prompt.clone()),
        Some(strings(&["--", "{prompt}"]))
    );
}

#[test]
fn a_launch_of_a_profile_without_a_delivery_table_carries_none() {
    let tree = TempDir::new("yagura-cli-test", "delivery-launch-none");
    let profiles_dir = tree.make_dir("profiles");
    write_profile(&profiles_dir, "plain", &source_with(""));
    let config = config_with(Some(profiles_dir), lookup_nothing(), ProfileOs::host());

    let launch = resolve_launch(&config, "plain", None, None, &LaunchOptionValues::default())
        .expect("the profile launches");

    assert!(launch.delivery.is_none());
}

const AWKWARD_PROMPT: &str = "say \"hi\" and 'bye' with $HOME and %PATH% ; | & {prompt} {text}";

#[test]
fn the_prompt_is_put_into_the_template_once_and_whatever_it_holds_stays_as_written() {
    let delivery = delivery_of("[delivery]\nlaunch_prompt = [\"--\", \"{prompt}\"]\n");

    let injection = launch_prompt_injection(&delivery, AWKWARD_PROMPT)
        .expect("a profile with a launch prompt template yields an injection");

    assert_eq!(injection.args, strings(&["--", AWKWARD_PROMPT]));
    assert!(injection.config_file.is_none());
}

#[test]
fn a_template_with_the_prompt_inside_a_longer_element_keeps_the_rest_of_the_element() {
    let delivery = delivery_of("[delivery]\nlaunch_prompt = [\"--prompt={prompt}\"]\n");

    let injection = launch_prompt_injection(&delivery, "go {prompt}").unwrap();

    assert_eq!(injection.args, strings(&["--prompt=go {prompt}"]));
}

#[test]
fn a_profile_without_a_launch_prompt_template_yields_no_injection() {
    let delivery = delivery_of("[delivery]\nwake = \"wait\"\n");

    assert!(launch_prompt_injection(&delivery, "anything").is_none());
}

fn probe_config() -> DaemonConfig {
    DaemonConfig {
        host_os: ProfileOs::host(),
        ..approver_base_config()
    }
}

fn sentinel(text: &str, name: &str) -> Option<String> {
    let prefix = format!("<<{name}=");
    let start = text.rfind(&prefix)? + prefix.len();
    let end = text[start..].find(">>")? + start;
    Some(text[start..end].to_string())
}

#[tokio::test]
async fn the_prompt_arrives_in_the_childs_argv_after_every_other_injection_and_verbatim() {
    let h = Harness::start("delivery-prompt-argv", probe_config()).await;
    let delivery = delivery_of("[delivery]\nlaunch_prompt = [\"--\", \"{prompt}\"]\n");
    let injections = vec![
        CliInjection {
            kind: InjectionKind::Hooks,
            args: strings(&["--hooks-arg"]),
            config_file: None,
            config_dir: None,
        },
        launch_prompt_injection(&delivery, AWKWARD_PROMPT).expect("an injection"),
    ];

    let opened = h
        .registry
        .open_with_extra_env(
            OpenWindowRequest {
                command: vec![argv_probe_path().to_str().expect("UTF-8").to_string()],
                cwd: None,
                name: None,
                vendor: None,
                detection: None,
                on_name_taken: Default::default(),
            },
            Vec::new(),
            injections,
            WindowProvenance::default(),
        )
        .await
        .expect("the window opens");
    let window_id = opened.window_id;

    h.wait_for_scrollback(&window_id, b"<<argv[3]=").await;
    let text = String::from_utf8_lossy(&h.scrollback(&window_id)).into_owned();
    assert_eq!(sentinel(&text, "argv[1]").as_deref(), Some("--hooks-arg"));
    assert_eq!(sentinel(&text, "argv[2]").as_deref(), Some("--"));
    assert_eq!(sentinel(&text, "argv[3]").as_deref(), Some(AWKWARD_PROMPT));
}
