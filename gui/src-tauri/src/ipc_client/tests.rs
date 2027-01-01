use super::*;
use crate::host::fake::FakeHost;
use crate::window_record::WindowRecord;
use yagura_protocol::{TranscriptBlock, TranscriptUsual};

/// A message other than the revision probe, which a window connection
/// writes once it is open.
fn a_message_past_the_probe() -> ClientMessage {
    ClientMessage::SetVisible { visible: true }
}

/// Sends `message` through a writer over an in-memory pipe and returns
/// the outcome with every byte that reached the other end.
async fn send_and_collect(
    message: &ClientMessage,
    settled: Option<u32>,
) -> (Result<(), IpcError>, Vec<u8>) {
    use tokio::io::AsyncReadExt;
    let (mut near, mut far) = tokio::io::duplex(64 * 1024);
    let outcome = wire::write_frame(&mut near, message, None, settled)
        .await
        .map_err(IpcError::from);
    drop(near);
    let mut written = Vec::new();
    far.read_to_end(&mut written)
        .await
        .expect("the far end reads until the writer is gone");
    (outcome, written)
}

// Before the revision is settled only the probe goes out; after it, only a
// daemon of this build's own wire revision is written anything else.
#[tokio::test]
async fn nothing_but_the_probe_is_written_unless_the_settled_revision_is_this_wire() {
    let messages = [
        ClientMessage::ListWindows,
        a_message_past_the_probe(),
        ClientMessage::ClearChatRoom {
            room_id: "main".to_owned(),
        },
    ];
    let revisions = [
        None,
        Some(yagura_protocol::PROTOCOL_REVISION - 1),
        Some(yagura_protocol::PROTOCOL_REVISION + 1),
    ];
    let mut written_anyway = Vec::new();
    for message in &messages {
        for settled in revisions {
            let (outcome, written) = send_and_collect(message, settled).await;
            if !matches!(outcome, Err(IpcError::Unsupported { .. })) || !written.is_empty() {
                written_anyway.push(format!(
                    "{message:?} at {settled:?}: {outcome:?}, {} bytes",
                    written.len()
                ));
            }
        }
    }
    assert!(
        written_anyway.is_empty(),
        "not refused unwritten:\n{}",
        written_anyway.join("\n")
    );

    let probe = ClientMessage::GetProtocolRevision;
    let (outcome, written) = send_and_collect(&probe, None).await;
    assert!(
        outcome.is_ok(),
        "the probe before a revision: got {outcome:?}"
    );
    assert_eq!(
        written,
        yagura_protocol::frame_encode(&yagura_protocol::encode_client_message(&probe))
    );
}

#[tokio::test]
async fn a_message_is_written_once_the_settled_revision_is_this_wire() {
    let settled = Some(yagura_protocol::PROTOCOL_REVISION);
    let message = a_message_past_the_probe();
    let (outcome, written) = send_and_collect(&message, settled).await;
    assert!(outcome.is_ok(), "got {outcome:?}");
    assert_eq!(
        written,
        yagura_protocol::frame_encode(&yagura_protocol::encode_client_message(&message))
    );
}

#[test]
fn a_reconnect_restores_the_last_visibility_that_was_sent() {
    assert_eq!(
        visibility_restore(Some(false)),
        Some(ClientMessage::SetVisible { visible: false })
    );
    assert_eq!(
        visibility_restore(Some(true)),
        Some(ClientMessage::SetVisible { visible: true })
    );
}

#[test]
fn a_reconnect_sends_no_visibility_when_none_was_ever_sent() {
    assert_eq!(visibility_restore(None), None);
}

#[tokio::test]
async fn is_connected_is_false_for_a_freshly_created_control_client() {
    let client = IpcClient::new();
    assert!(!client.is_connected().await);
}

#[tokio::test]
async fn is_connected_is_false_for_a_freshly_created_window_client() {
    let client = IpcClient::new_window(Arc::new(WindowRecord::new()));
    assert!(!client.is_connected().await);
}

/// A control client open on a generation over an in-memory stream, with
/// the far end of that stream to play the daemon on. Answers are handed to
/// the generation the way its reader hands them over, so what a request
/// returns is measured apart from how frames are read.
fn wired() -> (
    IpcClient,
    Arc<Generation>,
    tokio::io::DuplexStream,
    impl Sized,
) {
    let (near, far) = tokio::io::duplex(1 << 20);
    let (generation, reader) = Generation::wired(near);
    let client = IpcClient::wired(Arc::clone(&generation));
    (client, generation, far, reader)
}

/// The next request written to `peer`, with the correlation id it carries.
async fn next_request(peer: &mut tokio::io::DuplexStream) -> (Option<u64>, ClientMessage) {
    use tokio::io::AsyncReadExt;
    let mut length = [0u8; 4];
    peer.read_exact(&mut length).await.expect("frame length");
    let mut body = vec![0u8; u32::from_le_bytes(length) as usize];
    peer.read_exact(&mut body).await.expect("frame body");
    yagura_protocol::decode_correlated_client_message(&body).expect("a client frame")
}

