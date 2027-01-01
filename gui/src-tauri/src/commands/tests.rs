//! Contract tests for the argument validators and dispatch logic in this module.
//!
//! The command functions themselves cannot be called here: every command takes
//! `State<'_, Arc<ConnectionPool>>`, which only a running Tauri app can hand out.

use super::*;
use crate::host::fake::{FakeHost, Reaction, ScriptedDaemon, attached, text, window_info};
use yagura_protocol::WindowStatus;
use yagura_test_support::paths::TempDir;

const TEMP_DIR_PREFIX: &str = "yagura-test";

#[test]
fn validate_window_id_rejects_the_empty_string() {
    assert!(validate_window_id("").is_err());
}

#[test]
fn a_minimum_window_side_is_taken_only_as_a_finite_number_in_range() {
    for side in [1.0, 929.0, MAX_MIN_WINDOW_SIDE] {
        assert!(
            check_min_window_side(side).is_ok(),
            "{side} is a usable side"
        );
    }
    for side in [
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        0.0,
        -1.0,
        MAX_MIN_WINDOW_SIDE + 1.0,
    ] {
        assert!(check_min_window_side(side).is_err(), "{side} is refused");
    }
}

#[test]
fn frame_acks_become_one_frame_ack_message_per_window() {
    let acks = vec![
        FrameAckEntry {
            window_id: "a".to_owned(),
            seq: 3,
        },
        FrameAckEntry {
            window_id: "b".to_owned(),
            seq: 9,
        },
    ];
    assert_eq!(
        frame_ack_messages(acks),
        vec![
            ("a".to_owned(), ClientMessage::FrameAck { seq: 3 }),
            ("b".to_owned(), ClientMessage::FrameAck { seq: 9 }),
        ]
    );
}

#[test]
fn a_frame_ack_for_an_unusable_window_id_is_dropped() {
    let acks = vec![
        FrameAckEntry {
            window_id: String::new(),
            seq: 1,
        },
        FrameAckEntry {
            window_id: "a".to_owned(),
            seq: 2,
        },
    ];
    assert_eq!(
        frame_ack_messages(acks),
        vec![("a".to_owned(), ClientMessage::FrameAck { seq: 2 })]
    );
}

#[test]
fn an_attachment_read_takes_only_a_well_formed_id_and_a_length_within_one_read() {
    const ID: &str = "a-0123456789abcdef0123456789abcdef";
    let max = yagura_protocol::ATTACHMENT_READ_MAX_BYTES as u64;
    for length in [None, Some(1), Some(max)] {
        assert!(validate_attachment_read(ID, length).is_ok(), "{length:?}");
    }
    for length in [0, max + 1] {
        assert!(
            validate_attachment_read(ID, Some(length)).is_err(),
            "{length}"
        );
    }
    for id in [
        "",
        "a-1",
        "A-0123456789abcdef0123456789abcdef",
        "a-0123456789ABCDEF0123456789abcdef",
        "a-0123456789abcdef0123456789abcdef0",
        "../a-0123456789abcdef0123456789abcdef",
    ] {
        assert!(validate_attachment_read(id, None).is_err(), "{id:?}");
    }
}

#[test]
fn validate_window_id_accepts_a_non_empty_id() {
    assert!(validate_window_id("w1-3f9a").is_ok());
}

#[test]
fn validate_layout_json_len_accepts_exactly_the_bound() {
    let at_limit = "x".repeat(MAX_LAYOUT_JSON_BYTES);
    assert!(validate_layout_json_len(&at_limit).is_ok());
}

#[test]
fn validate_layout_json_len_rejects_one_byte_over_the_bound() {
    let oversized = "x".repeat(MAX_LAYOUT_JSON_BYTES + 1);
    assert!(validate_layout_json_len(&oversized).is_err());
}

#[test]
fn window_name_rule_accepts_an_ordinary_name() {
    assert!(validate_window_name("valid-name").is_ok());
}

#[test]
fn window_name_rule_rejects_the_empty_string() {
    assert!(validate_window_name("").is_err());
}

#[test]
fn chat_read_limit_rule_accepts_an_omitted_limit() {
    assert!(validate_chat_read_limit(None).is_ok());
}

