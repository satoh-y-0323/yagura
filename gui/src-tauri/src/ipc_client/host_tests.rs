//! The connection logic against a host that records and a daemon that is
//! scripted: connecting, losing the connection, and registering as an approver.

use std::sync::atomic::AtomicUsize;

use serde_json::json;
use tokio::sync::Notify;
use yagura_protocol::{
    ApprovalRequester, ApprovalRequesterKind, ApprovalTarget, DaemonMessage, MAX_PASTE_BYTES,
    Palette, StatusBoot, WindowStatus,
};
use yagura_test_support::ipc::reply_within;

use super::*;
use crate::connection_pool::ConnectionPool;
use crate::events::{
    EVENT_DAEMON_COMPATIBILITY, EVENT_DAEMON_CONNECTED, EVENT_MCP_REGISTRATION_RESULT,
    EVENT_WINDOW_LINK,
};
use crate::host::fake::{
    FakeHost, Link, Reaction, RecordedEvent, ScriptedDaemon, SentFrame, announced, attach_pane,
    attached, brief, connected, connection, error_frame, probes_answered_at, probes_answered_in,
    protocol_revision, protocol_revision_at, sample_palette, text,
};

const BOOT_A: StatusBoot = StatusBoot { origin: 7, seq: 1 };
const BOOT_B: StatusBoot = StatusBoot { origin: 7, seq: 2 };
const WEAK_START: &str = "started without breaking away";

/// A daemon that lets every window attach.
fn attaching_daemon() -> ScriptedDaemon {
    ScriptedDaemon::new(|request| match request {
        ClientMessage::AttachView { .. } => Reaction::reply(attached(false)),
        _ => None,
    })
}

const ATTACH_SIZE: TerminalSize = TerminalSize { cols: 80, rows: 24 };

/// A host served by `daemon`, a pool, and the client the pool attached to
/// `w1` through it, as a pane that is hidden.
async fn attached_window(
    daemon: &ScriptedDaemon,
    tag: &str,
) -> (FakeHost, ConnectionPool, Arc<IpcClient>) {
    let host = FakeHost::served_by(tag, daemon).await;
    let pool = ConnectionPool::new();
    attach_pane(&pool, &host, "w1", Some(ATTACH_SIZE), false)
        .await
        .expect("attach");
    let client = pool.get_window("w1").await.expect("w1 is tracked");
    (host, pool, client)
}

/// The next link report about `window_id`, with every event emitted before
/// it, which [`FakeHost::next_link`] would skip.
async fn next_link_with_events(host: &FakeHost, window_id: &str) -> (Link, Vec<RecordedEvent>) {
    let mut before = Vec::new();
    loop {
        let mut events = host.events_through(EVENT_WINDOW_LINK).await;
        let link = events.pop().expect("the events end with the link report");
        before.append(&mut events);
        if link.payload["window_id"] == window_id {
            return (Link::from_payload(&link.payload), before);
        }
        before.push(link);
    }
}

fn is_input(request: &ClientMessage) -> bool {
    matches!(
        request,
        ClientMessage::Key(_)
            | ClientMessage::Text { .. }
            | ClientMessage::Paste { .. }
            | ClientMessage::Pointer(_)
            | ClientMessage::Wheel(_)
            | ClientMessage::Focus { .. }
    )
}

fn approval_request(request_id: &str) -> ApprovalRequest {
    ApprovalRequest {
        request_id: request_id.to_owned(),
        tool: "close_window".to_owned(),
        requester: ApprovalRequester {
            kind: ApprovalRequesterKind::External,
            window_id: None,
            name: None,
            mark: None,
            status: None,
            wants_answer: false,
            profile: None,
        },
        target: Some(ApprovalTarget {
            window_id: "w1".to_owned(),
            name: "build".to_owned(),
            status: WindowStatus::Running,
            wants_answer: false,
            mark: yagura_protocol::window_mark("w1"),
            profile: None,
        }),
        text: None,
        room: None,
        remaining_ms: None,
    }
}

fn refused_with(outcome: &Result<Vec<ApprovalRequest>, IpcError>, wanted: &str) -> bool {
    matches!(outcome, Err(IpcError::Rejected { code, .. }) if code == wanted)
}

/// Default palettes whose app palette is all `shade`, so two values differ.
fn default_palettes(shade: u8) -> DefaultPalettes {
    let color: yagura_protocol::Rgb = [shade, shade, shade];
    DefaultPalettes {
        app: Palette {
            foreground: color,
            background: color,
            cursor: color,
            ansi: vec![color; 16],
        },
        vendors: Default::default(),
    }
}