/// Plays the daemon for one round trip: reads the request, then hands
/// `outcome` to `generation` under the request's key and `kind`. Returns
/// the request that arrived.
async fn answer(
    generation: &Generation,
    peer: &mut tokio::io::DuplexStream,
    kind: PendingKind,
    outcome: Result<Reply, IpcError>,
) -> ClientMessage {
    let (key, request) =
        yagura_test_support::ipc::reply_within("request", next_request(peer)).await;
    generation.settle(key, kind, outcome);
    request
}

fn rejected(code: &str) -> IpcError {
    IpcError::Rejected {
        code: code.to_owned(),
        message: String::new(),
        rejected_argument: None,
    }
}

fn refused(outcome: &Result<(), IpcError>, wanted: &str) -> bool {
    matches!(outcome, Err(IpcError::Rejected { code, .. }) if code == wanted)
}

fn window_info(window_id: &str) -> WindowInfo {
    WindowInfo {
        window_id: window_id.to_owned(),
        name: "build".to_owned(),
        vendor: None,
        cwd: "/work".to_owned(),
        status: yagura_protocol::WindowStatus::Idle,
        exit_code: None,
        layout_json: None,
        room: None,
        unknown_reason: None,
        detection_warning: None,
        status_rev: None,
        status_boot: None,
        mcp_connected: None,
        status_reports_missing: None,
        queued_count: None,
        task_report: None,
        mark: None,
        status_at_ms: None,
        status_detail: None,
        transcript_known: None,
        transcript_expected: None,
        continues: None,
    }
}

fn profile_command() -> yagura_protocol::ProfileCommandDetail {
    yagura_protocol::ProfileCommandDetail {
        argv: vec!["sh".to_owned()],
        shipped: None,
        changed: true,
    }
}

fn approval_settings(plans_require_approval: bool) -> ApprovalSettingsReply {
    ApprovalSettingsReply {
        playbook: "loaded".to_owned(),
        tools: Vec::new(),
        plans_require_approval,
    }
}

// A daemon that returns keys answers under the key of the request; an
// answer under another key, or under none, answers nothing waiting here.
#[tokio::test]
async fn an_answer_meets_the_request_only_under_the_key_the_request_carried() {
    let (client, generation, mut peer, _reader) = wired();

    let (listed, ()) = tokio::join!(client.list_windows(), async {
        let (key, request) =
            yagura_test_support::ipc::reply_within("request", next_request(&mut peer)).await;
        assert_eq!(request, ClientMessage::ListWindows);
        let key = key.expect("a request carries a correlation id");
        generation.settle(
            Some(key.wrapping_add(1)),
            PendingKind::ListWindows,
            Ok(Reply::WindowList(vec![window_info("other")])),
        );
        generation.settle(
            None,
            PendingKind::ListWindows,
            Ok(Reply::WindowList(vec![window_info("unkeyed")])),
        );
        generation.settle(
            Some(key),
            PendingKind::ListWindows,
            Ok(Reply::WindowList(vec![window_info("w1")])),
        );
    });

    assert_eq!(listed.expect("list_windows"), vec![window_info("w1")]);
}