#[test]
fn chat_read_limit_rule_accepts_exactly_the_bound() {
    assert!(validate_chat_read_limit(Some(CHAT_READ_LIMIT_MAX)).is_ok());
}

#[test]
fn chat_read_limit_rule_rejects_one_past_the_bound() {
    assert!(validate_chat_read_limit(Some(CHAT_READ_LIMIT_MAX + 1)).is_err());
}

#[test]
fn chat_read_limit_rule_rejects_zero() {
    assert!(validate_chat_read_limit(Some(0)).is_err());
}

#[test]
fn chat_body_rule_accepts_an_ordinary_message() {
    assert!(validate_chat_body("@reviewer please take a look").is_ok());
}

#[test]
fn chat_body_rule_rejects_the_empty_string() {
    assert!(validate_chat_body("").is_err());
}

#[test]
fn keymap_file_path_with_root_names_the_file_load_keymap_reads() {
    let temp_dir = TempDir::new(TEMP_DIR_PREFIX, "keymap-file-path");

    let reported = keymap_file_path_with_root(Some(temp_dir.path()));

    assert_eq!(
        reported,
        Some(
            temp_dir
                .path()
                .join("keymap.toml")
                .to_string_lossy()
                .into_owned()
        )
    );
}

#[test]
fn keymap_file_path_with_root_reports_nothing_without_a_root() {
    assert_eq!(keymap_file_path_with_root(None), None);
}

#[test]
fn load_keymap_with_root_returns_not_found_when_root_is_none() {
    let result = load_keymap_with_root(None);

    assert_eq!(result.failure, Some(crate::keymap::KeymapFailure::NotFound));
    assert!(result.keys.is_empty());
}

#[test]
fn load_keymap_with_root_loads_file_when_root_is_some() {
    let temp_dir = TempDir::new(TEMP_DIR_PREFIX, "load-keymap");
    temp_dir.write_file(
        "keymap.toml",
        "[keys]\nopen-window-form = \"Ctrl+Shift+n\"\n",
    );

    let result = load_keymap_with_root(Some(temp_dir.path()));

    assert_eq!(result.failure, None);
    assert_eq!(
        result.keys.get("open-window-form"),
        Some(&"Ctrl+Shift+n".to_owned())
    );
}

#[test]
fn load_themes_with_root_returns_not_found_when_root_is_none() {
    let result = load_themes_with_root(None);

    assert_eq!(result.failure, Some(crate::themes::ThemesFailure::NotFound));
    assert!(result.themes.is_empty());
}

#[test]
fn load_themes_with_root_loads_file_when_root_is_some() {
    let temp_dir = TempDir::new(TEMP_DIR_PREFIX, "load-themes");
    temp_dir.write_file(
        "themes.toml",
        "[themes.custom]\ncolor-bg-primary = \"#101010\"\n",
    );

    let result = load_themes_with_root(Some(temp_dir.path()));

    assert_eq!(result.failure, None);
    assert_eq!(
        result
            .themes
            .get("custom")
            .and_then(|theme| theme.get("color-bg-primary")),
        Some(&"#101010".to_owned())
    );
}

fn command_line() -> Vec<String> {
    vec!["bash".to_owned()]
}

/// The kind and the sentence the WebView reads of a failure, off the wire.
fn kind_and_text(failure: CommandFailure) -> (serde_json::Value, serde_json::Value) {
    let wire = serde_json::to_value(failure).expect("a failure serializes");
    (wire["kind"].clone(), wire["text"].clone())
}

/// What a refusal of `reason` reaches the WebView as.
fn refused_here(reason: impl std::fmt::Display) -> (serde_json::Value, serde_json::Value) {
    (
        serde_json::json!("local"),
        serde_json::json!(reason.to_string()),
    )
}

#[test]
fn a_daemon_that_cannot_be_brought_up_reaches_the_webview_with_its_reason() {
    for (error, reason) in [
        (IpcError::DaemonNotFound, "not_found"),
        (IpcError::DaemonSpawn, "spawn_failed"),
        (IpcError::ConnectTimeout, "no_answer"),
    ] {
        let text = error.to_string();
        assert_eq!(
            serde_json::to_value(CommandFailure::from(error)).expect("a failure serializes"),
            serde_json::json!({ "kind": "daemon_unavailable", "reason": reason, "text": text })
        );
    }
    assert_eq!(
        kind_and_text(IpcError::NotConnected.into()),
        refused_here(IpcError::NotConnected)
    );
}