#[tokio::test]
async fn connecting_a_control_client_registers_it_and_settles_the_revision() {
    let reached = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());
    let daemon = ScriptedDaemon::new({
        let reached = Arc::clone(&reached);
        let gate = Arc::clone(&gate);
        move |request| match request {
            ClientMessage::RegisterApprover => Reaction::replies_after(
                Arc::clone(&reached),
                Arc::clone(&gate),
                vec![DaemonMessage::ApproverRegistered {
                    pending: Vec::new(),
                }],
            ),
            _ => None,
        }
    });
    let host = FakeHost::served_by("connect", &daemon).await;
    let client = Arc::new(IpcClient::new());
    let connecting = tokio::spawn({
        let client = Arc::clone(&client);
        let host = host.clone();
        async move { client.connect(&host).await }
    });
    let shown = ClientMessage::SetVisible { visible: true };

    // Until the generation opens, a request and a send are refused unwritten,
    // and the connect is not answered.
    reply_within("the held registration", reached.notified()).await;
    let listed = reply_within("a request while opening", client.list_windows()).await;
    let sent = reply_within("a send while opening", client.send(&shown)).await;
    assert!(
        matches!(listed, Err(IpcError::NotConnected)),
        "got {listed:?}"
    );
    assert!(matches!(sent, Err(IpcError::NotConnected)), "got {sent:?}");
    assert!(
        !connecting.is_finished(),
        "a connect is answered once the generation opens"
    );
    gate.notify_one();
    reply_within("the connect", connecting)
        .await
        .expect("task")
        .expect("connect");

    assert!(client.is_connected().await);
    assert!(client.is_approver_registered());
    assert_eq!(
        client.protocol_revision(),
        Some(yagura_protocol::PROTOCOL_REVISION)
    );
    assert_eq!(
        daemon.received(),
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::RegisterApprover
        ]
    );
    assert_eq!(host.spawn_count(), 0);
    assert_eq!(announced(&host.take_events()), [connected(None, None)]);
    client.send(&shown).await.expect("a send once open");
    assert_eq!(
        daemon.recorded_at_least(3).await,
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::RegisterApprover,
            shown
        ]
    );
}

#[tokio::test]
async fn a_daemon_that_is_not_running_is_not_started_by_connecting_to_an_existing_one() {
    let host = FakeHost::new("existing");
    let client = Arc::new(IpcClient::new());

    let outcome = client.connect_existing(&host).await;

    assert!(
        matches!(outcome, Err(IpcError::NotConnected)),
        "got {outcome:?}"
    );
    assert_eq!(host.spawn_count(), 0);
}

#[tokio::test]
async fn a_daemon_that_is_not_running_is_started_by_connecting_and_a_failed_start_is_reported() {
    let host = FakeHost::new("spawn-fails");
    let client = Arc::new(IpcClient::new());

    let outcome = client.connect(&host).await;

    assert!(
        matches!(outcome, Err(IpcError::DaemonSpawn)),
        "got {outcome:?}"
    );
    assert_eq!(host.spawn_count(), 1);

    // Each failure reaches the caller as itself: its text is what the
    // WebView shows.
    host.fails_spawns_with(|| IpcError::DaemonNotFound);
    let outcome = client.connect(&host).await;
    assert!(
        matches!(outcome, Err(IpcError::DaemonNotFound)),
        "got {outcome:?}"
    );
    assert_eq!(host.spawn_count(), 2);

    host.fails_endpoint_with(|| {
        IpcError::EndpointName(yagura_os::OsError::Security("no user id".to_owned()))
    });
    let outcome = client.connect(&host).await;
    assert!(
        matches!(outcome, Err(IpcError::EndpointName(_))),
        "got {outcome:?}"
    );
    assert_eq!(host.spawn_count(), 2, "no endpoint, no start");
}

#[tokio::test]
async fn connecting_reaches_the_daemon_it_started() {
    let probe_count = AtomicUsize::new(0);
    let daemon = ScriptedDaemon::new(move |request| match request {
        ClientMessage::GetProtocolRevision => match probe_count.fetch_add(1, Ordering::SeqCst) {
            // The third connection's probe fails, so that generation never opens.
            2 => Reaction::reply(error_frame(ERROR_CODE_INTERNAL)),
            0 | 1 | 3 => Reaction::reply(protocol_revision(None)),
            _ => Reaction::reply(protocol_revision(Some(BOOT_B))),
        },
        _ => None,
    });
    let host = FakeHost::new("spawned");
    host.starts_daemon_with_warning(&daemon, WEAK_START);
    let client = Arc::new(IpcClient::new());
    let weak = connected(None, Some(WEAK_START));

    client.connect(&host).await.expect("connect");

    assert_eq!(host.spawn_count(), 1);
    assert!(client.is_connected().await);
    assert_eq!(announced(&host.take_events()), std::slice::from_ref(&weak));

    // A daemon naming no boot may be a new start on each connection, so each is
    // announced; it may also be the start this client made, so its warning stays.
    daemon.hang_up();
    assert_eq!(host.next_event(EVENT_DAEMON_CONNECTED).await, weak);

    // A generation that cannot open announces nothing; the next one that
    // opens announces once.
    daemon.hang_up();
    daemon.received_at_least(5).await;
    client
        .connect(&host)
        .await
        .expect("the next generation opens");
    assert_eq!(announced(&host.take_events()), [weak]);

    daemon.hang_up();
    assert_eq!(
        host.next_event(EVENT_DAEMON_CONNECTED).await,
        connected(Some(BOOT_B), None)
    );
    assert_eq!(host.spawn_count(), 1);
}

#[tokio::test]
async fn a_connection_the_daemon_hangs_up_is_reported_as_disconnected_when_it_cannot_be_restored() {
    let daemon = attaching_daemon();
    let (host, _pool, client) = attached_window(&daemon, "lost").await;
    assert_eq!(host.next_link("w1").await.state, "attached");
    host.set_endpoint(None);

    daemon.hang_up();

    let connecting = host.next_link("w1").await;
    let lost = host.next_link("w1").await;
    assert_eq!(connecting.state, "connecting");
    assert_eq!(
        (lost.state.as_str(), lost.reason.as_deref()),
        ("lost", Some("reconnect_failed"))
    );
    assert!(
        lost.epoch > connecting.epoch,
        "{connecting:?} then {lost:?}"
    );
    assert!(!client.is_connected().await);
    assert_eq!(client.window_id().await, None);
    assert_eq!(client.protocol_revision(), None);
}

