#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Judges `detection/copilot-cli.toml` against real GitHub Copilot CLI screen captures
//! (1.0.101, 1.0.112 and 1.0.129). See `tests/fixtures/copilot-cli/README.md` for fixture provenance, the
//! `VtScreen::bottom_lines(16)` extraction rule, and the redactions applied.

use crate::common;

use common::detection_rules::judge;
use common::repo_definition_text;
use yagura_daemon::detector::definition::parse_definition;
use yagura_daemon::input_encode::NamedPress;
use yagura_protocol::{DetectedStatus, UnknownReason, WindowStatus};

const FIXTURE_100X30_IDLE_STARTUP: &str =
    include_str!("fixtures/copilot-cli/100x30-idle-startup.txt");
const FIXTURE_100X30_IDLE_STARTUP_WSL: &str =
    include_str!("fixtures/copilot-cli/100x30-idle-startup-wsl.txt");
const FIXTURE_100X30_DONE: &str = include_str!("fixtures/copilot-cli/100x30-done.txt");
const FIXTURE_100X30_WAITING_INPUT_DRAFT: &str =
    include_str!("fixtures/copilot-cli/100x30-waiting-input-draft.txt");
const FIXTURE_100X30_INTERRUPTED: &str =
    include_str!("fixtures/copilot-cli/100x30-interrupted.txt");
const FIXTURE_100X30_RUNNING: &str = include_str!("fixtures/copilot-cli/100x30-running.txt");
const FIXTURE_100X30_RUNNING_ESC_ONCE: &str =
    include_str!("fixtures/copilot-cli/100x30-running-esc-once.txt");
const FIXTURE_100X30_APPROVAL_COMMAND: &str =
    include_str!("fixtures/copilot-cli/100x30-approval-command.txt");
const FIXTURE_100X30_TRUST: &str = include_str!("fixtures/copilot-cli/100x30-trust.txt");
const FIXTURE_100X30_TRUST_WSL: &str = include_str!("fixtures/copilot-cli/100x30-trust-wsl.txt");
const FIXTURE_100X30_RUNNING_JUST_SUBMITTED: &str =
    include_str!("fixtures/copilot-cli/100x30-running-just-submitted.txt");
const FIXTURE_100X30_WAITING_INPUT_WRAPPED_DRAFT: &str =
    include_str!("fixtures/copilot-cli/100x30-waiting-input-wrapped-draft.txt");
const FIXTURE_100X30_IDLE_STARTUP_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-idle-startup-no-palette.txt");
const FIXTURE_100X30_IDLE_STARTUP_WSL_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-idle-startup-wsl-no-palette.txt");
const FIXTURE_100X30_DONE_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-done-no-palette.txt");
const FIXTURE_100X30_WAITING_INPUT_DRAFT_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-waiting-input-draft-no-palette.txt");
const FIXTURE_100X30_INTERRUPTED_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-interrupted-no-palette.txt");
const FIXTURE_100X30_RUNNING_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-running-no-palette.txt");
const FIXTURE_100X30_RUNNING_ESC_ONCE_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-running-esc-once-no-palette.txt");
const FIXTURE_100X30_RUNNING_JUST_SUBMITTED_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-running-just-submitted-no-palette.txt");
const FIXTURE_100X30_WAITING_INPUT_WRAPPED_DRAFT_NO_PALETTE: &str =
    include_str!("fixtures/copilot-cli/100x30-waiting-input-wrapped-draft-no-palette.txt");
const FIXTURE_100X30_TAB_SESSIONS: &str =
    include_str!("fixtures/copilot-cli/100x30-tab-sessions.txt");
const FIXTURE_100X30_TAB_ISSUES: &str = include_str!("fixtures/copilot-cli/100x30-tab-issues.txt");
const FIXTURE_100X30_TAB_PULL_REQUESTS: &str =
    include_str!("fixtures/copilot-cli/100x30-tab-pull-requests.txt");
const FIXTURE_100X30_TAB_GISTS: &str = include_str!("fixtures/copilot-cli/100x30-tab-gists.txt");
const FIXTURE_100X30_TAB_BACK_TO_CURRENT: &str =
    include_str!("fixtures/copilot-cli/100x30-tab-back-to-current.txt");
