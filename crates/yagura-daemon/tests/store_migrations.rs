#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The database is seeded and read with raw SQL, which only tests may do.
#![allow(clippy::disallowed_methods)]

//! Migration and schema contracts for the SQLite store. Nothing here spawns a
//! PTY, so the file is OS-independent.
//!
//! Seeding and preparation use `rusqlite::Connection::open` directly, since the store
//! deliberately exposes no query port. Every verification read goes through
//! `store::open_readonly`, the non-destructive read port. A `Store` returned by
//! `open_store` is always dropped before a second connection writes to the same file, so
//! the two never contend for the write lock.
//!
//! Every database lives in a per-test temporary directory, and the `resolve_db_path`
//! contract passes synthetic `OsString`s rather than reading the real environment.

use crate::common;

use std::ffi::OsString;
use std::path::PathBuf;

use common::store_fixtures::{insert_window_table_row, temp_store_db};
use yagura_daemon::room::ChatDeliveryState;
use yagura_daemon::store;

/// The comparison query, fixed verbatim.
const SCHEMA_QUERY: &str =
    "SELECT type, name, sql FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name";

/// Normalizes one `sqlite_master.sql` value: CRLF to LF, every run of
/// whitespace (newlines included) collapsed to a single space, trimmed.
fn normalize_sql(sql: &str) -> String {
    sql.replace("\r\n", "\n")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The `(type, name, normalized sql)` row set of a database.
fn read_schema(conn: &rusqlite::Connection) -> Vec<(String, String, String)> {
    let mut stmt = conn
        .prepare(SCHEMA_QUERY)
        .expect("the schema comparison query must prepare");
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?.unwrap_or_default(),
            ))
        })
        .expect("the schema comparison query must run");
    rows.map(|row| {
        let (kind, name, sql) = row.expect("schema row must decode");
        (kind, name, normalize_sql(&sql))
    })
    .collect()
}

fn user_version(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version must be readable")
}

/// Schema v2, derived mechanically in two steps:
///
/// 1. Schema v1 comes from the DDL fence: split the fenced DDL on `;`, drop each
///    statement's trailing semicolon (`sqlite_master.sql` does not store it), normalize
///    whitespace, and order the resulting `(type, name, sql)` rows by `(type, name)`.
/// 2. `002_layout.sql`'s `ALTER TABLE ... ADD COLUMN` is folded into
///    `snapshot_windows`'s `CREATE TABLE` text: `, layout_json TEXT` goes immediately
///    after the last column definition and before the table constraint. `snapshot_meta`
///    has no table constraint, so this fold rule is specific to `snapshot_windows`.
const EXPECTED_SCHEMA_V2: &[(&str, &str, &str)] = &[
    (
        "table",
        "snapshot_meta",
        "CREATE TABLE snapshot_meta ( id INTEGER PRIMARY KEY CHECK (id = 1), \
         taken_at_epoch_s INTEGER NOT NULL, prev_taken_at_epoch_s INTEGER )",
    ),
    (
        "table",
        "snapshot_windows",
        "CREATE TABLE snapshot_windows ( slot INTEGER NOT NULL CHECK (slot IN (0, 1)), \
         position INTEGER NOT NULL, command_json TEXT NOT NULL, cwd TEXT NOT NULL, \
         name TEXT NOT NULL, vendor TEXT, detection TEXT, layout_json TEXT, \
         PRIMARY KEY (slot, position) )",
    ),
];

fn expected_schema_v2() -> Vec<(String, String, String)> {
    EXPECTED_SCHEMA_V2
        .iter()
        .map(|(kind, name, sql)| ((*kind).to_string(), (*name).to_string(), (*sql).to_string()))
        .collect()
}

/// Schema v3, derived mechanically: `EXPECTED_SCHEMA_V2`'s two rows plus the three
/// `CREATE TABLE` statements fenced in the chat schema's design record, normalized the
/// same way as v1 was (split on `;`, drop the trailing semicolon, collapse whitespace),
/// sorted by `(type, name)`. The fenced `INSERT` is not schema and is checked separately
/// (see `production_migrations_seed_the_main_chat_room_row`).
const EXPECTED_SCHEMA_V3: &[(&str, &str, &str)] = &[
    (
        "table",
        "chat_delivery",
        "CREATE TABLE chat_delivery ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         window_id TEXT NOT NULL, state TEXT NOT NULL, at_ms INTEGER NOT NULL, \
         PRIMARY KEY (room_id, seq, window_id) )",
    ),
    (
        "table",
        "chat_message",
        "CREATE TABLE chat_message ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         at_ms INTEGER NOT NULL, from_kind TEXT NOT NULL, from_window_id TEXT, \
         from_name TEXT NOT NULL, body TEXT NOT NULL, mentions_json TEXT NOT NULL, \
         broadcast INTEGER NOT NULL DEFAULT 0, silence_noted INTEGER NOT NULL DEFAULT 0, \
         PRIMARY KEY (room_id, seq) )",
    ),
    (
        "table",
        "chat_room",
        "CREATE TABLE chat_room ( room_id TEXT PRIMARY KEY, halted_reason TEXT, \
         halted_at_ms INTEGER, needs_user INTEGER NOT NULL DEFAULT 0 )",
    ),
    (
        "table",
        "snapshot_meta",
        "CREATE TABLE snapshot_meta ( id INTEGER PRIMARY KEY CHECK (id = 1), \
         taken_at_epoch_s INTEGER NOT NULL, prev_taken_at_epoch_s INTEGER )",
    ),
    (
        "table",
        "snapshot_windows",
        "CREATE TABLE snapshot_windows ( slot INTEGER NOT NULL CHECK (slot IN (0, 1)), \
         position INTEGER NOT NULL, command_json TEXT NOT NULL, cwd TEXT NOT NULL, \
         name TEXT NOT NULL, vendor TEXT, detection TEXT, layout_json TEXT, \
         PRIMARY KEY (slot, position) )",
    ),
];

fn expected_schema_v3() -> Vec<(String, String, String)> {
    EXPECTED_SCHEMA_V3
        .iter()
        .map(|(kind, name, sql)| ((*kind).to_string(), (*name).to_string(), (*sql).to_string()))
        .collect()
}

/// Schema v4, derived mechanically from `EXPECTED_SCHEMA_V3`: `004_chat_rooms.sql` is three `ALTER TABLE chat_room ADD COLUMN`
/// statements plus one `CREATE UNIQUE INDEX`. There is no `display_name` column: the
/// display name a room shows is a read-time value the disambiguation function derives
/// from `(workspace_kind, workspace_key)`, so a stored copy would only be able to drift
/// from it. Applying the DDL to a fresh v3 database and reading `sqlite_master.sql` back
/// (verified against a live SQLite connection, not guessed) shows two changes relative to
/// v3: `chat_room`'s `CREATE TABLE` text gets `, workspace_kind TEXT, workspace_key TEXT,
/// created_at_ms INTEGER NOT NULL DEFAULT 0` folded in immediately before its closing
/// parenthesis (the same "ADD COLUMN text lands right before the closing paren" rule
/// `EXPECTED_SCHEMA_V2`'s doc comment already documents for `layout_json`), and a new
/// `chat_room_workspace` index row appears. `chat_delivery`, `chat_message`,
/// `snapshot_meta` and `snapshot_windows` are untouched. Sorted by `(type, name)`:
/// `"index" < "table"` lexically, so the new index row sorts before every table row.
const EXPECTED_SCHEMA_V4: &[(&str, &str, &str)] = &[
    (
        "index",
        "chat_room_workspace",
        "CREATE UNIQUE INDEX chat_room_workspace ON chat_room (workspace_kind, workspace_key) \
         WHERE workspace_key IS NOT NULL",
    ),
    (
        "table",
        "chat_delivery",
        "CREATE TABLE chat_delivery ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         window_id TEXT NOT NULL, state TEXT NOT NULL, at_ms INTEGER NOT NULL, \
         PRIMARY KEY (room_id, seq, window_id) )",
    ),
    (
        "table",
        "chat_message",
        "CREATE TABLE chat_message ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         at_ms INTEGER NOT NULL, from_kind TEXT NOT NULL, from_window_id TEXT, \
         from_name TEXT NOT NULL, body TEXT NOT NULL, mentions_json TEXT NOT NULL, \
         broadcast INTEGER NOT NULL DEFAULT 0, silence_noted INTEGER NOT NULL DEFAULT 0, \
         PRIMARY KEY (room_id, seq) )",
    ),
    (
        "table",
        "chat_room",
        "CREATE TABLE chat_room ( room_id TEXT PRIMARY KEY, halted_reason TEXT, \
         halted_at_ms INTEGER, needs_user INTEGER NOT NULL DEFAULT 0 , workspace_kind TEXT, \
         workspace_key TEXT, created_at_ms INTEGER NOT NULL DEFAULT 0)",
    ),
    (
        "table",
        "snapshot_meta",
        "CREATE TABLE snapshot_meta ( id INTEGER PRIMARY KEY CHECK (id = 1), \
         taken_at_epoch_s INTEGER NOT NULL, prev_taken_at_epoch_s INTEGER )",
    ),
    (
        "table",
        "snapshot_windows",
        "CREATE TABLE snapshot_windows ( slot INTEGER NOT NULL CHECK (slot IN (0, 1)), \
         position INTEGER NOT NULL, command_json TEXT NOT NULL, cwd TEXT NOT NULL, \
         name TEXT NOT NULL, vendor TEXT, detection TEXT, layout_json TEXT, \
         PRIMARY KEY (slot, position) )",
    ),
];

fn expected_schema_v4() -> Vec<(String, String, String)> {
    EXPECTED_SCHEMA_V4
        .iter()
        .map(|(kind, name, sql)| ((*kind).to_string(), (*name).to_string(), (*sql).to_string()))
        .collect()
}