#[tokio::test]
async fn window_requests_hand_back_what_the_daemon_answered() {
    let (client, generation, mut peer, _reader) = wired();
    let host = FakeHost::new("window-requests");

    let (windows, sent) = tokio::join!(
        client.list_windows(),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListWindows,
            Ok(Reply::WindowList(vec![window_info("w1")]))
        )
    );
    assert_eq!(sent, ClientMessage::ListWindows);
    assert_eq!(windows.expect("list_windows"), vec![window_info("w1")]);

    let (detections, sent) = tokio::join!(
        client.list_detections(),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListDetections,
            Ok(Reply::DetectionList(DetectionListReply {
                names: vec!["shell".to_owned()],
                warning: None,
            }))
        )
    );
    assert_eq!(sent, ClientMessage::ListDetections);
    assert_eq!(detections.expect("list_detections").names, ["shell"]);

    let (profiles, sent) = tokio::join!(
        client.list_profiles(),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListProfiles,
            Ok(Reply::ProfileList(ProfileListReply {
                profiles: Vec::new(),
                warnings: vec!["skipped bad.toml".to_owned()],
            }))
        )
    );
    assert_eq!(sent, ClientMessage::ListProfiles);
    assert_eq!(
        profiles.expect("list_profiles").warnings,
        ["skipped bad.toml"]
    );

    let (opened, sent) = tokio::join!(
        client.open_window(
            vec!["sh".to_owned()],
            Some("/work".to_owned()),
            Some("build".to_owned()),
            Default::default(),
            None,
            Some("vendor-a".to_owned()),
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::OpenWindow,
            Ok(Reply::WindowOpened(OpenWindowReply {
                window_id: "w2".to_owned(),
                name: None,
                detection_warning: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::OpenWindow {
            command: vec!["sh".to_owned()],
            cwd: Some("/work".to_owned()),
            name: Some("build".to_owned()),
            vendor: Some("vendor-a".to_owned()),
            detection: None,
            on_name_taken: Default::default(),
        }
    );
    assert_eq!(opened.expect("open_window").window_id, "w2");

    let (opened, sent) = tokio::join!(
        client.open_window_from_profile(
            Some("shell".to_owned()),
            Some("reviewer".to_owned()),
            None,
            None,
            Default::default(),
            Some("fast".to_owned()),
            None,
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::OpenWindow,
            Ok(Reply::WindowOpened(OpenWindowReply {
                window_id: "w3".to_owned(),
                name: None,
                detection_warning: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::OpenWindowFromProfile {
            profile: Some("shell".to_owned()),
            role: Some("reviewer".to_owned()),
            cwd: None,
            name: None,
            model: Some("fast".to_owned()),
            effort: None,
            on_name_taken: Default::default(),
        }
    );
    assert_eq!(opened.expect("open_window_from_profile").window_id, "w3");

    // A role alone is enough: its row supplies the profile.
    let (opened, sent) = tokio::join!(
        client.open_window_from_profile(
            None,
            Some("reviewer".to_owned()),
            None,
            None,
            Default::default(),
            None,
            None,
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::OpenWindow,
            Ok(Reply::WindowOpened(OpenWindowReply {
                window_id: "w4".to_owned(),
                name: None,
                detection_warning: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::OpenWindowFromProfile {
            profile: None,
            role: Some("reviewer".to_owned()),
            cwd: None,
            name: None,
            model: None,
            effort: None,
            on_name_taken: Default::default(),
        }
    );
    assert_eq!(opened.expect("open_window_from_profile").window_id, "w4");

    let place = TranscriptPlace {
        path: "/home/someone/s.jsonl".to_owned(),
        real_path: None,
        handed_path: None,
        usual: TranscriptUsual::Inside,
        usual_leads_to: None,
        environment: None,
    };
    let (told, sent) = tokio::join!(
        client.get_transcript_place("w1".to_owned(), Some("shell".to_owned())),
        answer(
            &generation,
            &mut peer,
            PendingKind::GetTranscriptPlace,
            Ok(Reply::TranscriptPlace(TranscriptPlaceReply {
                place: place.clone(),
                block: Some(TranscriptBlock::Missing),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::GetTranscriptPlace {
            window_id: "w1".to_owned(),
            profile: Some("shell".to_owned()),
        }
    );
    let told = told.expect("get_transcript_place");
    assert_eq!(
        (&told.place, told.block),
        (&place, Some(TranscriptBlock::Missing))
    );

    let (opened, sent) = tokio::join!(
        client.continue_window(
            "w1".to_owned(),
            "shell".to_owned(),
            None,
            "Go on.".to_owned(),
            place.clone(),
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::OpenWindow,
            Ok(Reply::WindowOpened(OpenWindowReply {
                window_id: "w5".to_owned(),
                name: None,
                detection_warning: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::ContinueWindow {
            window_id: "w1".to_owned(),
            profile: "shell".to_owned(),
            cwd: None,
            request: "Go on.".to_owned(),
            seen: place,
        }
    );
    assert_eq!(opened.expect("continue_window").window_id, "w5");

    // The daemon's stored name, not the requested one, is what comes back.
    let (renamed, sent) = tokio::join!(
        client.rename_window("w1", "build"),
        answer(
            &generation,
            &mut peer,
            PendingKind::RenameWindow,
            Ok(Reply::WindowRenamed("build (2)".to_owned()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::RenameWindow {
            window_id: "w1".to_owned(),
            name: "build".to_owned(),
        }
    );
    assert_eq!(renamed.expect("rename_window"), "build (2)");

    let (candidates, sent) = tokio::join!(
        client.list_restore_candidates(),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListRestoreCandidates,
            Ok(Reply::RestoreCandidateList(RestoreCandidateListReply {
                windows: Vec::new(),
                taken_at_epoch_s: Some(42),
            }))
        )
    );
    assert_eq!(sent, ClientMessage::ListRestoreCandidates);
    assert_eq!(
        candidates
            .expect("list_restore_candidates")
            .taken_at_epoch_s,
        Some(42)
    );

    let (health, sent) = tokio::join!(
        client.get_daemon_health(&host),
        answer(
            &generation,
            &mut peer,
            PendingKind::GetDaemonHealth,
            Ok(Reply::DaemonHealth(DaemonHealthReply {
                problems: vec![yagura_protocol::DaemonProblem {
                    kind: yagura_protocol::DaemonProblemKind::WindowsUnavailable,
                    detail: "conpty.dll missing".to_owned(),
                }],
            }))
        )
    );
    assert_eq!(sent, ClientMessage::GetDaemonHealth);
    assert_eq!(health.expect("get_daemon_health").problems.len(), 1);

    let (updated, sent) = tokio::join!(
        client.update_window_layout("w1", "{}".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::UpdateWindowLayout,
            Ok(Reply::WindowLayoutUpdated(UpdateWindowLayoutReply {
                window_id: "w1".to_owned(),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::UpdateWindowLayout {
            window_id: "w1".to_owned(),
            layout_json: "{}".to_owned(),
        }
    );
    assert_eq!(updated.expect("update_window_layout").window_id, "w1");
}

#[tokio::test]
async fn destructive_requests_succeed_when_the_daemon_is_done() {
    let (client, generation, mut peer, _reader) = wired();

    let close = DestructiveRequest::close_window("w1", Some(true));
    let (closed, sent) = tokio::join!(
        client.send_destructive(&close),
        answer(
            &generation,
            &mut peer,
            PendingKind::CloseWindow,
            Ok(Reply::Done)
        )
    );
    assert_eq!(
        sent,
        ClientMessage::CloseWindow {
            window_id: "w1".to_owned(),
            force: Some(true),
        }
    );
    assert!(closed.is_ok(), "got {closed:?}");

    let interrupt = DestructiveRequest::interrupt_window("w1");
    let (interrupted, sent) = tokio::join!(
        client.send_destructive(&interrupt),
        answer(
            &generation,
            &mut peer,
            PendingKind::InterruptWindow,
            Ok(Reply::Done)
        )
    );
    assert_eq!(
        sent,
        ClientMessage::InterruptWindow {
            window_id: "w1".to_owned(),
        }
    );
    assert!(interrupted.is_ok(), "got {interrupted:?}");

    let (decided, sent) = tokio::join!(
        client.decide_approval("r1", false),
        answer(
            &generation,
            &mut peer,
            PendingKind::DecideApproval,
            Ok(Reply::Done)
        )
    );
    assert_eq!(
        sent,
        ClientMessage::ApprovalDecision {
            request_id: "r1".to_owned(),
            approved: false,
        }
    );
    let decided = decided.into_result();
    assert!(decided.is_ok(), "got {decided:?}");
}

#[tokio::test]
async fn destructive_requests_report_the_daemons_rejection() {
    let (client, generation, mut peer, _reader) = wired();

    let close = DestructiveRequest::close_window("w1", None);
    let (closed, _) = tokio::join!(
        client.send_destructive(&close),
        answer(
            &generation,
            &mut peer,
            PendingKind::CloseWindow,
            Err(rejected("window_not_found"))
        )
    );
    assert!(refused(&closed, "window_not_found"), "got {closed:?}");

    let interrupt = DestructiveRequest::interrupt_window("w1");
    let (interrupted, _) = tokio::join!(
        client.send_destructive(&interrupt),
        answer(
            &generation,
            &mut peer,
            PendingKind::InterruptWindow,
            Err(rejected("invalid_state"))
        )
    );
    assert!(
        refused(&interrupted, "invalid_state"),
        "got {interrupted:?}"
    );

    let (decided, _) = tokio::join!(
        client.decide_approval("r1", true),
        answer(
            &generation,
            &mut peer,
            PendingKind::DecideApproval,
            Err(rejected("approval_not_pending"))
        )
    );
    let decided = decided.into_result();
    assert!(refused(&decided, "approval_not_pending"), "got {decided:?}");
}

#[tokio::test]
async fn chat_requests_hand_back_what_the_daemon_answered() {
    let (client, generation, mut peer, _reader) = wired();
    let posted = |seq| ChatPostedReply {
        room_id: "r1".to_owned(),
        seq,
        targets: Vec::new(),
        user: false,
        unresolved: Vec::new(),
        halted: false,
    };

    let (sent_chat, sent) = tokio::join!(
        client.send_chat(Some("r1".to_owned()), "hi".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::SendChat,
            Ok(Reply::ChatPosted(posted(3)))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SendChat {
            room_id: Some("r1".to_owned()),
            body: "hi".to_owned(),
        }
    );
    assert_eq!(sent_chat.expect("send_chat").seq, 3);

    let (broadcast, sent) = tokio::join!(
        client.broadcast_chat(None, "all".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::SendChat,
            Ok(Reply::ChatPosted(posted(4)))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::BroadcastChat {
            room_id: None,
            body: "all".to_owned(),
        }
    );
    assert_eq!(broadcast.expect("broadcast_chat").seq, 4);

    let (page, sent) = tokio::join!(
        client.read_chat(Some("r1".to_owned()), Some(2), Some(10)),
        answer(
            &generation,
            &mut peer,
            PendingKind::ReadChat,
            Ok(Reply::ChatMessages(ChatMessagesReply {
                room_id: "r1".to_owned(),
                messages: Vec::new(),
                next_after_seq: 7,
                halted: None,
                needs_user: false,
                roster: Vec::new(),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::ReadChat {
            room_id: Some("r1".to_owned()),
            after_seq: Some(2),
            limit: Some(10),
        }
    );
    assert_eq!(page.expect("read_chat").next_after_seq, 7);

    let (rooms, sent) = tokio::join!(
        client.list_chat_rooms(),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListChatRooms,
            Ok(Reply::ChatRoomList(ChatRoomListReply { rooms: Vec::new() }))
        )
    );
    assert_eq!(sent, ClientMessage::ListChatRooms);
    assert!(rooms.is_ok(), "got {rooms:?}");
}

#[tokio::test]
async fn plan_and_role_requests_hand_back_what_the_daemon_answered() {
    let (client, generation, mut peer, _reader) = wired();
    let summary = PlanSummary {
        plan_id: "p1".to_owned(),
        title: "release".to_owned(),
        owner_window: None,
        task_count: 2,
        review: None,
        unseen_changes: false,
        ticket_ref: None,
    };
    let plan = PlanInfo {
        plan_id: "p1".to_owned(),
        title: "release".to_owned(),
        cwd: "/work".to_owned(),
        owner_window: Some("w1".to_owned()),
        waves: Vec::new(),
        tasks: Vec::new(),
        roles_warning: None,
        review: None,
        version: 3,
        ticket_ref: None,
    };

    let (plans, sent) = tokio::join!(
        client.list_plans(),
        answer(
            &generation,
            &mut peer,
            PendingKind::PlanList,
            Ok(Reply::PlanList(vec![summary.clone()]))
        )
    );
    assert_eq!(sent, ClientMessage::ListPlans);
    assert_eq!(plans.expect("list_plans"), vec![summary]);

    let (detail, sent) = tokio::join!(
        client.get_plan("p1".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::PlanDetail,
            Ok(Reply::PlanDetail(plan.clone()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::GetPlan {
            plan_id: "p1".to_owned(),
        }
    );
    assert_eq!(detail.expect("get_plan"), plan);

    let (deleted, sent) = tokio::join!(
        client.delete_plan("p1".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::PlanDeleted,
            Ok(Reply::PlanDeleted("p1".to_owned()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::DeletePlan {
            plan_id: "p1".to_owned(),
        }
    );
    assert_eq!(deleted.expect("delete_plan"), "p1");

    let (roles, sent) = tokio::join!(
        client.list_roles(),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleList,
            Ok(Reply::RoleList(RoleListReply {
                roles: Vec::new(),
                default_role: Some("dev".to_owned()),
            }))
        )
    );
    assert_eq!(sent, ClientMessage::ListRoles);
    assert_eq!(
        roles.expect("list_roles").default_role.as_deref(),
        Some("dev")
    );

    let (saved, sent) = tokio::join!(
        client.save_roles(
            Vec::new(),
            None,
            vec![yagura_protocol::PromptCarry {
                from: "dev".to_owned(),
                to: "build".to_owned(),
            }],
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleList,
            Ok(Reply::RoleList(RoleListReply {
                roles: Vec::new(),
                default_role: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SaveRoles {
            roles: Vec::new(),
            default_role: None,
            carry_prompts: vec![yagura_protocol::PromptCarry {
                from: "dev".to_owned(),
                to: "build".to_owned(),
            }],
        }
    );
    assert!(saved.is_ok(), "got {saved:?}");

    let detail = || crate::commands::RoleDetailReply {
        role: yagura_protocol::RoleEntry {
            name: "dev".to_owned(),
            profile: "shell".to_owned(),
            model: None,
            effort: None,
        },
        prompt: yagura_protocol::RolePromptDetail::Present {
            text: "Done when the tests pass.
"
            .to_owned(),
        },
        moved_aside: false,
    };
    let (read, sent) = tokio::join!(
        client.get_role(Some("dev".to_owned())),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleDetail,
            Ok(Reply::RoleDetail(detail()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::GetRole {
            name: Some("dev".to_owned()),
        }
    );
    let read = serde_json::to_value(read.expect("get_role")).expect("serialize");
    assert_eq!(read["role"]["name"], "dev");
    assert_eq!(
        read["prompt"],
        serde_json::json!({ "state": "present", "text": "Done when the tests pass.
" })
    );

    let (_, sent) = tokio::join!(
        client.get_role(None),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleDetail,
            Ok(Reply::RoleDetail(detail()))
        )
    );
    assert_eq!(sent, ClientMessage::GetRole { name: None });

    let (written, sent) = tokio::join!(
        client.save_role_prompt(
            "dev".to_owned(),
            Some("Done when it builds.".to_owned()),
            Some("Done when it compiles.".to_owned())
        ),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleDetail,
            Ok(Reply::RoleDetail(detail()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SaveRolePrompt {
            name: "dev".to_owned(),
            text: Some("Done when it builds.".to_owned()),
            seen_text: Some("Done when it compiles.".to_owned()),
        }
    );
    assert!(written.is_ok(), "got {written:?}");

    let (_, sent) = tokio::join!(
        client.save_role_prompt("dev".to_owned(), None, None),
        answer(
            &generation,
            &mut peer,
            PendingKind::RoleDetail,
            Ok(Reply::RoleDetail(detail()))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SaveRolePrompt {
            name: "dev".to_owned(),
            text: None,
            seen_text: None,
        }
    );
}

#[tokio::test]
async fn profile_requests_hand_back_what_the_daemon_answered() {
    let (client, generation, mut peer, _reader) = wired();
    let alias = LaunchOptionAlias {
        alias: "fast".to_owned(),
        value: "model-fast".to_owned(),
    };

    let (choices, sent) = tokio::join!(
        client.list_model_choices("shell".to_owned(), 5),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListModelChoices,
            Ok(Reply::ModelChoicesRequested(ModelChoicesRequestedReply {
                request_id: 5,
                profile: "shell".to_owned(),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::ListModelChoices {
            profile: "shell".to_owned(),
            request_id: 5,
        }
    );
    assert_eq!(choices.expect("list_model_choices").request_id, 5);

    let (saved, sent) = tokio::join!(
        client.save_model_aliases("shell".to_owned(), vec![alias.clone()]),
        answer(
            &generation,
            &mut peer,
            PendingKind::SaveModelAliases,
            Ok(Reply::ModelAliasesSaved(ModelAliasesSavedReply {
                profile: "shell".to_owned(),
                aliases: vec![alias.clone()],
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SaveModelAliases {
            profile: "shell".to_owned(),
            aliases: vec![alias.clone()],
        }
    );
    assert_eq!(saved.expect("save_model_aliases").aliases, vec![alias]);

    let (listed, sent) = tokio::join!(
        client.list_mcp_registrations(6),
        answer(
            &generation,
            &mut peer,
            PendingKind::ListMcpRegistrations,
            Ok(Reply::McpRegistrationsListed(McpRegistrationsListedReply {
                request_id: 6,
                bridge: None,
                rows: Vec::new(),
                running: None,
            }))
        )
    );
    assert_eq!(sent, ClientMessage::ListMcpRegistrations { request_id: 6 });
    assert_eq!(listed.expect("list_mcp_registrations").request_id, 6);

    let (requested, sent) = tokio::join!(
        client.run_mcp_registration("shell".to_owned(), McpRegistrationAction::Register, 7),
        answer(
            &generation,
            &mut peer,
            PendingKind::RunMcpRegistration,
            Ok(Reply::McpRegistrationRequested(
                McpRegistrationRequestedReply {
                    request_id: 7,
                    profile: "shell".to_owned(),
                    action: "register".to_owned(),
                }
            ))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::RunMcpRegistration {
            profile: "shell".to_owned(),
            action: McpRegistrationAction::Register,
            request_id: 7,
        }
    );
    assert_eq!(requested.expect("run_mcp_registration").request_id, 7);

    let (enabled, sent) = tokio::join!(
        client.set_profile_enabled("shell".to_owned(), false),
        answer(
            &generation,
            &mut peer,
            PendingKind::SetProfileEnabled,
            Ok(Reply::ProfileEnabledSet(ProfileEnabledSetReply {
                profile: "shell".to_owned(),
                enabled: false,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SetProfileEnabled {
            profile: "shell".to_owned(),
            enabled: false,
        }
    );
    assert!(!enabled.expect("set_profile_enabled").enabled);

    let (detail, sent) = tokio::join!(
        client.get_profile_detail("shell".to_owned()),
        answer(
            &generation,
            &mut peer,
            PendingKind::GetProfileDetail,
            Ok(Reply::ProfileDetail(ProfileDetailReply {
                profile: "shell".to_owned(),
                shipped_base: true,
                command: profile_command(),
                entries: Vec::new(),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::GetProfileDetail {
            profile: "shell".to_owned(),
        }
    );
    assert!(detail.expect("get_profile_detail").shipped_base);

    let (command_set, sent) = tokio::join!(
        client.set_profile_command("shell".to_owned(), Some(vec!["sh".to_owned()])),
        answer(
            &generation,
            &mut peer,
            PendingKind::SetProfileCommand,
            Ok(Reply::ProfileCommandSet(ProfileCommandSetReply {
                profile: "shell".to_owned(),
                command: profile_command(),
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SetProfileCommand {
            profile: "shell".to_owned(),
            argv: Some(vec!["sh".to_owned()]),
        }
    );
    assert_eq!(
        command_set.expect("set_profile_command").command,
        profile_command()
    );
}

#[tokio::test]
async fn approval_settings_requests_hand_back_what_the_daemon_answered() {
    let (client, generation, mut peer, _reader) = wired();

    let (settings, sent) = tokio::join!(
        client.get_approval_settings(),
        answer(
            &generation,
            &mut peer,
            PendingKind::GetApprovalSettings,
            Ok(Reply::ApprovalSettings(approval_settings(false)))
        )
    );
    assert_eq!(sent, ClientMessage::GetApprovalSettings {});
    assert_eq!(
        settings.expect("get_approval_settings"),
        approval_settings(false)
    );

    let (settings, sent) = tokio::join!(
        client.set_auto_approve("close_window".to_owned(), true),
        answer(
            &generation,
            &mut peer,
            PendingKind::SetAutoApprove,
            Ok(Reply::AutoApproveSet(approval_settings(false)))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SetAutoApprove {
            tool: "close_window".to_owned(),
            auto_approve: true,
        }
    );
    assert_eq!(
        settings.expect("set_auto_approve"),
        approval_settings(false)
    );

    let (settings, sent) = tokio::join!(
        client.set_plan_approval_required(true),
        answer(
            &generation,
            &mut peer,
            PendingKind::SetPlanApprovalRequired,
            Ok(Reply::PlanApprovalRequiredSet(approval_settings(true)))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::SetPlanApprovalRequired { required: true }
    );
    assert_eq!(
        settings.expect("set_plan_approval_required"),
        approval_settings(true)
    );
}

#[tokio::test]
async fn copy_selection_hands_back_the_selected_text_or_none() {
    let (client, generation, mut peer, _reader) = wired();

    let (selected, sent) = tokio::join!(
        client.copy_selection(),
        answer(
            &generation,
            &mut peer,
            PendingKind::CopySelection,
            Ok(Reply::SelectionText(Some("picked".to_owned())))
        )
    );
    assert_eq!(sent, ClientMessage::CopySelection);
    assert_eq!(selected.expect("copy_selection").as_deref(), Some("picked"));

    let (selected, _) = tokio::join!(
        client.copy_selection(),
        answer(
            &generation,
            &mut peer,
            PendingKind::CopySelection,
            Ok(Reply::SelectionText(None))
        )
    );
    assert_eq!(selected.expect("copy_selection"), None);
}

#[tokio::test]
async fn an_attached_client_reports_the_window_it_attached_to() {
    let (client, generation, mut peer, _reader) = wired();
    let host = FakeHost::new("attach");
    let size = Some(TerminalSize { cols: 80, rows: 24 });

    let (attached, sent) = tokio::join!(
        client.request_attach(&host, "w1", size),
        answer(
            &generation,
            &mut peer,
            PendingKind::Attach,
            Ok(Reply::Attached(AttachResponse {
                child_exited: false,
                exit_code: None,
            }))
        )
    );
    assert_eq!(
        sent,
        ClientMessage::AttachView {
            window_id: "w1".to_owned(),
            size,
        }
    );
    assert!(attached.is_ok(), "got {attached:?}");
    assert_eq!(client.window_id().await.as_deref(), Some("w1"));
}

// A request written before the disconnect may have been carried out, so
// it ends as lost rather than as never sent.
#[tokio::test]
async fn disconnect_releases_the_connection_and_fails_the_request_in_flight() {
    use crate::host::fake::{Reaction, ScriptedDaemon};
    use tokio::sync::Notify;

    let reached = Arc::new(Notify::new());
    let daemon = ScriptedDaemon::new({
        let reached = Arc::clone(&reached);
        move |request| match request {
            ClientMessage::ListWindows => {
                Reaction::replies_after(Arc::clone(&reached), Arc::new(Notify::new()), Vec::new())
            }
            _ => None,
        }
    });
    let host = FakeHost::served_by("disconnect", &daemon).await;
    let client = Arc::new(IpcClient::new());
    client.connect(&host).await.expect("connect");
    assert!(client.is_connected().await);
    let generation = client.shared.open().expect("the open generation");

    let (listed, ()) = tokio::join!(
        yagura_test_support::ipc::reply_within("the held list", client.list_windows()),
        async {
            yagura_test_support::ipc::reply_within("the held list", reached.notified()).await;
            client.disconnect().await;
        }
    );
    assert!(
        matches!(listed, Err(IpcError::ConnectionLost)),
        "got {listed:?}"
    );
    assert!(!client.is_connected().await);

    // A caller still holding the ended generation is refused before
    // anything is written: unlike a request lost after its frame went
    // out, whose decision the daemon may have applied.
    let asked = generation
        .request(&ClientMessage::ListWindows, PendingKind::ListWindows)
        .await;
    let sent = generation.write(&ClientMessage::ListWindows).await;
    assert!(
        matches!(asked, Err(IpcError::NotConnected)),
        "a request on an ended generation: got {asked:?}"
    );
    assert!(
        matches!(sent, Err(IpcError::NotConnected)),
        "a write on an ended generation: got {sent:?}"
    );

    // With no open generation a decision is written nowhere and gets no
    // answer, which leaves it unconfirmed like one lost in flight.
    let decided = client.decide_approval("r1", true).await;
    assert!(
        matches!(decided, StepReply::Unanswered(IpcError::NotConnected)),
        "a decision with no open generation: got {decided:?}"
    );
    let outcome = crate::pool_outcomes::map_decide_approval_result(decided);
    assert!(
        matches!(
            outcome,
            Ok(crate::pool_outcomes::DecideApprovalOutcome::Unconfirmed)
        ),
        "a decision with no open generation maps to: got {outcome:?}"
    );
}

#[test]
fn the_revision_the_daemon_answers_is_settled_for_the_current_generation() {
    let outcome = revision_probe_outcome(&Ok(Reply::ProtocolRevision {
        revision: 9,
        boot: None,
    }));
    assert_eq!(outcome.map(|(revision, _)| revision), Some(9));
}

// A daemon that does not know the probe, or answers it in a shape this
// build cannot read, speaks another wire revision: the probe settles one
// that is not this build's, so the generation opens as incompatible.
#[test]
fn a_daemon_that_does_not_know_the_probe_or_cannot_be_read_settles_another_revision() {
    let mut settled_ours_or_nothing = Vec::new();
    for answer in [
        Err(rejected(ERROR_CODE_UNKNOWN_TYPE)),
        Err(IpcError::UnexpectedReply),
    ] {
        let outcome = revision_probe_outcome(&answer);
        if !matches!(outcome, Some((revision, _)) if revision != yagura_protocol::PROTOCOL_REVISION)
        {
            settled_ours_or_nothing.push(format!("{answer:?} settles {outcome:?}"));
        }
    }
    assert!(
        settled_ours_or_nothing.is_empty(),
        "not another revision:\n{}",
        settled_ours_or_nothing.join("\n")
    );
}

#[test]
fn a_probe_refused_for_another_reason_settles_nothing() {
    let outcome = revision_probe_outcome(&Err(rejected(ERROR_CODE_INTERNAL)));
    assert_eq!(outcome.map(|(revision, _)| revision), None);
}

#[tokio::test]
async fn a_refused_frame_names_the_request_it_refused() {
    let settled = Some(yagura_protocol::PROTOCOL_REVISION - 1);
    let (outcome, _) = send_and_collect(&ClientMessage::ListWindows, settled).await;
    assert!(
        matches!(&outcome, Err(IpcError::Unsupported { request_type }) if request_type == "list_windows"),
        "got {outcome:?}"
    );
}

/// Polls `future` once with a waker nothing wakes: what it does before it
/// would wait is done when this returns.
fn poll_now<F: std::future::Future + ?Sized>(
    future: std::pin::Pin<&mut F>,
) -> std::task::Poll<F::Output> {
    future.poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
}

/// The requests already written to `peer`, read without waiting.
fn written_now(peer: &mut tokio::io::DuplexStream) -> Vec<ClientMessage> {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0u8; 4096];
        let read = std::pin::pin!(tokio::task::unconstrained(peer.read(&mut chunk)));
        match poll_now(read) {
            std::task::Poll::Ready(Ok(count)) if count > 0 => {
                bytes.extend_from_slice(&chunk[..count]);
            }
            std::task::Poll::Ready(Ok(_)) | std::task::Poll::Pending => break,
            std::task::Poll::Ready(Err(error)) => panic!("reading the peer: {error}"),
        }
    }
    let mut requests = Vec::new();
    let mut rest = bytes.as_slice();
    while !rest.is_empty() {
        let (length, tail) = rest.split_at(4);
        let length = u32::from_le_bytes(length.try_into().expect("a frame length")) as usize;
        let (body, tail) = tail.split_at(length);
        let (_, request) =
            yagura_protocol::decode_correlated_client_message(body).expect("a client frame");
        requests.push(request);
        rest = tail;
    }
    requests
}

fn attach_view(window_id: &str) -> ClientMessage {
    ClientMessage::AttachView {
        window_id: window_id.to_owned(),
        size: None,
    }
}

fn attached_reply() -> Result<Reply, IpcError> {
    Ok(Reply::Attached(AttachResponse {
        child_exited: false,
        exit_code: None,
    }))
}

// A window connection routes frames to the one window it attached, so a
// second attach is written only once the first is answered.
#[tokio::test]
async fn a_second_attach_is_written_only_once_the_first_is_answered() {
    let (_client, generation, mut peer, _reader) = wired();
    let mut first = std::pin::pin!(tokio::task::unconstrained(request_attach(
        &generation,
        "w1",
        None,
        None
    )));
    assert!(poll_now(first.as_mut()).is_pending());
    let (key, sent) =
        yagura_test_support::ipc::reply_within("the first attach", next_request(&mut peer)).await;
    assert_eq!(sent, attach_view("w1"));

    let mut second = std::pin::pin!(tokio::task::unconstrained(request_attach(
        &generation,
        "w2",
        None,
        None
    )));
    assert!(poll_now(second.as_mut()).is_pending());
    assert_eq!(
        written_now(&mut peer),
        Vec::<ClientMessage>::new(),
        "a second attach is written while the first is unanswered"
    );

    assert_eq!(
        generation.settle(key, PendingKind::Attach, attached_reply()),
        Settled::Answered
    );
    let answered = poll_now(first.as_mut());
    assert!(
        matches!(answered, std::task::Poll::Ready(StepReply::Answered(Ok(_)))),
        "got {answered:?}"
    );
    assert!(poll_now(second.as_mut()).is_pending());
    assert_eq!(written_now(&mut peer), [attach_view("w2")]);
}

// Only attaches go one at a time: a request of another kind is written
// while an attach waits for its answer.
#[tokio::test]
async fn a_copy_is_written_while_an_attach_waits_for_its_answer() {
    let (client, generation, mut peer, _reader) = wired();
    let mut attaching = std::pin::pin!(tokio::task::unconstrained(request_attach(
        &generation,
        "w1",
        None,
        None
    )));
    assert!(poll_now(attaching.as_mut()).is_pending());
    let (_, sent) =
        yagura_test_support::ipc::reply_within("the attach", next_request(&mut peer)).await;
    assert_eq!(sent, attach_view("w1"));

    let copying = std::pin::pin!(tokio::task::unconstrained(client.copy_selection()));
    assert!(poll_now(copying).is_pending());
    assert_eq!(written_now(&mut peer), [ClientMessage::CopySelection]);
}