const FIXTURE_100X30_SIDEBAR_IDLE: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-idle.txt");
const FIXTURE_100X30_SIDEBAR_DRAFT: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-draft.txt");
const FIXTURE_100X30_SIDEBAR_RUNNING_JUST_SUBMITTED: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-running-just-submitted.txt");
const FIXTURE_100X30_SIDEBAR_RUNNING: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-running.txt");
const FIXTURE_100X30_SIDEBAR_RUNNING_ESC_ONCE: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-running-esc-once.txt");
const FIXTURE_100X30_SIDEBAR_APPROVAL_COMMAND: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-approval-command.txt");
const FIXTURE_100X30_SIDEBAR_INTERRUPTED: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-interrupted.txt");
const FIXTURE_100X30_SIDEBAR_FOCUSED: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-focused.txt");
const FIXTURE_100X30_SIDEBAR_CLOSED: &str =
    include_str!("fixtures/copilot-cli/100x30-sidebar-closed.txt");

const FIXTURE_88X30_V112_RUNNING_JUST_SUBMITTED: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-running-just-submitted.txt");
const FIXTURE_88X30_V112_RUNNING_THINKING: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-running-thinking.txt");
const FIXTURE_88X30_V112_RUNNING_TOOL: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-running-tool.txt");
const FIXTURE_122X30_V112_RUNNING_TOOL_WSL: &str =
    include_str!("fixtures/copilot-cli/122x30-v112-running-tool-wsl.txt");
const FIXTURE_88X30_V112_RUNNING_BACKGROUND_SHELLS: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-running-background-shells.txt");
const FIXTURE_88X30_V112_CTRL_C_ONCE: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-ctrl-c-once.txt");
const FIXTURE_88X30_V112_INTERRUPTED: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-interrupted.txt");
const FIXTURE_88X30_V112_DONE: &str = include_str!("fixtures/copilot-cli/88x30-v112-done.txt");
const FIXTURE_88X30_V112_IDLE: &str = include_str!("fixtures/copilot-cli/88x30-v112-idle.txt");
const FIXTURE_88X30_V112_APPROVAL_COMMAND: &str =
    include_str!("fixtures/copilot-cli/88x30-v112-approval-command.txt");

const FIXTURE_88X30_V129_IDLE_PLAN: &str =
    include_str!("fixtures/copilot-cli/88x30-v129-idle-plan.txt");
const FIXTURE_44X20_V129_QUESTION_CHOICE: &str =
    include_str!("fixtures/copilot-cli/44x20-v129-question-choice.txt");
const FIXTURE_120X40_V129_QUESTION_SEVERAL: &str =
    include_str!("fixtures/copilot-cli/120x40-v129-question-several.txt");
const FIXTURE_88X30_V129_QUESTION_TEXT_TYPED: &str =
    include_str!("fixtures/copilot-cli/88x30-v129-question-text-typed.txt");
const FIXTURE_88X30_V129_QUESTION_OTHER_TYPED: &str =
    include_str!("fixtures/copilot-cli/88x30-v129-question-other-typed.txt");