/// Schema v5, derived mechanically from `EXPECTED_SCHEMA_V4`: the chat delivery reason
/// migration is one `ALTER TABLE chat_delivery ADD COLUMN unknown_reason TEXT`, no other
/// object. Applying that statement to a table with a trailing `PRIMARY KEY` constraint
/// (verified against a live SQLite connection, not guessed) folds the new column text in
/// immediately before the constraint, the same "ADD COLUMN text lands right before the
/// closing paren" rule `EXPECTED_SCHEMA_V2`'s doc comment documents for `layout_json`.
/// `chat_message`, `chat_room`, `chat_room_workspace`, `snapshot_meta` and
/// `snapshot_windows` are untouched.
const EXPECTED_SCHEMA_V5: &[(&str, &str, &str)] = &[
    (
        "index",
        "chat_room_workspace",
        "CREATE UNIQUE INDEX chat_room_workspace ON chat_room (workspace_kind, workspace_key) \
         WHERE workspace_key IS NOT NULL",
    ),
    (
        "table",
        "chat_delivery",
        "CREATE TABLE chat_delivery ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         window_id TEXT NOT NULL, state TEXT NOT NULL, at_ms INTEGER NOT NULL, \
         unknown_reason TEXT, PRIMARY KEY (room_id, seq, window_id) )",
    ),
    (
        "table",
        "chat_message",
        "CREATE TABLE chat_message ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         at_ms INTEGER NOT NULL, from_kind TEXT NOT NULL, from_window_id TEXT, \
         from_name TEXT NOT NULL, body TEXT NOT NULL, mentions_json TEXT NOT NULL, \
         broadcast INTEGER NOT NULL DEFAULT 0, silence_noted INTEGER NOT NULL DEFAULT 0, \
         PRIMARY KEY (room_id, seq) )",
    ),
    (
        "table",
        "chat_room",
        "CREATE TABLE chat_room ( room_id TEXT PRIMARY KEY, halted_reason TEXT, \
         halted_at_ms INTEGER, needs_user INTEGER NOT NULL DEFAULT 0 , workspace_kind TEXT, \
         workspace_key TEXT, created_at_ms INTEGER NOT NULL DEFAULT 0)",
    ),
    (
        "table",
        "snapshot_meta",
        "CREATE TABLE snapshot_meta ( id INTEGER PRIMARY KEY CHECK (id = 1), \
         taken_at_epoch_s INTEGER NOT NULL, prev_taken_at_epoch_s INTEGER )",
    ),
    (
        "table",
        "snapshot_windows",
        "CREATE TABLE snapshot_windows ( slot INTEGER NOT NULL CHECK (slot IN (0, 1)), \
         position INTEGER NOT NULL, command_json TEXT NOT NULL, cwd TEXT NOT NULL, \
         name TEXT NOT NULL, vendor TEXT, detection TEXT, layout_json TEXT, \
         PRIMARY KEY (slot, position) )",
    ),
];

fn expected_schema_v5() -> Vec<(String, String, String)> {
    EXPECTED_SCHEMA_V5
        .iter()
        .map(|(kind, name, sql)| ((*kind).to_string(), (*name).to_string(), (*sql).to_string()))
        .collect()
}

/// Schema v7, derived mechanically from `EXPECTED_SCHEMA_V5`: schema v6's own migration
/// (`006_chat_delivery_reason_check.sql`) rebuilds `chat_delivery` under a temporary name
/// and renames it back, which -- verified against a live SQLite connection, not guessed
/// -- makes `sqlite_master.sql` quote the table name (`CREATE TABLE "chat_delivery"`)
/// where the original `CREATE TABLE chat_delivery` was not quoted; every other v5 object
/// is untouched by that migration. Migration 007 (`007_plans.sql`) then adds four new
/// tables in one plan module: `plan` (one row per plan), `plan_task` (one row per task,
/// parent- and user-specified profile/model/effort each their own nullable column, plus
/// the task's bound `window_id`), `plan_task_dep` (one row per dependency edge) and
/// `plan_task_write` (one row per normalized write target). None of the four tables
/// existed before migration 007; none of the six v6 objects changes. Migration 008
/// (`008_task_report.sql`, this contract's own addition) then adds four nullable columns
/// to `plan_task` through four `ALTER TABLE ... ADD COLUMN` statements -- `report_outcome`
/// (with the `IN ('succeeded', 'failed')` CHECK), `report_summary`, `report_path`,
/// `reported_at` -- and touches no other table. `ALTER TABLE ADD COLUMN` folds each new
/// column definition into `sqlite_master.sql` immediately after the previous last column and
/// before `plan_task`'s trailing `PRIMARY KEY` clause (the same fold rule
/// `expected_schema_v2`'s doc comment records for `snapshot_windows.layout_json`,
/// confirmed here against SQLite 3.45.1 directly: four sequential
/// `ADD COLUMN` calls on `plan_task` land in declaration order, all before
/// the `PRIMARY KEY`). No table is added or renamed, so every row here besides
/// `plan_task` is unchanged from what migration 007 already produced.
const EXPECTED_SCHEMA_V8: &[(&str, &str, &str)] = &[
    (
        "index",
        "chat_room_workspace",
        "CREATE UNIQUE INDEX chat_room_workspace ON chat_room (workspace_kind, workspace_key) \
         WHERE workspace_key IS NOT NULL",
    ),
    (
        "table",
        "chat_delivery",
        "CREATE TABLE \"chat_delivery\" ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         window_id TEXT NOT NULL, state TEXT NOT NULL, at_ms INTEGER NOT NULL, \
         unknown_reason TEXT, PRIMARY KEY (room_id, seq, window_id), \
         CHECK (unknown_reason IS NULL OR state = 'undelivered_unknown') )",
    ),
    (
        "table",
        "chat_message",
        "CREATE TABLE chat_message ( room_id TEXT NOT NULL, seq INTEGER NOT NULL, \
         at_ms INTEGER NOT NULL, from_kind TEXT NOT NULL, from_window_id TEXT, \
         from_name TEXT NOT NULL, body TEXT NOT NULL, mentions_json TEXT NOT NULL, \
         broadcast INTEGER NOT NULL DEFAULT 0, silence_noted INTEGER NOT NULL DEFAULT 0, \
         PRIMARY KEY (room_id, seq) )",
    ),
    (
        "table",
        "chat_room",
        "CREATE TABLE chat_room ( room_id TEXT PRIMARY KEY, halted_reason TEXT, \
         halted_at_ms INTEGER, needs_user INTEGER NOT NULL DEFAULT 0 , workspace_kind TEXT, \
         workspace_key TEXT, created_at_ms INTEGER NOT NULL DEFAULT 0)",
    ),
    (
        "table",
        "plan",
        "CREATE TABLE plan ( plan_id TEXT PRIMARY KEY, title TEXT NOT NULL, cwd TEXT NOT NULL, \
         owner_window TEXT, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL )",
    ),
    (
        "table",
        "plan_task",
        "CREATE TABLE plan_task ( plan_id TEXT NOT NULL, task_id TEXT NOT NULL, \
         seq INTEGER NOT NULL, title TEXT NOT NULL, role TEXT, parent_profile TEXT, \
         parent_model TEXT, parent_effort TEXT, user_profile TEXT, user_model TEXT, \
         user_effort TEXT, window_id TEXT, \
         report_outcome TEXT CHECK (report_outcome IN ('succeeded', 'failed')), \
         report_summary TEXT, report_path TEXT, reported_at INTEGER, \
         PRIMARY KEY (plan_id, task_id) )",
    ),
    (
        "table",
        "plan_task_dep",
        "CREATE TABLE plan_task_dep ( plan_id TEXT NOT NULL, task_id TEXT NOT NULL, \
         depends_on TEXT NOT NULL, PRIMARY KEY (plan_id, task_id, depends_on) )",
    ),
    (
        "table",
        "plan_task_write",
        "CREATE TABLE plan_task_write ( plan_id TEXT NOT NULL, task_id TEXT NOT NULL, \
         path TEXT NOT NULL, PRIMARY KEY (plan_id, task_id, path) )",
    ),
    (
        "table",
        "snapshot_meta",
        "CREATE TABLE snapshot_meta ( id INTEGER PRIMARY KEY CHECK (id = 1), \
         taken_at_epoch_s INTEGER NOT NULL, prev_taken_at_epoch_s INTEGER )",
    ),
    (
        "table",
        "snapshot_windows",
        "CREATE TABLE snapshot_windows ( slot INTEGER NOT NULL CHECK (slot IN (0, 1)), \
         position INTEGER NOT NULL, command_json TEXT NOT NULL, cwd TEXT NOT NULL, \
         name TEXT NOT NULL, vendor TEXT, detection TEXT, layout_json TEXT, \
         PRIMARY KEY (slot, position) )",
    ),
];

fn expected_schema_v8() -> Vec<(String, String, String)> {
    EXPECTED_SCHEMA_V8
        .iter()
        .map(|(kind, name, sql)| ((*kind).to_string(), (*name).to_string(), (*sql).to_string()))
        .collect()
}

#[test]
fn fresh_open_store_reaches_the_shipped_schema_version_with_the_same_object_names() {
    let db = temp_store_db("store-fresh-open");
    common::store_fixtures::create_schema(&db.path);

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(
        user_version(&conn),
        store::MIGRATIONS.len() as i64,
        "a fresh database must be migrated all the way to the end of the shipped series"
    );

    let window_columns = |conn: &rusqlite::Connection| -> Vec<String> {
        table_columns(conn, "windows")
            .into_iter()
            .map(|(_, name, ..)| name)
            .collect()
    };
    let (_before_db, before_drop) =
        migrated_readonly("store-fresh-open-before-026", &[&store::MIGRATIONS[..25]]);
    assert!(
        window_columns(&before_drop).contains(&"guest".to_string()),
        "the window table must carry the guest column before migration 026, or the check \
         below proves nothing about that migration"
    );
    assert!(
        !window_columns(&conn).contains(&"guest".to_string()),
        "migration 026 must leave the window table without the guest column no code reads \
         or writes"
    );

    let (_before_role_db, before_role) =
        migrated_readonly("store-fresh-open-before-028", &[&store::MIGRATIONS[..27]]);
    assert!(
        !window_columns(&before_role).contains(&"role".to_string()),
        "the window table must lack the role column before migration 028, or the check below          proves nothing about that migration"
    );
    assert!(
        window_columns(&conn).contains(&"role".to_string()),
        "migration 028 must give the window table the role column a window opened with a role          is recorded in"
    );

    let names: Vec<String> = read_schema(&conn)
        .into_iter()
        .map(|(_, name, _)| name)
        .collect();
    assert_eq!(
        names,
        vec![
            "attachment_by_writer".to_string(),
            "attachment_reader_by_window".to_string(),
            "chat_room_workspace".to_string(),
            "attachment".to_string(),
            "attachment_reader".to_string(),
            "chat_delivery".to_string(),
            "chat_message".to_string(),
            "chat_room".to_string(),
            "chat_seq".to_string(),
            "default_palettes".to_string(),
            "delivery_marks".to_string(),
            "inbox_parcels".to_string(),
            "plan".to_string(),
            "plan_task".to_string(),
            "plan_task_dep".to_string(),
            "plan_task_write".to_string(),
            "report_parcels".to_string(),
            "snapshot_meta".to_string(),
            "snapshot_windows".to_string(),
            "windows".to_string(),
            "attachment_readers_take_their_attachment".to_string(),
            "windows_take_their_attachments".to_string(),
            "windows_take_their_delivery_marks".to_string(),
            "windows_take_their_parcels".to_string(),
            "attachment_in_plan".to_string(),
            "unheld_attachment".to_string(),
        ],
        "migration 007 (the plan module) adds four new tables, migration 014 the chat numbering \
         table, migration 015 the default palettes table, migration 016 the five ticket \
         tables (migration 027 drops them again), migration 017 the window table, migration 018 the two parcel tables with \
         the trigger that removes them with a window's row and migration 019 the delivery \
         marks table with its own such trigger, and migration 031 the two attachment tables, their \
         indexes, views and triggers, on top of the six the chat and \
         session-store migrations already left in place; nothing after the fourth migration changes any of those first six object \
         names"
    );
}