#[tokio::test]
async fn a_request_held_when_its_generation_ends_ends_as_lost_however_the_generation_ends() {
    // The daemon hangs up: the reconnect opens a generation of its own.
    {
        let reached = Arc::new(Notify::new());
        let lists = AtomicUsize::new(0);
        let daemon = ScriptedDaemon::new({
            let reached = Arc::clone(&reached);
            move |request| match request {
                ClientMessage::ListWindows => match lists.fetch_add(1, Ordering::SeqCst) {
                    0 => Reaction::replies_after(
                        Arc::clone(&reached),
                        Arc::new(Notify::new()),
                        Vec::new(),
                    ),
                    _ => Reaction::reply(DaemonMessage::WindowList {
                        windows: Vec::new(),
                    }),
                },
                _ => None,
            }
        });
        let host = FakeHost::served_by("lost-hang-up", &daemon).await;
        let client = Arc::new(IpcClient::new());
        client.connect(&host).await.expect("connect");
        let held = tokio::spawn({
            let client = Arc::clone(&client);
            async move { client.list_windows().await }
        });
        reply_within("the held list", reached.notified()).await;

        daemon.hang_up();

        let outcome = reply_within("the held list", held).await.expect("task");
        assert!(
            matches!(outcome, Err(IpcError::ConnectionLost)),
            "hang-up: got {outcome:?}"
        );
        client
            .connect_existing(&host)
            .await
            .expect("the reconnect opens");
        assert_eq!(
            client.list_windows().await.expect("the next request"),
            Vec::new()
        );
        assert_eq!(daemon.probes(), 2, "hang-up: one reconnect");
    }

    // A frame under the request's key that reads as no answer: the daemon
    // broke the contract, so the generation is lost the same way.
    {
        let lists = AtomicUsize::new(0);
        let daemon = ScriptedDaemon::new(move |request| match request {
            ClientMessage::ListWindows => match lists.fetch_add(1, Ordering::SeqCst) {
                0 => Reaction::sends(vec![SentFrame::Unreadable {
                    tag: "window_list",
                    keyed: true,
                }]),
                _ => Reaction::reply(DaemonMessage::WindowList {
                    windows: Vec::new(),
                }),
            },
            _ => None,
        });
        let host = FakeHost::served_by("lost-unreadable", &daemon).await;
        let client = Arc::new(IpcClient::new());
        client.connect(&host).await.expect("connect");

        let outcome = reply_within("the unreadable answer", client.list_windows()).await;

        assert!(
            matches!(outcome, Err(IpcError::ConnectionLost)),
            "unreadable answer: got {outcome:?}"
        );
        client
            .connect_existing(&host)
            .await
            .expect("the reconnect opens");
        assert_eq!(
            client.list_windows().await.expect("the next request"),
            Vec::new()
        );
        assert_eq!(daemon.probes(), 2, "unreadable answer: one reconnect");
    }

    // Another GUI takes the daemon over: nothing reconnects until asked.
    {
        let reached = Arc::new(Notify::new());
        let probe_count = AtomicUsize::new(0);
        let lists = AtomicUsize::new(0);
        let daemon = ScriptedDaemon::new({
            let reached = Arc::clone(&reached);
            move |request| match request {
                // The first connection made after the takeover cannot open,
                // so whichever makes it fails: a reconnect started by the
                // takeover itself would take that failure, and the caller's
                // own connection would open.
                ClientMessage::GetProtocolRevision => {
                    match probe_count.fetch_add(1, Ordering::SeqCst) {
                        1 => Reaction::reply(error_frame(ERROR_CODE_INTERNAL)),
                        _ => Reaction::reply(protocol_revision(None)),
                    }
                }
                ClientMessage::ListWindows => match lists.fetch_add(1, Ordering::SeqCst) {
                    0 => Reaction::replies_after(
                        Arc::clone(&reached),
                        Arc::new(Notify::new()),
                        Vec::new(),
                    ),
                    _ => Reaction::reply(DaemonMessage::WindowList {
                        windows: Vec::new(),
                    }),
                },
                _ => None,
            }
        });
        let host = FakeHost::served_by("lost-superseded", &daemon).await;
        let client = Arc::new(IpcClient::new());
        client.connect(&host).await.expect("connect");
        let held = tokio::spawn({
            let client = Arc::clone(&client);
            async move { client.list_windows().await }
        });
        reply_within("the held list", reached.notified()).await;

        daemon.supersede();

        let outcome = reply_within("the held list", held).await.expect("task");
        assert!(
            matches!(outcome, Err(IpcError::ConnectionLost)),
            "superseded: got {outcome:?}"
        );
        assert_eq!(daemon.received().len(), 3, "superseded: nothing more yet");
        let first = client.connect(&host).await;
        assert!(
            matches!(first, Err(IpcError::NotConnected)),
            "the first connection after the takeover is the caller's: got {first:?}"
        );
        client.connect(&host).await.expect("asked again, it opens");
        assert_eq!(
            client.list_windows().await.expect("the next request"),
            Vec::new()
        );
        assert_eq!(daemon.probes(), 3, "superseded: only what was asked for");
        assert_eq!(host.spawn_count(), 0);
    }

    // The pool lets the window go: nothing opens again.
    {
        let reached = Arc::new(Notify::new());
        let daemon = ScriptedDaemon::new({
            let reached = Arc::clone(&reached);
            move |request| match request {
                ClientMessage::AttachView { .. } => Reaction::reply(attached(false)),
                ClientMessage::CopySelection => Reaction::replies_after(
                    Arc::clone(&reached),
                    Arc::new(Notify::new()),
                    Vec::new(),
                ),
                _ => None,
            }
        });
        let (host, _pool, client) = attached_window(&daemon, "lost-retired").await;
        assert_eq!(host.next_link("w1").await.state, "attached");
        let held = tokio::spawn({
            let client = Arc::clone(&client);
            async move { client.copy_selection().await }
        });
        reply_within("the held copy", reached.notified()).await;

        client.disconnect().await;

        let outcome = reply_within("the held copy", held).await.expect("task");
        assert!(
            matches!(outcome, Err(IpcError::ConnectionLost)),
            "retired: got {outcome:?}"
        );
        let again = client.attach_window(&host, "w1", None).await;
        assert!(
            matches!(again, Err(IpcError::NotConnected)),
            "retired: got {again:?}"
        );
        assert_eq!(daemon.probes(), 1, "retired: no other connection");
    }
}

