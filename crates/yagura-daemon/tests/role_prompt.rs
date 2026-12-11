#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! A role's prompt over IPC: how `roles/<name>.md`, beside `roles.toml`, is
//! read into the three states the daemon answers with (absent, present,
//! unreadable and why), who may read and write it, which window a nameless
//! `get_role` answers for, and that a refusal or an unreadable state never
//! carries any of the prompt's content.
//!
//! The states are compared as the JSON the wire carries, so the reason
//! spellings are the wire's own.

use crate::common;
use crate::common::bins::{self, ready_child_profile_source};
use crate::common::open_request::OpenRequest;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::inbox::{INTRO, context_of, full_lead, unresolved_lead, with_intro};

use common::{
    Harness, approver_base_config, expect_error, identify, policy, read_response,
    register_approver, send, unique_temp_dir, write_profile,
};
use serde_json::{Value, json};
use yagura_daemon::DaemonConfig;
use yagura_daemon::plan_permit::LockTable;
use yagura_daemon::window::{OpenWindowRequest, TaskOrigin, WindowProvenance};
use yagura_protocol::{
    ClientMessage, DaemonMessage, PlanInfo, PlanTaskSpec, PromptCarry, RoleEntry,
};
use yagura_test_support::ipc::Connection;

const PROFILE: &str = "role-profile";

/// Content that must never come back in an answer or an error.
const SECRET: &str = "SECRET-BODY";

pub(crate) struct Fixture {
    pub(crate) harness: Harness,
    _locks: Arc<LockTable>,
    pub(crate) dir: PathBuf,
}

impl Fixture {
    pub(crate) fn roles_path(&self) -> PathBuf {
        self.dir.join("roles.toml")
    }

    /// Where the prompt of `name` lives: `roles/<name>.md` beside `roles.toml`.
    pub(crate) fn prompt_path(&self, name: &str) -> PathBuf {
        self.dir.join("roles").join(format!("{name}.md"))
    }

    pub(crate) fn write_prompt(&self, name: &str, content: &[u8]) {
        let path = self.prompt_path(name);
        std::fs::create_dir_all(path.parent().expect("a prompt path has a parent"))
            .expect("the roles directory must be creatable");
        std::fs::write(&path, content).expect("a prompt fixture must be writable");
    }
}

fn config(dir: &Path, profiles_dir: PathBuf, roles_path: Option<PathBuf>) -> DaemonConfig {
    let mut config = approver_base_config();
    config.approval_policy = Some(policy(&["open_window"]));
    config.store_db_path_resolved = Some(dir.join("plan.db"));
    config.profiles_dir = Some(profiles_dir);
    config.roles_path = roles_path;
    config.plan_approval_required = false;
    config
}

/// A `roles.toml` with one row per name, all on [`PROFILE`].
pub(crate) fn roles_toml(names: &[&str], default_role: Option<&str>) -> String {
    let mut out = String::from("schema = 1\n");
    if let Some(default_role) = default_role {
        out.push_str(&format!("default_role = \"{default_role}\"\n"));
    }
    for name in names {
        out.push_str(&format!(
            "\n[[role]]\nname = \"{name}\"\nprofile = \"{PROFILE}\"\n"
        ));
    }
    out
}

/// [`PROFILE`]'s source: a window is given a role only by a profile that declares
/// the bridge.
fn role_profile_source() -> String {
    format!(
        "{}{}",
        ready_child_profile_source("Role Profile"),
        bins::DECLARES_MCP_BRIDGE
    )
}

async fn start(tag: &str, roles_toml: &str) -> Fixture {
    start_with(tag, roles_toml, |_| {}).await
}

/// [`start`], with the daemon's configuration changed by `tweak` first.
pub(crate) async fn start_with(
    tag: &str,
    roles_toml: &str,
    tweak: impl FnOnce(&mut DaemonConfig),
) -> Fixture {
    let dir = unique_temp_dir(tag);
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_profile(&profiles_dir, PROFILE, &role_profile_source());
    std::fs::write(dir.join("roles.toml"), roles_toml).expect("write roles.toml");
    let mut config = config(&dir, profiles_dir, Some(dir.join("roles.toml")));
    tweak(&mut config);
    let (harness, locks) = Harness::start_with_ledger(tag, config).await;
    Fixture {
        harness,
        _locks: locks,
        dir,
    }
}

async fn read_ledger_reply(client: &mut Connection) -> DaemonMessage {
    loop {
        let frame = read_response(client).await;
        if !matches!(frame, DaemonMessage::PlanChanged { .. }) {
            return frame;
        }
    }
}

async fn request(client: &mut Connection, message: &ClientMessage) -> DaemonMessage {
    send(client, message).await;
    read_ledger_reply(client).await
}

async fn approver_connection(h: &Harness) -> Connection {
    let mut client = h.connect().await;
    register_approver(&mut client).await;
    client
}

pub(crate) async fn window_connection(h: &Harness) -> Connection {
    let window_id = h.open(bins::echo_child_command(), None).await;
    identified_connection(h, &window_id).await
}

async fn identified_connection(h: &Harness, window_id: &str) -> Connection {
    let mut client = h.connect().await;
    identify(&mut client, window_id).await;
    client
}

async fn get_role(client: &mut Connection, name: Option<&str>) -> DaemonMessage {
    request(
        client,
        &ClientMessage::GetRole {
            name: name.map(str::to_string),
        },
    )
    .await
}

/// A save of `name`'s prompt by a sender that saw no prompt there.
async fn save_role_prompt(
    client: &mut Connection,
    name: &str,
    text: Option<&str>,
) -> DaemonMessage {
    save_role_prompt_seeing(client, name, text, None).await
}

/// A save of `name`'s prompt by a sender that last read `seen` there.
async fn save_role_prompt_seeing(
    client: &mut Connection,
    name: &str,
    text: Option<&str>,
    seen: Option<&str>,
) -> DaemonMessage {
    request(
        client,
        &ClientMessage::SaveRolePrompt {
            name: name.to_string(),
            text: text.map(str::to_string),
            seen_text: seen.map(str::to_string),
        },
    )
    .await
}

/// The row, the prompt state and the moved-aside flag of a `role_detail`
/// answer; the row and the state as the wire carries them.
fn expect_detail_and_aside(msg: DaemonMessage) -> (Value, Value, bool) {
    match msg {
        DaemonMessage::RoleDetail {
            role,
            prompt,
            moved_aside,
        } => (
            serde_json::to_value(role).expect("a role row must serialize"),
            serde_json::to_value(prompt).expect("a prompt state must serialize"),
            moved_aside,
        ),
        other => panic!("expected role_detail, got {other:?}"),
    }
}

/// The row and the prompt state of a `role_detail` answer, as the wire
/// carries them.
fn expect_detail(msg: DaemonMessage) -> (Value, Value) {
    let (row, prompt, _) = expect_detail_and_aside(msg);
    (row, prompt)
}

/// The answer's rows, each as the wire carries it.
fn expect_rows(msg: DaemonMessage) -> Vec<Value> {
    match msg {
        DaemonMessage::RoleList { roles, .. } => roles
            .into_iter()
            .map(|row| serde_json::to_value(row).expect("a role row must serialize"))
            .collect(),
        other => panic!("expected role_list, got {other:?}"),
    }
}

fn row_json(name: &str, prompt: Value) -> Value {
    json!({
        "name": name,
        "profile": PROFILE,
        "model": null,
        "effort": null,
        "prompt": prompt,
    })
}

pub(crate) fn plan_task(task_id: &str, role: Option<&str>, profile: Option<&str>) -> PlanTaskSpec {
    PlanTaskSpec {
        task_id: task_id.to_string(),
        title: "do the thing".to_string(),
        role: role.map(str::to_string),
        profile: profile.map(str::to_string),
        model: None,
        effort: None,
        depends_on: Vec::new(),
        writes: vec![format!("{task_id}.txt")],
        instruction: None,
        instruction_attachment_id: None,
    }
}

pub(crate) async fn create_plan(owner: &mut Connection, tasks: Vec<PlanTaskSpec>) -> PlanInfo {
    match request(
        owner,
        &ClientMessage::CreatePlan {
            title: "plan".to_string(),
            tasks,
            ticket_ref: None,
        },
    )
    .await
    {
        DaemonMessage::PlanDetail { plan } => plan,
        other => panic!("expected plan_detail, got {other:?}"),
    }
}

/// Opens `task_id` of `plan` as a window and returns a connection identified
/// as that window.
async fn open_task_window(
    h: &Harness,
    owner: &mut Connection,
    plan: &PlanInfo,
    task_id: &str,
) -> Connection {
    let window_id = open_task_window_id(owner, plan, task_id).await;
    identified_connection(h, &window_id).await
}

/// Opens `task_id` of `plan` as a window and returns its id.
pub(crate) async fn open_task_window_id(
    owner: &mut Connection,
    plan: &PlanInfo,
    task_id: &str,
) -> String {
    let reply = request(
        owner,
        &ClientMessage::OpenTaskWindow {
            plan_id: plan.plan_id.clone(),
            task_id: task_id.to_string(),
            name: None,
        },
    )
    .await;
    let DaemonMessage::TaskWindowOpened { window_id, .. } = reply else {
        panic!("expected task_window_opened, got {reply:?}");
    };
    window_id
}

// --- the three states and why a file is unreadable -----------------------

/// How one prompt file is laid out, and what the daemon must say of it.
struct Case {
    name: &'static str,
    layout: Layout,
    /// The `prompt` of `role_detail`.
    detail: Value,
    /// The `prompt` of a role-list row.
    summary: Value,
}