/// The five tables migration 016 made for the ticket board, which a later migration drops.
const TICKET_TABLES: [&str; 5] = [
    "ticket",
    "ticket_field",
    "ticket_milestone",
    "ticket_result",
    "ticket_workspace",
];

/// The names of the columns of `table`.
fn column_names(conn: &rusqlite::Connection, table: &str) -> Vec<String> {
    table_columns(conn, table)
        .into_iter()
        .map(|(_, name, ..)| name)
        .collect()
}

/// The `sqlite_master` definition of the table `name`, `None` when there is none.
fn table_definition(conn: &rusqlite::Connection, name: &str) -> Option<String> {
    read_schema(conn)
        .into_iter()
        .find(|(kind, found, _)| kind == "table" && found == name)
        .map(|(_, _, sql)| sql)
}

/// A database written at schema v15 (before any ticket table) or at v16 (what v0.3.0
/// shipped: the ticket tables, and a plan tied to one of the tickets) keeps its plans, with
/// their titles and tasks, through every later migration. The tie to a ticket is not kept:
/// the ticket tables are dropped and no plan names a ticket any more.
#[test]
fn a_plan_written_at_v15_or_v16_survives_every_later_migration_with_no_ticket_reference() {
    for start in [15_usize, 16] {
        let db = temp_store_db(&format!("store-v{start}-plan-to-latest"));
        {
            let mut conn =
                rusqlite::Connection::open(&db.path).expect("a seed connection must open");
            store::apply_migrations(&mut conn, &store::MIGRATIONS[..start])
                .unwrap_or_else(|err| panic!("the first {start} migrations must apply: {err}"));
            conn.execute_batch(
                "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
                 VALUES ('p-tied', 'tied', 'C:/work', NULL, 1000, 1000), \
                        ('p-free', 'free', 'C:/work', NULL, 1000, 1000); \
                 INSERT INTO plan_task (plan_id, task_id, seq, title) \
                 VALUES ('p-tied', 'a', 0, 'tied task'), ('p-free', 'a', 0, 'free task');",
            )
            .expect("seeding two v15 plans must succeed");
            if start == 16 {
                conn.execute_batch(
                    "INSERT INTO ticket_workspace (workspace_id, kind, key, next_number) \
                     VALUES (1, 'git', 'C:/repo', 2); \
                     INSERT INTO ticket (workspace_id, number, title, body, state, milestone, \
                                         created_at, updated_at) \
                     VALUES (1, 1, 'a ticket', 'body', 'todo', 'm1', 1000, 1000); \
                     INSERT INTO ticket_field (workspace_id, number, name, value) \
                     VALUES (1, 1, 'f', 'v'); \
                     INSERT INTO ticket_result (workspace_id, number, seq, at, text) \
                     VALUES (1, 1, 1, 1000, 'a result'); \
                     INSERT INTO ticket_milestone (workspace_id, name, position, title, \
                                                   description) \
                     VALUES (1, 'm1', 1, 'M1', NULL); \
                     UPDATE plan SET ticket_workspace_id = 1, ticket_number = 1 \
                     WHERE plan_id = 'p-tied';",
                )
                .expect("seeding a ticket and the plan tied to it must succeed");
            }
            store::apply_migrations(&mut conn, store::MIGRATIONS).unwrap_or_else(|err| {
                panic!("every later migration must apply on v{start}: {err}")
            });
        }

        let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
        assert_eq!(
            user_version(&conn),
            store::MIGRATIONS.len() as i64,
            "a v{start} database must be migrated all the way to the end of the shipped series"
        );
        let columns = column_names(&conn, "plan");
        assert!(
            columns.contains(&"ticket_ref".to_string()),
            "v{start}: a plan keeps one opaque reference column: {columns:?}"
        );
        for gone in ["ticket_workspace_id", "ticket_number"] {
            assert!(
                !columns.contains(&gone.to_string()),
                "v{start}: a plan no longer ties to a ticket by {gone}: {columns:?}"
            );
        }
        for table in TICKET_TABLES {
            assert_eq!(
                table_definition(&conn, table),
                None,
                "v{start}: the ticket table {table} must be dropped"
            );
        }

        let plans: Vec<(String, String, Option<String>)> = conn
            .prepare("SELECT plan_id, title, ticket_ref FROM plan ORDER BY plan_id")
            .expect("the plan query must prepare")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .expect("the plan query must run")
            .map(|row| row.expect("a plan row must decode"))
            .collect();
        assert_eq!(
            plans,
            vec![
                ("p-free".to_string(), "free".to_string(), None),
                ("p-tied".to_string(), "tied".to_string(), None),
            ],
            "v{start}: both plans stay, and neither names a ticket"
        );
        let tasks: Vec<(String, String, String)> = conn
            .prepare("SELECT plan_id, task_id, title FROM plan_task ORDER BY plan_id, task_id")
            .expect("the task query must prepare")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .expect("the task query must run")
            .map(|row| row.expect("a task row must decode"))
            .collect();
        assert_eq!(
            tasks,
            vec![
                (
                    "p-free".to_string(),
                    "a".to_string(),
                    "free task".to_string()
                ),
                (
                    "p-tied".to_string(),
                    "a".to_string(),
                    "tied task".to_string()
                ),
            ],
            "v{start}: each plan keeps its task"
        );
    }
}

/// A plan stored before a task kept whether a window was ever opened for it: the tasks that
/// still name one, and the ones that hold what only an opened window leaves behind, are read as
/// opened, and the rest as never started.
#[test]
fn tasks_stored_before_migration_032_are_opened_when_they_hold_what_a_window_left() {
    let db = temp_store_db("store-v31-window-opened");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, &store::MIGRATIONS[..31])
        .expect("the first 31 migrations must apply");
    conn.execute_batch(
        "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
         VALUES ('p', 'plan', 'C:/work', NULL, 1000, 1000); \
         INSERT INTO plan_task (plan_id, task_id, seq, title, window_id, report_outcome, \
                                instruction_notice_state) \
         VALUES ('p', 'bound', 0, 't', 'w1', NULL, NULL), \
                ('p', 'instructed', 1, 't', NULL, NULL, 'window_closed'), \
                ('p', 'reported', 2, 't', NULL, 'failed', NULL), \
                ('p', 'unstarted', 3, 't', NULL, NULL, NULL);",
    )
    .expect("seeding a v31 plan must succeed");
    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the later migrations must apply on v31");

    let opened: Vec<(String, bool)> = conn
        .prepare("SELECT task_id, window_opened FROM plan_task ORDER BY seq")
        .expect("the task query must prepare")
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("the task query must run")
        .map(|row| row.expect("a task row must decode"))
        .collect();
    assert_eq!(
        opened,
        [
            ("bound".to_string(), true),
            ("instructed".to_string(), true),
            ("reported".to_string(), true),
            ("unstarted".to_string(), false),
        ]
    );
}

/// The fixture that rewinds a store so a daemon migrates it again does bring back what the
/// last migration dropped. Rewound to schema 26, the five ticket tables are defined as
/// they were at 26 and the plan carries the two ticket columns and no reference column;
/// opened again, the store is migrated back to the end of the series and holds none of
/// them. A fixture that rewound nothing would let every test built on it pass vacuously.
#[test]
fn rewinding_a_current_store_to_schema_26_brings_the_dropped_tables_and_columns_back() {
    let db = temp_store_db("store-rewind-to-26");
    common::store_fixtures::create_schema(&db.path);
    {
        let conn = rusqlite::Connection::open(&db.path).expect("a rewinding connection must open");
        common::store_fixtures::undo_schema_migrations_after(&conn, 26);
        conn.pragma_update(None, "user_version", 26)
            .expect("rewinding the schema version must succeed");
    }
    let (_reference_db, at_26) =
        migrated_readonly("store-rewind-reference", &[&store::MIGRATIONS[..26]]);

    let rewound = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(user_version(&rewound), 26);
    for table in TICKET_TABLES {
        let definition = table_definition(&rewound, table);
        assert!(
            definition.is_some(),
            "the ticket table {table} must be back after the rewind"
        );
        assert_eq!(
            definition,
            table_definition(&at_26, table),
            "the ticket table {table} must be defined as migration 016 made it"
        );
    }
    let columns = column_names(&rewound, "plan");
    for back in ["ticket_workspace_id", "ticket_number"] {
        assert!(
            columns.contains(&back.to_string()),
            "the plan must carry {back} again: {columns:?}"
        );
    }
    assert!(
        !columns.contains(&"ticket_ref".to_string()),
        "the plan must not carry the reference column the rewound migration adds: {columns:?}"
    );
    drop(rewound);

    let reopened = store::open_migrated(&db.path).expect("open_migrated must succeed");
    assert_eq!(
        user_version(&reopened),
        store::MIGRATIONS.len() as i64,
        "opening the rewound store must migrate it again to the end of the series"
    );
    for table in TICKET_TABLES {
        assert_eq!(
            table_definition(&reopened, table),
            None,
            "the ticket table {table} must be dropped again"
        );
    }
    let columns = column_names(&reopened, "plan");
    assert!(
        columns.contains(&"ticket_ref".to_string())
            && !columns.contains(&"ticket_workspace_id".to_string())
            && !columns.contains(&"ticket_number".to_string()),
        "the plan must carry only the reference column again: {columns:?}"
    );
}