/// The real fixtures read from the screen text alone, with their recorded geometry and
/// expected verdict, per `tests/fixtures/copilot-cli/README.md`.
const CASES: &[(&str, &str, u16, u16, WindowStatus)] = &[
    (
        "100x30-idle-startup",
        FIXTURE_100X30_IDLE_STARTUP,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-idle-startup-wsl",
        FIXTURE_100X30_IDLE_STARTUP_WSL,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-done",
        FIXTURE_100X30_DONE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-waiting-input-draft",
        FIXTURE_100X30_WAITING_INPUT_DRAFT,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-interrupted",
        FIXTURE_100X30_INTERRUPTED,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-running",
        FIXTURE_100X30_RUNNING,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-running-esc-once",
        FIXTURE_100X30_RUNNING_ESC_ONCE,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-approval-command",
        FIXTURE_100X30_APPROVAL_COMMAND,
        100,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "100x30-trust",
        FIXTURE_100X30_TRUST,
        100,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "100x30-trust-wsl",
        FIXTURE_100X30_TRUST_WSL,
        100,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "100x30-running-just-submitted",
        FIXTURE_100X30_RUNNING_JUST_SUBMITTED,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-idle-startup-no-palette",
        FIXTURE_100X30_IDLE_STARTUP_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-idle-startup-wsl-no-palette",
        FIXTURE_100X30_IDLE_STARTUP_WSL_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-done-no-palette",
        FIXTURE_100X30_DONE_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-waiting-input-draft-no-palette",
        FIXTURE_100X30_WAITING_INPUT_DRAFT_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-interrupted-no-palette",
        FIXTURE_100X30_INTERRUPTED_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-running-no-palette",
        FIXTURE_100X30_RUNNING_NO_PALETTE,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-running-esc-once-no-palette",
        FIXTURE_100X30_RUNNING_ESC_ONCE_NO_PALETTE,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-running-just-submitted-no-palette",
        FIXTURE_100X30_RUNNING_JUST_SUBMITTED_NO_PALETTE,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-waiting-input-wrapped-draft-no-palette",
        FIXTURE_100X30_WAITING_INPUT_WRAPPED_DRAFT_NO_PALETTE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-tab-sessions",
        FIXTURE_100X30_TAB_SESSIONS,
        100,
        30,
        WindowStatus::Unknown,
    ),
    (
        "100x30-tab-issues",
        FIXTURE_100X30_TAB_ISSUES,
        100,
        30,
        WindowStatus::Unknown,
    ),
    (
        "100x30-tab-pull-requests",
        FIXTURE_100X30_TAB_PULL_REQUESTS,
        100,
        30,
        WindowStatus::Unknown,
    ),
    (
        "100x30-tab-gists",
        FIXTURE_100X30_TAB_GISTS,
        100,
        30,
        WindowStatus::Unknown,
    ),
    (
        "100x30-tab-back-to-current",
        FIXTURE_100X30_TAB_BACK_TO_CURRENT,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-sidebar-idle",
        FIXTURE_100X30_SIDEBAR_IDLE,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-sidebar-draft",
        FIXTURE_100X30_SIDEBAR_DRAFT,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-sidebar-running-just-submitted",
        FIXTURE_100X30_SIDEBAR_RUNNING_JUST_SUBMITTED,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-sidebar-running",
        FIXTURE_100X30_SIDEBAR_RUNNING,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-sidebar-running-esc-once",
        FIXTURE_100X30_SIDEBAR_RUNNING_ESC_ONCE,
        100,
        30,
        WindowStatus::Running,
    ),
    (
        "100x30-sidebar-approval-command",
        FIXTURE_100X30_SIDEBAR_APPROVAL_COMMAND,
        100,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "100x30-sidebar-interrupted",
        FIXTURE_100X30_SIDEBAR_INTERRUPTED,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "100x30-sidebar-focused",
        FIXTURE_100X30_SIDEBAR_FOCUSED,
        100,
        30,
        WindowStatus::Unknown,
    ),
    (
        "100x30-sidebar-closed",
        FIXTURE_100X30_SIDEBAR_CLOSED,
        100,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "88x30-v112-running-just-submitted",
        FIXTURE_88X30_V112_RUNNING_JUST_SUBMITTED,
        88,
        30,
        WindowStatus::Running,
    ),
    (
        "88x30-v112-running-thinking",
        FIXTURE_88X30_V112_RUNNING_THINKING,
        88,
        30,
        WindowStatus::Running,
    ),
    (
        "88x30-v112-running-tool",
        FIXTURE_88X30_V112_RUNNING_TOOL,
        88,
        30,
        WindowStatus::Running,
    ),
    (
        "122x30-v112-running-tool-wsl",
        FIXTURE_122X30_V112_RUNNING_TOOL_WSL,
        122,
        30,
        WindowStatus::Running,
    ),
    (
        "88x30-v112-running-background-shells",
        FIXTURE_88X30_V112_RUNNING_BACKGROUND_SHELLS,
        88,
        30,
        WindowStatus::Running,
    ),
    (
        "88x30-v112-ctrl-c-once",
        FIXTURE_88X30_V112_CTRL_C_ONCE,
        88,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "88x30-v112-interrupted",
        FIXTURE_88X30_V112_INTERRUPTED,
        88,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "88x30-v112-done",
        FIXTURE_88X30_V112_DONE,
        88,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "88x30-v112-idle",
        FIXTURE_88X30_V112_IDLE,
        88,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "88x30-v112-approval-command",
        FIXTURE_88X30_V112_APPROVAL_COMMAND,
        88,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "88x30-v129-idle-plan",
        FIXTURE_88X30_V129_IDLE_PLAN,
        88,
        30,
        WindowStatus::WaitingInput,
    ),
    (
        "44x20-v129-question-choice",
        FIXTURE_44X20_V129_QUESTION_CHOICE,
        44,
        20,
        WindowStatus::WaitingApproval,
    ),
    (
        "120x40-v129-question-several",
        FIXTURE_120X40_V129_QUESTION_SEVERAL,
        120,
        40,
        WindowStatus::WaitingApproval,
    ),
    (
        "88x30-v129-question-text-typed",
        FIXTURE_88X30_V129_QUESTION_TEXT_TYPED,
        88,
        30,
        WindowStatus::WaitingApproval,
    ),
    (
        "88x30-v129-question-other-typed",
        FIXTURE_88X30_V129_QUESTION_OTHER_TYPED,
        88,
        30,
        WindowStatus::WaitingApproval,
    ),
];