enum Layout {
    NoFile,
    File(Vec<u8>),
    /// A directory where the file should be.
    Directory,
    /// The file lives where no row reads it: under `roles/<sub>/`.
    Under(&'static str, Vec<u8>),
}

const BOM: &str = "\u{FEFF}";

fn present(text: &str) -> (Value, Value) {
    (
        json!({ "state": "present", "text": text }),
        json!({ "state": "present", "bytes": text.len() }),
    )
}

fn unreadable(reason: &str) -> (Value, Value) {
    let state = json!({ "state": "unreadable", "reason": reason });
    (state.clone(), state)
}

fn case(name: &'static str, layout: Layout, states: (Value, Value)) -> Case {
    Case {
        name,
        layout,
        detail: states.0,
        summary: states.1,
    }
}

fn cases() -> Vec<Case> {
    let absent = || (json!({ "state": "absent" }), json!({ "state": "absent" }));
    let at_limit = "a".repeat(16 * 1024);
    let crlf_that_fits = "a\r\n".repeat(6000);
    let secret_then_big = format!("{SECRET}{}", "a".repeat(70_000));
    let secret_then_bidi = format!("{SECRET}\u{202E}rest");
    let mut secret_not_utf8 = SECRET.as_bytes().to_vec();
    secret_not_utf8.extend_from_slice(&[0xff, 0xfe, 0x41]);
    vec![
        case("absent", Layout::NoFile, absent()),
        case(
            "plain",
            Layout::File(b"Run the gates.\nReport the numbers.\n".to_vec()),
            present("Run the gates.\nReport the numbers.\n"),
        ),
        case(
            "bom-crlf",
            Layout::File(format!("{BOM}a\r\nb\rc").into_bytes()),
            present("a\nb\nc"),
        ),
        case(
            "multibyte",
            Layout::File("日本語の指示".as_bytes().to_vec()),
            present("日本語の指示"),
        ),
        case(
            "at-limit",
            Layout::File(at_limit.clone().into_bytes()),
            present(&at_limit),
        ),
        // 18,000 bytes on disk, 12,000 once the line ends are LF: the limit
        // is measured on the normalized text.
        case(
            "crlf-fits",
            Layout::File(crlf_that_fits.into_bytes()),
            present(&"a\n".repeat(6000)),
        ),
        case(
            "over-limit",
            Layout::File("a".repeat(16 * 1024 + 1).into_bytes()),
            unreadable("too_large"),
        ),
        case(
            "over-raw",
            Layout::File(secret_then_big.into_bytes()),
            unreadable("too_large"),
        ),
        case(
            "not-utf8",
            Layout::File(secret_not_utf8),
            unreadable("not_utf8"),
        ),
        case("empty-file", Layout::File(Vec::new()), unreadable("empty")),
        case(
            "bom-only",
            Layout::File(BOM.as_bytes().to_vec()),
            unreadable("empty"),
        ),
        case(
            "forbidden",
            Layout::File(secret_then_bidi.into_bytes()),
            unreadable("forbidden_char"),
        ),
        case("dir", Layout::Directory, unreadable("io")),
        case(
            "removed-dir",
            Layout::Under("removed", b"not this row's prompt".to_vec()),
            absent(),
        ),
        case(
            "nested",
            Layout::Under("sub", b"not this row's prompt".to_vec()),
            absent(),
        ),
    ]
}

/// Starts a daemon whose `roles.toml` has one row per case, with each case's
/// file laid out.
async fn start_with_cases(tag: &str, cases: &[Case]) -> Fixture {
    let names: Vec<&str> = cases.iter().map(|case| case.name).collect();
    let f = start(tag, &roles_toml(&names, None)).await;
    for case in cases {
        match &case.layout {
            Layout::NoFile => {}
            Layout::File(bytes) => f.write_prompt(case.name, bytes),
            Layout::Directory => {
                std::fs::create_dir_all(f.prompt_path(case.name))
                    .expect("a directory in place of the prompt file");
            }
            Layout::Under(sub, bytes) => {
                let path = f
                    .dir
                    .join("roles")
                    .join(sub)
                    .join(format!("{}.md", case.name));
                std::fs::create_dir_all(path.parent().expect("a parent"))
                    .expect("the sub directory must be creatable");
                std::fs::write(path, bytes).expect("a prompt fixture must be writable");
            }
        }
    }
    f
}

#[tokio::test]
async fn get_role_reads_a_prompt_file_as_absent_present_or_unreadable_with_its_reason() {
    let cases = cases();
    let f = start_with_cases("role-prompt-states", &cases).await;
    let mut approver = approver_connection(&f.harness).await;

    for case in &cases {
        let reply = get_role(&mut approver, Some(case.name)).await;
        let leaked = format!("{reply:?}").contains(SECRET);
        let (role, prompt) = expect_detail(reply);
        assert_eq!(role["name"], json!(case.name), "case {}", case.name);
        assert_eq!(role["profile"], json!(PROFILE), "case {}", case.name);
        assert_eq!(prompt, case.detail, "case {}", case.name);
        if case.detail["state"] == json!("unreadable") {
            assert!(
                !leaked,
                "case {}: an unreadable state must carry none of the file's content",
                case.name
            );
        }
    }
}

#[tokio::test]
async fn get_role_reads_the_file_again_each_time() {
    let f = start("role-prompt-reread", &roles_toml(&["tester"], None)).await;
    let mut approver = approver_connection(&f.harness).await;

    f.write_prompt("tester", b"first");
    let (_, prompt) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(prompt, json!({ "state": "present", "text": "first" }));

    f.write_prompt("tester", b"second");
    let (_, prompt) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(prompt, json!({ "state": "present", "text": "second" }));

    std::fs::remove_file(f.prompt_path("tester")).expect("remove the prompt file");
    let (_, prompt) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(prompt, json!({ "state": "absent" }));
}

#[tokio::test]
async fn list_roles_and_save_roles_answer_each_row_with_its_prompt_state_and_no_body() {
    let cases = cases();
    let f = start_with_cases("role-prompt-summaries", &cases).await;
    let mut approver = approver_connection(&f.harness).await;
    let expected: Vec<Value> = cases
        .iter()
        .map(|case| row_json(case.name, case.summary.clone()))
        .collect();

    let listed = request(&mut approver, &ClientMessage::ListRoles).await;
    assert!(
        !format!("{listed:?}").contains(SECRET),
        "a row's prompt state must carry none of the file's content"
    );
    assert_eq!(expect_rows(listed), expected, "list_roles");

    let mut window = window_connection(&f.harness).await;
    assert_eq!(
        expect_rows(request(&mut window, &ClientMessage::ListRoles).await),
        expected,
        "a window reads the same rows"
    );

    let table: Vec<RoleEntry> = cases
        .iter()
        .map(|case| RoleEntry {
            name: case.name.to_string(),
            profile: PROFILE.to_string(),
            model: None,
            effort: None,
        })
        .collect();
    let saved = request(
        &mut approver,
        &ClientMessage::SaveRoles {
            roles: table,
            default_role: None,
            carry_prompts: Vec::new(),
        },
    )
    .await;
    assert_eq!(
        expect_rows(saved),
        expected,
        "save_roles answers with the state read after the write"
    );
}

// --- who may read, and which names are rows -------------------------------

#[tokio::test]
async fn a_named_get_role_is_open_to_a_window_and_an_approver_but_not_to_an_unidentified_caller() {
    let f = start("role-prompt-named-auth", &roles_toml(&["tester"], None)).await;
    f.write_prompt("tester", b"Run the gates.");
    let expected_prompt = json!({ "state": "present", "text": "Run the gates." });

    let mut window = window_connection(&f.harness).await;
    let (role, prompt) = expect_detail(get_role(&mut window, Some("tester")).await);
    assert_eq!(role["name"], json!("tester"));
    assert_eq!(prompt, expected_prompt);

    let mut approver = approver_connection(&f.harness).await;
    let (_, prompt) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(prompt, expected_prompt);

    let mut external = f.harness.connect().await;
    let message = expect_error(get_role(&mut external, Some("tester")).await, "auth_failed");
    assert!(
        !message.contains("Run the gates"),
        "a refusal must not carry the prompt: {message}"
    );
}

#[tokio::test]
async fn get_role_refuses_a_name_that_is_not_a_row_or_not_a_valid_role_name() {
    let f = start("role-prompt-names", &roles_toml(&["tester"], None)).await;
    // A file with no row is never read, and neither is one in a sub directory.
    f.write_prompt("ghost", SECRET.as_bytes());
    let mut approver = approver_connection(&f.harness).await;

    for name in ["ghost", "nobody", "con", "nul", "Bad Name", "../tester", ""] {
        let reply = get_role(&mut approver, Some(name)).await;
        let message = expect_error(reply, "invalid_argument");
        assert!(
            !message.contains(SECRET),
            "name {name:?}: a refusal must not carry a file's content: {message}"
        );
    }
}

#[tokio::test]
async fn get_role_without_a_name_is_for_a_window_that_has_a_role_not_an_approver() {
    let f = start(
        "role-prompt-nameless-approver",
        &roles_toml(&["tester"], None),
    )
    .await;
    let mut approver = approver_connection(&f.harness).await;
    expect_error(get_role(&mut approver, None).await, "invalid_argument");

    let mut plain_window = window_connection(&f.harness).await;
    expect_error(get_role(&mut plain_window, None).await, "invalid_argument");
}

#[tokio::test]
async fn get_role_with_an_unreadable_roles_file_is_invalid_state_and_never_leaks_its_content() {
    let f = start("role-prompt-bad-table", &roles_toml(&["tester"], None)).await;
    std::fs::write(
        f.roles_path(),
        format!("not-a-valid-roles-document-\u{7}-{SECRET}"),
    )
    .expect("write a malformed roles file");
    let mut approver = approver_connection(&f.harness).await;

    let message = expect_error(
        get_role(&mut approver, Some("tester")).await,
        "invalid_state",
    );
    assert!(
        !message.contains(SECRET) && !message.contains("not-a-valid-roles-document"),
        "the refusal must not carry the file's content: {message}"
    );
}

// --- a window's own role --------------------------------------------------

#[tokio::test]
async fn a_task_window_gets_its_tasks_role_else_the_default_row_and_reads_the_file_afresh() {
    let f = start(
        "role-prompt-task-window",
        &roles_toml(&["impl", "review"], Some("impl")),
    )
    .await;
    f.write_prompt("impl", b"impl prompt");
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![
            plan_task("t-review", Some("review"), None),
            plan_task("t-none", None, None),
            plan_task("t-unknown", Some("docs"), None),
        ],
    )
    .await;