/// The plan module's own schema plus the task-report columns migration 008 adds to
/// `plan_task`, checked field-for-field rather than by name alone (`expected_schema_v8`'s
/// doc comment records how each `plan*` table's DDL was derived). Kept meaningful
/// independently of whatever `MIGRATIONS` holds beyond index 7, the same way the v2
/// through v5 cases keep their versions meaningful.
#[test]
fn migrations_through_the_task_report_reach_schema_v8_matching_the_frozen_ddl() {
    let (version, schema) = apply_and_read("store-v8-ddl", &[&store::MIGRATIONS[..8]]);
    assert_eq!(
        version, 8,
        "applying the first eight migrations must set user_version to 8"
    );
    assert_eq!(
        schema,
        expected_schema_v8(),
        "the v8 schema (including plan_task's four task-report columns) must match the \
         frozen v8 DDL exactly, not merely carry the right object names"
    );
}

/// Schema v9: migration 009 (`009_task_instruction.sql`) adds one nullable `instruction
/// TEXT` column to `plan_task` through `ALTER TABLE ... ADD COLUMN`, folded into
/// `sqlite_master.sql` after `reported_at` and before the trailing `PRIMARY KEY` clause
/// (the fold rule `expected_schema_v8`'s doc comment records). Every other object is
/// unchanged from v8.
fn expected_schema_v9() -> Vec<(String, String, String)> {
    const V8_PLAN_TASK_TAIL: &str = "reported_at INTEGER, PRIMARY KEY (plan_id, task_id) )";
    const V9_PLAN_TASK_TAIL: &str =
        "reported_at INTEGER, instruction TEXT, PRIMARY KEY (plan_id, task_id) )";
    expected_schema_v8()
        .into_iter()
        .map(|(kind, name, sql)| {
            if name == "plan_task" {
                assert!(
                    sql.ends_with(V8_PLAN_TASK_TAIL),
                    "the v8 plan_task DDL must end with the tail the v9 fold replaces"
                );
                let sql = sql.replace(V8_PLAN_TASK_TAIL, V9_PLAN_TASK_TAIL);
                (kind, name, sql)
            } else {
                (kind, name, sql)
            }
        })
        .collect()
}

/// Applying the first nine migrations reaches `user_version` 9 with
/// `plan_task.instruction` as a nullable `TEXT` column and nothing else changed, matching
/// the frozen v9 DDL exactly -- kept meaningful independently of whatever `MIGRATIONS`
/// currently holds beyond index 8, the same way `migrations_through_the_task_report_reach_schema_v8_matching_the_frozen_ddl`
/// keeps v8 meaningful (that test's own `&store::MIGRATIONS[..8]` shape). Migration 010
/// (`instruction_notice_state` / `instruction_notice_at`) moved "the shipped series ends
/// here" off of v9 and onto v10 (`fresh_open_store_reaches_schema_v10_with_nullable_instruction_notice_columns`);
/// this contract only pins what v9 itself looks like.
#[test]
fn fresh_open_store_reaches_schema_v9_with_a_nullable_task_instruction_column() {
    let (_db, conn) = migrated_readonly("store-v9-ddl", &[&store::MIGRATIONS[..9]]);
    assert_eq!(
        user_version(&conn),
        9,
        "applying the first nine migrations must set user_version to 9"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v9(),
        "the v9 schema (plan_task.instruction TEXT on top of the v8 DDL) must match the \
         frozen v9 DDL exactly, not merely carry the right object names"
    );
    let instruction_column: Vec<_> = table_columns(&conn, "plan_task")
        .into_iter()
        .filter(|(_, name, ..)| name == "instruction")
        .map(|(_, _, kind, notnull, default, pk)| (kind, notnull, default, pk))
        .collect();
    assert_eq!(
        instruction_column,
        vec![("TEXT".to_string(), 0, None, 0)],
        "plan_task.instruction must be a single nullable TEXT column with no default"
    );
}

/// Migration 009 is additive -- applied on top of a v8 database it lands on the same
/// schema as the whole series applied at once.
#[test]
fn apply_migration_009_alone_reaches_the_same_schema_as_a_fresh_database() {
    assert!(
        store::MIGRATIONS.len() >= 9,
        "this contract is meaningless until migration 009 exists: with only eight migrations \
         shipped, applying the first eight and applying all of them are the same no-op, which \
         would make the equality assertions below vacuous"
    );

    let (fresh_version, fresh_schema) =
        apply_and_read("store-instruction-fresh", &[store::MIGRATIONS]);
    let (incremental_version, incremental_schema) = apply_and_read(
        "store-instruction-incremental",
        &[&store::MIGRATIONS[..8], store::MIGRATIONS],
    );
    assert_eq!(
        incremental_version, fresh_version,
        "applying migration 009 on top of a v8 database must reach the same version as a \
         fresh database migrated in one go"
    );
    assert_eq!(
        fresh_schema, incremental_schema,
        "a database migrated straight to v9 and one upgraded from v8 by migration 009 alone \
         must land on an identical schema"
    );
}

/// `(instruction, title, window_id, report_outcome, report_summary, report_path, reported_at)`.
type LegacyTaskRow = (
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
);

/// A plan task row written by a v8 database keeps every value it had once migration
/// 009 runs, and its new `instruction` reads as NULL.
#[test]
fn a_task_row_written_at_v8_reads_a_null_instruction_after_migration_009() {
    let db = temp_store_db("store-instruction-legacy-row");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..8])
            .expect("the first eight migrations must apply");
        conn.execute_batch(
            "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
             VALUES ('p-legacy', 'legacy', 'C:/work', NULL, 1000, 1000); \
             INSERT INTO plan_task (plan_id, task_id, seq, title, window_id, report_outcome, \
             report_summary, report_path, reported_at) \
             VALUES ('p-legacy', 't1', 0, 'old task', 'w-old', 'failed', 'old summary', \
             'C:/out/r.txt', 2000);",
        )
        .expect("seeding a v8 task row must succeed");
        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("the rest of the shipped series must apply on top of v8");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let row: LegacyTaskRow = conn
        .query_row(
            "SELECT instruction, title, window_id, report_outcome, report_summary, \
             report_attachment_id, reported_at FROM plan_task WHERE plan_id = 'p-legacy' AND task_id = 't1'",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .expect("the v8 task row must be readable with its instruction column after migration");
    assert_eq!(
        row,
        (
            None,
            "old task".to_string(),
            Some("w-old".to_string()),
            Some("failed".to_string()),
            Some("old summary".to_string()),
            None,
            Some(2000),
        ),
        "migration 009 must leave a v8 row's values intact and its instruction NULL"
    );
}

/// Schema v10: migration 010 (`010_instruction_notice.sql`) adds two nullable columns to
/// `plan_task` through two `ALTER TABLE ... ADD COLUMN` statements --
/// `instruction_notice_state` (with the `IN ('pending', 'delivered', 'window_closed')`
/// CHECK) and `instruction_notice_at` -- folded into `sqlite_master.sql` after
/// `instruction` and before the trailing `PRIMARY KEY` clause (the same fold rule
/// `expected_schema_v8`'s doc comment records, confirmed here against a live SQLite
/// connection through `rusqlite` 0.40.2 / `libsqlite3-sys` 0.38.2, this workspace's pinned
/// version, rather than guessed: applying the two `ADD COLUMN` statements to a v9 database
/// and reading `sqlite_master.sql` back lands both new columns, in declaration order,
/// immediately before `PRIMARY KEY (plan_id, task_id)`). Every other object is unchanged
/// from v9.
fn expected_schema_v10() -> Vec<(String, String, String)> {
    const V9_PLAN_TASK_TAIL: &str = "instruction TEXT, PRIMARY KEY (plan_id, task_id) )";
    const V10_PLAN_TASK_TAIL: &str = "instruction TEXT, instruction_notice_state TEXT CHECK \
         (instruction_notice_state IN ('pending', 'delivered', 'window_closed')), \
         instruction_notice_at INTEGER, PRIMARY KEY (plan_id, task_id) )";
    expected_schema_v9()
        .into_iter()
        .map(|(kind, name, sql)| {
            if name == "plan_task" {
                assert!(
                    sql.ends_with(V9_PLAN_TASK_TAIL),
                    "the v9 plan_task DDL must end with the tail the v10 fold replaces"
                );
                let sql = sql.replace(V9_PLAN_TASK_TAIL, V10_PLAN_TASK_TAIL);
                (kind, name, sql)
            } else {
                (kind, name, sql)
            }
        })
        .collect()
}

/// Applying the first ten migrations reaches `user_version` 10 with
/// `plan_task.instruction_notice_state` and `plan_task.instruction_notice_at` as nullable
/// columns, the state column CHECK-constrained to exactly the three wire values, and
/// nothing else changed -- pinned to `&store::MIGRATIONS[..10]` so later migrations do
/// not move what v10 itself looks like.
#[test]
fn fresh_open_store_reaches_schema_v10_with_nullable_instruction_notice_columns() {
    let (_db, conn) = migrated_readonly("store-fresh-open-v10-ddl", &[&store::MIGRATIONS[..10]]);
    assert_eq!(
        user_version(&conn),
        10,
        "applying the first ten migrations must set user_version to 10"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v10(),
        "a fresh database's full schema must match the v9 DDL plus plan_task's two \
         instruction-notice columns"
    );
    let columns: Vec<_> = table_columns(&conn, "plan_task")
        .into_iter()
        .filter(|(_, name, ..)| {
            name == "instruction_notice_state" || name == "instruction_notice_at"
        })
        .map(|(_, name, kind, notnull, default, pk)| (name, kind, notnull, default, pk))
        .collect();
    assert_eq!(
        columns,
        vec![
            (
                "instruction_notice_state".to_string(),
                "TEXT".to_string(),
                0,
                None,
                0
            ),
            (
                "instruction_notice_at".to_string(),
                "INTEGER".to_string(),
                0,
                None,
                0
            ),
        ],
        "both instruction-notice columns must be nullable with no default"
    );
}

