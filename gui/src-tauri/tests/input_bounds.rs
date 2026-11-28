#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! The core refuses input the WebView sends past its bounds before it reaches the daemon,
//! for the reason `yagura_protocol::check_input_bounds` gives -- the check the daemon
//! applies too -- and accepts what the daemon would take. A paste may be 1 MiB.
//!
//! The text of a desktop notice is checked before it reaches the system: control
//! characters are refused and a long title is cut at a cap only the core knows.
//!
//! The activation token a notification server sends with a click is checked before it
//! reaches the windowing library, which copies it into a C string.

use yagura_gui::attention::{MAX_DESKTOP_NOTICE_TITLE_CHARS, check_desktop_notice_text};
use yagura_gui::commands::validate_window_input;
use yagura_gui::foreground::{ActivationToken, MAX_ACTIVATION_TOKEN_BYTES};
use yagura_protocol::{
    CellPosition, ClientMessage, Key, KeyInput, MAX_TEXT_INPUT_BYTES, MAX_WHEEL_LINES, Modifiers,
    NamedKey, WheelInput, check_input_bounds,
};

const ONE_MEBIBYTE: usize = 1024 * 1024;

fn paste(len: usize) -> ClientMessage {
    ClientMessage::Paste {
        text: "q".repeat(len),
    }
}

fn wheel(delta: i32) -> ClientMessage {
    ClientMessage::Wheel(WheelInput {
        delta,
        cell: CellPosition { col: 0, row: 0 },
        mods: Modifiers::default(),
    })
}

#[test]
fn a_paste_of_one_mebibyte_is_taken() {
    assert!(validate_window_input(&paste(ONE_MEBIBYTE)).is_ok());
}

#[test]
fn a_paste_past_one_mebibyte_is_refused_for_the_protocols_reason() {
    let over = paste(ONE_MEBIBYTE + 1);
    let reason = check_input_bounds(&over).expect_err("the protocol refuses this paste");
    let error = validate_window_input(&over).expect_err("the core refuses this paste");
    assert!(
        error.to_string().contains(reason),
        "`{error}` should carry the protocol's reason `{reason}`"
    );
}

#[test]
fn text_and_wheel_past_their_bounds_are_refused_for_the_protocols_reasons() {
    let over = [
        ClientMessage::Text {
            text: "q".repeat(MAX_TEXT_INPUT_BYTES + 1),
        },
        wheel(i32::from(MAX_WHEEL_LINES) + 1),
        wheel(-i32::from(MAX_WHEEL_LINES) - 1),
    ];
    for msg in over {
        let reason = check_input_bounds(&msg).expect_err("the protocol refuses this input");
        let error = validate_window_input(&msg).expect_err("the core refuses this input");
        assert!(
            error.to_string().contains(reason),
            "`{error}` should carry the protocol's reason `{reason}`"
        );
    }
}

#[test]
fn the_input_messages_within_their_bounds_are_taken() {
    let taken = [
        ClientMessage::Key(KeyInput {
            key: Key::Named(NamedKey::Enter),
            mods: Modifiers::default(),
        }),
        ClientMessage::Text {
            text: "q".repeat(MAX_TEXT_INPUT_BYTES),
        },
        paste(1),
        wheel(i32::from(MAX_WHEEL_LINES)),
        ClientMessage::Focus { focused: true },
    ];
    for msg in taken {
        assert!(validate_window_input(&msg).is_ok(), "{msg:?}");
    }
}

#[test]
fn a_message_that_is_not_input_is_refused() {
    assert!(validate_window_input(&ClientMessage::Ping).is_err());
    assert!(validate_window_input(&ClientMessage::Resize { cols: 80, rows: 24 }).is_err());
}

const CONTROL_CHARACTERS: [char; 9] = [
    '\u{0}', '\t', '\n', '\r', '\u{1B}', '\u{1F}', '\u{7F}', '\u{80}', '\u{9F}',
];

#[test]
fn a_desktop_notice_with_a_control_character_in_its_title_or_body_is_refused() {
    for control in CONTROL_CHARACTERS {
        let text = format!("review{control}er");
        assert!(
            check_desktop_notice_text(&text, Some("Needs approval")).is_err(),
            "title with {control:?}"
        );
        assert!(
            check_desktop_notice_text("reviewer", Some(&text)).is_err(),
            "body with {control:?}"
        );
    }
}

#[test]
fn desktop_notice_names_with_markup_characters_pass_unchanged() {
    let names = [
        "reviewer",
        "<b>reviewer</b>",
        "a & b",
        "say \"hi\"",
        "it's",
        "\u{A0}spaced\u{A0}",
        "\u{30EC}\u{30D3}\u{30E5}\u{30FC}",
    ];
    for name in names {
        let text = check_desktop_notice_text(name, Some("Needs approval"))
            .unwrap_or_else(|error| panic!("`{name}` was refused: {error:?}"));
        assert_eq!(text.title, name);
        assert_eq!(text.body.as_deref(), Some("Needs approval"));
    }
    let without_body = check_desktop_notice_text("Permission request", None).unwrap();
    assert_eq!(without_body.title, "Permission request");
    assert_eq!(without_body.body, None);
}

const FORMAT_CHARACTERS: [char; 7] = [
    '\u{AD}',
    '\u{200B}',
    '\u{200E}',
    '\u{202E}',
    '\u{2066}',
    '\u{FEFF}',
    '\u{E0001}',
];

