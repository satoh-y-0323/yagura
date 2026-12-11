#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The window rows are removed with SQL of the test's own.
#![allow(clippy::disallowed_methods)]

//! Contracts of the attachment store: reading in parts at character
//! boundaries, how long a text is kept, who may delete it and the bounds one
//! window writes under. The window rows that bound a text's life are written
//! and removed directly, as the window table does when windows open and close.
//!
//! The last section drives the daemon: the three tools over IPC, and when a
//! window that is handed an attachment can read it.

use crate::common;
use crate::common::bins::{self, echo_child_path};
use crate::common::real_daemon::{ClientCommand, ClientLog, ClientRead, Sandbox};
use crate::common::store_fixtures::{create_schema, insert_window_table_row};
use crate::common::{
    CONTROL_DETECTION_NAME, Harness, decide, expect_approval_requested_skipping_pushes,
    expect_error, expect_handoff_sent, expect_reads, expect_unreadable, identify, policy,
    read_attachment, read_response, register_approver, send, write_attachment,
};
use crate::send_message_lifecycle::{close_own_window, open_wait_window, sending_config};

use std::path::PathBuf;

use yagura_daemon::DaemonConfig;
use yagura_daemon::attachment_store::{
    AttachmentError, AttachmentLimits, AttachmentStore, GrantOutcome, Reader, ReaderGrant,
    ReaderSource,
};
use yagura_daemon::control::RequestOrigin;
use yagura_daemon::fault_point::{FaultPoint, FaultPoints};
use yagura_daemon::plan::{PlanSpec, TaskSpec, ValidatedPlan, validate_plan};
use yagura_daemon::plan_permit::{self, ChangeKind, ChangePermit, LockTable};
use yagura_daemon::plan_store::{PlanStore, PlanStoreError};
use yagura_daemon::window::{OpenWindowRequest, WindowRegistry};
use yagura_protocol::{ClientMessage, DaemonMessage, PlanTaskSpec, ReportOutcome};
use yagura_test_support::ipc::Connection;
use yagura_test_support::paths::TempDir;

const LIMITS: AttachmentLimits = AttachmentLimits {
    max_bytes: 64,
    per_window: 3,
    bytes_per_window: 100,
    read_max_bytes: 16,
    read_default_bytes: 8,
};

/// A migrated database with a row for each of `windows`.
fn database(tag: &str, windows: &[&str]) -> PathBuf {
    let path = common::unique_temp_dir(tag).join("yagura.db");
    create_schema(&path);
    for window in windows {
        open_row(&path, window);
    }
    path
}

fn open_row(path: &std::path::Path, window: &str) {
    let conn = rusqlite::Connection::open(path).expect("a seeding connection must open");
    insert_window_table_row(
        &conn,
        window,
        window,
        "live",
        rusqlite::types::Value::Text("[\"cmd.exe\"]".to_owned()),
        rusqlite::types::Value::Null,
    );
}

fn close_row(path: &std::path::Path, window: &str) {
    let conn = rusqlite::Connection::open(path).expect("a closing connection must open");
    conn.execute("DELETE FROM windows WHERE window_id = ?1", [window])
        .expect("removing a window's row must succeed");
}

fn store(path: &std::path::Path) -> AttachmentStore {
    AttachmentStore::open(path).expect("AttachmentStore::open must succeed")
}

fn write(store: &mut AttachmentStore, window: &str, text: &str) -> String {
    store
        .write(window, text, &LIMITS)
        .expect("a text within the bounds must be written")
        .attachment_id
}

/// Whether the attachment is there at all, as the approver sees it.
fn kept(store: &AttachmentStore, id: &str) -> bool {
    match store.read_slice(Reader::Approver, id, None, None, &LIMITS) {
        Ok(_) => true,
        Err(AttachmentError::NotFound) => false,
        Err(error) => panic!("unexpected read refusal: {error}"),
    }
}

/// Asserts that `window`, which wrote `id`, can no longer add to it.
fn assert_sealed(store: &mut AttachmentStore, window: &str, id: &str) {
    assert!(matches!(
        store.append(window, id, "!", &LIMITS),
        Err(AttachmentError::Sealed)
    ));
}

fn grant(source: &str, id: &str) -> ReaderGrant {
    ReaderGrant {
        attachment_id: id.to_owned(),
        source: ReaderSource::Window(source.to_owned()),
    }
}

// --- reading in parts ------------------------------------------------------