/// Migration 010 is additive -- applied on top of a v9 database it lands on the
/// same schema as the whole series applied at once.
#[test]
fn apply_migration_010_alone_reaches_the_same_schema_as_a_fresh_database() {
    assert!(
        store::MIGRATIONS.len() >= 10,
        "this contract is meaningless until migration 010 exists: with only nine migrations \
         shipped, applying the first nine and applying all of them are the same no-op, which \
         would make the equality assertions below vacuous"
    );

    let (fresh_version, fresh_schema) =
        apply_and_read("store-instruction-notice-fresh", &[store::MIGRATIONS]);
    let (incremental_version, incremental_schema) = apply_and_read(
        "store-instruction-notice-incremental",
        &[&store::MIGRATIONS[..9], store::MIGRATIONS],
    );
    assert_eq!(
        incremental_version, fresh_version,
        "applying migration 010 on top of a v9 database must reach the same version as a \
         fresh database migrated in one go"
    );
    assert_eq!(
        fresh_schema, incremental_schema,
        "a database migrated straight to v10 and one upgraded from v9 by migration 010 alone \
         must land on an identical schema"
    );
}

/// `(window_id, title, instruction, instruction_notice_state, instruction_notice_at,
/// report_outcome)`, mirroring `LegacyTaskRow`'s purpose for the v10 legacy-row contract
/// below: a named alias rather than an inline 6-element tuple type, so `clippy::type_complexity`
/// (`-D warnings`) has nothing to flag, the same reason `LegacyTaskRow` already exists for
/// the v9 case.
type LegacyTaskRowV10 = (
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<String>,
);

/// A plan task row written by a v9 database keeps every value it had once migration
/// 010 runs, and both new columns read as NULL.
#[test]
fn a_task_row_written_at_v9_reads_null_instruction_notice_columns_after_migration_010() {
    let db = temp_store_db("store-instruction-notice-legacy-row");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..9])
            .expect("the first nine migrations must apply");
        conn.execute_batch(
            "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
             VALUES ('p-legacy-v9', 'legacy', 'C:/work', NULL, 1000, 1000); \
             INSERT INTO plan_task (plan_id, task_id, seq, title, window_id, instruction) \
             VALUES ('p-legacy-v9', 't1', 0, 'old task', 'w-old', 'do the old thing');",
        )
        .expect("seeding a v9 task row must succeed");
        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("the rest of the shipped series must apply on top of v9");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let row: LegacyTaskRowV10 = conn
        .query_row(
            "SELECT window_id, title, instruction, instruction_notice_state, instruction_notice_at, \
             report_outcome FROM plan_task WHERE plan_id = 'p-legacy-v9' AND task_id = 't1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .expect("the v9 task row must be readable with its instruction-notice columns after migration");
    assert_eq!(
        row,
        (
            Some("w-old".to_string()),
            "old task".to_string(),
            Some("do the old thing".to_string()),
            None,
            None,
            None,
        ),
        "migration 010 must leave a v9 row's values intact and both new columns NULL"
    );
}

/// `plan_task.instruction_notice_state`'s CHECK constraint refuses any value
/// outside `{'pending', 'delivered', 'window_closed'}`, asserted by SQLite's structured
/// error code (`ErrorCode::ConstraintViolation`) rather than by message text, mirroring
/// `report_outcome_check_rejects_a_value_outside_the_allowed_set`.
#[test]
fn instruction_notice_state_check_rejects_a_value_outside_the_allowed_set() {
    let db = temp_store_db("store-instruction-notice-state-check");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the shipped migrations must apply to a fresh database");

    conn.execute(
        "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
         VALUES ('p-notice-check', 'check fixture', 'C:/work', NULL, 1000, 1000)",
        [],
    )
    .expect("seeding the parent plan row must succeed");

    let refused = conn.execute(
        "INSERT INTO plan_task (plan_id, task_id, seq, title, instruction_notice_state) \
         VALUES ('p-notice-check', 't1', 0, 'do the thing', 'somehow_unknown')",
        [],
    );
    let Err(rusqlite::Error::SqliteFailure(ffi_error, _)) = refused else {
        panic!("expected a SqliteFailure carrying a constraint-violation code, got {refused:?}");
    };
    assert_eq!(
        ffi_error.code,
        rusqlite::ErrorCode::ConstraintViolation,
        "an instruction_notice_state value outside {{'pending', 'delivered', \
         'window_closed'}} must be refused as a CHECK constraint violation, not merely \
         rejected for some other reason"
    );
}

/// Schema v7 on its own, kept meaningful independently of whatever `MIGRATIONS` currently
/// holds beyond index 6 -- `apply_migration_008_alone_reaches_the_same_schema_as_a_fresh_database`
/// below needs a v7 starting point distinct from the full series to prove migration 008 is
/// additive rather than only ever exercised as part of the whole series at once.
#[test]
fn apply_migration_008_alone_reaches_the_same_schema_as_a_fresh_database() {
    assert!(
        store::MIGRATIONS.len() >= 8,
        "this contract is meaningless until migration 008 exists: with only seven migrations \
         shipped, applying the first seven and applying all of them are the same no-op, which \
         would make the equality assertions below vacuous"
    );

    let (fresh_version, fresh_schema) = apply_and_read("store-report-fresh", &[store::MIGRATIONS]);
    let (incremental_version, incremental_schema) = apply_and_read(
        "store-report-incremental",
        &[&store::MIGRATIONS[..7], store::MIGRATIONS],
    );

    assert_eq!(
        fresh_version,
        store::MIGRATIONS.len() as i64,
        "applying the whole shipped series in one go must reach the last version"
    );
    assert_eq!(
        incremental_version, fresh_version,
        "applying migration 008 on top of a v7 database must reach the same version as a \
         fresh database migrated in one go"
    );
    assert_eq!(
        fresh_schema, incremental_schema,
        "a database migrated straight to v8 and one upgraded from v7 by migration 008 alone \
         must land on an identical schema"
    );
}

/// `plan_task.report_outcome`'s CHECK constraint refuses any value outside
/// `{'succeeded', 'failed'}`. The refusal is asserted by SQLite's structured error code
/// (`ErrorCode::ConstraintViolation`, i.e. `SQLITE_CONSTRAINT`) rather than by message text,
/// so this contract cannot be satisfied by any other kind of failure (a missing column, for
/// instance, fails with a plain `SQLITE_ERROR` and would not carry this code).
#[test]
fn report_outcome_check_rejects_a_value_outside_the_allowed_set() {
    let db = temp_store_db("store-report-outcome-check");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the shipped migrations must apply to a fresh database");

    conn.execute(
        "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
         VALUES ('p-check', 'check fixture', 'C:/work', NULL, 1000, 1000)",
        [],
    )
    .expect("seeding the parent plan row must succeed");

    let refused = conn.execute(
        "INSERT INTO plan_task \
         (plan_id, task_id, seq, title, report_outcome, report_summary, reported_at) \
         VALUES ('p-check', 't1', 0, 'do the thing', 'done', NULL, 1000)",
        [],
    );
    let Err(rusqlite::Error::SqliteFailure(ffi_error, _)) = refused else {
        panic!("expected a SqliteFailure carrying a constraint-violation code, got {refused:?}");
    };
    assert_eq!(
        ffi_error.code,
        rusqlite::ErrorCode::ConstraintViolation,
        "a report_outcome value outside {{'succeeded', 'failed'}} must be refused as a CHECK \
         constraint violation, not merely rejected for some other reason"
    );
}

/// Schema v6 on its own, kept meaningful independently of whatever `MIGRATIONS` currently
/// holds beyond index 5, the same way the v2 through v5 cases above keep their versions
/// meaningful -- `apply_and_migration_007_alone_reach_the_same_schema_as_a_fresh_database`
/// below needs a v6 starting point distinct from the full series to prove migration 007 is
/// additive rather than only ever exercised as part of the whole series at once.
#[test]
fn apply_and_migration_007_alone_reach_the_same_schema_as_a_fresh_database() {
    assert!(
        store::MIGRATIONS.len() >= 7,
        "this contract is meaningless until migration 007 exists: with only six migrations \
         shipped, applying the first six and applying all of them are the same no-op, which \
         would make the equality assertions below vacuous"
    );

    let (fresh_version, fresh_schema) = apply_and_read("store-plan-fresh", &[store::MIGRATIONS]);
    let (incremental_version, incremental_schema) = apply_and_read(
        "store-plan-incremental",
        &[&store::MIGRATIONS[..6], store::MIGRATIONS],
    );

    assert_eq!(
        fresh_version,
        store::MIGRATIONS.len() as i64,
        "applying the whole shipped series in one go must reach the last version"
    );
    assert_eq!(
        incremental_version, fresh_version,
        "applying migration 007 on top of a v6 database must reach the same version as a \
         fresh database migrated in one go"
    );
    assert_eq!(
        fresh_schema, incremental_schema,
        "a database migrated straight to v7 and one upgraded from v6 by migration 007 alone \
         must land on an identical schema"
    );
}

/// The v4 state on its own -- the schema as it stood before the fifth migration added
/// `chat_delivery.unknown_reason` -- kept meaningful independently of whatever `MIGRATIONS`
/// currently holds beyond index 3, the same way `migrations_through_chat_reach_schema_v3_...`
/// keeps v3 meaningful.
#[test]
fn migrations_through_rooms_reach_schema_v4_with_workspace_index() {
    let db = temp_store_db("store-v4-only");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..4])
            .expect("applying the first four migrations must succeed");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(
        user_version(&conn),
        4,
        "applying only the first four migrations must stop at schema version 4"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v4(),
        "schema v4 is still exactly the frozen six-object DDL; the chat_delivery reason \
         column only arrives with the fifth migration"
    );
}

/// The v3 state on its own -- the three chat tables in the shape they had before the
/// fourth migration added the workspace columns and index -- kept meaningful independently
/// of whatever `MIGRATIONS` currently holds beyond index 2, the same way
/// `migrations_through_layout_reach_schema_v2_with_two_tables` keeps v2 meaningful.
#[test]
fn migrations_through_chat_reach_schema_v3_with_five_tables() {
    let db = temp_store_db("store-v3-only");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..3])
            .expect("applying the first three migrations must succeed");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(
        user_version(&conn),
        3,
        "applying only the first three migrations must stop at schema version 3"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v3(),
        "schema v3 is still exactly the frozen five-table DDL; the workspace columns and \
         index only arrive with the fourth migration"
    );
}