    let mut windows = Vec::new();
    for (task, role, text) in [
        ("t-review", "review", "review prompt"),
        ("t-none", "impl", "impl prompt"),
        ("t-unknown", "impl", "impl prompt"),
    ] {
        let mut window = open_task_window(h, &mut owner, &plan, task).await;
        let (row, prompt) = expect_detail(get_role(&mut window, None).await);
        assert_eq!(row["name"], json!(role), "task {task}");
        assert_eq!(
            prompt,
            json!({ "state": "present", "text": text }),
            "task {task}"
        );
        windows.push(window);
    }

    // The next read sees an edited file.
    f.write_prompt("review", b"review prompt, edited");
    let (_, prompt) = expect_detail(get_role(&mut windows[0], None).await);
    assert_eq!(
        prompt,
        json!({ "state": "present", "text": "review prompt, edited" })
    );
}

#[tokio::test]
async fn a_task_window_whose_task_names_no_row_and_has_no_default_has_no_role() {
    let f = start("role-prompt-no-role", &roles_toml(&["review"], None)).await;
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![
            plan_task("t-none", None, Some(PROFILE)),
            plan_task("t-unknown", Some("docs"), Some(PROFILE)),
        ],
    )
    .await;

    for task in ["t-none", "t-unknown"] {
        let mut window = open_task_window(h, &mut owner, &plan, task).await;
        expect_error(get_role(&mut window, None).await, "invalid_argument");
    }
}

#[tokio::test]
async fn a_task_window_loses_its_role_once_its_task_is_no_longer_bound_to_it() {
    let f = start("role-prompt-unbound", &roles_toml(&["review"], None)).await;
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![
            plan_task("t-review", Some("review"), None),
            plan_task("t-other", Some("review"), None),
        ],
    )
    .await;
    let mut window = open_task_window(h, &mut owner, &plan, "t-review").await;
    let (row, _) = expect_detail(get_role(&mut window, None).await);
    assert_eq!(row["name"], json!("review"), "bound while its task is");

    let reply = request(
        &mut owner,
        &ClientMessage::UpdatePlan {
            plan_id: plan.plan_id.clone(),
            title: None,
            tasks: vec![plan_task("t-other", Some("review"), None)],
        },
    )
    .await;
    assert!(
        matches!(reply, DaemonMessage::PlanDetail { .. }),
        "precondition: the owner dropped the task, got {reply:?}"
    );

    expect_error(get_role(&mut window, None).await, "invalid_argument");
}

#[tokio::test]
// Takes the plan table away with raw SQL, which only tests may do.
#[allow(clippy::disallowed_methods)]
async fn a_failing_plan_store_is_internal_for_a_nameless_get_role_and_not_a_missing_role() {
    let f = start("role-prompt-store-fails", &roles_toml(&["review"], None)).await;
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![plan_task("t-review", Some("review"), None)],
    )
    .await;
    let mut window = open_task_window(h, &mut owner, &plan, "t-review").await;
    let (row, _) = expect_detail(get_role(&mut window, None).await);
    assert_eq!(row["name"], json!("review"), "precondition: the role reads");

    // Take the task table away behind the running daemon so reading the plan fails.
    rusqlite::Connection::open(f.dir.join("plan.db"))
        .expect("open a second connection to the plan store")
        .execute_batch("ALTER TABLE plan_task RENAME TO plan_task_induced_gone;")
        .expect("rename the task table away");

    expect_error(get_role(&mut window, None).await, "internal");

    // Reading a role by name never consults the plan store.
    let mut approver = approver_connection(h).await;
    let (_, prompt) = expect_detail(get_role(&mut approver, Some("review")).await);
    assert_eq!(
        prompt,
        json!({ "state": "present", "text": "review prompt" })
    );
}

#[tokio::test]
async fn a_daemon_without_a_plan_store_has_no_role_for_a_task_window_and_that_is_not_a_failure() {
    let dir = unique_temp_dir("role-prompt-no-store");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    std::fs::write(
        dir.join("roles.toml"),
        roles_toml(&["review"], Some("review")),
    )
    .expect("write roles.toml");
    let mut config = config(&dir, profiles_dir, Some(dir.join("roles.toml")));
    config.store_db_path_resolved = None;
    let harness = Harness::start("role-prompt-no-store", config).await;

    let opened = harness
        .registry
        .open_with_extra_env(
            OpenWindowRequest {
                command: bins::echo_child_command(),
                cwd: None,
                name: None,
                vendor: None,
                detection: None,
                on_name_taken: Default::default(),
            },
            Vec::new(),
            Vec::new(),
            WindowProvenance {
                task_origin: Some(TaskOrigin {
                    plan_id: "p-gone".to_string(),
                    task_id: "t1".to_string(),
                }),
                ..Default::default()
            },
        )
        .await
        .expect("a window with a task origin must open");
    let mut window = identified_connection(&harness, &opened.window_id).await;

    expect_error(get_role(&mut window, None).await, "invalid_argument");
}

/// Opens a window that is given `role`, and returns a connection identified
/// as it.
async fn open_with_role(h: &Harness, role: &str) -> Connection {
    let window_id = open_with_role_id(h, role).await;
    identified_connection(h, &window_id).await
}

/// Opens a window that is given `role` and returns its id.
pub(crate) async fn open_with_role_id(h: &Harness, role: &str) -> String {
    let mut opener = window_connection(h).await;
    send(
        &mut opener,
        &OpenRequest {
            role: Some(role.to_string()),
            ..OpenRequest::default()
        }
        .message(),
    )
    .await;
    let DaemonMessage::WindowOpened { window_id, .. } = read_response(&mut opener).await else {
        panic!("a window must open for the role {role:?}");
    };
    window_id
}

#[tokio::test]
async fn a_window_opened_with_a_role_gets_it_and_loses_it_with_its_row_without_falling_to_the_default()
 {
    let f = start(
        "role-prompt-chosen",
        &roles_toml(&["impl", "review"], Some("impl")),
    )
    .await;
    f.write_prompt("impl", b"impl prompt");
    f.write_prompt("review", b"review prompt");
    let mut window = open_with_role(&f.harness, "review").await;

    let (row, prompt) = expect_detail(get_role(&mut window, None).await);
    assert_eq!(
        row["name"],
        json!("review"),
        "the chosen role, not the default"
    );
    assert_eq!(
        prompt,
        json!({ "state": "present", "text": "review prompt" })
    );

    std::fs::write(f.roles_path(), roles_toml(&["impl"], Some("impl")))
        .expect("rewrite roles.toml without the chosen row");
    expect_error(get_role(&mut window, None).await, "invalid_argument");
}

#[tokio::test]
async fn a_window_opened_with_a_role_has_it_without_a_plan_store() {
    let dir = unique_temp_dir("role-prompt-chosen-no-store");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    write_profile(&profiles_dir, PROFILE, &role_profile_source());
    std::fs::write(dir.join("roles.toml"), roles_toml(&["review"], None))
        .expect("write roles.toml");
    let mut config = config(&dir, profiles_dir, Some(dir.join("roles.toml")));
    config.store_db_path_resolved = None;
    let harness = Harness::start("role-prompt-chosen-no-store", config).await;
    let mut window = open_with_role(&harness, "review").await;

    let (row, _) = expect_detail(get_role(&mut window, None).await);
    assert_eq!(row["name"], json!("review"));
}

// --- save_role_prompt ----------------------------------------------------

#[tokio::test]
async fn save_role_prompt_is_for_an_approver_only_and_writes_nothing_otherwise() {
    let f = start("role-prompt-save-auth", &roles_toml(&["tester"], None)).await;
    let mut window = window_connection(&f.harness).await;
    let mut external = f.harness.connect().await;

    for client in [&mut window, &mut external] {
        let message = expect_error(
            save_role_prompt(client, "tester", Some(SECRET)).await,
            "auth_failed",
        );
        assert!(!message.contains(SECRET), "{message}");
    }
    assert!(
        !f.prompt_path("tester").exists(),
        "a refused request must write no file"
    );
}

#[tokio::test]
async fn save_role_prompt_is_unsupported_when_no_roles_file_is_resolved() {
    let dir = unique_temp_dir("role-prompt-save-no-path");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    let (harness, _locks) =
        Harness::start_with_ledger("role-prompt-save-no-path", config(&dir, profiles_dir, None))
            .await;
    let mut approver = approver_connection(&harness).await;

    expect_error(
        save_role_prompt(&mut approver, "tester", Some("text")).await,
        "unsupported",
    );
}