#[test]
fn every_part_starts_and_ends_on_a_character_boundary_and_the_parts_join_into_the_text() {
    let path = database("attachment-parts", &["w-writer"]);
    let mut store = store(&path);
    let text = "a\u{e9}\u{65e5}\u{1f600}bc\n\u{e9}\u{65e5}";
    // Written in two parts, split between multi-byte characters: everything
    // below reads it by bytes, as one text.
    let (head, tail) = text.split_at("a\u{e9}\u{65e5}".len());
    let id = write(&mut store, "w-writer", head);
    let appended = store
        .append("w-writer", &id, tail, &LIMITS)
        .expect("the writer appends");
    assert_eq!(appended.attachment_id, id);
    let total = text.len() as u64;
    assert_eq!(appended.total_bytes, total);
    let boundaries: Vec<usize> = (0..=text.len())
        .filter(|at| text.is_char_boundary(*at))
        .collect();
    let read = |offset: u64, length: u64| {
        store.read_slice(
            Reader::Window("w-writer"),
            &id,
            Some(offset),
            Some(length),
            &LIMITS,
        )
    };

    for offset in 0..=text.len() {
        if !text.is_char_boundary(offset) {
            let before = boundaries.iter().rev().find(|at| **at < offset).unwrap();
            let refusal = read(offset as u64, 4).expect_err("an offset inside a character");
            assert!(
                matches!(refusal, AttachmentError::InvalidRead(_))
                    && refusal
                        .to_string()
                        .ends_with(&format!("the boundary before it is {before}")),
                "offset {offset}: {refusal}"
            );
            continue;
        }
        for length in 1..=8u64 {
            let part = read(offset as u64, length).expect("a read at a boundary");
            let end = offset + part.text.len();
            assert_eq!(
                part.text,
                text[offset..end],
                "offset {offset} length {length}"
            );
            assert_eq!(part.total_bytes, total);
            assert_eq!(part.next_offset, (end < text.len()).then_some(end as u64));
            if offset < text.len() {
                let width = text[offset..].chars().next().unwrap().len_utf8();
                assert!(
                    !part.text.is_empty() && part.text.len() as u64 <= length.max(width as u64),
                    "offset {offset} length {length} gave {:?}",
                    part.text
                );
            } else {
                assert_eq!(part.text, "");
            }
        }
    }

    let mut joined = String::new();
    let mut next = Some(0);
    while let Some(offset) = next {
        let part = read(offset, 5).expect("following next_offset");
        joined.push_str(&part.text);
        next = part.next_offset;
    }
    assert_eq!(joined, text);

    // The default length, and what no read can take.
    let first = store
        .read_slice(Reader::Approver, &id, None, None, &LIMITS)
        .expect("a read with neither argument");
    assert_eq!(first.offset, 0);
    assert!(first.text.len() <= LIMITS.read_default_bytes);
    for (offset, length) in [(total + 1, 1), (u64::MAX, 1), (0, 0), (0, 17)] {
        assert!(
            matches!(read(offset, length), Err(AttachmentError::InvalidRead(_))),
            "offset {offset} length {length}"
        );
    }
}

#[test]
fn only_a_window_with_a_reader_row_and_the_approver_read_and_nothing_else_is_told_apart() {
    let path = database("attachment-readers", &["w-writer", "w-other"]);
    let mut store = store(&path);
    let id = write(&mut store, "w-writer", "secret");
    let unknown = "a-00000000000000000000000000000000";

    // Arguments no read can take are not judged for a window that cannot read.
    let strangers = [
        store.read_slice(Reader::Window("w-other"), &id, Some(999), Some(0), &LIMITS),
        store.read_slice(Reader::Window("w-writer"), unknown, None, None, &LIMITS),
        store.read_slice(Reader::Approver, unknown, None, None, &LIMITS),
    ];
    let messages: Vec<String> = strangers
        .into_iter()
        .map(|result| {
            let refusal = result.expect_err("nothing to read");
            assert!(matches!(refusal, AttachmentError::NotFound), "{refusal}");
            refusal.to_string()
        })
        .collect();
    assert!(messages.windows(2).all(|pair| pair[0] == pair[1]));
    assert!(!messages[0].contains(&id));

    for reader in [Reader::Window("w-writer"), Reader::Approver] {
        assert_eq!(
            store
                .read_slice(reader, &id, None, None, &LIMITS)
                .expect("a reader")
                .text,
            "secret"
        );
    }
}

// --- lifetime --------------------------------------------------------------

#[test]
fn a_text_is_kept_while_one_of_its_readers_has_a_row() {
    let path = database("attachment-life", &["w-writer", "w-a", "w-b"]);
    let mut store = store(&path);

    let alone = write(&mut store, "w-writer", "alone");
    let shared = write(&mut store, "w-writer", "shared");
    for window in ["w-a", "w-b"] {
        assert_eq!(
            store.grant(&grant("w-writer", &shared), window).unwrap(),
            GrantOutcome::Granted { new: true }
        );
    }
    assert_eq!(
        store.grant(&grant("w-a", &shared), "w-b").unwrap(),
        GrantOutcome::Granted { new: false }
    );

    assert!(matches!(
        store.append("w-writer", &shared, "!", &LIMITS),
        Err(AttachmentError::Sealed)
    ));
    assert!(matches!(
        store.append("w-a", &shared, "!", &LIMITS),
        Err(AttachmentError::NotAppender)
    ));
    assert!(matches!(
        store.append("w-a", &alone, "!", &LIMITS),
        Err(AttachmentError::NotFound)
    ));
    store
        .append("w-writer", &alone, "!", &LIMITS)
        .expect("nothing points at it yet");
    assert_eq!(
        store.grant(&grant("w-writer", &alone), "w-writer").unwrap(),
        GrantOutcome::Granted { new: false }
    );
    assert!(matches!(
        store.append("w-writer", &alone, "!", &LIMITS),
        Err(AttachmentError::Sealed)
    ));

    // Neither a window without a row nor a source that cannot read grants.
    assert_eq!(
        store.grant(&grant("w-writer", &shared), "w-gone").unwrap(),
        GrantOutcome::NoWindowRow
    );
    assert_eq!(
        store.grant(&grant("w-a", &alone), "w-b").unwrap(),
        GrantOutcome::NotReadable
    );
    assert!(!store.readable("w-b", &alone).unwrap());

    close_row(&path, "w-writer");
    assert!(!kept(&store, &alone), "no window is left to read it");
    assert!(store.readable("w-a", &shared).unwrap());

    // Taking a grant back keeps the same rule as closing a window.
    store.drop_reader(&shared, "w-a").unwrap();
    assert!(kept(&store, &shared), "w-b still reads it");
    store.drop_reader(&shared, "w-b").unwrap();
    assert!(!kept(&store, &shared));

    let ledger = ReaderGrant {
        attachment_id: shared,
        source: ReaderSource::Ledger,
    };
    assert_eq!(
        store.grant(&ledger, "w-a").unwrap(),
        GrantOutcome::NotReadable
    );

    let last = write(&mut store, "w-a", "closed with its last reader");
    store.grant(&grant("w-a", &last), "w-b").unwrap();
    close_row(&path, "w-b");
    assert!(kept(&store, &last));
    close_row(&path, "w-a");
    assert!(!kept(&store, &last));
}

