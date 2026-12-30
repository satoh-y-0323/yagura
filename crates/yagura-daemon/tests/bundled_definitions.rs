#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the bundled detection definitions embedded in the
//! `yagura-daemon` binary at build time.
//!
//! Scope: only the two public accessors in
//! `yagura_daemon::detector::definition` (`bundled_definition_names`,
//! `bundled_definition_source`) and the invariant that every bundled name
//! resolves to a definition that parses and validates, plus which dialogs their
//! rules say only ask for a permission. It does not cover
//! non-UTF-8 file names on the crate's `detection/` directory.

use std::collections::BTreeSet;
use std::path::PathBuf;

use yagura_daemon::detector::definition::{
    bundled_definition_names, bundled_definition_source, is_valid_detection_name, parse_definition,
};
use yagura_protocol::WindowStatus;

/// The crate's own `detection/` directory (`CARGO_MANIFEST_DIR/detection`),
/// read independently of the build script so this test does not just
/// re-check the generator's own output against itself.
fn crate_detection_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("detection")
}

/// Every `.toml` file stem directly under [`crate_detection_dir`].
fn toml_stems_on_disk() -> BTreeSet<String> {
    let dir = crate_detection_dir();
    let entries = std::fs::read_dir(&dir).unwrap_or_else(|err| {
        panic!("reading {} failed: {err}", dir.display());
    });
    let mut stems = BTreeSet::new();
    for entry in entries {
        let entry = entry.expect("readable directory entry");
        let path = entry.path();
        if path.extension().and_then(std::ffi::OsStr::to_str) != Some("toml") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .expect("UTF-8 file stem")
            .to_string();
        stems.insert(stem);
    }
    stems
}

#[test]
fn bundled_definition_names_matches_the_crate_detection_directory() {
    let expected = toml_stems_on_disk();
    assert!(
        !expected.is_empty(),
        "fixture assumption: the crate's detection/ directory holds at least one *.toml file"
    );

    let names = bundled_definition_names();
    assert!(!names.is_empty());

    let actual: BTreeSet<String> = names.iter().map(|name| name.to_string()).collect();
    assert_eq!(actual, expected);

    let mut sorted = names.to_vec();
    sorted.sort_unstable();
    assert_eq!(
        names, sorted,
        "bundled_definition_names() must already be in byte order"
    );
}

#[test]
fn every_bundled_name_resolves_to_a_valid_parseable_definition() {
    for name in bundled_definition_names() {
        assert!(
            is_valid_detection_name(name),
            "bundled name {name:?} must satisfy is_valid_detection_name"
        );

        let source = bundled_definition_source(name).unwrap_or_else(|| {
            panic!("bundled_definition_source({name:?}) returned None for a name reported by bundled_definition_names()")
        });

        parse_definition(source)
            .unwrap_or_else(|err| panic!("bundled definition {name:?} failed to parse: {err}"));
    }
}

/// A rule says `permission` only where its row is never a question's. The hints of Claude
/// Code and Codex CLI are the same for both, so theirs say nothing.
#[test]
fn the_rules_of_dialogs_that_only_ask_for_a_permission_say_so() {
    let permission = |name: &str, row: &str| {
        let source = bundled_definition_source(name).expect("a bundled definition");
        let mut rules = parse_definition(source).expect("it parses").rules;
        rules.sort_by_key(|rule| std::cmp::Reverse(rule.priority));
        let rule = rules.into_iter().find(|rule| rule.pattern.is_match(row));
        let rule = rule.unwrap_or_else(|| panic!("{name}: no rule reads {row:?}"));
        assert_eq!(rule.status, WindowStatus::WaitingApproval, "{name} {row:?}");
        rule.permission
    };
    for (name, row, expected) in [
        (
            "copilot-cli",
            "│ ↑/↓ to navigate · enter to select · esc to cancel │",
            true,
        ),
        (
            "copilot-cli",
            " ↑/↓ select · enter accept · esc cancel",
            false,
        ),
        ("grok-build", "  1/5:select  │  Ctrl+c:cancel", true),
        (
            "grok-build",
            "  Tab/Space:permission  │  Ctrl+c:cancel",
            true,
        ),
        (
            "grok-build",
            "  Do you trust the contents of this directory?",
            true,
        ),
        ("grok-build", "  Tab:next answer  │  Esc:scrollback", false),
        (
            "muse-code",
            "  Change approval defaults in /permissions",
            true,
        ),
        (
            "muse-code",
            "  Use Up/Down or 1/2, then Enter. Esc quits.",
            true,
        ),
        ("muse-code", "  Enter to select · ↑/↓ to move", false),
        ("muse-code", "    Interrupt turn", false),
    ] {
        assert_eq!(permission(name, row), expected, "{name} {row:?}");
    }
    for name in ["claude-code", "codex-cli"] {
        let source = bundled_definition_source(name).expect("a bundled definition");
        let rules = parse_definition(source).expect("it parses").rules;
        assert!(rules.iter().all(|rule| !rule.permission), "{name}");
    }
}

#[test]
fn bundled_definition_source_returns_none_for_an_unknown_name() {
    assert!(bundled_definition_source("does-not-exist-anywhere").is_none());
    assert!(bundled_definition_source("").is_none());
}

/// A CLI that drops its pending tool calls at the end of a turn without
/// cancelling them is declared in its bundled definition; the others are not.
#[test]
fn bundled_definitions_declare_which_cli_abandons_calls_at_turn_end() {
    for (name, abandons) in [
        ("codex-cli", true),
        ("claude-code", false),
        ("generic-shell", false),
    ] {
        let source = bundled_definition_source(name)
            .unwrap_or_else(|| panic!("{name} must be a bundled definition"));
        let definition = parse_definition(source)
            .unwrap_or_else(|err| panic!("bundled definition {name:?} failed to parse: {err}"));
        assert_eq!(
            definition.requests.abandoned_at_turn_end, abandons,
            "{name}: abandoned_at_turn_end"
        );
    }
}