#[tokio::test]
async fn save_role_prompt_writes_the_normalized_text_where_get_role_reads_it_and_none_deletes_it() {
    let f = start("role-prompt-save-write", &roles_toml(&["tester"], None)).await;
    let mut approver = approver_connection(&f.harness).await;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&f.dir, std::fs::Permissions::from_mode(0o755))
            .expect("loosen the roles.toml directory");
    }

    let reply = save_role_prompt(
        &mut approver,
        "tester",
        Some("\u{FEFF}line one\r\nline two\rline three"),
    )
    .await;
    let (row, prompt) = expect_detail(reply);
    assert_eq!(row["name"], json!("tester"));
    assert_eq!(
        prompt,
        json!({ "state": "present", "text": "line one\nline two\nline three" }),
        "the answer is the state after the save"
    );
    assert_eq!(
        std::fs::read(f.prompt_path("tester")).expect("the prompt file must exist"),
        b"line one\nline two\nline three",
        "the file holds the normalized text, in roles/<name>.md beside roles.toml"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for place in [f.dir.clone(), f.dir.join("roles")] {
            let mode = std::fs::metadata(&place)
                .expect("place")
                .permissions()
                .mode();
            assert_eq!(
                mode & 0o777,
                0o700,
                "{} is owner-only after a prompt is written",
                place.display()
            );
        }
    }
    let (_, read_back) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(read_back, prompt);

    // The sender saw what is there, so the file is replaced or deleted in its
    // place and nothing goes to removed/.
    let exactly_the_limit = "a".repeat(16 * 1024);
    let (_, prompt, moved_aside) = expect_detail_and_aside(
        save_role_prompt_seeing(
            &mut approver,
            "tester",
            Some(&exactly_the_limit),
            Some(
                "line one
line two
line three",
            ),
        )
        .await,
    );
    assert_eq!(prompt["state"], json!("present"), "16 KiB is allowed");
    assert!(!moved_aside, "a replaced text the sender saw is not moved");
    assert!(removed_names(&f).is_empty(), "nothing went to removed/");

    let (_, prompt, moved_aside) = expect_detail_and_aside(
        save_role_prompt_seeing(&mut approver, "tester", None, Some(&exactly_the_limit)).await,
    );
    assert_eq!(prompt, json!({ "state": "absent" }));
    assert!(!moved_aside, "a deleted text the sender saw is not moved");
    assert!(
        !f.prompt_path("tester").exists(),
        "None deletes the prompt file"
    );
    assert!(removed_names(&f).is_empty(), "nothing went to removed/");

    let (_, prompt) = expect_detail(save_role_prompt(&mut approver, "tester", None).await);
    assert_eq!(
        prompt,
        json!({ "state": "absent" }),
        "deleting a prompt that is not there is not an error"
    );

    // A file Settings could not read is moved aside, never replaced; a name
    // that only starts like this row's is not this row's.
    std::fs::create_dir_all(removed_dir(&f)).expect("removed dir");
    std::fs::write(
        removed_dir(&f).join("tester-extra-20240101-000000.md"),
        b"another row's file",
    )
    .expect("decoy");
    let unreadable: &[u8] = &[0xFF, 0xFE, b'x'];
    f.write_prompt("tester", unreadable);
    let (_, prompt, moved_aside) = expect_detail_and_aside(
        save_role_prompt(&mut approver, "tester", Some("fresh text")).await,
    );
    assert_eq!(prompt, json!({ "state": "present", "text": "fresh text" }));
    assert!(
        moved_aside,
        "an unreadable file that was set aside is said so"
    );
    let moved = moved_away(&f, "tester");
    assert_eq!(moved.len(), 1, "the unreadable file is in removed/ once");
    assert_eq!(std::fs::read(&moved[0]).expect("moved file"), unreadable);
    assert_eq!(
        std::fs::read(f.prompt_path("tester")).expect("the prompt file must exist"),
        b"fresh text"
    );

    // The sender saw this very text: it is replaced, not set aside.
    let (_, prompt, moved_aside) = expect_detail_and_aside(
        save_role_prompt_seeing(
            &mut approver,
            "tester",
            Some("second text"),
            Some("fresh text"),
        )
        .await,
    );
    assert_eq!(prompt, json!({ "state": "present", "text": "second text" }));
    assert!(!moved_aside, "a text the sender saw is replaced in place");
    assert_eq!(moved_away(&f, "tester").len(), 1, "removed/ did not grow");

    // The sender saw another text than the one there: the one there is kept in
    // removed/ before the new text is written.
    let (_, prompt, moved_aside) = expect_detail_and_aside(
        save_role_prompt_seeing(
            &mut approver,
            "tester",
            Some("third text"),
            Some("an older text"),
        )
        .await,
    );
    assert_eq!(prompt, json!({ "state": "present", "text": "third text" }));
    assert!(moved_aside, "a text the sender did not see is moved aside");
    let moved = moved_away(&f, "tester");
    assert_eq!(moved.len(), 2, "the unseen text is in removed/");
    let kept: Vec<Vec<u8>> = moved
        .iter()
        .map(|path| std::fs::read(path).expect("moved file"))
        .collect();
    assert!(
        kept.contains(&b"second text".to_vec()),
        "the unseen text is kept whole: {kept:?}"
    );

    // A delete by a sender that saw no text never removes one that is there.
    let (_, prompt, moved_aside) =
        expect_detail_and_aside(save_role_prompt(&mut approver, "tester", None).await);
    assert_eq!(prompt, json!({ "state": "absent" }));
    assert!(moved_aside, "the delete moved the unseen text aside");
    assert!(!f.prompt_path("tester").exists(), "the place is empty");
    let kept: Vec<Vec<u8>> = moved_away(&f, "tester")
        .iter()
        .map(|path| std::fs::read(path).expect("moved file"))
        .collect();
    assert_eq!(kept.len(), 3, "the unseen text is in removed/");
    assert!(
        kept.contains(&b"third text".to_vec()),
        "the unseen text is kept whole: {kept:?}"
    );
}

#[tokio::test]
async fn save_role_prompt_refuses_what_fails_validation_and_leaves_the_previous_file() {
    let f = start("role-prompt-save-refuse", &roles_toml(&["tester"], None)).await;
    let mut approver = approver_connection(&f.harness).await;
    expect_detail(save_role_prompt(&mut approver, "tester", Some("first")).await);

    let too_long = format!("{SECRET}{}", "a".repeat(16 * 1024));
    let bidi = format!("{SECRET}\u{202E}");
    let refused: [(&str, &str); 7] = [
        ("tester", ""),
        ("tester", too_long.as_str()),
        ("tester", bidi.as_str()),
        ("con", SECRET),
        ("Bad Name", SECRET),
        ("ghost", SECRET),
        ("../tester", SECRET),
    ];
    for (name, text) in refused {
        let message = expect_error(
            save_role_prompt(&mut approver, name, Some(text)).await,
            "invalid_argument",
        );
        assert!(
            !message.contains(SECRET),
            "name {name:?}: a refusal must not carry the text: {message}"
        );
        if ["tester", "ghost", "../tester"].contains(&name) {
            assert!(
                !message.contains(name),
                "a refusal must not carry the name {name:?}: {message}"
            );
        }
    }
    assert_eq!(
        std::fs::read(f.prompt_path("tester")).expect("the previous file must remain"),
        b"first",
        "a refused save must leave the previous file as it was"
    );
    assert!(
        !f.prompt_path("ghost").exists() && !f.prompt_path("con").exists(),
        "no file for a name that is not a row"
    );

    std::fs::write(f.roles_path(), "not-a-valid-roles-document-\u{7}")
        .expect("write a malformed roles file");
    expect_error(
        save_role_prompt(&mut approver, "tester", Some("second")).await,
        "invalid_state",
    );
    assert_eq!(
        std::fs::read(f.prompt_path("tester")).expect("the previous file must remain"),
        b"first"
    );
}

/// Removes what a test left in the process's working directory, even when the
/// test panics.
struct CwdFiles {
    roles_toml: PathBuf,
    roles_dir: PathBuf,
    roles_dir_existed: bool,
}

impl Drop for CwdFiles {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.roles_toml);
        if !self.roles_dir_existed {
            let _ = std::fs::remove_dir_all(&self.roles_dir);
        }
    }
}

#[tokio::test]
async fn save_role_prompt_works_when_roles_toml_is_given_as_a_bare_relative_path() {
    let dir = unique_temp_dir("role-prompt-relative");
    let unique = dir
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a unique directory name")
        .to_string();
    let bare = PathBuf::from(format!("{unique}.toml"));
    let cwd = std::env::current_dir().expect("the working directory");
    let _cleanup = CwdFiles {
        roles_toml: cwd.join(&bare),
        roles_dir: cwd.join("roles"),
        roles_dir_existed: cwd.join("roles").exists(),
    };
    std::fs::write(cwd.join(&bare), roles_toml(&["tester"], None)).expect("write roles.toml");
    let profiles_dir = dir.join("profiles");
    std::fs::create_dir_all(&profiles_dir).expect("create profiles dir");
    let (harness, _locks) = Harness::start_with_ledger(
        "role-prompt-relative",
        config(&dir, profiles_dir, Some(bare)),
    )
    .await;
    let mut approver = approver_connection(&harness).await;

    let (_, prompt) =
        expect_detail(save_role_prompt(&mut approver, "tester", Some("beside the table")).await);
    assert_eq!(
        prompt,
        json!({ "state": "present", "text": "beside the table" })
    );
    assert_eq!(
        std::fs::read(cwd.join("roles").join("tester.md")).expect("the prompt file must exist"),
        b"beside the table",
        "a relative roles.toml path puts the prompt in roles/ beside it, in the working directory"
    );
    let (_, read_back) = expect_detail(get_role(&mut approver, Some("tester")).await);
    assert_eq!(read_back, prompt);
}

// --- a window's role in the context its CLI starts with --------------------

#[tokio::test]
async fn a_task_window_starts_with_its_tasks_role_else_the_default_row_in_full() {
    let f = start_with(
        "role-prompt-door-task",
        &roles_toml(&["impl", "review"], Some("impl")),
        with_intro,
    )
    .await;
    f.write_prompt("impl", b"impl prompt");
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![
            plan_task("t-review", Some("review"), None),
            plan_task("t-none", None, None),
            plan_task("t-unknown", Some("docs"), None),
        ],
    )
    .await;

    for (task, role, text) in [
        ("t-review", "review", "review prompt"),
        ("t-none", "impl", "impl prompt"),
        ("t-unknown", "impl", "impl prompt"),
    ] {
        let window_id = open_task_window_id(&mut owner, &plan, task).await;
        assert_eq!(
            context_of(h, &window_id).await,
            format!("{}\n{text}\n\n{INTRO}", full_lead(role)),
            "task {task}"
        );
    }
}

#[tokio::test]
async fn a_window_opened_with_a_role_starts_with_it_in_full() {
    let f = start_with(
        "role-prompt-door-chosen",
        &roles_toml(&["impl", "review"], Some("impl")),
        with_intro,
    )
    .await;
    f.write_prompt("impl", b"impl prompt");
    f.write_prompt("review", b"review prompt");
    let window_id = open_with_role_id(&f.harness, "review").await;

    assert_eq!(
        context_of(&f.harness, &window_id).await,
        format!("{}\nreview prompt\n\n{INTRO}", full_lead("review"))
    );
}