// --- bounds and deletion ---------------------------------------------------

#[test]
fn one_window_writes_within_its_bounds_and_a_refused_write_keeps_the_earlier_ones() {
    let path = database("attachment-bounds", &["w-writer", "w-other"]);
    let mut store = store(&path);
    let refused = |store: &mut AttachmentStore, window: &str, text: &str| {
        store
            .write(window, text, &LIMITS)
            .expect_err("a refused write")
    };

    for text in [String::new(), "x".repeat(65), "bell\u{7}".to_owned()] {
        assert!(matches!(
            refused(&mut store, "w-writer", &text),
            AttachmentError::InvalidText(_)
        ));
    }
    assert!(matches!(
        refused(&mut store, "w-gone", "x"),
        AttachmentError::NoWindowRow
    ));

    let first = write(&mut store, "w-writer", &"a".repeat(64));
    assert!(matches!(
        refused(&mut store, "w-writer", &"b".repeat(37)),
        AttachmentError::TooManyBytes
    ));
    let second = write(&mut store, "w-writer", &"b".repeat(30));
    assert!(matches!(
        store.append("w-writer", &second, &"b".repeat(7), &LIMITS),
        Err(AttachmentError::TooManyBytes)
    ));
    assert!(matches!(
        store.append("w-writer", &second, &"b".repeat(35), &LIMITS),
        Err(AttachmentError::InvalidText(_))
    ));
    store
        .append("w-writer", &second, &"b".repeat(6), &LIMITS)
        .expect("up to the window's bytes");
    // The bounds are each window's own.
    write(&mut store, "w-other", &"c".repeat(64));
    store.delete("w-writer", &first, &|_| false).unwrap();
    write(&mut store, "w-writer", "c");
    write(&mut store, "w-writer", "d");
    assert!(matches!(
        refused(&mut store, "w-writer", "e"),
        AttachmentError::TooManyAttachments
    ));
}

#[test]
fn only_the_writer_deletes_and_only_while_no_other_live_window_can_read() {
    let path = database("attachment-delete", &["w-writer", "w-reader", "w-other"]);
    let mut store = store(&path);
    let id = write(&mut store, "w-writer", "text");
    store.grant(&grant("w-writer", &id), "w-reader").unwrap();

    assert!(matches!(
        store.delete("w-other", &id, &|_| false),
        Err(AttachmentError::NotFound)
    ));
    assert!(matches!(
        store.delete("w-reader", &id, &|_| false),
        Err(AttachmentError::NotWriter)
    ));
    assert!(matches!(
        store.delete("w-writer", &id, &|window| window == "w-reader"),
        Err(AttachmentError::StillRead)
    ));
    assert!(kept(&store, &id));
    store
        .delete("w-writer", &id, &|window| window == "w-writer")
        .expect("no other live window reads it");
    assert!(!kept(&store, &id));
}

// --- what a plan points at -------------------------------------------------

fn task(task_id: &str, attachment: Option<&str>) -> TaskSpec {
    TaskSpec {
        task_id: task_id.to_owned(),
        title: task_id.to_owned(),
        role: None,
        profile: None,
        model: None,
        effort: None,
        depends_on: Vec::new(),
        writes: Vec::new(),
        instruction: None,
        instruction_attachment_id: attachment.map(str::to_owned),
    }
}

fn plan_of(tasks: Vec<TaskSpec>) -> ValidatedPlan {
    let spec = PlanSpec {
        title: "plan".to_owned(),
        tasks,
        ticket_ref: None,
    };
    validate_plan(&spec, |_| true).expect("a valid plan")
}

/// A plan owned by an alive window, with the stores over its database.
struct Ledger {
    path: PathBuf,
    registry: WindowRegistry,
    locks: LockTable,
    plans: PlanStore,
    attachments: AttachmentStore,
    owner: String,
}