#[tokio::test]
async fn a_lost_connection_is_restored_and_the_window_attached_again_as_it_was() {
    let probe = probes_answered_in(vec![Some(BOOT_A), Some(BOOT_B)]);
    let daemon = ScriptedDaemon::new(move |request| match request {
        ClientMessage::AttachView { .. } => Reaction::reply(attached(false)),
        _ => probe(request),
    });
    let (host, _pool, client) = attached_window(&daemon, "restore").await;
    let (first, mut events) = next_link_with_events(&host, "w1").await;
    assert_eq!(first.state, "attached");
    let first_connection = daemon.received_at_least(3).await;
    assert_eq!(first_connection.len(), 3);

    daemon.hang_up();
    let (connecting, more) = next_link_with_events(&host, "w1").await;
    events.extend(more);
    let (reattached, more) = next_link_with_events(&host, "w1").await;
    events.extend(more);
    let all = daemon.received_at_least(6).await;

    assert_eq!(
        all[3..],
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::AttachView {
                window_id: "w1".to_owned(),
                size: Some(ATTACH_SIZE),
            },
            ClientMessage::SetVisible { visible: false },
        ]
    );
    assert_eq!(
        (connecting.state.as_str(), reattached.state.as_str()),
        ("connecting", "attached"),
        "a reconnect that succeeds reports nothing else in between"
    );
    assert!(
        first.epoch < connecting.epoch && connecting.epoch < reattached.epoch,
        "{first:?}, {connecting:?}, {reattached:?}"
    );
    assert!(client.is_connected().await);
    assert_eq!(client.window_id().await.as_deref(), Some("w1"));
    assert!(
        announced(&events).is_empty(),
        "a window connection announces no daemon boot, even a new one"
    );
}

#[tokio::test]
async fn a_window_reconnect_that_reaches_a_daemon_of_another_wire_revision_attaches_nothing_and_is_lost()
 {
    let probe = probes_answered_at(vec![
        yagura_protocol::PROTOCOL_REVISION,
        yagura_protocol::PROTOCOL_REVISION + 1,
    ]);
    let daemon = ScriptedDaemon::new(move |request| match request {
        ClientMessage::AttachView { .. } => Reaction::reply(attached(false)),
        _ => probe(request),
    });
    let (host, _pool, _client) = attached_window(&daemon, "restore-incompatible").await;
    assert_eq!(host.next_link("w1").await.state, "attached");
    assert_eq!(daemon.received_at_least(3).await.len(), 3);

    daemon.hang_up();

    let (connecting, mut events) = next_link_with_events(&host, "w1").await;
    let (ended, more) = next_link_with_events(&host, "w1").await;
    events.extend(more);
    assert_eq!(connecting.state, "connecting");
    assert_eq!(ended.state, "lost", "got {ended:?}");
    let received = daemon.received();
    assert_eq!(
        connection(&received, 1),
        [ClientMessage::GetProtocolRevision],
        "a daemon of another wire revision is sent nothing but the probe"
    );
    assert!(
        compatibility_of(&events).is_empty(),
        "only the control connection tells whether the daemon is usable: {events:?}"
    );
}

/// The daemon-compatibility events among `events`, oldest first, as
/// `(incompatible, rev)`.
fn compatibility_of(events: &[RecordedEvent]) -> Vec<(bool, u64)> {
    events
        .iter()
        .filter(|event| event.name == EVENT_DAEMON_COMPATIBILITY)
        .map(|event| {
            (
                event.payload["incompatible"]
                    .as_bool()
                    .expect("a boolean incompatible"),
                event.payload["rev"].as_u64().expect("an integer rev"),
            )
        })
        .collect()
}