#[tokio::test]
async fn the_next_start_up_shows_a_role_the_plan_the_table_or_the_prompt_file_changed() {
    let f = start_with(
        "role-prompt-door-next",
        &roles_toml(&["impl", "review"], Some("impl")),
        with_intro,
    )
    .await;
    f.write_prompt("impl", b"impl prompt");
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![
            plan_task("t-a", Some("review"), None),
            plan_task("t-b", None, None),
        ],
    )
    .await;
    let a = open_task_window_id(&mut owner, &plan, "t-a").await;
    let b = open_task_window_id(&mut owner, &plan, "t-b").await;
    let shows = |role: &str, text: &str| format!("{}\n{text}\n\n{INTRO}", full_lead(role));
    assert_eq!(context_of(h, &a).await, shows("review", "review prompt"));

    f.write_prompt("review", b"review prompt, edited");
    assert_eq!(
        context_of(h, &a).await,
        shows("review", "review prompt, edited")
    );

    std::fs::write(
        f.roles_path(),
        roles_toml(&["impl", "review"], Some("review")),
    )
    .expect("rewrite roles.toml with another default row");
    assert_eq!(
        context_of(h, &b).await,
        shows("review", "review prompt, edited"),
        "a task that names no role follows the default row as it is now"
    );

    let reply = request(
        &mut owner,
        &ClientMessage::UpdatePlan {
            plan_id: plan.plan_id.clone(),
            title: None,
            tasks: vec![
                plan_task("t-a", Some("impl"), None),
                plan_task("t-b", None, None),
            ],
        },
    )
    .await;
    assert!(
        matches!(reply, DaemonMessage::PlanDetail { .. }),
        "precondition: the owner changed the task's role, got {reply:?}"
    );
    assert_eq!(context_of(h, &a).await, shows("impl", "impl prompt"));

    let reply = request(
        &mut owner,
        &ClientMessage::UpdatePlan {
            plan_id: plan.plan_id.clone(),
            title: None,
            tasks: vec![plan_task("t-b", None, None)],
        },
    )
    .await;
    assert!(
        matches!(reply, DaemonMessage::PlanDetail { .. }),
        "precondition: the owner dropped the task, got {reply:?}"
    );
    assert_eq!(
        context_of(h, &a).await,
        INTRO,
        "a window whose task is no longer bound to it has no role"
    );
}

#[tokio::test]
// Takes the plan table away with raw SQL, which only tests may do.
#[allow(clippy::disallowed_methods)]
async fn a_task_window_whose_plan_cannot_be_read_is_told_to_call_get_role_and_still_gets_its_intro()
{
    let f = start_with(
        "role-prompt-door-store-fails",
        &roles_toml(&["review"], None),
        with_intro,
    )
    .await;
    f.write_prompt("review", b"review prompt");
    let h = &f.harness;
    let mut owner = window_connection(h).await;
    let plan = create_plan(
        &mut owner,
        vec![plan_task("t-review", Some("review"), None)],
    )
    .await;
    let window_id = open_task_window_id(&mut owner, &plan, "t-review").await;
    assert_eq!(
        context_of(h, &window_id).await,
        format!("{}\nreview prompt\n\n{INTRO}", full_lead("review")),
        "precondition: the role reads"
    );

    rusqlite::Connection::open(f.dir.join("plan.db"))
        .expect("open a second connection to the plan store")
        .execute_batch("ALTER TABLE plan_task RENAME TO plan_task_induced_gone;")
        .expect("rename the task table away");

    assert_eq!(
        context_of(h, &window_id).await,
        format!("{}\n\n{INTRO}", unresolved_lead())
    );
}

// --- save_roles: which prompt files stay, travel with a rename, or leave ----

fn entry(name: &str) -> RoleEntry {
    RoleEntry {
        name: name.to_string(),
        profile: PROFILE.to_string(),
        model: None,
        effort: None,
    }
}

async fn save_roles(
    client: &mut Connection,
    names: &[&str],
    carry: &[(&str, &str)],
) -> DaemonMessage {
    request(
        client,
        &ClientMessage::SaveRoles {
            roles: names.iter().map(|name| entry(name)).collect(),
            default_role: None,
            carry_prompts: carry
                .iter()
                .map(|(from, to)| PromptCarry {
                    from: from.to_string(),
                    to: to.to_string(),
                })
                .collect(),
        },
    )
    .await
}

fn removed_dir(f: &Fixture) -> PathBuf {
    f.dir.join("roles").join("removed")
}

/// Every entry name directly inside `roles/removed/`, sorted; empty when the
/// directory does not exist.
fn removed_names(f: &Fixture) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(removed_dir(f)) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Whether `entry` is exactly `<name>-<8 digits>-<6 digits>[-<digits>].md`, the
/// shape of a file moved out of `name`'s place into `roles/removed/`.
fn is_moved_away_name(entry: &str, name: &str) -> bool {
    let Some(rest) = entry
        .strip_prefix(name)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_suffix(".md"))
    else {
        return false;
    };
    let digits = |part: &str, len: Option<usize>| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && len.is_none_or(|len| part.len() == len)
    };
    let parts: Vec<&str> = rest.split('-').collect();
    match parts.as_slice() {
        [date, time] => digits(date, Some(8)) && digits(time, Some(6)),
        [date, time, n] => digits(date, Some(8)) && digits(time, Some(6)) && digits(n, None),
        _ => false,
    }
}

/// The entries of `roles/removed/` that were moved out of `name`'s place.
fn moved_away(f: &Fixture, name: &str) -> Vec<PathBuf> {
    removed_names(f)
        .into_iter()
        .filter(|n| is_moved_away_name(n, name))
        .map(|n| removed_dir(f).join(n))
        .collect()
}

/// The files that make up the role table: `roles.toml` and everything under
/// `roles/` (prompts, `removed/`, a save's record), by relative path and bytes
/// (a file that is not a regular one stands as a fixed text). Empty
/// directories and permissions are not compared.
fn roles_files(f: &Fixture) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(read) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in read {
            let entry = entry.expect("entry");
            let key = format!("{prefix}/{}", entry.file_name().to_string_lossy());
            if entry.file_type().expect("file type").is_dir() {
                walk(&entry.path(), &key, out);
            } else if std::fs::metadata(entry.path()).is_ok_and(|meta| meta.is_file()) {
                out.insert(key, std::fs::read(entry.path()).expect("read a roles file"));
            } else {
                // Reading a FIFO would wait for a writer.
                out.insert(key, b"<not a regular file>".to_vec());
            }
        }
    }
    let mut files = BTreeMap::new();
    if let Ok(bytes) = std::fs::read(f.roles_path()) {
        files.insert("roles.toml".to_string(), bytes);
    }
    let roles = f.dir.join("roles");
    match std::fs::read(&roles) {
        Ok(bytes) => {
            files.insert("roles".to_string(), bytes);
        }
        Err(_) => walk(&roles, "roles", &mut files),
    }
    files
}

fn row_state(rows: &[Value], name: &str) -> Value {
    rows.iter()
        .find(|row| row["name"] == json!(name))
        .unwrap_or_else(|| panic!("no row {name}"))["prompt"]
        .clone()
}

#[tokio::test]
async fn save_roles_moves_a_renamed_rows_prompt_file_with_it_and_swaps_two_names() {
    let f = start(
        "role-prompt-carry",
        &roles_toml(
            &["alpha", "xray", "yankee", "november", "papa", "keep"],
            None,
        ),
    )
    .await;
    let mut approver = approver_connection(&f.harness).await;
    let forbidden = format!("papa body {SECRET}\u{202E}").into_bytes();
    f.write_prompt("alpha", b"alpha body");
    f.write_prompt("xray", b"x body");
    f.write_prompt("yankee", b"y body");
    f.write_prompt("papa", &forbidden);
    f.write_prompt("keep", b"keep body");

    let saved = save_roles(
        &mut approver,
        &["charlie", "yankee", "xray", "mike", "quebec", "keep"],
        &[
            ("alpha", "charlie"),
            ("xray", "yankee"),
            ("yankee", "xray"),
            ("november", "mike"),
            ("papa", "quebec"),
        ],
    )
    .await;
    let rows = expect_rows(saved);

    let read = |name: &str| std::fs::read(f.prompt_path(name));
    assert_eq!(read("charlie").expect("alpha moved"), b"alpha body");
    assert_eq!(read("yankee").expect("swapped"), b"x body");
    assert_eq!(read("xray").expect("swapped"), b"y body");
    assert_eq!(
        read("quebec").expect("an unreadable file moves too"),
        forbidden
    );
    assert_eq!(read("keep").expect("untouched"), b"keep body");
    for gone in ["alpha", "papa", "november", "mike"] {
        assert!(
            !f.prompt_path(gone).exists(),
            "{gone}: nothing left or made"
        );
    }
    assert_eq!(
        removed_names(&f),
        Vec::<String>::new(),
        "a rename leaves nothing in removed/"
    );

    assert_eq!(
        row_state(&rows, "charlie"),
        json!({ "state": "present", "bytes": 10 })
    );
    assert_eq!(
        row_state(&rows, "yankee"),
        json!({ "state": "present", "bytes": 6 })
    );
    assert_eq!(row_state(&rows, "mike"), json!({ "state": "absent" }));
    assert_eq!(
        row_state(&rows, "quebec"),
        json!({ "state": "unreadable", "reason": "forbidden_char" }),
        "the state travels with the file"
    );
    assert!(!format!("{rows:?}").contains(SECRET));
}

