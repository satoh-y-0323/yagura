#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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

// COM hands a notice's launch back from any caller allowed to activate it,
// so `parse` must gate it before it leads anywhere.
#[cfg(windows)]
mod desktop_notice_launch {
    use std::ffi::{OsStr, OsString};

    use yagura_gui::attention::{DesktopNoticeLaunch, DesktopNoticeTarget};
    use yagura_os::InstanceNamespace;
    use yagura_os::desktop_notice::MAX_NOTICE_LAUNCH_BYTES;
    use yagura_os::pty::EnvOp;

    use super::{permission, window};

    fn namespace(instance: Option<&str>) -> InstanceNamespace {
        yagura_os::resolve_instance_from(instance.map(OsStr::new))
            .unwrap_or_else(|error| panic!("{instance:?} must name an instance: {error:?}"))
    }

    fn describe(ops: &[EnvOp]) -> Vec<String> {
        ops.iter()
            .map(|op| match op {
                EnvOp::Set(name, value) => format!("set {name:?}={value:?}"),
                EnvOp::Remove(name) => format!("remove {name:?}"),
            })
            .collect()
    }

    fn launch(instance: Option<&str>, target: DesktopNoticeTarget) -> DesktopNoticeLaunch {
        DesktopNoticeLaunch {
            instance: instance.map(str::to_owned),
            target,
        }
    }

    /// A launch whose written form is exactly `bytes` long, padded in the window id.
    fn launch_of_length(bytes: usize) -> String {
        let written_without_id = launch(Some("dev"), window("")).to_launch().len();
        let padded = launch(Some("dev"), window(&"w".repeat(bytes - written_without_id)));
        let written = padded.to_launch();
        assert_eq!(
            written.len(),
            bytes,
            "the padding must reach the length exactly"
        );
        written
    }

    #[test]
    fn a_launch_reads_back_as_the_value_it_was_written_from() {
        let launches = [
            launch(None, window("w-1")),
            launch(Some("dev"), window("w-1")),
            launch(None, permission("external")),
            launch(Some("tmp-a"), permission("w-2")),
        ];
        for written in launches {
            assert_eq!(
                DesktopNoticeLaunch::parse(&written.to_launch()),
                Some(written.clone()),
                "{written:?}"
            );
        }
    }

    #[test]
    fn a_launch_at_the_limit_is_read_and_one_byte_past_it_is_refused() {
        let at_limit = launch_of_length(MAX_NOTICE_LAUNCH_BYTES);
        assert!(DesktopNoticeLaunch::parse(&at_limit).is_some());

        let past_limit = launch_of_length(MAX_NOTICE_LAUNCH_BYTES + 1);
        assert_eq!(DesktopNoticeLaunch::parse(&past_limit), None);
    }

    #[test]
    fn a_launch_in_any_other_shape_is_refused() {
        let accepted = r#"{"instance":"dev","target":{"kind":"window","window_id":"w-1"}}"#;
        assert_eq!(
            DesktopNoticeLaunch::parse(accepted),
            Some(launch(Some("dev"), window("w-1"))),
            "the shape every refusal below changes one thing of"
        );

        let refused = [
            "",
            "w-1",
            r#"{"instance":"dev","target":{"kind":"window","window_id":"w-1"},"extra":1}"#,
            r#"{"instance":"dev","target":{"kind":"window","window_id":"w-1","extra":1}}"#,
            r#"{"instance":"dev","target":{"kind":"permission","requester":"w-1","window_id":"w-1"}}"#,
            r#"{"instance":"Not Valid!","target":{"kind":"window","window_id":"w-1"}}"#,
            r#"{"instance":"dev","target":{"kind":"room","window_id":"w-1"}}"#,
        ];
        for value in refused {
            assert_eq!(DesktopNoticeLaunch::parse(value), None, "{value}");
        }
    }

    // A notice of another instance must be handed on, not followed. `None` is
    // a process that resolved no instance.
    #[test]
    fn a_launch_leads_to_its_target_only_in_a_gui_of_its_own_instance() {
        let target = window("w-1");
        type Case<'a> = (Option<&'a str>, Option<Option<&'a str>>, bool);
        let cases: [Case<'_>; 7] = [
            (None, Some(None), true),
            (Some("dev"), Some(Some("dev")), true),
            (None, Some(Some("dev")), false),
            (Some("dev"), Some(None), false),
            (Some("dev"), Some(Some("tmp-a")), false),
            (Some("dev"), None, false),
            (None, None, false),
        ];
        for (instance, own, leads) in cases {
            let own = own.map(namespace);
            let launch = launch(instance, target.clone());
            assert_eq!(
                launch.target_for(own.as_ref()),
                leads.then_some(&target),
                "a launch of {instance:?} in a GUI of {own:?}"
            );
        }
    }