#[tokio::test]
async fn the_control_connection_tells_each_time_it_comes_to_or_leaves_an_unusable_daemon() {
    let usable = ScriptedDaemon::new(probes_answered_in(vec![Some(BOOT_B)]));
    let newer = ScriptedDaemon::new(|request| match request {
        ClientMessage::GetProtocolRevision => Reaction::reply(protocol_revision_at(
            yagura_protocol::PROTOCOL_REVISION + 1,
            Some(BOOT_A),
        )),
        _ => None,
    });
    let host = FakeHost::served_by("compatibility", &usable).await;
    let newer_endpoint = FakeHost::new("compatibility-newer").endpoint_name();
    newer.listen(&newer_endpoint).await;
    let pool = ConnectionPool::new();
    pool.control_connection()
        .connect(&host)
        .await
        .expect("connect to the usable daemon");

    host.set_endpoint(Some(newer_endpoint));
    usable.hang_up();
    let came = host.events_through(EVENT_DAEMON_COMPATIBILITY).await;
    // Only the connection drops: the daemon that answers again is the same
    // start, which is not announced a second time.
    newer.hang_up();
    let left = host.events_through(EVENT_DAEMON_COMPATIBILITY).await;
    let came_again = host.events_through(EVENT_DAEMON_COMPATIBILITY).await;
    let pulled_while_open = pool.daemon_compatibility();
    host.set_endpoint(Some(FakeHost::new("compatibility-gone").endpoint_name()));
    newer.hang_up();
    let left_for_good = host.events_through(EVENT_DAEMON_COMPATIBILITY).await;
    let pulled_after = pool.daemon_compatibility();

    let mut newer_start = connected(Some(BOOT_A), None);
    newer_start["compatible"] = json!(false);
    assert_eq!(
        announced(&came),
        [connected(Some(BOOT_B), None), newer_start],
        "a usable daemon tells nothing of compatibility, and the start comes first"
    );
    assert!(
        announced(&came_again).is_empty(),
        "the same start is not announced again: {came_again:?}"
    );
    let told: Vec<(bool, u64)> = [&came, &left, &came_again, &left_for_good]
        .into_iter()
        .flat_map(|events| compatibility_of(events))
        .collect();
    assert_eq!(
        told.iter()
            .map(|(incompatible, _)| *incompatible)
            .collect::<Vec<_>>(),
        [true, false, true, false]
    );
    assert!(
        told.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "each change is ordered after the one before: {told:?}"
    );
    let pulled: Vec<(bool, u64)> = [pulled_while_open, pulled_after]
        .into_iter()
        .map(|payload| (payload.incompatible, payload.rev))
        .collect();
    assert_eq!(
        pulled,
        [told[2], told[3]],
        "a WebView that starts listening late reads the last change"
    );
}

#[tokio::test]
async fn reattaching_to_a_child_that_exited_without_a_code_reports_the_code_as_unknown() {
    let attaches = Arc::new(AtomicUsize::new(0));
    let daemon = ScriptedDaemon::new({
        let attaches = Arc::clone(&attaches);
        move |request| match request {
            ClientMessage::AttachView { .. } => {
                let earlier = attaches.fetch_add(1, Ordering::SeqCst);
                Reaction::reply(attached(earlier > 0))
            }
            ClientMessage::CopySelection => {
                Reaction::reply(DaemonMessage::SelectionText { text: None })
            }
            _ => None,
        }
    });
    let (host, pool, client) = attached_window(&daemon, "exited").await;
    assert_eq!(host.next_link("w1").await.state, "attached");
    pool.set_window_visible("w1", false).await.expect("hide");
    pool.set_window_palette("w1", sample_palette())
        .await
        .expect("palette");

    daemon.hang_up();

    let events = host.events_through(EVENT_EXIT).await;
    assert_eq!(
        events.last().map(|event| &event.payload),
        Some(&json!({ "window_id": "w1", "exit_code": null }))
    );
    let links: Vec<Link> = events
        .iter()
        .filter(|event| event.name == EVENT_WINDOW_LINK)
        .map(|event| Link::from_payload(&event.payload))
        .collect();
    assert!(
        links.iter().all(|link| link.state != "attached"),
        "a window whose child is gone is not attached: {links:?}"
    );
    // A round trip on the same connection: whatever was written before it
    // has reached the daemon by the time it answers.
    client
        .copy_selection()
        .await
        .expect("the connection answers");
    let received = daemon.received();
    let second = connection(&received, 1);
    assert!(
        !second.iter().any(|request| matches!(
            request,
            ClientMessage::SetVisible { .. } | ClientMessage::SetPalette(_)
        )),
        "nothing is restored to an exited child: {second:?}"
    );
}

#[tokio::test]
async fn a_superseded_window_is_reported_and_never_reconnects() {
    let daemon = attaching_daemon();
    let (host, _pool, client) = attached_window(&daemon, "superseded").await;
    assert_eq!(host.next_link("w1").await.state, "attached");

    daemon.supersede();

    assert_eq!(host.next_link("w1").await.state, "superseded");
    assert!(!client.is_connected().await);
    assert_eq!(
        daemon.probes(),
        1,
        "a reconnect would have made a second connection ask again"
    );
}