/// The v2 state on its own -- the session-store tables only, before the chat migration
/// runs -- kept meaningful independently of whatever `MIGRATIONS` currently holds beyond
/// index 1.
#[test]
fn migrations_through_layout_reach_schema_v2_with_two_tables() {
    let db = temp_store_db("store-v2-only");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..2])
            .expect("applying the first two migrations must succeed");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(
        user_version(&conn),
        2,
        "applying only the first two migrations must stop at schema version 2"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v2(),
        "schema v2 is still exactly the frozen two-table DDL; the chat tables only arrive \
         with the third migration"
    );
}

/// A dummy migration series (never the production one), so this contract
/// stays meaningful at schema versions above 1 without depending on what
/// `MIGRATIONS` currently holds.
const DUMMY_MIGRATIONS: &[&str] = &[
    "CREATE TABLE dummy_first (id INTEGER PRIMARY KEY, label TEXT NOT NULL);",
    "CREATE TABLE dummy_second (id INTEGER PRIMARY KEY, amount INTEGER);",
];

/// Same series with one deliberate column-type difference in version 2. Used
/// as the control: the schema comparison must be able to tell it apart from
/// [`DUMMY_MIGRATIONS`], or the "fresh equals incremental" assertion above
/// would be vacuous.
const DUMMY_MIGRATIONS_DIVERGENT: &[&str] = &[
    "CREATE TABLE dummy_first (id INTEGER PRIMARY KEY, label TEXT NOT NULL);",
    "CREATE TABLE dummy_second (id INTEGER PRIMARY KEY, amount TEXT);",
];

/// Applies `series` to a brand-new database at `tag` and returns its
/// `(user_version, schema)` as read back through `open_readonly`.
fn apply_and_read(tag: &str, steps: &[&[&'static str]]) -> (i64, Vec<(String, String, String)>) {
    let db = temp_store_db(tag);
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        for series in steps {
            store::apply_migrations(&mut conn, series).expect("apply_migrations must succeed");
        }
    }
    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    (user_version(&conn), read_schema(&conn))
}

#[test]
fn apply_migrations_fresh_and_incremental_reach_the_same_schema() {
    let (fresh_version, fresh_schema) = apply_and_read("store-migrate-fresh", &[DUMMY_MIGRATIONS]);
    let (incremental_version, incremental_schema) = apply_and_read(
        "store-migrate-incremental",
        &[&DUMMY_MIGRATIONS[..1], DUMMY_MIGRATIONS],
    );

    assert_eq!(
        fresh_version, 2,
        "applying a two-version series must set user_version to 2"
    );
    assert_eq!(
        incremental_version, 2,
        "re-applying the full series over version 1 must advance to version 2 exactly once"
    );
    assert_eq!(
        fresh_schema, incremental_schema,
        "a database migrated in one go and one migrated version by version must be identical"
    );

    // Control: the comparison must actually be able to fail.
    let (_, divergent_schema) =
        apply_and_read("store-migrate-divergent", &[DUMMY_MIGRATIONS_DIVERGENT]);
    assert_ne!(
        fresh_schema, divergent_schema,
        "a deliberate column-type difference must be detected by the schema comparison, \
         otherwise the equality assertion above proves nothing"
    );
}

/// The v5 state on its own -- the chat delivery table with its reason column but before
/// any constraint tied the reason to the state -- kept meaningful independently of whatever
/// `MIGRATIONS` currently holds beyond index 4, the same way the v2 / v3 / v4 cases above
/// keep their versions meaningful.
#[test]
fn migrations_through_the_delivery_reason_column_reach_schema_v5() {
    let db = temp_store_db("store-v5-only");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..5])
            .expect("applying the first five migrations must succeed");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert_eq!(
        user_version(&conn),
        5,
        "applying only the first five migrations must stop at schema version 5"
    );
    assert_eq!(
        read_schema(&conn),
        expected_schema_v5(),
        "schema v5 is still exactly the frozen six-object DDL with a plain, unconstrained \
         reason column"
    );
}

/// The columns of one table, as SQLite itself reports them: `(cid, name, type, notnull,
/// dflt_value, pk)`. Used to compare two live databases against each other, never against a
/// DDL string written by hand: a migration that rebuilds a table must land on the same
/// columns, and the way to know that is to read both.
fn table_columns(
    conn: &rusqlite::Connection,
    table: &str,
) -> Vec<(i64, String, String, i64, Option<String>, i64)> {
    let mut stmt = conn
        .prepare("SELECT cid, name, type, \"notnull\", dflt_value, pk FROM pragma_table_info(?1)")
        .expect("the column query must prepare");
    let rows = stmt
        .query_map(rusqlite::params![table], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
            ))
        })
        .expect("the column query must run");
    rows.map(|row| row.expect("a column row must decode"))
        .collect()
}

/// Applies `series` to a brand-new database at `tag` and hands the caller a read-only
/// connection to it, with the seeding connection already closed.
fn migrated_readonly(
    tag: &str,
    steps: &[&[&'static str]],
) -> (common::store_fixtures::TempStoreDb, rusqlite::Connection) {
    let db = temp_store_db(tag);
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        for series in steps {
            store::apply_migrations(&mut conn, series).expect("apply_migrations must succeed");
        }
    }
    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    (db, conn)
}

/// A room an earlier version halted for the rule that was dropped (one participant posting
/// several times in a row, reason `monologue`) reads as running again once the later
/// migrations are applied: `halted_reason` and `halted_at_ms` are cleared, `needs_user` stays
/// as it was, and a halt for a rule that still exists is left alone. Both rooms are read back
/// before the later migrations too, so the seeded rows are known to be the halted ones.
#[test]
fn a_room_halted_by_the_dropped_consecutive_post_rule_runs_again_after_the_later_migrations() {
    let db = temp_store_db("store-v29-monologue-halt");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, &store::MIGRATIONS[..29])
        .expect("the first 29 migrations must apply");
    conn.execute_batch(
        "INSERT INTO chat_room (room_id, halted_reason, halted_at_ms, needs_user) \
         VALUES ('r-consecutive', 'monologue', 1000, 1), ('r-budget', 'turn_budget', 2000, 1);",
    )
    .expect("seeding two halted rooms must succeed");

    let halt_of =
        |conn: &rusqlite::Connection, room_id: &str| -> (Option<String>, Option<i64>, i64) {
            conn.query_row(
                "SELECT halted_reason, halted_at_ms, needs_user FROM chat_room WHERE room_id = ?1",
                rusqlite::params![room_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("the seeded room must be readable")
        };
    assert_eq!(
        halt_of(&conn, "r-consecutive"),
        (Some("monologue".to_string()), Some(1000), 1),
        "the seeded room must start out halted"
    );

    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the later migrations must apply on top of version 29");

    assert_eq!(
        halt_of(&conn, "r-consecutive"),
        (None, None, 1),
        "the halt for the dropped rule must be lifted and needs_user must stay"
    );
    assert_eq!(
        halt_of(&conn, "r-budget"),
        (Some("turn_budget".to_string()), Some(2000), 1),
        "a halt for a rule that still exists must be left alone"
    );
}

/// What a migration that rebuilds `chat_delivery` must not disturb: a database built by
/// running the whole shipped series at once and one upgraded onto it from the version
/// before must be indistinguishable, and the rebuilt table must keep the columns it had.
/// Both sides of every comparison are read from a live database; nothing here repeats a
/// DDL string from a design document.
#[test]
fn rebuilding_the_delivery_table_leaves_the_schema_and_its_columns_as_they_were() {
    let (_fresh_db, fresh) = migrated_readonly("store-rebuild-fresh", &[store::MIGRATIONS]);
    let (_upgraded_db, upgraded) = migrated_readonly(
        "store-rebuild-upgraded",
        &[&store::MIGRATIONS[..5], store::MIGRATIONS],
    );
    let (_previous_db, previous) =
        migrated_readonly("store-rebuild-previous", &[&store::MIGRATIONS[..5]]);

    assert_eq!(
        user_version(&fresh),
        user_version(&upgraded),
        "both paths must end at the same schema version"
    );
    assert_eq!(
        read_schema(&fresh),
        read_schema(&upgraded),
        "a database built in one go and one upgraded from the previous version must land on \
         the identical schema"
    );
    assert_eq!(
        table_columns(&previous, "chat_delivery"),
        table_columns(&fresh, "chat_delivery"),
        "rebuilding the delivery table must carry every column across unchanged -- same \
         names, same order, same types, same nullability, same primary key"
    );
}

/// A reason may only sit next to the one state that means "not delivered because the
/// destination's status was unknown". The database itself refuses any other pairing, and the
/// control shows the same write going through on the version before the constraint existed,
/// so the refusal is the constraint's doing and not the fixture's.
#[test]
fn a_reason_next_to_any_other_delivery_state_is_refused_by_the_shipped_schema() {
    const CONTRADICTORY: &str = "INSERT INTO chat_delivery \
         (room_id, seq, window_id, state, at_ms, unknown_reason) \
         VALUES ('main', 1, 'w-a', 'taken', 1000, 'screen_lost')";

    let control_db = temp_store_db("store-delivery-check-control");
    {
        let mut conn =
            rusqlite::Connection::open(&control_db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..5])
            .expect("applying the first five migrations must succeed");
        conn.execute(CONTRADICTORY, []).expect(
            "without the constraint the same write must be accepted, or this case \
                     proves nothing about the constraint",
        );
    }

    let db = temp_store_db("store-delivery-check");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the shipped migrations must apply to a fresh database");

    let refused = conn.execute(CONTRADICTORY, []);
    assert!(
        refused.is_err(),
        "a reason recorded next to a state other than undelivered_unknown must be refused \
         by the database, but the write was accepted"
    );

    conn.execute(
        "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
         VALUES ('main', 1, 'w-b', 'undelivered_unknown', 1000, 'screen_lost')",
        [],
    )
    .expect("a reason next to undelivered_unknown must still be accepted");
    conn.execute(
        "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
         VALUES ('main', 1, 'w-c', 'taken', 1000, NULL)",
        [],
    )
    .expect("a row with no reason must be accepted whatever its state");
    conn.execute(
        "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
         VALUES ('main', 1, 'w-d', 'undelivered_unknown', 1000, NULL)",
        [],
    )
    .expect("undelivered_unknown with no reason must be accepted: the rule is one-way");
}

/// A database written before the constraint existed can hold rows the constraint forbids.
/// Migrating it must still succeed -- a daemon that cannot open its own database cannot
/// start -- and each offending row must lose only its reason, never the row.
#[test]
fn migrating_a_database_whose_reason_contradicts_its_state_keeps_the_row_without_the_reason() {
    let db = temp_store_db("store-delivery-check-repair");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..5])
            .expect("applying the first five migrations must succeed");
        for sql in [
            "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
             VALUES ('main', 1, 'w-contradicting', 'confirmed', 1000, 'screen_lost')",
            "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
             VALUES ('main', 1, 'w-conforming', 'undelivered_unknown', 1100, 'no_rule_matched')",
            "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms, unknown_reason) \
             VALUES ('main', 1, 'w-plain', 'pending', 1200, NULL)",
        ] {
            conn.execute(sql, [])
                .expect("seeding a v5-era row must succeed");
        }

        store::apply_migrations(&mut conn, &store::MIGRATIONS[..6])
            .expect("a database holding rows the new constraint forbids must still migrate");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let mut stmt = conn
        .prepare(
            "SELECT window_id, state, at_ms, unknown_reason FROM chat_delivery \
             WHERE room_id = 'main' AND seq = 1 ORDER BY window_id",
        )
        .expect("the delivery query must prepare");
    let rows: Vec<(String, String, i64, Option<String>)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .expect("the delivery query must run")
        .map(|row| row.expect("a delivery row must decode"))
        .collect();

    assert_eq!(
        rows,
        vec![
            (
                "w-conforming".to_string(),
                "undelivered_unknown".to_string(),
                1100,
                Some("no_rule_matched".to_string())
            ),
            (
                "w-contradicting".to_string(),
                "confirmed".to_string(),
                1000,
                None
            ),
            ("w-plain".to_string(), "pending".to_string(), 1200, None),
        ],
        "the contradicting row must survive the migration with its state and timestamp \
         intact and only its reason dropped, while the conforming and reason-less rows are \
         carried across untouched"
    );
}