#[tokio::test]
async fn save_roles_moves_every_file_it_takes_out_of_a_place_to_removed_and_never_replaces_one() {
    let f = start(
        "role-prompt-sweep",
        &roles_toml(&["alpha", "delta", "hotel", "keep"], None),
    )
    .await;
    let mut approver = approver_connection(&f.harness).await;
    f.write_prompt("alpha", b"alpha body");
    f.write_prompt("delta", b"delta body");
    f.write_prompt("keep", b"keep body");
    // No old row names bravo and echo (a carry lands on one, the other is a
    // new row); whiskey is named by no table and no carry, so a save never
    // touches it.
    f.write_prompt("bravo", b"orphan bravo");
    f.write_prompt("echo", b"orphan echo");
    f.write_prompt("whiskey", b"w1");
    std::fs::create_dir_all(f.prompt_path("hotel")).expect("a directory in a prompt place");
    std::fs::write(f.prompt_path("hotel").join("inner.txt"), b"inner").expect("inner file");

    // delta and hotel are removed; alpha becomes bravo; echo is new.
    expect_rows(
        save_roles(
            &mut approver,
            &["bravo", "keep", "echo"],
            &[("alpha", "bravo")],
        )
        .await,
    );

    let only = |name: &str| {
        let moved = moved_away(&f, name);
        assert_eq!(moved.len(), 1, "{name}: one file moved to removed/");
        moved[0].clone()
    };
    assert_eq!(
        std::fs::read(f.prompt_path("bravo")).expect("carried"),
        b"alpha body"
    );
    assert_eq!(
        std::fs::read(only("bravo")).expect("the file that was in the way"),
        b"orphan bravo"
    );
    assert_eq!(
        std::fs::read(only("delta")).expect("removed row"),
        b"delta body"
    );
    assert_eq!(
        std::fs::read(only("echo")).expect("new row old file"),
        b"orphan echo"
    );
    assert_eq!(
        std::fs::read(only("hotel").join("inner.txt")).expect("a directory moves whole"),
        b"inner"
    );
    assert_eq!(
        std::fs::read(f.prompt_path("whiskey")).expect("an untouched name stays"),
        b"w1"
    );
    assert!(
        moved_away(&f, "whiskey").is_empty(),
        "whiskey is named by nothing the save touches: it is not moved"
    );
    for gone in ["alpha", "delta", "hotel", "echo"] {
        assert!(!f.prompt_path(gone).exists(), "{gone}: the place is free");
    }
    assert_eq!(
        std::fs::read(f.prompt_path("keep")).expect("kept"),
        b"keep body"
    );
    assert_eq!(removed_names(&f).len(), 4, "nothing else is in removed/");

    // A file put back by hand under the name of the removed row delta, then a
    // save that touches delta again (it is a new row now), sits beside the
    // first one: a move never replaces. Files that belong to rows stay.
    f.write_prompt("delta", b"delta body 2");
    let rows =
        expect_rows(save_roles(&mut approver, &["bravo", "keep", "echo", "delta"], &[]).await);
    let mut delta: Vec<Vec<u8>> = moved_away(&f, "delta")
        .iter()
        .map(|p| std::fs::read(p).expect("moved file"))
        .collect();
    delta.sort();
    assert_eq!(
        delta,
        vec![b"delta body".to_vec(), b"delta body 2".to_vec()]
    );
    assert_eq!(removed_names(&f).len(), 5);
    assert_eq!(
        std::fs::read(f.prompt_path("whiskey")).expect("still there"),
        b"w1"
    );
    assert_eq!(
        std::fs::read(f.prompt_path("bravo")).expect("still there"),
        b"alpha body"
    );
    assert_eq!(
        std::fs::read(f.prompt_path("keep")).expect("still there"),
        b"keep body"
    );

    // A row added under a name that was swept starts with no prompt.
    assert_eq!(row_state(&rows, "delta"), json!({ "state": "absent" }));
    assert_eq!(row_state(&rows, "echo"), json!({ "state": "absent" }));
}

#[tokio::test]
async fn save_roles_refuses_a_bad_carry_or_caller_before_writing_anything() {
    let f = start(
        "role-prompt-carry-refuse",
        &roles_toml(&["alpha", "beta"], None),
    )
    .await;
    let mut approver = approver_connection(&f.harness).await;
    f.write_prompt("alpha", b"alpha body");
    f.write_prompt("beta", b"beta body");

    let snapshot = |f: &Fixture| {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(f.dir.join("roles"))
            .expect("roles dir")
            .map(|e| {
                let e = e.expect("entry");
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap_or_default(),
                )
            })
            .collect();
        files.sort();
        (
            std::fs::read(f.roles_path()).expect("roles.toml"),
            files,
            removed_names(f),
        )
    };
    let before = snapshot(&f);

    type Refusal<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, &'a str)]);
    let refused: [Refusal; 8] = [
        (
            "from breaks the name rule",
            &["alpha", "gamma"],
            &[("Bad Name", "gamma")],
        ),
        (
            "to breaks the name rule",
            &["alpha", "Bad Name"],
            &[("beta", "Bad Name")],
        ),
        ("from equals to", &["alpha", "beta"], &[("alpha", "alpha")]),
        (
            "to is no row of the new table",
            &["alpha", "beta"],
            &[("beta", "gamma")],
        ),
        (
            "to twice",
            &["gamma"],
            &[("alpha", "gamma"), ("beta", "gamma")],
        ),
        (
            "from twice",
            &["gamma", "delta"],
            &[("alpha", "gamma"), ("alpha", "delta")],
        ),
        (
            "from is no row of the old table",
            &["gamma"],
            &[("ghost", "gamma")],
        ),
        (
            "the new table is invalid",
            &["gamma", "gamma"],
            &[("alpha", "gamma")],
        ),
    ];
    for (label, names, carry) in refused {
        let message = expect_error(
            save_roles(&mut approver, names, carry).await,
            "invalid_argument",
        );
        assert!(
            !message.contains("ghost"),
            "{label}: a refusal does not echo the name: {message}"
        );
        assert_eq!(snapshot(&f), before, "{label}: nothing is written");
    }

    let mut window = window_connection(&f.harness).await;
    expect_error(
        save_roles(&mut window, &["gamma", "beta"], &[("alpha", "gamma")]).await,
        "auth_failed",
    );
    assert_eq!(snapshot(&f), before, "a window writes nothing");

    // An old table that cannot be read: a carry cannot be checked, so it is
    // refused; without one the save goes through and moves no file.
    std::fs::write(f.roles_path(), "not-a-valid-roles-document-\u{7}").expect("break roles.toml");
    let broken = snapshot(&f);
    expect_error(
        save_roles(&mut approver, &["gamma"], &[("alpha", "gamma")]).await,
        "invalid_state",
    );
    assert_eq!(snapshot(&f), broken, "a refused carry writes nothing");
    expect_rows(save_roles(&mut approver, &["alpha"], &[]).await);
    assert_eq!(
        std::fs::read(f.prompt_path("alpha")).expect("kept"),
        b"alpha body"
    );
    assert_eq!(
        std::fs::read(f.prompt_path("beta")).expect("not moved"),
        b"beta body"
    );
    assert_eq!(removed_names(&f), Vec::<String>::new());
}

#[tokio::test]
async fn save_roles_that_cannot_move_a_file_changes_nothing_and_goes_through_when_retried() {
    let f = start(
        "role-prompt-sweep-fail",
        &roles_toml(&["alpha", "beta"], None),
    )
    .await;
    let mut approver = approver_connection(&f.harness).await;
    f.write_prompt("alpha", b"alpha body");
    f.write_prompt("beta", b"beta body");
    // A regular file where removed/ must be a directory.
    std::fs::write(removed_dir(&f), b"block").expect("a file in the place of removed/");
    let before = roles_files(&f);

    expect_error(save_roles(&mut approver, &["alpha"], &[]).await, "internal");
    assert_eq!(roles_files(&f), before, "a refused save changes no file");

    let rename_all = ["gamma"];
    let carry = [("alpha", "gamma")];
    expect_error(
        save_roles(&mut approver, &rename_all, &carry).await,
        "internal",
    );
    assert_eq!(roles_files(&f), before, "a refused save changes no file");

    std::fs::remove_file(removed_dir(&f)).expect("remove the obstacle");
    expect_rows(save_roles(&mut approver, &rename_all, &carry).await);
    assert_eq!(
        std::fs::read(f.prompt_path("gamma")).expect("gamma holds alpha's text"),
        b"alpha body"
    );
    assert!(!f.prompt_path("alpha").exists());
    assert!(!f.prompt_path("beta").exists());
    let moved = moved_away(&f, "beta");
    assert_eq!(moved.len(), 1, "beta's file is in removed/ exactly once");
    assert_eq!(std::fs::read(&moved[0]).expect("moved file"), b"beta body");
    assert!(
        !f.dir.join("roles").join(".save-in-progress.json").exists(),
        "no save record is left behind"
    );
}

// --- a save that stopped part-way is finished or undone, never half left ----

const STAMP: &str = "20261206-225110";
const RECORD_KEY: &str = "roles/.save-in-progress.json";

fn leaf(name: &str) -> String {
    format!("{name}-{STAMP}.md")
}

/// A save record in its documented form; `aside` names get their `removed/`
/// name from [`leaf`].
fn record(stage: &str, old: &str, new: &str, aside: &[&str], carry: &[(&str, &str)]) -> Value {
    json!({
        "version": 1,
        "stage": stage,
        "stamp": STAMP,
        "old_roles": old,
        "new_roles": new,
        "aside": aside.iter().map(|n| json!({"name": n, "leaf": leaf(n)})).collect::<Vec<_>>(),
        "carry": carry.iter().map(|(f, t)| json!({"from": f, "to": t})).collect::<Vec<_>>(),
    })
}

