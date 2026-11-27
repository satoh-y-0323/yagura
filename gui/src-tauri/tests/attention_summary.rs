//! Integration test: the attention decision behind `set_attention_summary`.
//! The state is driven without a window: each observation takes the waiting
//! counts, whether something newly arrived and whether the main window has
//! focus, and returns the title to set and whether to request the user's
//! attention.
//!
//! The desktop notice gate behind `show_desktop_notice` is driven the same
//! way: whether the main window is in front is passed in as a value.

use std::collections::HashMap;

use serde_json::{Value, json};
use yagura_gui::attention::{
    AttentionState, DESKTOP_NOTICE_EXTRA_KEY, DesktopNoticeGate, DesktopNoticeTarget,
};

const UNFOCUSED: bool = false;
const FOCUSED: bool = true;
const NOT_ARRIVED: bool = false;
const ARRIVED: bool = true;

const IN_BACK: bool = false;
const IN_FRONT: bool = true;
const SHOWN: bool = true;
const NOT_SHOWN: bool = false;

#[test]
fn the_title_follows_the_sum_of_the_counts_and_nothing_arrived_requests_nothing() {
    let state = AttentionState::new("yagura", Some("dev"));

    let first = state.observe(2, 1, NOT_ARRIVED, UNFOCUSED);
    assert_eq!(first.title, "(3) yagura [dev]");
    assert!(!first.request_attention);

    // The same counts again: the title is rebuilt from the startup stem.
    let again = state.observe(2, 1, NOT_ARRIVED, UNFOCUSED);
    assert_eq!(again.title, "(3) yagura [dev]");

    // Moving a count between the two sources keeps the sum.
    let moved = state.observe(0, 3, NOT_ARRIVED, UNFOCUSED);
    assert_eq!(moved.title, "(3) yagura [dev]");

    // A rising total alone is not an arrival.
    let risen = state.observe(5, 3, NOT_ARRIVED, UNFOCUSED);
    assert_eq!(risen.title, "(8) yagura [dev]");
    assert!(!risen.request_attention);

    let cleared = state.observe(0, 0, NOT_ARRIVED, UNFOCUSED);
    assert_eq!(cleared.title, "yagura [dev]");
    assert!(!cleared.request_attention);
}

#[test]
fn an_arrival_while_the_main_window_lacks_focus_requests_attention() {
    let state = AttentionState::new("yagura", None);

    // The very first observation is not held back.
    let first = state.observe(1, 0, ARRIVED, UNFOCUSED);
    assert!(first.request_attention);
    assert_eq!(first.title, "(1) yagura");

    // A new arrival requests again even when the total did not rise.
    let replaced = state.observe(0, 1, ARRIVED, UNFOCUSED);
    assert!(replaced.request_attention);
    assert_eq!(replaced.title, "(1) yagura");
}

#[test]
fn an_arrival_while_the_main_window_has_focus_requests_nothing() {
    let state = AttentionState::new("yagura", None);

    let focused = state.observe(2, 1, ARRIVED, FOCUSED);
    assert!(!focused.request_attention);
    assert_eq!(focused.title, "(3) yagura");

    // Focus is read per observation: the same arrival without focus requests.
    let unfocused = state.observe(2, 1, ARRIVED, UNFOCUSED);
    assert!(unfocused.request_attention);
}

fn window(id: &str) -> DesktopNoticeTarget {
    DesktopNoticeTarget::Window {
        window_id: id.to_owned(),
    }
}

fn permission(requester: &str) -> DesktopNoticeTarget {
    DesktopNoticeTarget::Permission {
        requester: requester.to_owned(),
    }
}