/// The key hint of a question, as the CLI could quote it in the history.
const QUESTION_HINT: &str = " ↑/↓ select · enter accept · ctrl+d decline · esc cancel";

/// The width of the session sidebar in the `sidebar-` fixtures, its `│` not counted.
const SIDEBAR_COLS: usize = 30;

/// A draft that wraps pushes the composer's marker row out of the bottom window, so the
/// verdict depends on the daemon reading the draft's continuation rows as the composer's
/// body. That needs the cursor where the CLI leaves it, at the end of the draft; the
/// capture keeps text only, so the cursor is put there after the repaint.
#[tokio::test]
async fn copilot_cli_definition_reads_a_wrapped_draft_through_the_composer() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");
    let lines: Vec<&str> = FIXTURE_100X30_WAITING_INPUT_WRAPPED_DRAFT.lines().collect();
    let closing_rule = lines
        .iter()
        .rposition(|line| line.starts_with('╹'))
        .expect("the composer is closed by a rule row");
    let last_body_row = closing_rule - 1;
    let last_body_col = lines[last_body_row].trim_end().chars().count();

    let mut engine =
        common::new_engine_sized(&source, &yagura_daemon::DaemonConfig::default(), 100, 30);
    let mut bytes = common::repaint_lines(&lines);
    bytes
        .extend_from_slice(format!("\x1b[{};{}H", last_body_row + 1, last_body_col + 1).as_bytes());
    common::ScreenFeed::feed(&mut engine, &bytes);
    common::tick_after_ms(&mut engine, 350).await;

    assert_eq!(engine.status(), WindowStatus::WaitingInput);
}

/// The tabs other than Current and the focused sidebar take a key as an action, not as
/// text, so the definition names them Unknown itself rather than leaving them unmatched.
#[tokio::test]
async fn copilot_cli_definition_declares_screens_without_a_composer_unknown() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");

    for (name, fixture) in [
        ("100x30-tab-sessions", FIXTURE_100X30_TAB_SESSIONS),
        ("100x30-tab-issues", FIXTURE_100X30_TAB_ISSUES),
        ("100x30-tab-pull-requests", FIXTURE_100X30_TAB_PULL_REQUESTS),
        ("100x30-tab-gists", FIXTURE_100X30_TAB_GISTS),
        ("100x30-sidebar-focused", FIXTURE_100X30_SIDEBAR_FOCUSED),
    ] {
        let lines: Vec<&str> = fixture.lines().collect();
        let mut engine =
            common::new_engine_sized(&source, &yagura_daemon::DaemonConfig::default(), 100, 30);
        common::ScreenFeed::feed(&mut engine, &common::repaint_lines(&lines));
        common::tick_after_ms(&mut engine, 350).await;

        assert_eq!(
            engine.detected(),
            DetectedStatus::Unknown(UnknownReason::DeclaredUnknown),
            "{name}"
        );
    }
}

/// The question rule reads every row, so its hint can also stand in the history, quoted by
/// the CLI: the row at the top of each capture is given that text here, right of the
/// sidebar where it is open.
#[tokio::test]
async fn copilot_cli_definition_does_not_read_a_questions_hint_in_the_history_as_a_question() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");
    let hint = QUESTION_HINT;
    let beside_the_sidebar = format!("{}│{hint}", " ".repeat(SIDEBAR_COLS));

    let mut mismatches = Vec::new();
    for (name, fixture, cols, rows, expected) in CASES {
        let mut lines: Vec<&str> = fixture.lines().collect();
        let sidebar_open = name.contains("-sidebar-") && !name.ends_with("-closed");
        lines[0] = if sidebar_open {
            &beside_the_sidebar
        } else {
            hint
        };
        let status = judge(&source, *cols, *rows, &lines).await;
        if status != *expected {
            mismatches.push(format!("{name}: expected {expected:?}, got {status:?}"));
        }
    }

    assert!(
        mismatches.is_empty(),
        "a hint in the history must leave every verdict as it is: {mismatches:#?}"
    );
}