impl Ledger {
    async fn new(tag: &str) -> Self {
        let path = database(tag, &[]);
        let registry = WindowRegistry::new(bins::default_config_with_holder());
        let mut ledger = Self {
            plans: PlanStore::open(&path).expect("PlanStore::open must succeed"),
            attachments: store(&path),
            path,
            registry,
            locks: LockTable::new(),
            owner: String::new(),
        };
        ledger.owner = ledger.window().await;
        ledger
    }

    /// An alive window with a row.
    async fn window(&self) -> String {
        let child = echo_child_path();
        let request = OpenWindowRequest {
            command: vec![child.to_str().expect("a UTF-8 path").to_owned()],
            cwd: None,
            name: None,
            vendor: None,
            detection: None,
            on_name_taken: Default::default(),
        };
        let window = self.registry.open(request).await.expect("open").window_id;
        open_row(&self.path, &window);
        window
    }

    fn create(&mut self, plan: &ValidatedPlan) -> Result<String, PlanStoreError> {
        let permit =
            plan_permit::issue_create(&RequestOrigin::Window(self.owner.clone()), &self.registry)
                .expect("an alive window creates plans");
        self.plans.create_plan(&permit, plan, None)
    }

    async fn change(&self, plan_id: &str, kind: ChangeKind) -> ChangePermit {
        let guard = self.locks.lock(plan_id).await;
        let origin = RequestOrigin::Window(self.owner.clone());
        plan_permit::issue_change(&origin, kind, guard, &self.plans, &self.registry)
            .expect("the owner changes its plan")
    }

    async fn bind(&mut self, plan_id: &str, task_id: &str, window: &str) {
        let permit = self.change(plan_id, ChangeKind::OpenTaskWindow).await;
        self.plans
            .set_task_window(&permit, task_id, window)
            .expect("bind");
    }

    async fn replace(&mut self, plan_id: &str, tasks: Vec<TaskSpec>) {
        let permit = self.change(plan_id, ChangeKind::UpdatePlan).await;
        self.plans
            .replace_tasks(&permit, &plan_of(tasks))
            .expect("replace_tasks");
    }

    async fn report(
        &mut self,
        plan_id: &str,
        task_id: &str,
        window: &str,
        attachment: Option<&str>,
    ) -> Result<(), PlanStoreError> {
        let guard = self.locks.lock(plan_id).await;
        let origin = RequestOrigin::Window(window.to_owned());
        let permit = plan_permit::issue_report(&origin, task_id, guard, &self.plans)
            .expect("the bound window reports");
        self.plans
            .write_task_report(&permit, ReportOutcome::Succeeded, "done", attachment)
    }

    async fn nominate(&mut self, plan_id: &str, window: &str) {
        let guard = self.locks.lock(plan_id).await;
        let permit =
            plan_permit::issue_nominate(&RequestOrigin::Approver, guard, window, &self.registry)
                .expect("the approver nominates an alive window");
        self.plans.set_owner(permit).expect("set_owner");
        self.owner = window.to_owned();
    }

    fn reported_attachment(&self, plan_id: &str) -> Option<String> {
        let plan = self.plans.get_plan(plan_id).expect("get_plan");
        plan.expect("the plan").tasks[0]
            .report
            .clone()
            .and_then(|report| report.attachment_id)
    }
}

#[tokio::test]
async fn an_instruction_a_plan_points_at_outlives_the_windows_that_could_read_it() {
    let mut ledger = Ledger::new("attachment-plan-instruction").await;
    let owner = ledger.owner.clone();
    let old = write(&mut ledger.attachments, &owner, "old instruction");
    let foreign_writer = ledger.window().await;
    let foreign = write(&mut ledger.attachments, &foreign_writer, "not the owner's");

    assert!(matches!(
        ledger.create(&plan_of(vec![task("t1", Some(&foreign))])),
        Err(PlanStoreError::AttachmentNotFound)
    ));
    assert!(ledger.plans.list_plans().unwrap().is_empty());
    let plan_id = ledger
        .create(&plan_of(vec![task("t1", Some(&old))]))
        .expect("create_plan");
    assert!(matches!(
        ledger.attachments.delete(&owner, &old, &|_| false),
        Err(AttachmentError::HeldByPlan)
    ));

    assert_sealed(&mut ledger.attachments, &owner, &old);
    let early = write(&mut ledger.attachments, &owner, "before any window");
    ledger
        .replace(&plan_id, vec![task("t1", Some(&early))])
        .await;
    assert_sealed(&mut ledger.attachments, &owner, &early);
    ledger.replace(&plan_id, vec![task("t1", Some(&old))]).await;

    close_row(&ledger.path, &owner);
    assert!(
        kept(&ledger.attachments, &old),
        "the plan still points at it"
    );

    let successor = ledger.window().await;
    ledger.nominate(&plan_id, &successor).await;
    assert!(ledger.attachments.readable(&successor, &old).unwrap());

    // The task's window is granted from the ledger alone.
    let worker = ledger.window().await;
    ledger.bind(&plan_id, "t1", &worker).await;
    let bound = ledger.plans.get_plan(&plan_id).unwrap().unwrap();
    assert!(
        bound.tasks[0].instruction_notice.is_some(),
        "a task with only an attached instruction is handed a notice"
    );
    let from_ledger = ReaderGrant {
        attachment_id: old.clone(),
        source: ReaderSource::Ledger,
    };
    assert_eq!(
        ledger.attachments.grant(&from_ledger, &worker).unwrap(),
        GrantOutcome::Granted { new: true }
    );

    // A newly pointed text is read by the task's open window; the old one stays
    // while a window reads it.
    let new = write(&mut ledger.attachments, &successor, "new instruction");
    ledger.replace(&plan_id, vec![task("t1", Some(&new))]).await;
    assert!(ledger.attachments.readable(&worker, &new).unwrap());
    assert!(kept(&ledger.attachments, &old));
    close_row(&ledger.path, &worker);
    close_row(&ledger.path, &successor);
    assert!(!kept(&ledger.attachments, &old));
    assert!(kept(&ledger.attachments, &new), "the plan points at it");

    // A pointer the owner can no longer read does not stop other changes, and
    // the text goes with the last pointer to it.
    let third = ledger.window().await;
    ledger.nominate(&plan_id, &third).await;
    close_row(&ledger.path, &third);
    ledger
        .replace(&plan_id, vec![task("t1", Some(&new)), task("t2", None)])
        .await;
    assert!(kept(&ledger.attachments, &new));
    ledger.replace(&plan_id, vec![task("t1", None)]).await;
    assert!(!kept(&ledger.attachments, &new));
}