enum When {
    /// The record is on disk before the daemon starts; the first request, a
    /// `list_roles`, must settle it.
    Start,
    /// The record appears after start-up; the first request, a `get_role` of
    /// this name, must settle it.
    Reader(&'static str),
    /// The record appears after start-up; the first role-writing request (a
    /// `save_roles` of these names) must settle it.
    Writer(Vec<&'static str>),
}

/// What stands where the record would.
enum RecordForm {
    /// The record's own bytes.
    File,
    /// A FIFO (made only on Unix).
    #[cfg_attr(not(unix), allow(dead_code, reason = "no scene makes a FIFO off Unix"))]
    Fifo,
    /// A folder with a file in it, which is no record a save wrote.
    Folder,
}

struct Recovery {
    scene: &'static str,
    roles: String,
    record: Value,
    when: When,
    /// Files placed under the config root before the settling (relative path, text).
    placed: Vec<(String, String)>,
    /// Files that must be there afterwards (relative path, text); nothing else
    /// under `roles/` besides the record may be.
    expect: Vec<(String, String)>,
    /// Paths that must not exist afterwards.
    never: Vec<&'static str>,
    /// Whether the record must be gone (false where the design leaves a
    /// record that cannot be read unspecified).
    record_gone: bool,
    /// What stands where the record would.
    record_form: RecordForm,
    /// Whether the record cannot be settled and stays: a save of the table is
    /// then refused and a save of a prompt is accepted.
    blocked: bool,
}

fn pairs(files: &[(&str, &str)]) -> Vec<(String, String)> {
    files
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect()
}

fn recovery(
    scene: &'static str,
    roles: &str,
    record: Value,
    placed: &[(&str, &str)],
    expect: &[(&str, &str)],
) -> Recovery {
    Recovery {
        scene,
        roles: roles.to_string(),
        record,
        when: When::Start,
        placed: pairs(placed),
        expect: pairs(expect),
        never: Vec::new(),
        record_gone: true,
        record_form: RecordForm::File,
        blocked: false,
    }
}

fn place(dir: &Path, rel: &str, content: &[u8]) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().expect("a placed path has a parent"))
        .expect("create the parent of a placed file");
    std::fs::write(path, content).expect("place a file");
}

#[cfg(unix)]
#[allow(
    clippy::disallowed_methods,
    reason = "the fixture runs mkfifo once and waits for it to finish"
)]
fn make_fifo(path: &Path) {
    std::fs::create_dir_all(path.parent().expect("a record has a parent")).expect("create roles/");
    let made = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .expect("run mkfifo");
    assert!(made.success(), "mkfifo");
}

#[cfg(not(unix))]
fn make_fifo(_path: &Path) {
    panic!("a FIFO is a Unix file");
}

/// Puts the scene's record (or what stands in its place) under the config root.
fn put_record(dir: &Path, form: &RecordForm, bytes: &[u8]) {
    match form {
        RecordForm::File => place(dir, RECORD_KEY, bytes),
        RecordForm::Fifo => make_fifo(&dir.join(RECORD_KEY)),
        RecordForm::Folder => place(dir, &format!("{RECORD_KEY}/inside"), b"not a record"),
    }
}

/// Runs one scene and returns what did not hold (empty when it all held).
async fn settle(s: &Recovery) -> Vec<String> {
    let mut problems = Vec::new();
    let record_bytes = serde_json::to_vec(&s.record).expect("a record serializes");
    let at_start = matches!(s.when, When::Start);
    // Only a writer rewrites roles.toml.
    let table_rewritten = matches!(s.when, When::Writer(_));
    let placed = s.placed.clone();
    let record_for_start = record_bytes.clone();
    let f = start_with(&format!("role-recover-{}", s.scene), &s.roles, move |c| {
        let dir = c
            .roles_path
            .as_ref()
            .and_then(|p| p.parent())
            .expect("a roles path has a parent")
            .to_path_buf();
        for (rel, text) in &placed {
            place(&dir, rel, text.as_bytes());
        }
        if at_start {
            put_record(&dir, &s.record_form, &record_for_start);
        }
    })
    .await;
    let mut approver = approver_connection(&f.harness).await;
    match &s.when {
        When::Start => {
            // The first answer after the daemon takes requests is the sync point.
            let first = request(&mut approver, &ClientMessage::ListRoles).await;
            if !matches!(first, DaemonMessage::RoleList { .. }) {
                problems.push(format!("list_roles did not answer role_list: {first:?}"));
            }
        }
        When::Reader(name) => {
            put_record(&f.dir, &s.record_form, &record_bytes);
            let first = get_role(&mut approver, Some(name)).await;
            if !matches!(first, DaemonMessage::RoleDetail { .. }) {
                problems.push(format!("get_role did not answer role_detail: {first:?}"));
            }
        }
        When::Writer(names) => {
            put_record(&f.dir, &s.record_form, &record_bytes);
            let answer = save_roles(&mut approver, names, &[]).await;
            if !matches!(answer, DaemonMessage::RoleList { .. }) {
                problems.push(format!("the first writer was refused: {answer:?}"));
            }
        }
    }
    if s.blocked {
        let refused = save_roles(&mut approver, &["alpha"], &[]).await;
        match refused {
            DaemonMessage::Error { code, message, .. }
                if code == "internal"
                    && message.starts_with("an earlier save of the roles is not finished") => {}
            other => problems.push(format!("a save of the table was not refused: {other:?}")),
        }
        let accepted = save_role_prompt(&mut approver, "alpha", Some("written")).await;
        if !matches!(accepted, DaemonMessage::RoleDetail { .. }) {
            problems.push(format!("a save of a prompt was not accepted: {accepted:?}"));
        }
    }
    let mut actual = roles_files(&f);
    if actual.remove(RECORD_KEY).is_some() && s.record_gone {
        problems.push("the record is still there".to_string());
    }
    if table_rewritten {
        actual.remove("roles.toml");
    }
    let mut want: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (rel, text) in &s.expect {
        if rel == "roles.toml" || rel.starts_with("roles/") {
            if !table_rewritten || rel != "roles.toml" {
                want.insert(rel.clone(), text.as_bytes().to_vec());
            }
        } else {
            match std::fs::read(f.dir.join(rel)) {
                Ok(bytes) if bytes == text.as_bytes() => {}
                other => problems.push(format!("{rel} should be unchanged, found {other:?}")),
            }
        }
    }
    let show = |m: &BTreeMap<String, Vec<u8>>| -> BTreeMap<String, String> {
        m.iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    String::from_utf8_lossy(v).chars().take(60).collect(),
                )
            })
            .collect()
    };
    if actual != want {
        problems.push(format!(
            "files differ: want {:?}, found {:?}",
            show(&want),
            show(&actual)
        ));
    }
    for rel in &s.never {
        if f.dir.join(rel).exists() {
            problems.push(format!("{rel} must not exist"));
        }
    }
    problems
        .into_iter()
        .map(|p| format!("[{}] {p}", s.scene))
        .collect()
}