    // An inherited store override would open another instance's data, and a
    // named instance refuses one.
    #[test]
    fn a_child_started_for_a_notice_names_its_instance_and_drops_the_store_override() {
        let cases: [(Option<&str>, [EnvOp; 2]); 3] = [
            (
                Some("dev"),
                [
                    EnvOp::Set("YAGURA_INSTANCE".into(), "dev".into()),
                    EnvOp::Remove("YAGURA_STORE_DB".into()),
                ],
            ),
            (
                Some("tmp-a"),
                [
                    EnvOp::Set("YAGURA_INSTANCE".into(), "tmp-a".into()),
                    EnvOp::Remove("YAGURA_STORE_DB".into()),
                ],
            ),
            (
                None,
                [
                    EnvOp::Remove("YAGURA_INSTANCE".into()),
                    EnvOp::Remove("YAGURA_STORE_DB".into()),
                ],
            ),
        ];
        for (instance, expected) in cases {
            let ops = yagura_gui::attention::notice_child_env_ops(&namespace(instance));
            assert!(
                ops.len() == expected.len() && expected.iter().all(|op| ops.contains(op)),
                "a child of {instance:?} gets {:?}, expected {:?}",
                describe(&ops),
                describe(&expected)
            );
        }
    }

    // Only the form COM was measured to send serves: the registered argument
    // then exactly `-Embedding`. A launch that is not UTF-8 is not followed.
    #[test]
    fn a_start_is_read_from_its_arguments() {
        use yagura_gui::attention::DesktopNoticeStart;
        use yagura_gui::foreground::{NOTICE_ACTIVATOR_ARG, OPEN_DESKTOP_NOTICE_ARG};

        let exe = "yagura.exe";
        let written = launch(Some("dev"), window("w-1")).to_launch();
        let report = format!("{}1,2,3", yagura_os::gui_presence::HOLD_REPORT_ARG);
        let for_notice = |launch: Option<&str>| DesktopNoticeStart::ForNotice {
            launch: launch.map(str::to_owned),
        };
        let cases: [(Vec<&str>, DesktopNoticeStart); 15] = [
            (
                vec![exe, NOTICE_ACTIVATOR_ARG, "-Embedding"],
                DesktopNoticeStart::ServeActivator,
            ),
            (
                vec![exe, NOTICE_ACTIVATOR_ARG],
                DesktopNoticeStart::EndWithoutServing,
            ),
            (
                vec![exe, NOTICE_ACTIVATOR_ARG, "/Embedding"],
                DesktopNoticeStart::EndWithoutServing,
            ),
            (
                vec![exe, NOTICE_ACTIVATOR_ARG, "-embedding"],
                DesktopNoticeStart::EndWithoutServing,
            ),
            (
                vec![exe, NOTICE_ACTIVATOR_ARG, "--other", "-Embedding"],
                DesktopNoticeStart::EndWithoutServing,
            ),
            (
                vec![exe, NOTICE_ACTIVATOR_ARG, "-Embedding", "--other"],
                DesktopNoticeStart::EndWithoutServing,
            ),
            (
                vec![exe, "-Embedding", NOTICE_ACTIVATOR_ARG],
                DesktopNoticeStart::Plain,
            ),
            (
                vec![exe, "--other", NOTICE_ACTIVATOR_ARG, "-Embedding"],
                DesktopNoticeStart::Plain,
            ),
            (
                vec![exe, OPEN_DESKTOP_NOTICE_ARG, &written],
                for_notice(Some(&written)),
            ),
            (
                vec![exe, OPEN_DESKTOP_NOTICE_ARG, &written, &report],
                for_notice(Some(&written)),
            ),
            (
                vec![exe, OPEN_DESKTOP_NOTICE_ARG, &written, "--other"],
                for_notice(None),
            ),
            (vec![exe, OPEN_DESKTOP_NOTICE_ARG], for_notice(None)),
            (
                vec![exe, "--other", OPEN_DESKTOP_NOTICE_ARG, &written],
                DesktopNoticeStart::Plain,
            ),
            (vec![exe, &written], DesktopNoticeStart::Plain),
            (vec![exe], DesktopNoticeStart::Plain),
        ];
        let mut cases: Vec<(Vec<OsString>, DesktopNoticeStart)> = cases
            .into_iter()
            .map(|(args, expected)| (args.iter().map(OsString::from).collect(), expected))
            .collect();
        cases.push((
            vec![
                OsString::from(exe),
                OsString::from(OPEN_DESKTOP_NOTICE_ARG),
                std::os::windows::ffi::OsStringExt::from_wide(&[0xD800]),
            ],
            for_notice(None),
        ));
        for (args, expected) in cases {
            assert_eq!(
                DesktopNoticeStart::read(&args),
                expected,
                "a start with {args:?}"
            );
        }
    }
}