/// The chat delivery reason column the fifth migration adds must be nullable, and every
/// row a database created before the fifth migration already carries must read back with
/// no reason: a migration adds a column, it does not retroactively invent
/// data for rows that predate it.
#[test]
fn migrating_to_v5_leaves_pre_existing_delivery_rows_with_no_reason() {
    let db = temp_store_db("store-migrate-delivery-reason-null");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..4])
            .expect("applying the first four migrations must reach schema v4");
        conn.execute(
            "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms) \
             VALUES ('main', 1, 'w-a', 'pending', 1000)",
            [],
        )
        .expect("seeding a v4-era chat_delivery row must succeed");
        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("applying the remaining migrations must reach the latest schema");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let reason: Option<String> = conn
        .query_row(
            "SELECT unknown_reason FROM chat_delivery WHERE room_id = 'main' AND seq = 1 \
             AND window_id = 'w-a'",
            [],
            |row| row.get(0),
        )
        .expect("the pre-existing chat_delivery row must still be readable after migrating");
    assert_eq!(
        reason, None,
        "a chat_delivery row written before the reason column existed must read back with \
         a NULL reason, not a guessed value"
    );
}

/// The chat migration's own `INSERT`, checked separately from the `CREATE TABLE` schema
/// comparison above: it is data, not schema, and does not appear in `sqlite_master`.
#[test]
fn production_migrations_seed_the_main_chat_room_row() {
    let db = temp_store_db("store-migrate-chat-room-seed");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("the production migrations must apply to a fresh database");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let room_ids: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT room_id FROM chat_room")
            .expect("the chat_room query must prepare");
        stmt.query_map([], |row| row.get(0))
            .expect("the chat_room query must run")
            .map(|row| row.expect("chat_room row must decode"))
            .collect()
    };
    assert_eq!(
        room_ids,
        vec!["main".to_string()],
        "the chat schema's own INSERT must seed exactly one chat_room row, id 'main'"
    );
}

#[test]
fn a_future_schema_version_is_refused_and_left_untouched() {
    let db = temp_store_db("store-future-version");
    {
        let conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        conn.execute_batch(
            "CREATE TABLE future_marker (id INTEGER PRIMARY KEY, note TEXT); \
             PRAGMA user_version = 99;",
        )
        .expect("seeding a future-version database must succeed");
    }

    let before = {
        let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
        (user_version(&conn), read_schema(&conn))
    };
    assert_eq!(before.0, 99, "the fixture must really be at version 99");

    // Left unbound so the refused `Store` is released before the verification read below,
    // and for the `clippy::drop_non_drop` reason documented on `create_schema`.
    assert!(
        store::open_store(&db.path).is_err(),
        "a database written by a future version of yagura must be refused rather than \
         migrated or written to (fail-safe)"
    );

    let after = {
        let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
        (user_version(&conn), read_schema(&conn))
    };
    assert_eq!(
        before, after,
        "refusing a future-version database must leave its user_version and schema untouched"
    );
}

/// The default instance's namespace, for the precedence cases below that are
/// not about instance naming at all.
fn default_namespace() -> yagura_os::InstanceNamespace {
    yagura_os::resolve_instance_from(None).expect("the default instance always resolves")
}

#[test]
fn resolve_db_path_follows_the_documented_precedence() {
    let explicit = PathBuf::from("explicit-store.db");
    let env_value = OsString::from("env-store.db");
    let local_app_data = OsString::from("local-app-data-root");
    let namespace = default_namespace();

    assert_eq!(
        store::resolve_db_path(
            Some(explicit.clone()),
            Some(env_value.clone()),
            Some(local_app_data.clone()),
            &namespace,
        ),
        Some(explicit.clone()),
        "an explicit path wins over both the environment and LOCALAPPDATA"
    );
    assert_eq!(
        store::resolve_db_path(
            None,
            Some(env_value.clone()),
            Some(local_app_data.clone()),
            &namespace,
        ),
        Some(PathBuf::from(&env_value)),
        "YAGURA_STORE_DB wins over the LOCALAPPDATA default"
    );
    assert_eq!(
        store::resolve_db_path(None, None, Some(local_app_data.clone()), &namespace),
        Some(
            yagura_os::instance_dir(&PathBuf::from(&local_app_data), &namespace).join("yagura.db")
        ),
        "with neither override, the default is yagura.db in the instance directory"
    );
    assert_eq!(
        store::resolve_db_path(None, None, None, &namespace),
        None,
        "with no path at all, persistence degrades to disabled rather than guessing one"
    );
}

/// The size boundary these tests assert against, kept as a local literal so a change to
/// `store::MAX_COMMAND_JSON_BYTES` has to be mirrored here deliberately.
const MAX_COMMAND_JSON_BYTES_EXPECTED: usize = 1_048_576;

/// Builds a syntactically valid JSON array of one string whose encoded byte length is
/// exactly `total_len`; no escaping is needed since the padding is plain ASCII.
fn command_json_of_exact_length(total_len: usize) -> String {
    const OVERHEAD: usize = 4; // the two brackets and two quotes
    let padding_len = total_len
        .checked_sub(OVERHEAD)
        .expect("total_len must be at least 4 to hold an empty JSON string");
    format!("[\"{}\"]", "x".repeat(padding_len))
}

#[test]
fn a_command_json_row_at_exactly_the_byte_limit_is_still_returned() {
    let db = temp_store_db("store-boundary-json");
    common::store_fixtures::create_schema(&db.path);

    let at_limit = command_json_of_exact_length(MAX_COMMAND_JSON_BYTES_EXPECTED);
    assert_eq!(
        at_limit.len(),
        MAX_COMMAND_JSON_BYTES_EXPECTED,
        "the fixture itself must be exactly at the boundary for this contract to mean anything"
    );
    {
        let conn = rusqlite::Connection::open(&db.path).expect("a write connection must open");
        insert_window_table_row(
            &conn,
            "w00000000",
            "at-limit",
            "lost",
            rusqlite::types::Value::Text(at_limit),
            rusqlite::types::Value::Null,
        );
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let rows = store::read_lost_windows(&conn)
        .expect("a well-formed row at exactly the byte limit must read back normally")
        .windows;

    assert_eq!(
        rows.len(),
        1,
        "a command_json value of exactly {MAX_COMMAND_JSON_BYTES_EXPECTED} bytes must remain a \
         restore candidate: the limit rejects rows that exceed it, not rows that meet it \
         (boundary regression guard against an off-by-one `>=` rewrite)",
    );
}

#[test]
fn opening_a_store_creates_its_missing_parent_directories() {
    let db = temp_store_db("store-missing-parents");
    let nested = db
        .path
        .parent()
        .expect("the fixture database has a parent directory")
        .join("first-run")
        .join("data")
        .join("yagura.db");

    store::open_store(&nested).expect("open_store must create the missing parent directories");

    assert!(
        nested.is_file(),
        "the database file must exist at {nested:?}"
    );
}

// A connection that does not wait on a lock fails at once when another
// connection (a second daemon, the window table's writer) is writing the same file.
#[test]
fn every_store_connection_waits_on_a_locked_database_instead_of_failing_at_once() {
    let db = temp_store_db("store-busy-timeout");
    let busy_timeout = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("busy_timeout must be readable")
    };

    let read_write = store::open_migrated(&db.path).expect("open_migrated must succeed");
    assert!(busy_timeout(&read_write) > 0);
    drop(read_write);

    let read_only = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert!(busy_timeout(&read_only) > 0);
}

/// Every delivery state this build writes. A new variant stops the match from compiling,
/// which sends whoever adds it here to extend the list the schema contracts below check.
fn every_delivery_state() -> Vec<ChatDeliveryState> {
    use ChatDeliveryState::{
        Pending, Taken, UndeliveredExhausted, UndeliveredHalted, UndeliveredRestart,
        UndeliveredUnknown,
    };
    let all = [
        Pending,
        Taken,
        UndeliveredUnknown,
        UndeliveredHalted,
        UndeliveredExhausted,
        UndeliveredRestart,
    ];
    for state in all {
        match state {
            Pending | Taken | UndeliveredUnknown | UndeliveredHalted | UndeliveredExhausted
            | UndeliveredRestart => {}
        }
    }
    all.to_vec()
}