#[tokio::test]
async fn a_report_a_plan_points_at_is_kept_until_the_report_or_the_plan_goes() {
    let mut ledger = Ledger::new("attachment-plan-report").await;
    let owner = ledger.owner.clone();
    let plan_id = ledger
        .create(&plan_of(vec![task("t1", None)]))
        .expect("create_plan");
    let worker = ledger.window().await;
    ledger.bind(&plan_id, "t1", &worker).await;

    let unreadable = write(&mut ledger.attachments, &owner, "the owner's own");
    assert!(matches!(
        ledger
            .report(&plan_id, "t1", &worker, Some(&unreadable))
            .await,
        Err(PlanStoreError::AttachmentNotFound)
    ));
    assert_eq!(ledger.reported_attachment(&plan_id), None);

    // Each pointer that is dropped takes a text nobody else holds with it.
    let first = write(&mut ledger.attachments, &worker, "first result");
    ledger
        .report(&plan_id, "t1", &worker, Some(&first))
        .await
        .expect("the reporter reads it");
    assert_eq!(ledger.reported_attachment(&plan_id), Some(first.clone()));
    assert_sealed(&mut ledger.attachments, &worker, &first);
    close_row(&ledger.path, &worker);
    assert!(kept(&ledger.attachments, &first));
    // The first has no reader left, so the report that replaces it removes it.
    open_row(&ledger.path, &worker);
    let third = write(&mut ledger.attachments, &worker, "third result");
    ledger
        .report(&plan_id, "t1", &worker, Some(&third))
        .await
        .expect("the reporter reads it");
    assert!(!kept(&ledger.attachments, &first));

    // Binding the task again drops the report and what only it held.
    close_row(&ledger.path, &worker);
    let next = ledger.window().await;
    ledger.bind(&plan_id, "t1", &next).await;
    assert!(!kept(&ledger.attachments, &third));

    // Deleting the plan drops the last pointer.
    let fourth = write(&mut ledger.attachments, &next, "fourth result");
    ledger
        .report(&plan_id, "t1", &next, Some(&fourth))
        .await
        .expect("the reporter reads it");
    // The delivery of a report is what lets the owner read it.
    ledger
        .attachments
        .grant(&grant(&next, &fourth), &owner)
        .expect("grant");
    // With its writer and the plan's owner both gone, only the plan holds it.
    close_row(&ledger.path, &next);
    close_row(&ledger.path, &owner);
    assert!(kept(&ledger.attachments, &fourth));
    let successor = ledger.window().await;
    ledger.nominate(&plan_id, &successor).await;
    assert_eq!(
        ledger
            .attachments
            .read_slice(Reader::Window(&successor), &fourth, None, None, &LIMITS)
            .expect("the new owner reads the report")
            .text,
        "fourth r"
    );
    // Back to the plan alone holding it.
    ledger
        .attachments
        .drop_reader(&fourth, &successor)
        .expect("drop_reader");
    assert!(kept(&ledger.attachments, &fourth));
    let permit = ledger.change(&plan_id, ChangeKind::DeletePlan).await;
    ledger.plans.delete_plan(permit).expect("delete_plan");
    assert!(!kept(&ledger.attachments, &fourth));
}

// --- the tools over IPC ----------------------------------------------------

/// `base` over a database of its own, whose windows get rows once [`serve`]
/// wires it.
fn stored(dir: &std::path::Path, base: DaemonConfig) -> DaemonConfig {
    DaemonConfig {
        store_db_path_resolved: Some(dir.join("yagura.db")),
        plan_approval_required: false,
        ..base
    }
}

async fn serve(tag: &str, config: DaemonConfig) -> Harness {
    let database = config.store_db_path_resolved.clone();
    let (h, _locks) = Harness::start_with_ledger(tag, config).await;
    yagura_daemon::store::wire_into(&h.registry, database);
    h
}