/// The footer names the mode `Shift+Tab` chose. Only Plan's is a capture of its own, so the
/// others are put in its place, whole and as a narrow window would cut them.
#[tokio::test]
async fn copilot_cli_definition_waits_for_input_under_every_modes_footer() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");

    for mode in ["Interactive", "Plan", "Autopilot"] {
        for start in [" ", " ← open sidebar · "] {
            for rest in ["Manual Approval · / commands", "Manual App"] {
                let row = format!("{start}{mode} · {rest}");
                let mut lines: Vec<&str> = FIXTURE_88X30_V129_IDLE_PLAN.lines().collect();
                let footer = lines.len() - 1;
                lines[0] = QUESTION_HINT;
                lines[footer] = &row;
                assert_eq!(
                    judge(&source, 88, 30, &lines).await,
                    WindowStatus::WaitingInput,
                    "{row:?}"
                );
            }
        }
    }
}

/// A window can be so narrow that the hint wraps right after the key that accepts.
#[tokio::test]
async fn copilot_cli_definition_reads_a_questions_hint_wrapped_after_accept() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");
    // A checkout on Windows can give the file other line ends.
    let captured = FIXTURE_44X20_V129_QUESTION_CHOICE.replace("\r\n", "\n");
    let wrapped = captured.replacen(
        "enter accept · ctrl+d decline\n · esc cancel",
        "enter accept\n · ctrl+d decline · esc cancel",
        1,
    );
    assert_ne!(wrapped, captured);
    let lines: Vec<&str> = wrapped.lines().collect();

    let status = judge(&source, 44, 20, &lines).await;

    assert_eq!(status, WindowStatus::WaitingApproval);
}

/// No question was captured with the session sidebar open, so the sidebar's column is put
/// left of each captured question.
#[tokio::test]
async fn copilot_cli_definition_reads_a_question_beside_the_open_sidebar() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");

    for (name, fixture, cols, rows, expected) in CASES {
        if !name.contains("-question-") {
            continue;
        }
        let beside: Vec<String> = fixture
            .lines()
            .map(|line| format!("{}│{line}", " ".repeat(SIDEBAR_COLS)))
            .collect();
        let lines: Vec<&str> = beside.iter().map(String::as_str).collect();
        let cols = *cols + u16::try_from(SIDEBAR_COLS).unwrap() + 1;
        assert_eq!(
            judge(&source, cols, *rows, &lines).await,
            *expected,
            "{name}"
        );
    }
}

#[tokio::test]
async fn copilot_cli_definition_classifies_captured_screens() {
    tokio::time::pause();
    let source = repo_definition_text("copilot-cli.toml");

    let mut mismatches = Vec::new();
    for (name, fixture, cols, rows, expected) in CASES {
        let lines: Vec<&str> = fixture.lines().collect();
        let status = judge(&source, *cols, *rows, &lines).await;
        if status != *expected {
            mismatches.push(format!("{name}: expected {expected:?}, got {status:?}"));
        }
    }

    // The bundled key whose press ends a turn is named on every 1.0.112 running
    // screen and on no 1.0.101 screen, so a 1.0.101 window is never ended by it.
    let definition = parse_definition(&source).expect("the bundled definition loads");
    match definition.turn_end_key.as_ref() {
        None => mismatches.push("turn_end_key: the bundled definition declares none".to_string()),
        Some(declared) => {
            if declared.key != NamedPress::CtrlC {
                mismatches.push(format!(
                    "turn_end_key: expected the key CtrlC, got {:?}",
                    declared.key
                ));
            }
            for (name, fixture, _, _, expected) in CASES {
                let v112_running = (name.starts_with("88x30-v112-running-")
                    || name.starts_with("122x30-v112-running-"))
                    && *expected == WindowStatus::Running;
                let v101 = name.starts_with("100x30-");
                let named = fixture.lines().any(|line| declared.shown.is_match(line));
                if v112_running && !named {
                    mismatches.push(format!("turn_end_key: {name} never names the key"));
                }
                if v101 && named {
                    mismatches.push(format!(
                        "turn_end_key: the 1.0.101 screen {name} names the key"
                    ));
                }
            }
        }
    }

    assert!(
        mismatches.is_empty(),
        "every captured screen must classify as its recorded verdict: {mismatches:#?}"
    );
}