#[test]
fn open_window_arguments_accept_a_bare_command() {
    assert_eq!(
        check_open_window_arguments(&command_line(), None, None, None, None, None, None, None),
        Ok(())
    );
}

#[test]
fn open_window_arguments_reject_neither_a_command_nor_a_profile() {
    assert!(check_open_window_arguments(&[], None, None, None, None, None, None, None).is_err());
}

#[test]
fn open_window_arguments_reject_a_model_without_a_profile() {
    let checked = check_open_window_arguments(
        &command_line(),
        None,
        None,
        None,
        None,
        None,
        Some("m"),
        None,
    );
    let reason = validate_open_window_exclusivity(true, None, None, None, None, true)
        .expect_err("launch options without a profile are refused");
    assert_eq!(
        kind_and_text(checked.expect_err("refused")),
        refused_here(reason)
    );

    // A role supplies a whole profile, model and effort set, so a model
    // alongside it without a profile is refused for the same reason.
    let checked =
        check_open_window_arguments(&[], None, None, None, Some("r"), None, Some("m"), None);
    let reason = validate_open_window_exclusivity(false, None, Some("r"), None, None, true)
        .expect_err("a model beside a role alone is refused");
    assert_eq!(
        kind_and_text(checked.expect_err("refused")),
        refused_here(reason)
    );
}

#[test]
fn open_window_arguments_reject_an_effort_without_a_profile() {
    let checked = check_open_window_arguments(
        &command_line(),
        None,
        None,
        None,
        None,
        None,
        None,
        Some("e"),
    );
    let reason = validate_open_window_exclusivity(true, None, None, None, None, true)
        .expect_err("launch options without a profile are refused");
    assert_eq!(
        kind_and_text(checked.expect_err("refused")),
        refused_here(reason)
    );
}

#[test]
fn open_window_arguments_accept_launch_options_with_a_profile() {
    assert_eq!(
        check_open_window_arguments(&[], None, None, Some("p"), None, None, Some("m"), Some("e")),
        Ok(())
    );
}

#[test]
fn open_window_arguments_take_a_role_as_the_profile_side() {
    let checked = check_open_window_arguments(
        &command_line(),
        None,
        None,
        None,
        Some("r"),
        None,
        None,
        None,
    );
    let reason = validate_open_window_exclusivity(true, None, Some("r"), None, None, false)
        .expect_err("a role beside a command is refused");
    assert_eq!(
        kind_and_text(checked.expect_err("refused")),
        refused_here(reason)
    );
    assert_eq!(
        check_open_window_arguments(&[], None, None, None, Some("r"), None, None, None),
        Ok(())
    );
    assert_eq!(
        check_open_window_arguments(
            &[],
            None,
            None,
            Some("p"),
            Some("r"),
            None,
            Some("m"),
            Some("e")
        ),
        Ok(())
    );
}