#[tokio::test]
async fn input_typed_while_a_window_reconnects_reaches_it_after_what_was_asked_meanwhile_in_the_order_it_was_typed()
 {
    let attach_reached = Arc::new(Notify::new());
    let attach_gate = Arc::new(Notify::new());
    let flush_reached = Arc::new(Notify::new());
    let daemon = ScriptedDaemon::new({
        let attaches = AtomicUsize::new(0);
        let shown = AtomicUsize::new(0);
        let attach_reached = Arc::clone(&attach_reached);
        let attach_gate = Arc::clone(&attach_gate);
        let flush_reached = Arc::clone(&flush_reached);
        move |request| match request {
            // Both reconnects wait for the test to type into the gap first.
            ClientMessage::AttachView { .. } => match attaches.fetch_add(1, Ordering::SeqCst) {
                1 | 2 => Reaction::replies_after(
                    Arc::clone(&attach_reached),
                    Arc::clone(&attach_gate),
                    vec![attached(false)],
                ),
                _ => Reaction::reply(attached(false)),
            },
            // The third connection stops reading once it is told the window
            // is shown, so the input held behind that cannot all be written.
            ClientMessage::SetVisible { visible: true }
                if shown.fetch_add(1, Ordering::SeqCst) == 1 =>
            {
                Reaction::replies_after(
                    Arc::clone(&flush_reached),
                    Arc::new(Notify::new()),
                    Vec::new(),
                )
            }
            _ => None,
        }
    });
    let (host, pool, _client) = attached_window(&daemon, "typed-meanwhile").await;
    let first = host.next_link("w1").await;
    assert_eq!(first.state, "attached");
    assert_eq!(daemon.received_at_least(3).await.len(), 3);

    daemon.hang_up();
    let connecting = host.next_link("w1").await;
    assert_eq!(connecting.state, "connecting");
    reply_within("the second attach", attach_reached.notified()).await;
    pool.send_window_input("w1", &text("a"))
        .await
        .expect("a is held");
    pool.set_window_visible("w1", true)
        .await
        .expect("the visibility is recorded");
    pool.send_window_input("w1", &ClientMessage::Focus { focused: true })
        .await
        .expect("the focus is held");
    pool.send_window_input("w1", &text("b"))
        .await
        .expect("b is held");
    attach_gate.notify_one();
    let reattached = host.next_link("w1").await;
    pool.send_window_input("w1", &text("c"))
        .await
        .expect("c goes out");
    let second = daemon.received_at_least(10).await;

    assert_eq!(reattached.state, "attached");
    assert!(
        first.epoch < connecting.epoch && connecting.epoch < reattached.epoch,
        "{first:?}, {connecting:?}, {reattached:?}"
    );
    assert_eq!(
        connection(&second, 1),
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::AttachView {
                window_id: "w1".to_owned(),
                size: Some(ATTACH_SIZE),
            },
            ClientMessage::SetVisible { visible: true },
            text("a"),
            ClientMessage::Focus { focused: true },
            text("b"),
            text("c"),
        ]
    );

    // A write that fails while the held input goes out leaves what it did
    // not write for the next attach, which delivers it in order.
    let typed = [
        text("d"),
        ClientMessage::Paste {
            text: "p".repeat(MAX_PASTE_BYTES),
        },
        text("e"),
    ];
    daemon.hang_up();
    assert_eq!(host.next_link("w1").await.state, "connecting");
    reply_within("the third attach", attach_reached.notified()).await;
    for input in &typed {
        reply_within("the input held for w1", pool.send_window_input("w1", input))
            .await
            .expect("the input is held");
    }
    attach_gate.notify_one();
    reply_within(
        "the visibility on the third connection",
        flush_reached.notified(),
    )
    .await;
    daemon.hang_up();
    let mut count = second.len() + 7;
    let all = loop {
        let all = daemon.received_at_least(count).await;
        if all.last() == Some(&text("e")) {
            break all;
        }
        count = all.len() + 1;
    };
    // Waits on the record lock, so the fourth attach has reported its link.
    pool.set_window_visible("w1", true)
        .await
        .expect("the visibility is recorded");
    let links_after_second_hang_up: Vec<String> = host
        .take_events()
        .into_iter()
        .filter(|event| event.name == EVENT_WINDOW_LINK && event.payload["window_id"] == "w1")
        .map(|event| Link::from_payload(&event.payload).state)
        .collect();

    let restored = [
        ClientMessage::GetProtocolRevision,
        ClientMessage::AttachView {
            window_id: "w1".to_owned(),
            size: Some(ATTACH_SIZE),
        },
        ClientMessage::SetVisible { visible: true },
    ];
    assert_eq!(connection(&all, 2), restored);
    let fourth = connection(&all, 3);
    assert_eq!(fourth[..restored.len()], restored);
    let delivered = &fourth[restored.len()..];
    assert!(
        !delivered.is_empty() && delivered.iter().all(is_input) && typed.ends_with(delivered),
        "the input left over arrives as the tail of what was typed: {:?}",
        delivered.iter().map(brief).collect::<Vec<_>>()
    );
    assert_eq!(
        links_after_second_hang_up,
        ["connecting", "attached"],
        "a connection that could not take all the held input does not attach the window"
    );
}