/// A window a handoff can land on, and the connection identified as it.
async fn window(h: &Harness) -> (String, Connection) {
    let mut client = h.connect().await;
    let window_id = open_wait_window(h, &mut client, CONTROL_DETECTION_NAME).await;
    identify(&mut client, &window_id).await;
    (window_id, client)
}

async fn ask(client: &mut Connection, message: ClientMessage) -> DaemonMessage {
    send(client, &message).await;
    read_response(client).await
}

fn writing(text: &str, append_to: Option<&str>) -> ClientMessage {
    ClientMessage::WriteAttachment {
        text: text.to_owned(),
        append_to: append_to.map(str::to_owned),
    }
}

async fn delete(client: &mut Connection, attachment_id: &str) -> DaemonMessage {
    let attachment_id = attachment_id.to_owned();
    ask(client, ClientMessage::DeleteAttachment { attachment_id }).await
}

fn handoff_of(to_window: &str, attachment_id: &str) -> ClientMessage {
    ClientMessage::SendHandoff {
        window_id: Some(to_window.to_owned()),
        profile: None,
        cwd: None,
        name: None,
        model: None,
        effort: None,
        reference: "src/lib.rs".to_owned(),
        note: "see the attachment".to_owned(),
        attachment_id: Some(attachment_id.to_owned()),
    }
}

#[tokio::test]
async fn the_tools_write_within_the_configured_bounds_and_only_the_writer_deletes() {
    let dir = common::unique_temp_dir("attachment-tools");
    let config = DaemonConfig {
        attachment_max_bytes: 32,
        attachments_per_window: 2,
        attachment_read_max_bytes: 16,
        attachment_read_default_bytes: 16,
        ..stored(&dir, sending_config(&dir))
    };
    let h = serve("attachment-tools", config).await;
    let (_, mut writer) = window(&h).await;
    let (reader_id, mut reader) = window(&h).await;
    let (_, mut outsider) = window(&h).await;
    let mut external = h.connect().await;
    let mut approver = h.connect().await;
    register_approver(&mut approver).await;

    // Writing and deleting are a window's own.
    expect_error(
        ask(&mut external, writing("short", None)).await,
        "auth_failed",
    );
    expect_error(
        ask(&mut writer, writing(&"x".repeat(33), None)).await,
        "invalid_argument",
    );
    let id = write_attachment(&mut writer, "handed over").await;
    let planned = write_attachment(&mut writer, "planned").await;
    expect_error(
        ask(&mut writer, writing("third", None)).await,
        "resource_exhausted",
    );
    // Adding to a text takes no further place among the window's texts.
    match ask(&mut writer, writing(" in", Some(&id))).await {
        DaemonMessage::AttachmentWritten {
            attachment_id,
            total_bytes,
        } => assert_eq!((attachment_id, total_bytes), (id.clone(), 14)),
        other => panic!("expected attachment_written, got {other:?}"),
    }
    match ask(&mut writer, writing(" 2", Some(&id))).await {
        DaemonMessage::AttachmentWritten { total_bytes, .. } => assert_eq!(total_bytes, 16),
        other => panic!("expected attachment_written, got {other:?}"),
    }
    expect_error(
        ask(&mut writer, writing(&"x".repeat(17), Some(&id))).await,
        "invalid_argument",
    );
    expect_error(
        ask(&mut writer, writing("x", Some("not-an-id"))).await,
        "invalid_argument",
    );
    expect_error(
        ask(&mut outsider, writing("x", Some(&id))).await,
        "attachment_not_found",
    );
    expect_error(read_attachment(&mut external, &id).await, "auth_failed");
    expect_reads(&mut approver, &id, "handed over in 2").await;
    expect_error(delete(&mut approver, &id).await, "auth_failed");
    let too_long = ClientMessage::ReadAttachment {
        attachment_id: id.clone(),
        offset: None,
        length: Some(17),
    };
    expect_error(ask(&mut writer, too_long).await, "invalid_argument");
    expect_error(
        read_attachment(&mut writer, "not-an-id").await,
        "invalid_argument",
    );

    expect_unreadable(&mut reader, &id).await;
    expect_handoff_sent(ask(&mut writer, handoff_of(&reader_id, &id)).await);
    expect_reads(&mut reader, &id, "handed over in 2").await;
    // Handed on, it takes nothing more; a reader that did not write it never
    // could.
    expect_error(
        ask(&mut writer, writing("!", Some(&id))).await,
        "invalid_state",
    );
    expect_error(
        ask(&mut reader, writing("!", Some(&id))).await,
        "invalid_state",
    );
    expect_reads(&mut reader, &id, "handed over in 2").await;
    expect_error(delete(&mut writer, &id).await, "invalid_state");
    expect_error(delete(&mut reader, &id).await, "invalid_state");
    expect_error(delete(&mut outsider, &id).await, "attachment_not_found");

    // What a plan points at is the plan's.
    let create = ClientMessage::CreatePlan {
        title: "plan".to_owned(),
        tasks: vec![PlanTaskSpec {
            task_id: "t1".to_owned(),
            title: "t1".to_owned(),
            role: None,
            profile: None,
            model: None,
            effort: None,
            depends_on: Vec::new(),
            writes: Vec::new(),
            instruction: None,
            instruction_attachment_id: Some(planned.clone()),
        }],
        ticket_ref: None,
    };
    let created = ask(&mut writer, create).await;
    assert!(
        matches!(created, DaemonMessage::PlanDetail { .. }),
        "{created:?}"
    );
    expect_error(delete(&mut writer, &planned).await, "invalid_state");
    expect_error(
        ask(&mut writer, writing("!", Some(&planned))).await,
        "invalid_state",
    );

    close_own_window(&mut reader, &reader_id).await;
    let deleted = delete(&mut writer, &id).await;
    assert!(
        matches!(deleted, DaemonMessage::AttachmentDeleted { .. }),
        "{deleted:?}"
    );
    // The first approver has the plan's push waiting.
    let mut approver = h.connect().await;
    register_approver(&mut approver).await;
    expect_unreadable(&mut approver, &id).await;
    // Its room is free again.
    write_attachment(&mut writer, "third").await;
    h.registry.terminate_all().await;
}