/// The delivery states 0.1.0 stored, which no build since writes or reads.
const RETIRED_DELIVERY_STATES: [&str; 5] = [
    "confirmed",
    "unconfirmed",
    "not_observed",
    "not_written",
    "write_failed",
];

/// The schema version just before the delivery table was tied to the current state
/// vocabulary.
const BEFORE_DELIVERY_STATE_CHECK: usize = 12;

/// The shipped schema accepts every state this build writes and refuses any other, so a
/// change to the vocabulary cannot reach the database without a migration. The control
/// shows the version before accepting the same write, so the refusal is the schema's.
#[test]
fn the_shipped_schema_accepts_only_the_delivery_states_this_build_writes() {
    const RETIRED: &str = "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms) \
         VALUES ('main', 1, 'w-retired', 'confirmed', 1000)";

    let control_db = temp_store_db("store-delivery-state-check-control");
    {
        let mut conn =
            rusqlite::Connection::open(&control_db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..BEFORE_DELIVERY_STATE_CHECK])
            .expect("the migrations before the state check must apply");
        conn.execute(RETIRED, []).expect(
            "without the state check the same write must be accepted, or this case proves \
             nothing about the check",
        );
    }

    let db = temp_store_db("store-delivery-state-check");
    let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
    store::apply_migrations(&mut conn, store::MIGRATIONS)
        .expect("the shipped migrations must apply to a fresh database");

    for state in every_delivery_state() {
        conn.execute(
            "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms) \
             VALUES ('main', 1, ?1, ?1, 1000)",
            rusqlite::params![state.as_str()],
        )
        .unwrap_or_else(|e| panic!("the state {} must be accepted: {e}", state.as_str()));
    }
    assert!(
        conn.execute(RETIRED, []).is_err(),
        "a state this build does not write must be refused by the database, but the write \
         was accepted"
    );
}

/// A database written by 0.1.0 holds deliveries in the retired vocabulary. Migrating it
/// removes exactly those rows: their messages stay, and every row in the current
/// vocabulary is carried across unchanged.
#[test]
fn migrating_removes_deliveries_in_the_retired_vocabulary_and_keeps_the_rest() {
    let db = temp_store_db("store-delivery-retired-states");
    let current: Vec<&'static str> = every_delivery_state()
        .into_iter()
        .map(|state| state.as_str())
        .collect();
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..BEFORE_DELIVERY_STATE_CHECK])
            .expect("the migrations before the state check must apply");
        conn.execute(
            "INSERT INTO chat_message \
             (room_id, seq, at_ms, from_kind, from_window_id, from_name, body, mentions_json, \
              broadcast, silence_noted) \
             VALUES ('main', 1, 1000, 'user', NULL, 'user', 'kept', \
                     '{\"targets\":[],\"user\":false}', 0, 0)",
            [],
        )
        .expect("seeding the message must succeed");
        for state in RETIRED_DELIVERY_STATES.iter().chain(current.iter()) {
            conn.execute(
                "INSERT INTO chat_delivery (room_id, seq, window_id, state, at_ms) \
                 VALUES ('main', 1, ?1, ?1, 1000)",
                rusqlite::params![state],
            )
            .expect("seeding a delivery row must succeed");
        }

        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("a database holding retired states must still migrate");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let mut stmt = conn
        .prepare(
            "SELECT state FROM chat_delivery WHERE room_id = 'main' AND seq = 1 ORDER BY state",
        )
        .expect("the delivery query must prepare");
    let states: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .expect("the delivery query must run")
        .map(|row| row.expect("a delivery row must decode"))
        .collect();
    let mut expected: Vec<String> = current.iter().map(|s| (*s).to_string()).collect();
    expected.sort();
    assert_eq!(
        states, expected,
        "only the rows in the retired vocabulary may go; every current-state row must stay"
    );

    let bodies: Vec<String> = conn
        .prepare("SELECT body FROM chat_message WHERE room_id = 'main'")
        .expect("the message query must prepare")
        .query_map([], |row| row.get(0))
        .expect("the message query must run")
        .map(|row| row.expect("a message row must decode"))
        .collect();
    assert_eq!(
        bodies,
        vec!["kept".to_string()],
        "removing a message's delivery records must leave the message itself"
    );
}

/// Rebuilding the delivery table for the state check keeps its columns, and a database
/// upgraded onto it matches one built in one go.
#[test]
fn rebuilding_the_delivery_table_for_the_state_check_keeps_its_columns() {
    let (_fresh_db, fresh) = migrated_readonly("store-state-rebuild-fresh", &[store::MIGRATIONS]);
    let (_upgraded_db, upgraded) = migrated_readonly(
        "store-state-rebuild-upgraded",
        &[
            &store::MIGRATIONS[..BEFORE_DELIVERY_STATE_CHECK],
            store::MIGRATIONS,
        ],
    );
    let (_previous_db, previous) = migrated_readonly(
        "store-state-rebuild-previous",
        &[&store::MIGRATIONS[..BEFORE_DELIVERY_STATE_CHECK]],
    );

    assert_eq!(
        read_schema(&fresh),
        read_schema(&upgraded),
        "a database built in one go and one upgraded from the version before must land on \
         the identical schema"
    );
    assert_eq!(
        table_columns(&previous, "chat_delivery"),
        table_columns(&fresh, "chat_delivery"),
        "the rebuilt delivery table must keep every column unchanged"
    );
}

/// A database at v13 already holds chat history; migration 014 must seed each room's
/// numbering from the highest seq it has, so no number is handed out twice afterwards.
#[test]
fn migration_014_seeds_chat_seq_with_each_rooms_highest_seq() {
    let db = temp_store_db("store-chat-seq-v14");
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..13])
            .expect("the first thirteen migrations must apply");
        conn.execute_batch(
            "INSERT INTO chat_message (room_id, seq, at_ms, from_kind, from_name, body, mentions_json) \
             VALUES ('main', 1, 10, 'user', 'u', 'a', '{}'), \
                    ('main', 3, 30, 'user', 'u', 'b', '{}'), \
                    ('r-a', 7, 70, 'user', 'u', 'c', '{}');",
        )
        .expect("seeding v13 history must succeed");
        store::apply_migrations(&mut conn, store::MIGRATIONS)
            .expect("the rest of the shipped series must apply on top of v13");
    }

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    let mut stmt = conn
        .prepare("SELECT room_id, last_seq FROM chat_seq ORDER BY room_id")
        .expect("chat_seq must exist after migration 014");
    let rows: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("the chat_seq query must run")
        .map(|r| r.expect("chat_seq row must decode"))
        .collect();
    assert_eq!(
        rows,
        vec![("main".to_string(), 3), ("r-a".to_string(), 7)],
        "each room's counter starts at its highest stored seq"
    );
}

/// Migration 031 drops a task's stored report path, which the daemon never
/// opened, and a report kept in a parent's inbox with a `path` key still reads.
#[test]
fn a_report_stored_with_a_path_at_v30_reads_with_no_attachment_after_migration_031() {
    let db = temp_store_db("store-report-path-v30");
    let report_json = "{\"from_window_id\":\"w-old\",\"from_name\":\"old\",\
         \"outcome\":\"failed\",\"summary\":\"old summary\",\"path\":\"C:/out/r.txt\",\
         \"task\":null,\"at_ms\":2000}";
    {
        let mut conn = rusqlite::Connection::open(&db.path).expect("a seed connection must open");
        store::apply_migrations(&mut conn, &store::MIGRATIONS[..30])
            .expect("the first thirty migrations must apply");
        conn.execute_batch(
            "INSERT INTO plan (plan_id, title, cwd, owner_window, created_at, updated_at) \
             VALUES ('p-legacy', 'legacy', 'C:/work', NULL, 1000, 1000); \
             INSERT INTO plan_task (plan_id, task_id, seq, title, report_outcome, \
             report_summary, report_path, reported_at) \
             VALUES ('p-legacy', 't1', 0, 'old task', 'failed', 'old summary', \
             'C:/out/r.txt', 2000); \
             INSERT INTO windows (window_id, name, cwd, command_json, credentials, state) \
             VALUES ('w-parent', 'parent', 'C:/work', '[\"cmd.exe\"]', 'env', 'lost');",
        )
        .expect("seeding v30 rows must succeed");
        conn.execute(
            "INSERT INTO report_parcels (window_id, seq, report_json) VALUES ('w-parent', 0, ?1)",
            [report_json],
        )
        .expect("seeding a kept report must succeed");
    }

    let ledger = yagura_daemon::plan_store::PlanStore::open(&db.path)
        .expect("opening a v30 store must migrate it");
    let plan = ledger
        .get_plan("p-legacy")
        .expect("get_plan must not error")
        .expect("the plan survives the migration");
    let report = plan.tasks[0]
        .report
        .as_ref()
        .expect("the task keeps its report");
    assert_eq!(report.summary, "old summary");
    assert_eq!(report.attachment_id, None);
    assert_eq!(plan.tasks[0].instruction_attachment_id, None);

    let conn = store::open_readonly(&db.path).expect("open_readonly must succeed");
    assert!(
        !column_names(&conn, "plan_task").contains(&"report_path".to_string()),
        "migration 031 must drop the report path"
    );
    let kept: String = conn
        .query_row(
            "SELECT report_json FROM report_parcels WHERE window_id = 'w-parent'",
            [],
            |row| row.get(0),
        )
        .expect("the kept report stays");
    let kept: yagura_protocol::ReceivedReport =
        serde_json::from_str(&kept).expect("a report kept with a path key must still read");
    assert_eq!(kept.summary, "old summary");
    assert_eq!(kept.attachment_id, None);

    let conn = rusqlite::Connection::open(&db.path).expect("a writing connection must open");
    conn.execute(
        "INSERT INTO attachment (attachment_id, writer_window, body, bytes) \
         VALUES ('a-new', 'w-parent', x'61', 1)",
        [],
    )
    .expect("an attachment needs no sealed value");
    let sealed: i64 = conn
        .query_row("SELECT sealed FROM attachment", [], |row| row.get(0))
        .expect("the attachment reads back");
    assert_eq!(sealed, 0, "a new attachment takes appends");
    assert!(
        conn.execute("UPDATE attachment SET sealed = 2", [])
            .is_err(),
        "sealed is 0 or 1"
    );
}