#[tokio::test]
async fn each_registration_the_daemon_accepts_hands_the_pending_requests_to_the_webview_before_a_new_boot_is_announced()
 {
    let pending = vec![approval_request("a"), approval_request("b")];
    let probe = probes_answered_in(vec![Some(BOOT_A), Some(BOOT_A), Some(BOOT_B)]);
    let daemon = ScriptedDaemon::new({
        let pending = pending.clone();
        move |request| match request {
            ClientMessage::RegisterApprover => Reaction::reply(DaemonMessage::ApproverRegistered {
                pending: pending.clone(),
            }),
            _ => probe(request),
        }
    });
    let host = FakeHost::served_by("accepted", &daemon).await;
    let client = Arc::new(IpcClient::new());
    let handed = [
        (
            EVENT_APPROVAL_RESET.to_owned(),
            json!({ "requests": pending }),
        ),
        (
            EVENT_APPROVAL_REQUESTED.to_owned(),
            json!({ "request": pending[0] }),
        ),
        (
            EVENT_APPROVAL_REQUESTED.to_owned(),
            json!({ "request": pending[1] }),
        ),
    ];
    let named = |events: Vec<RecordedEvent>| -> Vec<(String, serde_json::Value)> {
        events
            .into_iter()
            .map(|event| (event.name, event.payload))
            .collect()
    };

    client.connect(&host).await.expect("connect");

    let mut first = handed.to_vec();
    first.push((
        EVENT_DAEMON_CONNECTED.to_owned(),
        connected(Some(BOOT_A), None),
    ));
    assert_eq!(named(host.take_events()), first);
    assert!(client.is_approver_registered());
    assert_eq!(client.sync_approvals(&host).await.expect("sync"), pending);
    assert!(host.take_events().is_empty(), "a pull emits nothing");

    // The second connection reaches the same boot; the pull waits for that
    // connection to open, so its probe has settled before the next hang-up.
    daemon.hang_up();
    daemon.received_at_least(5).await;
    client
        .connect_existing(&host)
        .await
        .expect("the second connection opens");
    assert_eq!(client.sync_approvals(&host).await.expect("sync"), pending);
    daemon.hang_up();
    let through_third = host.events_through(EVENT_DAEMON_CONNECTED).await;

    let mut later = handed.to_vec();
    later.extend(handed.iter().cloned());
    later.push((
        EVENT_DAEMON_CONNECTED.to_owned(),
        connected(Some(BOOT_B), None),
    ));
    assert_eq!(
        named(through_third),
        later,
        "the same boot is not announced again, and a new one once, after the registration"
    );
}

#[tokio::test]
async fn a_refused_registration_is_reported_once_per_generation() {
    let daemon = ScriptedDaemon::new(|request| match request {
        ClientMessage::RegisterApprover => Reaction::reply(error_frame("auth_failed")),
        _ => None,
    });
    let host = FakeHost::served_by("refused", &daemon).await;
    let client = Arc::new(IpcClient::new());
    let palettes = default_palettes(1);
    client
        .set_default_palettes(&host, palettes.clone())
        .await
        .expect("palettes are remembered while not connected");

    client.connect(&host).await.expect("connect");
    let first = client.sync_approvals(&host).await;
    let second = client.sync_approvals(&host).await;

    assert!(refused_with(&first, "auth_failed"), "got {first:?}");
    assert!(refused_with(&second, "auth_failed"), "got {second:?}");
    let events = host.take_events();
    // A refused generation is no approver, so the queue the WebView holds is
    // emptied before it hears of the refusal.
    let emptied = events.iter().position(|event| {
        event.name == EVENT_APPROVAL_RESET && event.payload == json!({ "requests": [] })
    });
    let refused = events
        .iter()
        .position(|event| event.name == EVENT_APPROVAL_REGISTRATION_REFUSED);
    assert!(
        matches!((emptied, refused), (Some(emptied), Some(refused)) if emptied < refused),
        "an empty reset before the refusal: {:?}",
        events.iter().map(|event| &event.name).collect::<Vec<_>>()
    );
    let refusals: Vec<_> = events
        .iter()
        .filter(|event| event.name == EVENT_APPROVAL_REGISTRATION_REFUSED)
        .collect();
    assert_eq!(refusals.len(), 1);
    assert_eq!(refusals[0].payload, json!({}));
    assert!(!client.is_approver_registered());
    // A refused generation still opens: the refusal comes first, then the
    // start is announced and the palettes are sent again.
    let told: Vec<&str> = events
        .iter()
        .map(|event| event.name.as_str())
        .filter(|name| [EVENT_APPROVAL_REGISTRATION_REFUSED, EVENT_DAEMON_CONNECTED].contains(name))
        .collect();
    assert_eq!(
        told,
        [EVENT_APPROVAL_REGISTRATION_REFUSED, EVENT_DAEMON_CONNECTED]
    );
    assert_eq!(announced(&events), [connected(None, None)]);
    assert_eq!(
        daemon.received(),
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::RegisterApprover,
            ClientMessage::SetDefaultPalettes(palettes),
            ClientMessage::RegisterApprover,
            ClientMessage::RegisterApprover,
        ]
    );
}

#[tokio::test]
async fn a_registration_refused_for_another_reason_stays_owed_and_is_not_reported() {
    let daemon = ScriptedDaemon::new(|request| match request {
        ClientMessage::RegisterApprover => Reaction::reply(error_frame(ERROR_CODE_INTERNAL)),
        _ => None,
    });
    let host = FakeHost::served_by("internal", &daemon).await;
    let client = Arc::new(IpcClient::new());

    let outcome = client.connect(&host).await;

    assert!(
        matches!(outcome, Err(IpcError::NotConnected)),
        "a generation whose registration fails does not open: got {outcome:?}"
    );
    let reported: Vec<String> = host
        .take_events()
        .into_iter()
        .map(|event| event.name)
        .collect();
    assert!(
        reported.is_empty(),
        "the refusal reports nothing of its own: {reported:?}"
    );
    assert!(!client.is_approver_registered());
    assert!(
        client.is_connected().await,
        "a daemon that answered is still seen as running"
    );
}