#[tokio::test]
async fn a_handoff_that_waits_for_approval_lets_its_target_read_only_once_approved() {
    let dir = common::unique_temp_dir("attachment-approval");
    let base = DaemonConfig {
        approval_policy: Some(policy(&["open_window"])),
        ..sending_config(&dir)
    };
    // `None` leaves the request to time out.
    for (tag, decision) in [
        ("attachment-denied", Some(false)),
        ("attachment-approved", Some(true)),
        ("attachment-timeout", None),
    ] {
        let sub = common::unique_temp_dir(tag);
        let config = DaemonConfig {
            approval_timeout_secs: if decision.is_none() { 1 } else { 600 },
            ..stored(&sub, base.clone())
        };
        let h = serve(tag, config).await;
        let (_, mut writer) = window(&h).await;
        let (target_id, mut target) = window(&h).await;
        let mut approver = h.connect().await;
        register_approver(&mut approver).await;
        let id = write_attachment(&mut writer, "handed over").await;

        send(&mut writer, &handoff_of(&target_id, &id)).await;
        let request = expect_approval_requested_skipping_pushes(&mut approver).await;
        expect_unreadable(&mut target, &id).await;
        if let Some(approved) = decision {
            decide(&mut approver, &request.request_id, approved).await;
        }
        let answer = read_response(&mut writer).await;
        if decision == Some(true) {
            expect_handoff_sent(answer);
            expect_reads(&mut target, &id, "handed over").await;
        } else {
            assert!(
                matches!(answer, DaemonMessage::Error { .. }),
                "{tag}: {answer:?}"
            );
            expect_unreadable(&mut target, &id).await;
        }
        // Sealed from the moment approval was asked, whatever came of it.
        expect_error(
            ask(&mut writer, writing("!", Some(&id))).await,
            "invalid_state",
        );
        h.registry.terminate_all().await;
    }
}

#[tokio::test]
async fn a_window_without_a_row_writes_nothing_and_no_window_starts_without_its_grant() {
    let tree = TempDir::new("yagura-cli-test", "attachment-rowless");
    let profiles = tree.make_dir("profiles");
    let detection = tree.make_dir("detection");
    common::write_profile(
        &profiles,
        "attachment-rowless-profile",
        &common::launch_prompt_profile_source("Rowless", None, ""),
    );
    let mut config = common::handoff_profile_config(
        Some(profiles),
        common::empty_lookup(),
        &detection,
        None,
        Some(policy(&["send_handoff"])),
        30,
    );
    config.faults = FaultPoints::arm(FaultPoint::WindowRowReserveFails);
    let dir = common::unique_temp_dir("attachment-rowless");
    let h = serve("attachment-rowless", stored(&dir, config)).await;

    let writer_id = h.open(bins::echo_child_command(), None).await;
    let mut writer = h.connect().await;
    identify(&mut writer, &writer_id).await;
    expect_error(
        ask(&mut writer, writing("handed over", None)).await,
        "invalid_state",
    );

    // A row the fault did not write, so there is an attachment to hand on.
    open_row(&dir.join("yagura.db"), &writer_id);
    let id = write_attachment(&mut writer, "handed over").await;
    let mut message = handoff_of(&writer_id, &id);
    if let ClientMessage::SendHandoff {
        window_id, profile, ..
    } = &mut message
    {
        *window_id = None;
        *profile = Some("attachment-rowless-profile".to_owned());
    }
    expect_error(ask(&mut writer, message).await, "internal");
    assert_eq!(common::call_list_windows(&mut writer).await.len(), 1);
    h.registry.terminate_all().await;
}

// --- readable from the first request ---------------------------------------