async fn settle_all(scenes: Vec<Recovery>) {
    let mut problems = Vec::new();
    for s in &scenes {
        problems.extend(settle(s).await);
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[tokio::test]
async fn the_first_read_of_the_roles_finishes_or_undoes_a_save_that_stopped_part_way_and_drops_a_record_it_cannot_trust()
 {
    let old = roles_toml(&["alpha"], None);
    let new = roles_toml(&["gamma"], None);
    let same = roles_toml(&["alpha", "beta"], None);
    let rename = |stage: &str| record(stage, &old, &new, &["alpha"], &[("alpha", "gamma")]);
    let swap = |stage: &str| {
        record(
            stage,
            &same,
            &same,
            &["alpha", "beta"],
            &[("alpha", "beta"), ("beta", "alpha")],
        )
    };
    let la = format!("roles/removed/{}", leaf("alpha"));
    let lb = format!("roles/removed/{}", leaf("beta"));
    let a_b = [
        ("roles.toml", same.as_str()),
        ("roles/alpha.md", "a body"),
        ("roles/beta.md", "b body"),
    ];
    let mut scenes = vec![
        // Undone: the table is old, the original file went aside.
        recovery(
            "pending-rename",
            &old,
            rename("pending"),
            &[(&la, "alpha body")],
            &[("roles.toml", &old), ("roles/alpha.md", "alpha body")],
        ),
        // Finished: the table was already written when it stopped, which is
        // past the commit point.
        recovery(
            "pending-after-the-table",
            &new,
            rename("pending"),
            &[(&la, "alpha body")],
            &[("roles.toml", &new), ("roles/gamma.md", "alpha body")],
        ),
        // Past the commit point, but the new name holds a file someone put
        // there: it stays, and the freed file stays in removed/.
        recovery(
            "pending-after-the-table-target-taken",
            &new,
            rename("pending"),
            &[(&la, "alpha body"), ("roles/gamma.md", "put there by hand")],
            &[
                ("roles.toml", &new),
                ("roles/gamma.md", "put there by hand"),
                (&la, "alpha body"),
            ],
        ),
        // Undone, but the original place holds a file someone put there: both
        // files stay and the record is dropped.
        recovery(
            "pending-the-original-place-taken",
            &old,
            rename("pending"),
            &[(&la, "alpha body"), ("roles/alpha.md", "put there by hand")],
            &[
                ("roles.toml", &old),
                ("roles/alpha.md", "put there by hand"),
                (&la, "alpha body"),
            ],
        ),
        // Finished: the carry never started.
        recovery(
            "committed-carry-not-started",
            &new,
            rename("committed"),
            &[(&la, "alpha body")],
            &[("roles.toml", &new), ("roles/gamma.md", "alpha body")],
        ),
        // Finished by the first read, whichever read it is: the daemon is up
        // before the record appears.
        {
            let mut reader = recovery(
                "reader-committed-carry-not-started",
                &new,
                rename("committed"),
                &[(&la, "alpha body")],
                &[("roles.toml", &new), ("roles/gamma.md", "alpha body")],
            );
            reader.when = When::Reader("gamma");
            reader
        },
        // Finished before: only the last record removal failed.
        recovery(
            "committed-carry-all-done",
            &new,
            rename("committed"),
            &[("roles/gamma.md", "alpha body")],
            &[("roles.toml", &new), ("roles/gamma.md", "alpha body")],
        ),
        // A swap of two names in a table whose bytes do not change: every point
        // the first stage can stop at goes back to the original layout.
        recovery(
            "swap-pending-nothing-moved",
            &same,
            swap("pending"),
            &[("roles/alpha.md", "a body"), ("roles/beta.md", "b body")],
            &a_b,
        ),
        recovery(
            "swap-pending-alpha-aside",
            &same,
            swap("pending"),
            &[(&la, "a body"), ("roles/beta.md", "b body")],
            &a_b,
        ),
        recovery(
            "swap-pending-beta-aside",
            &same,
            swap("pending"),
            &[("roles/alpha.md", "a body"), (&lb, "b body")],
            &a_b,
        ),
        recovery(
            "swap-pending-both-aside",
            &same,
            swap("pending"),
            &[(&la, "a body"), (&lb, "b body")],
            &a_b,
        ),
        // The same bytes, but committed: forward, not back.
        recovery(
            "swap-committed-both-aside",
            &same,
            swap("committed"),
            &[(&la, "a body"), (&lb, "b body")],
            &[
                ("roles.toml", &same),
                ("roles/alpha.md", "b body"),
                ("roles/beta.md", "a body"),
            ],
        ),
        recovery(
            "swap-committed-one-carried",
            &same,
            swap("committed"),
            &[("roles/beta.md", "a body"), (&lb, "b body")],
            &[
                ("roles.toml", &same),
                ("roles/alpha.md", "b body"),
                ("roles/beta.md", "a body"),
            ],
        ),
        // Someone wrote roles.toml while the daemon was down: move nothing.
        recovery(
            "table-is-neither-old-nor-new",
            &roles_toml(&["zeta"], None),
            rename("pending"),
            &[(&la, "alpha body")],
            &[
                ("roles.toml", &roles_toml(&["zeta"], None)),
                (&la, "alpha body"),
            ],
        ),
    ];

    // A record whose names break the rules is not used: nothing moves, the
    // table is not rewritten, the record is dropped.
    let bad = |scene: &'static str, rec: Value, placed: &[(&str, &str)]| {
        let mut expect: Vec<(&str, &str)> = vec![("roles.toml", &new)];
        expect.extend_from_slice(placed);
        recovery(scene, &new, rec, placed, &expect)
    };
    let pending_with = |aside: Value, carry: Value| {
        json!({"version": 1, "stage": "pending", "stamp": STAMP, "old_roles": old,
               "new_roles": new, "aside": aside, "carry": carry})
    };
    scenes.push(bad(
        "bad-name-a-device-name",
        pending_with(json!([{"name": "nul", "leaf": leaf("nul")}]), json!([])),
        &[(&format!("roles/removed/{}", leaf("nul")), "x")],
    ));
    scenes.push(bad(
        "bad-name-empty",
        pending_with(
            json!([{"name": "", "leaf": format!("-{STAMP}.md")}]),
            json!([]),
        ),
        &[(&format!("roles/removed/-{STAMP}.md"), "x")],
    ));
    let mut escape = bad(
        "bad-name-leaves-the-directory",
        pending_with(
            json!([{"name": "../escape", "leaf": leaf("escape")}]),
            json!([]),
        ),
        &[(&format!("roles/removed/{}", leaf("escape")), "x")],
    );
    escape.never = vec!["escape.md"];
    scenes.push(escape);
    let mut leaf_out = bad(
        "bad-leaf-leaves-the-directory",
        pending_with(
            json!([{"name": "alpha", "leaf": "../../planted.md"}]),
            json!([]),
        ),
        &[("planted.md", "planted")],
    );
    leaf_out.never = vec!["roles/alpha.md"];
    scenes.push(leaf_out);
    scenes.push(bad(
        "bad-leaf-has-no-stamp",
        pending_with(json!([{"name": "alpha", "leaf": "alpha.md"}]), json!([])),
        &[("roles/removed/alpha.md", "x")],
    ));
    let mut carry_out = bad(
        "bad-carry-target-leaves-the-directory",
        json!({"version": 1, "stage": "committed", "stamp": STAMP, "old_roles": old,
               "new_roles": new, "aside": [{"name": "alpha", "leaf": leaf("alpha")}],
               "carry": [{"from": "alpha", "to": "../escape2"}]}),
        &[(&la, "alpha body")],
    );
    carry_out.never = vec!["escape2.md"];
    scenes.push(carry_out);

    // A record over the size limit is not used; the files stay as they are.
    let mut huge_table = record("pending", &old, &new, &["alpha"], &[("alpha", "gamma")]);
    huge_table["old_roles"] = json!(format!("#{}\n", "x".repeat(1024 * 1024)));
    let oversize = bad("oversize-table", huge_table, &[(&la, "alpha body")]);
    scenes.push(oversize);
    let many: Vec<Value> = (0..3000)
        .map(|i| json!({"name": format!("n{i}"), "leaf": leaf(&format!("n{i}"))}))
        .collect();
    let oversize_names = bad(
        "oversize-names",
        pending_with(Value::Array(many), json!([])),
        &[(&la, "alpha body")],
    );
    scenes.push(oversize_names);

    // Something that is no record stands where the record belongs: the daemon
    // does not delete it, a save of the table is refused until it is cleared,
    // and a save of a prompt does not depend on it.
    let mut folder = recovery(
        "record-is-a-folder",
        &old,
        rename("pending"),
        &[],
        &[
            ("roles.toml", &old),
            (&format!("{RECORD_KEY}/inside"), "not a record"),
            ("roles/alpha.md", "written"),
        ],
    );
    folder.record_form = RecordForm::Folder;
    folder.record_gone = false;
    folder.blocked = true;
    scenes.push(folder);

    settle_all(scenes).await;
}

#[tokio::test]
async fn the_first_role_writing_request_settles_a_save_that_stopped_part_way_before_it_writes() {
    let old = roles_toml(&["alpha"], None);
    let new = roles_toml(&["gamma"], None);
    let la = format!("roles/removed/{}", leaf("alpha"));
    let rename = |stage: &str| record(stage, &old, &new, &["alpha"], &[("alpha", "gamma")]);
    let writer = |scene: &'static str,
                  roles: &str,
                  rec: Value,
                  placed: &[(&str, &str)],
                  expect: &[(&str, &str)],
                  name: &'static str| {
        let mut r = recovery(scene, roles, rec, placed, expect);
        r.when = When::Writer(vec![name]);
        r
    };
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut scenes = vec![
        // Only the record was left: a save of the same table is not an error and
        // moves nothing.
        writer(
            "writer-committed-carry-all-done",
            &new,
            rename("committed"),
            &[("roles/gamma.md", "alpha body")],
            &[("roles/gamma.md", "alpha body")],
            "gamma",
        ),
        writer(
            "writer-committed-carry-not-started",
            &new,
            rename("committed"),
            &[(&la, "alpha body")],
            &[("roles/gamma.md", "alpha body")],
            "gamma",
        ),
        writer(
            "writer-pending",
            &old,
            rename("pending"),
            &[(&la, "alpha body")],
            &[("roles/alpha.md", "alpha body")],
            "alpha",
        ),
    ];
    // A FIFO where the record belongs is no record a save wrote: it is dropped
    // and the save goes through.
    #[cfg(unix)]
    {
        let mut fifo = writer(
            "writer-record-is-a-fifo",
            &old,
            rename("pending"),
            &[],
            &[],
            "alpha",
        );
        fifo.record_form = RecordForm::Fifo;
        scenes.push(fifo);
    }
    settle_all(scenes).await;
}

// --- a prompt file that cannot be moved yet is shown as waiting ------------

/// Windows only: a file opened without sharing cannot be moved, which is the one
/// way the standard library lets a test fail a move at a chosen point.
#[cfg(windows)]
#[tokio::test]
async fn a_prompt_file_that_cannot_be_moved_yet_is_listed_as_waiting_and_moves_once_it_can() {
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::Mutex;

    let old = roles_toml(&["alpha"], None);
    let new = roles_toml(&["gamma"], None);
    let la = format!("roles/removed/{}", leaf("alpha"));
    let rename = |stage: &str| record(stage, &old, &new, &["alpha"], &[("alpha", "gamma")]);
    // (scene, the table on disk, the record, the row whose file waits)
    let scenes = [
        ("forward", &new, rename("committed"), "gamma"),
        ("backward", &old, rename("pending"), "alpha"),
    ];
    for (scene, table, rec, row) in scenes {
        let held = Arc::new(Mutex::new(None));
        let slot = Arc::clone(&held);
        let record_bytes = serde_json::to_vec(&rec).expect("a record serializes");
        let freed = la.clone();
        let f = start_with(&format!("role-wait-{scene}"), table, move |c| {
            let dir = c
                .roles_path
                .as_ref()
                .and_then(|p| p.parent())
                .expect("a roles path has a parent")
                .to_path_buf();
            place(&dir, &freed, b"alpha body");
            place(&dir, RECORD_KEY, &record_bytes);
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(dir.join(&freed))
                .expect("open the freed file without sharing");
            *slot.lock().expect("the slot") = Some(file);
        })
        .await;
        let mut approver = approver_connection(&f.harness).await;

        let rows = expect_rows(request(&mut approver, &ClientMessage::ListRoles).await);
        assert_eq!(
            row_state(&rows, row),
            json!({ "state": "waiting" }),
            "[{scene}] a file that cannot be moved is waiting for its place"
        );
        assert!(
            f.dir.join(RECORD_KEY).exists(),
            "[{scene}] the record stays while a file waits"
        );

        drop(held.lock().expect("the slot").take());
        let rows = expect_rows(request(&mut approver, &ClientMessage::ListRoles).await);
        assert_eq!(
            row_state(&rows, row),
            json!({ "state": "present", "bytes": "alpha body".len() }),
            "[{scene}] the file is moved once it can be"
        );
        assert!(
            !roles_files(&f).contains_key(RECORD_KEY),
            "[{scene}] the record is gone once nothing waits"
        );
    }
}