#[test]
fn a_notice_shows_once_per_target_while_the_app_stays_in_the_back() {
    let mut gate = DesktopNoticeGate::new();
    let reviewer = window("w-1");

    assert!(
        gate.admit(&reviewer, IN_BACK),
        "the first arrival in the back shows"
    );
    // Held while its show is pending: a second arrival does not show.
    assert!(!gate.admit(&reviewer, IN_BACK));

    gate.shown(&reviewer, SHOWN);
    assert!(
        !gate.admit(&reviewer, IN_BACK),
        "a shown target stays remembered"
    );

    let other = window("w-2");
    assert!(
        gate.admit(&other, IN_BACK),
        "another window is its own target"
    );
}

#[test]
fn a_failed_show_releases_its_hold_so_the_next_arrival_shows() {
    let mut gate = DesktopNoticeGate::new();
    let reviewer = window("w-1");

    assert!(gate.admit(&reviewer, IN_BACK));
    gate.shown(&reviewer, NOT_SHOWN);
    assert!(gate.admit(&reviewer, IN_BACK));
}

#[test]
fn an_admit_in_front_shows_nothing_and_forgets_every_remembered_and_held_target() {
    let mut gate = DesktopNoticeGate::new();
    let remembered = window("w-1");
    let held = permission("external");
    let fresh = window("w-3");

    assert!(gate.admit(&remembered, IN_BACK));
    gate.shown(&remembered, SHOWN);
    assert!(gate.admit(&held, IN_BACK));

    assert!(
        !gate.admit(&fresh, IN_FRONT),
        "nothing shows while in front"
    );
    assert!(!gate.admit(&remembered, IN_FRONT));

    // Back again: a new background period, so each shows once more.
    assert!(gate.admit(&remembered, IN_BACK));
    assert!(gate.admit(&held, IN_BACK));
    assert!(
        gate.admit(&fresh, IN_BACK),
        "an admit in front holds nothing"
    );
}

#[test]
fn returning_to_front_forgets_every_remembered_and_held_target() {
    let mut gate = DesktopNoticeGate::new();
    let remembered = window("w-1");
    let held = permission("w-1");

    assert!(gate.admit(&remembered, IN_BACK));
    gate.shown(&remembered, SHOWN);
    assert!(gate.admit(&held, IN_BACK));

    gate.returned_to_front();

    assert!(gate.admit(&remembered, IN_BACK));
    assert!(gate.admit(&held, IN_BACK));
}

#[test]
fn a_show_that_ends_after_the_return_to_front_is_not_remembered() {
    let mut gate = DesktopNoticeGate::new();
    let reviewer = window("w-1");

    assert!(gate.admit(&reviewer, IN_BACK));
    gate.returned_to_front();
    // The pending show of the earlier background period ends now.
    gate.shown(&reviewer, SHOWN);

    assert!(
        gate.admit(&reviewer, IN_BACK),
        "the earlier period's notice must not hold back the next period"
    );
}

#[test]
fn window_and_permission_targets_are_independent_even_with_the_same_id() {
    let mut gate = DesktopNoticeGate::new();

    assert!(gate.admit(&window("w-1"), IN_BACK));
    gate.shown(&window("w-1"), SHOWN);

    assert!(gate.admit(&permission("w-1"), IN_BACK));
    gate.shown(&permission("w-1"), SHOWN);
    assert!(gate.admit(&permission("external"), IN_BACK));
    assert!(gate.admit(&permission("unknown"), IN_BACK));

    assert!(!gate.admit(&window("w-1"), IN_BACK));
    assert!(!gate.admit(&permission("w-1"), IN_BACK));
}

#[test]
fn an_unreadable_extra_has_no_target() {
    let at_key = |value: Value| HashMap::from([(DESKTOP_NOTICE_EXTRA_KEY.to_owned(), value)]);
    let unreadable: [HashMap<String, Value>; 5] = [
        HashMap::new(),
        HashMap::from([("unrelated".to_owned(), json!({ "window_id": "w-1" }))]),
        at_key(Value::Null),
        at_key(json!(42)),
        at_key(json!({})),
    ];
    for extra in unreadable {
        assert_eq!(DesktopNoticeTarget::from_extra(&extra), None, "{extra:?}");
    }
}