#[test]
fn a_desktop_notice_with_a_format_character_in_its_title_or_body_is_refused() {
    for format in FORMAT_CHARACTERS {
        let text = format!("review{format}er");
        assert!(
            check_desktop_notice_text(&text, Some("Needs approval")).is_err(),
            "title with U+{:04X}",
            u32::from(format)
        );
        assert!(
            check_desktop_notice_text("reviewer", Some(&text)).is_err(),
            "body with U+{:04X}",
            u32::from(format)
        );
    }
    // Tags outside a flag's whole sequence are hidden characters too.
    let stray_tags = [
        "reviewer\u{E0067}\u{E0062}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}",
        "\u{1F3F4}\u{E007F}",
        "reviewer\u{E007F}",
    ];
    for title in stray_tags {
        assert!(
            check_desktop_notice_text(title, Some("Needs approval")).is_err(),
            "{title:?}"
        );
    }
}

#[test]
fn desktop_notice_names_shaped_by_joiners_or_a_flags_tags_pass_unchanged() {
    let names = [
        "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
        "\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}",
        "\u{645}\u{6CC}\u{200C}\u{62E}\u{648}\u{627}\u{647}\u{645}",
        "\u{1F3F4}\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
        "team \u{1F3F4}\u{E0067}\u{E0062}\u{E0077}\u{E006C}\u{E0073}\u{E007F} reviewer",
    ];
    for name in names {
        let text = check_desktop_notice_text(name, Some("Needs input"))
            .unwrap_or_else(|error| panic!("`{name}` was refused: {error:?}"));
        assert_eq!(text.title, name);
    }
}

#[test]
fn a_desktop_notice_body_with_a_markup_character_is_refused_and_its_words_pass() {
    for body in [
        "<b>Needs input</b>",
        "Needs < input",
        "Needs > input",
        "Needs &amp; input",
    ] {
        assert!(
            check_desktop_notice_text("reviewer", Some(body)).is_err(),
            "{body:?}"
        );
    }
    for word in ["Needs input", "Needs approval", "Permission request"] {
        let text = check_desktop_notice_text("reviewer", Some(word))
            .unwrap_or_else(|error| panic!("`{word}` was refused: {error:?}"));
        assert_eq!(text.body.as_deref(), Some(word));
    }
}

#[test]
fn a_desktop_notice_title_past_its_cap_is_cut_at_the_cap_and_marked() {
    let at_cap = "q".repeat(MAX_DESKTOP_NOTICE_TITLE_CHARS);
    assert_eq!(
        check_desktop_notice_text(&at_cap, None).unwrap().title,
        at_cap
    );

    let over = "q".repeat(MAX_DESKTOP_NOTICE_TITLE_CHARS + 1);
    assert_eq!(
        check_desktop_notice_text(&over, None).unwrap().title,
        format!("{at_cap}\u{2026}")
    );

    // The cap counts characters, not bytes.
    let wide_at_cap = "\u{3042}".repeat(MAX_DESKTOP_NOTICE_TITLE_CHARS);
    let wide_over = "\u{3042}".repeat(MAX_DESKTOP_NOTICE_TITLE_CHARS * 2);
    assert_eq!(
        check_desktop_notice_text(&wide_at_cap, None).unwrap().title,
        wide_at_cap
    );
    assert_eq!(
        check_desktop_notice_text(&wide_over, None).unwrap().title,
        format!("{wide_at_cap}\u{2026}")
    );
}

fn activation_token(text: &str) -> Option<String> {
    ActivationToken::new(text.to_owned()).map(|token| token.as_str().to_owned())
}

#[test]
fn an_activation_token_of_the_form_gnome_sends_is_taken_unchanged() {
    let token = "gnome-shell/yagura/1234-5-host_TIME3009645";
    assert_eq!(activation_token(token).as_deref(), Some(token));
}

#[test]
fn an_empty_activation_token_or_one_with_a_nul_is_refused() {
    // glib panics on an interior NUL in a debug build and cuts the token there in a release build.
    let refused = [
        "",
        "\u{0}",
        "\u{0}gnome-shell/yagura/1234-5-host_TIME3009645",
        "gnome-shell/yagura\u{0}/1234-5-host_TIME3009645",
        "gnome-shell/yagura/1234-5-host_TIME3009645\u{0}",
    ];
    for token in refused {
        assert_eq!(activation_token(token), None, "{token:?}");
    }
}

#[test]
fn an_activation_token_past_its_cap_is_refused() {
    let at_cap = "q".repeat(MAX_ACTIVATION_TOKEN_BYTES);
    assert_eq!(activation_token(&at_cap), Some(at_cap.clone()));
    assert_eq!(activation_token(&format!("{at_cap}q")), None);

    // The cap counts bytes, not characters.
    let wide_at_cap = format!(
        "{}\u{3042}",
        "q".repeat(MAX_ACTIVATION_TOKEN_BYTES - '\u{3042}'.len_utf8())
    );
    assert_eq!(activation_token(&wide_at_cap), Some(wide_at_cap.clone()));
    assert_eq!(activation_token(&format!("{wide_at_cap}q")), None);

    // The longest token one Wayland request can carry next to its surface is 4079 bytes: 4096
    // less the header, the string length, the NUL and the object id.
    assert_eq!(activation_token(&"q".repeat(4080)), None);
}