#[test]
fn open_window_arguments_reject_an_empty_window_name() {
    let checked = check_open_window_arguments(
        &command_line(),
        Some(""),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    let reason = validate_window_name("").expect_err("an empty name is refused");
    // Named, so the New window dialog can show the refusal under its Name field.
    assert_eq!(
        serde_json::to_value(checked.expect_err("refused")).expect("a failure serializes"),
        serde_json::json!({
            "kind": "local",
            "rejected_argument": "name",
            "text": reason.to_string(),
        })
    );
}

#[test]
fn validate_plan_id_rejects_the_empty_string_and_accepts_an_id() {
    assert!(validate_plan_id("").is_err());
    assert!(validate_plan_id("plan-1").is_ok());
}

#[test]
fn validate_task_id_rejects_the_empty_string_and_accepts_an_id() {
    assert!(validate_task_id("").is_err());
    assert!(validate_task_id("task-1").is_ok());
}

#[test]
fn validate_profile_id_rejects_a_path_and_accepts_a_token() {
    assert!(validate_profile_id("../etc").is_err());
    assert!(validate_profile_id("claude-code").is_ok());
}

#[test]
fn validate_tool_name_rejects_an_uppercase_name_and_accepts_a_token() {
    assert!(validate_tool_name("Close_Window").is_err());
    assert!(validate_tool_name("close_window").is_ok());
}

#[test]
fn mcp_registration_action_parses_each_known_name_to_its_own_action() {
    for action in MCP_REGISTRATION_ACTIONS {
        let parsed = parse_mcp_registration_action(mcp_registration_action_str(action))
            .expect("a known action name parses");
        assert_eq!(parsed, action);
    }
}

#[test]
fn mcp_registration_action_rejects_an_unknown_name() {
    assert!(parse_mcp_registration_action("purge").is_err());
}

fn palette_with(ansi_count: usize) -> Palette {
    let color: yagura_protocol::Rgb = [0, 0, 0];
    Palette {
        foreground: color,
        background: color,
        cursor: color,
        ansi: vec![color; ansi_count],
    }
}

#[test]
fn validate_palette_accepts_exactly_sixteen_ansi_colors() {
    assert!(validate_palette(&palette_with(ANSI_COLOR_COUNT)).is_ok());
}

#[test]
fn validate_palette_rejects_a_palette_missing_an_ansi_color() {
    assert!(validate_palette(&palette_with(ANSI_COLOR_COUNT - 1)).is_err());
}

#[test]
fn validate_dimension_accepts_the_bounds_and_rejects_past_them() {
    assert!(validate_dimension(MIN_PTY_COLS, MIN_PTY_COLS, "cols").is_ok());
    assert!(validate_dimension(MAX_PTY_DIMENSION, MIN_PTY_COLS, "cols").is_ok());
    assert!(validate_dimension(MIN_PTY_COLS - 1, MIN_PTY_COLS, "cols").is_err());
    assert!(validate_dimension(MAX_PTY_DIMENSION + 1, MIN_PTY_COLS, "cols").is_err());
}

#[tokio::test]
async fn an_input_that_is_refused_keeps_neither_the_ones_before_it_nor_the_ones_after_it_from_the_window()
 {
    let daemon = ScriptedDaemon::new(|request| match request {
        ClientMessage::AttachView { .. } => Reaction::reply(attached(false)),
        _ => None,
    });
    let host = FakeHost::served_by("inputs-refused", &daemon).await;
    let pool = ConnectionPool::new();
    pool.track_window_list(&[window_info("w1", WindowStatus::Running)])
        .await;
    pool.attach_window(&host, "w1", None)
        .await
        .expect("w1 attaches");
    let before = daemon.received().len();

    let outcome = forward_window_inputs(
        &pool,
        "w1",
        vec![
            serde_json::json!({ "type": "text", "text": "a" }),
            serde_json::json!({ "type": "focus", "focused": "maybe" }),
            serde_json::json!({ "type": "focus", "focused": true }),
            serde_json::json!({ "type": "list_windows" }),
            serde_json::json!({ "type": "paste", "text": "p" }),
            serde_json::json!({ "type": "text", "text": "b" }),
        ],
    )
    .await;
    let received = daemon.received_at_least(before + 4).await;

    assert!(
        matches!(
            outcome,
            Err(IpcError::InvalidArgument("input is not a message"))
        ),
        "the first refusal is told: {outcome:?}"
    );
    assert_eq!(
        received[before..],
        [
            text("a"),
            ClientMessage::Focus { focused: true },
            ClientMessage::Paste {
                text: "p".to_owned()
            },
            text("b"),
        ]
    );
}

#[test]
fn a_request_to_go_on_with_is_held_to_its_rule_before_it_is_sent() {
    for (request, taken) in [
        ("Run the tests.\r\nThen stop.\n", true),
        (" \n\t ", false),
        ("a\u{1b}[2J", false),
    ] {
        assert_eq!(
            check_continue_request(request).is_ok(),
            taken,
            "{request:?}"
        );
    }
    let too_long = "x".repeat(yagura_protocol::CONTINUE_REQUEST_MAX_BYTES + 1);
    assert!(check_continue_request(&too_long).is_err());
}