#[tokio::test]
async fn a_spawned_connection_whose_revision_settles_later_announces_its_boot_and_warning_and_sends_the_palettes_then()
 {
    let reached = Arc::new(Notify::new());
    let gate = Arc::new(Notify::new());
    let probe_count = AtomicUsize::new(0);
    let daemon = ScriptedDaemon::new({
        let reached = Arc::clone(&reached);
        let gate = Arc::clone(&gate);
        move |request| match request {
            ClientMessage::GetProtocolRevision => {
                match probe_count.fetch_add(1, Ordering::SeqCst) {
                    0 => Reaction::reply(error_frame(ERROR_CODE_INTERNAL)),
                    1 => Reaction::reply(protocol_revision(Some(BOOT_A)))
                        .map(|reaction| reaction.held(Arc::clone(&reached), Arc::clone(&gate))),
                    _ => Reaction::reply(protocol_revision(Some(BOOT_A))),
                }
            }
            ClientMessage::CopySelection => {
                Reaction::reply(DaemonMessage::SelectionText { text: None })
            }
            _ => None,
        }
    });
    let host = FakeHost::new("unsettled");
    host.starts_daemon_with_warning(&daemon, WEAK_START);
    let client = Arc::new(IpcClient::new());
    client
        .set_default_palettes(&host, default_palettes(1))
        .await
        .expect("palettes are remembered while not connected");

    let refused = client.connect(&host).await;

    assert!(
        matches!(refused, Err(IpcError::NotConnected)),
        "a generation whose revision probe fails does not open: got {refused:?}"
    );
    assert_eq!(client.protocol_revision(), None);
    assert!(announced(&host.take_events()).is_empty());

    // Palettes asked for while the next generation opens go out as it opens,
    // and its revision is probed once.
    let opening = tokio::spawn({
        let client = Arc::clone(&client);
        let host = host.clone();
        async move { client.connect(&host).await }
    });
    reply_within("the second probe", reached.notified()).await;
    reply_within(
        "palettes while opening",
        client.set_default_palettes(&host, default_palettes(2)),
    )
    .await
    .expect("palettes are remembered while opening");
    gate.notify_one();
    reply_within("the second connect", opening)
        .await
        .expect("task")
        .expect("connect");
    assert_eq!(
        announced(&host.take_events()),
        [connected(Some(BOOT_A), Some(WEAK_START))]
    );
    client.connect(&host).await.expect("connected");
    assert!(
        announced(&host.take_events()).is_empty(),
        "a generation is announced once"
    );

    // Once open, a new value goes out on the same generation, and the same
    // value again does not.
    client
        .set_default_palettes(&host, default_palettes(3))
        .await
        .expect("palettes once open");
    client
        .set_default_palettes(&host, default_palettes(3))
        .await
        .expect("the same palettes again");
    client
        .copy_selection()
        .await
        .expect("a round trip behind the palettes");
    assert_eq!(
        daemon.received(),
        [
            ClientMessage::GetProtocolRevision,
            ClientMessage::GetProtocolRevision,
            ClientMessage::RegisterApprover,
            ClientMessage::SetDefaultPalettes(default_palettes(2)),
            ClientMessage::SetDefaultPalettes(default_palettes(3)),
            ClientMessage::CopySelection,
        ]
    );
    assert_eq!(host.spawn_count(), 1);
}

#[tokio::test]
async fn a_result_the_daemon_replays_right_after_the_registration_reaches_the_webview_once_as_a_replay()
 {
    let daemon = ScriptedDaemon::new(|request| match request {
        ClientMessage::RegisterApprover => Reaction::sends(vec![
            SentFrame::Answer(DaemonMessage::ApproverRegistered {
                pending: Vec::new(),
            }),
            SentFrame::Unkeyed(DaemonMessage::McpRegistrationResult {
                request_id: 5,
                profile: "shell".to_owned(),
                action: McpRegistrationAction::Register,
                steps: Vec::new(),
                error: None,
                status: yagura_protocol::McpRegistrationStatusInfo {
                    profile: "shell".to_owned(),
                    state: yagura_protocol::McpRegistrationState::Registered,
                    differs_in: Vec::new(),
                    reason: None,
                    add: None,
                    remove: None,
                    refused_by_claim: None,
                },
                replay: true,
            }),
        ]),
        ClientMessage::ListWindows => Reaction::reply(DaemonMessage::WindowList {
            windows: Vec::new(),
        }),
        _ => None,
    });
    let host = FakeHost::served_by("replayed-result", &daemon).await;
    let client = Arc::new(IpcClient::new());

    client.connect(&host).await.expect("connect");
    // The reader emits each frame before it reads the next, so once this
    // answer has come back the replayed result has been handled.
    reply_within("a list after the replay", client.list_windows())
        .await
        .expect("list_windows");

    let results: Vec<RecordedEvent> = host
        .take_events()
        .into_iter()
        .filter(|event| event.name == EVENT_MCP_REGISTRATION_RESULT)
        .collect();
    assert_eq!(results.len(), 1, "the replay is delivered once");
    assert_eq!(
        results[0].payload,
        json!({
            "request_id": 5,
            "profile": "shell",
            "action": "register",
            "steps": [],
            "error": null,
            "status": {
                "profile": "shell",
                "state": "registered",
                "differs_in": [],
                "reason": null,
                "add": null,
                "remove": null,
                "refused_by_claim": null,
            },
            "replay": true,
        })
    );
}