/// A profile whose window identifies as itself, reads `attachment_id` as its
/// first request and ends. Returns where its answer arrives.
fn write_reader_profile(
    sandbox: &Sandbox,
    profile: &str,
    attachment_id: &str,
) -> (ClientLog, ClientCommand) {
    let mut log = ClientLog::new(sandbox, profile);
    let identify = ClientMessage::Identify {
        window_id: "$YAGURA_WINDOW_ID".to_owned(),
        token: "$YAGURA_STATUS_TOKEN".to_owned(),
        declaration: None,
    };
    let read = ClientMessage::ReadAttachment {
        attachment_id: attachment_id.to_owned(),
        offset: None,
        length: None,
    };
    let first = log.exchange("c", &identify, ClientRead::One);
    let second = log.exchange("c", &read, ClientRead::One);
    let commands: String = [(&first, &identify), (&second, &read)]
        .into_iter()
        .map(|(command, message)| {
            let line = serde_json::json!({
                "id": command.id,
                "op": "exchange",
                "conn": "c",
                "message": serde_json::to_value(message).expect("a client message encodes"),
                "read": "one",
            });
            format!("{line}\n")
        })
        .collect();
    let script = sandbox
        .tree
        .make_dir(&format!("script-{profile}"))
        .join("commands");
    std::fs::write(&script, commands).expect("write the commands");
    let argv = [
        bins::window_client_path(),
        PathBuf::from("once"),
        log.path().to_path_buf(),
        script,
    ];
    let argv: Vec<&str> = argv
        .iter()
        .map(|element| element.to_str().expect("a UTF-8 path"))
        .collect();
    sandbox.write_probe_profile(profile, &argv, common::LAUNCH_PROMPT_TABLE);
    (log, second)
}

#[tokio::test]
async fn a_task_window_and_a_handoff_window_read_their_attachment_as_their_first_request() {
    let sandbox = Sandbox::new("attachment-first-request");
    let mut log = ClientLog::new(&sandbox, "owner");
    let owner_command = bins::window_client_command(log.path());
    let owner_command: Vec<&str> = owner_command.iter().map(String::as_str).collect();
    sandbox.write_probe_profile("owner", &owner_command, "");
    let playbook = sandbox
        .tree
        .make_dir("attachment-playbook")
        .join("playbook.toml");
    std::fs::write(
        &playbook,
        "[approval]\nauto_approve = [\"open_window\", \"send_handoff\"]\n\
         [plans]\nrequire_approval = false\n",
    )
    .expect("write the playbook");
    let playbook = playbook.to_str().expect("a UTF-8 path");
    let mut daemon = sandbox.start_from(&[("YAGURA_PLAYBOOK", playbook)]).await;
    let owner = daemon.open_profile_window(&sandbox, "owner").await;
    let conn = log.new_conn();

    // The owner's own connection, from inside its window.
    macro_rules! owner_asks {
        ($message:expr) => {{
            let command = log.exchange(&conn, &$message, ClientRead::One);
            daemon.type_command(&owner, &command).await;
            command
        }};
    }
    let identify = owner_asks!(ClientMessage::Identify {
        window_id: "$YAGURA_WINDOW_ID".to_owned(),
        token: "$YAGURA_STATUS_TOKEN".to_owned(),
        declaration: None,
    });
    log.message(&identify).await;
    let write = owner_asks!(ClientMessage::WriteAttachment {
        text: "read me first".to_owned(),
        append_to: None,
    });
    let attachment_id = match log.message(&write).await {
        DaemonMessage::AttachmentWritten { attachment_id, .. } => attachment_id,
        other => panic!("expected attachment_written, got {other:?}"),
    };
    let (mut task_log, task_read) = write_reader_profile(&sandbox, "task-reader", &attachment_id);
    let (mut handoff_log, handoff_read) =
        write_reader_profile(&sandbox, "handoff-reader", &attachment_id);

    let create = owner_asks!(ClientMessage::CreatePlan {
        title: "plan".to_owned(),
        tasks: vec![PlanTaskSpec {
            task_id: "t1".to_owned(),
            title: "t1".to_owned(),
            role: None,
            profile: Some("task-reader".to_owned()),
            model: None,
            effort: None,
            depends_on: Vec::new(),
            writes: Vec::new(),
            instruction: None,
            instruction_attachment_id: Some(attachment_id.clone()),
        }],
        ticket_ref: None,
    });
    let plan_id = match log.message(&create).await {
        DaemonMessage::PlanDetail { plan } => plan.plan_id,
        other => panic!("expected plan_detail, got {other:?}"),
    };
    let open = owner_asks!(ClientMessage::OpenTaskWindow {
        plan_id,
        task_id: "t1".to_owned(),
        name: None,
    });
    let opened = log.message(&open).await;
    assert!(
        matches!(opened, DaemonMessage::TaskWindowOpened { .. }),
        "{opened:?} {}",
        sandbox.daemon_log()
    );
    let expect_read = |answer: DaemonMessage| match answer {
        DaemonMessage::AttachmentRead { text, .. } => assert_eq!(text, "read me first"),
        other => panic!(
            "expected attachment_read, got {other:?}; daemon log:\n{}",
            sandbox.daemon_log()
        ),
    };
    expect_read(task_log.message(&task_read).await);

    owner_asks!(ClientMessage::SendHandoff {
        window_id: None,
        profile: Some("handoff-reader".to_owned()),
        cwd: None,
        name: None,
        model: None,
        effort: None,
        reference: "src/lib.rs".to_owned(),
        note: "see the attachment".to_owned(),
        attachment_id: Some(attachment_id),
    });
    expect_read(handoff_log.message(&handoff_read).await);
}
