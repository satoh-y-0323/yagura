//! IPC handlers for `list_mcp_registrations` (one row per profile that
//! describes how to register the daemon's own MCP bridge with its CLI, plus
//! one [`DaemonMessage::McpRegistrationStatus`] push per row read from the
//! CLI itself) and `run_mcp_registration` (registers, updates or removes one
//! profile's registration, pushing one
//! [`DaemonMessage::McpRegistrationResult`] when it finishes). Every
//! registration child is started through [`pty::spawn_one_shot`],
//! the same one-shot capture a window's model-choices listing uses.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value as JsonValue;
use tokio::sync::Semaphore;
use tokio::time::Instant;
use yagura_protocol::{
    DaemonMessage, DaemonPush, McpRegistrationAction, McpRegistrationCommand, McpRegistrationEntry,
    McpRegistrationRow, McpRegistrationState, McpRegistrationStatusInfo, McpRegistrationStep,
    McpRegistrationTomlSet, McpRegistrationTomlValue, McpRunningChange,
};

use crate::approval::ApprovalBroker;
use crate::config::{DaemonConfig, REPORT_EXE_NAME, ReportView};
use crate::control;
use crate::host_paths::{FileTools, HostPaths};
use crate::json_entry;
use crate::mcp_registration;
use crate::model_choices::parse_json_document;
use crate::profile;
use crate::pty;
use crate::toml_set;
use crate::window::{CliInjection, InjectionKind};

use super::listing_turn::ListingTarget;
use super::mcp_change::{McpChangeLedger, McpChangeOutcome};
use super::plan::{load_role_and_profile_state_blocking, unsupported_msg};
use super::{ConnectionState, Outbound, approver_only_msg, error_msg};

/// One row's registration table, together with everything a later state read
/// needs, kept apart from the wire row so a background read never re-parses
/// the profile it came from.
struct RowSource {
    profile: String,
    spec: mcp_registration::McpRegistrationSpec,
    target: mcp_registration::RegistrationTarget,
    launch_argv: Vec<String>,
    env: Vec<(OsString, OsString)>,
}

/// What [`build_listing`] (a blocking, filesystem-reading pass) produces: the
/// immediate wire answer, plus what each row's later state read needs.
struct ListingBuilt {
    bridge: Option<String>,
    rows: Vec<McpRegistrationRow>,
    sources: Vec<RowSource>,
}

/// What the two handlers share across connections: the slots that bound
/// their work and the record of the change in progress.
pub(super) struct RegistrationGates<'a> {
    /// Admits the profile reads a listing or a run starts with.
    pub(super) role_and_profile_reads: &'a Semaphore,
    /// Admits a listing's row reads, daemon-wide.
    pub(super) row_reads: &'a Arc<Semaphore>,
    /// Admits one change at a time, daemon-wide.
    pub(super) change_permits: &'a Arc<Semaphore>,
    /// Serializes every write of the registrations' settings files.
    pub(super) writes: &'a Arc<Semaphore>,
    /// The change running now, or the last that finished.
    pub(super) changes: &'a McpChangeLedger,
    /// Where a finished change's result is pushed.
    pub(super) broker: &'a Arc<ApprovalBroker>,
}

/// Answers `list_mcp_registrations`: an immediate `mcp_registrations_listed`,
/// then one `mcp_registration_status` push per row, from a detached task
/// that outlives the request that started it (the same shape as
/// [`super::model::handle_list_model_choices`]).
///
/// A newer listing on the same connection cancels this one without waiting
/// for it: a row that has not taken its read slot yet never starts, and a
/// row already reading runs to its end but pushes nothing. Each row read
/// waits for one of `gates.row_reads` (sized by
/// [`DaemonConfig::mcp_registration_status_max_concurrent`] across the
/// daemon), so a cancelled listing's running reads keep their slots until
/// their children end. A row whose out-of-date entries are rewritten waits
/// for `gates.writes` the way a window launch does ([`reconcile_entries`]).
pub(super) async fn handle_list_mcp_registrations(
    config: &DaemonConfig,
    gates: &RegistrationGates<'_>,
    outbound: &Arc<Outbound>,
    state: &mut ConnectionState,
    request_id: u64,
) {
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }
    if !profile::has_profile_source(config) {
        outbound.reply(&unsupported_msg());
        return;
    }
    // The rows name the daemon's copy; this is a moment to place it.
    let report = crate::config::ensure(config).await;
    let turn = state.listings.begin(ListingTarget::McpRegistrations);

    let built = build_listing(config, &report, gates.role_and_profile_reads).await;

    outbound.reply(&DaemonMessage::McpRegistrationsListed {
        request_id,
        bridge: built.bridge.clone(),
        rows: built.rows,
        running: gates.changes.running(),
    });

    // No bridge beside this daemon: no state to read.
    let Some(bridge) = built.bridge else {
        return;
    };

    let config = config.clone();
    // The rows are pushes, not this request's answer: they carry no
    // correlation id.
    let connection = Arc::clone(outbound.connection());
    let row_permits = Arc::clone(gates.row_reads);
    let writes = Arc::clone(gates.writes);
    tokio::spawn(async move {
        // Never dropped before every row is done: dropping a `JoinSet` aborts
        // its tasks, which would cut a row's settings write short.
        let mut tasks = tokio::task::JoinSet::new();
        for source in built.sources {
            let row_permits = Arc::clone(&row_permits);
            let config = config.clone();
            let report = report.clone();
            let connection = Arc::clone(&connection);
            let bridge = bridge.clone();
            let writes = Arc::clone(&writes);
            let mut turn = turn.clone();
            tasks.spawn(async move {
                // A row read waits for a slot rather than being dropped: a
                // listing with more rows than the limit still pushes every
                // one of them, just not all at once.
                let Some(slot) = turn.take_slot(&row_permits).await else {
                    return;
                };
                let Some(_slot) = turn.confirm(slot) else {
                    return;
                };
                let status =
                    compute_status(&config, &report, &source, &bridge, Some(&writes)).await;
                if !turn.is_cancelled() {
                    connection.push(DaemonPush::McpRegistrationStatus { request_id, status });
                }
            });
        }
        while tasks.join_next().await.is_some() {}
    });
}

/// Reads the profiles directory and builds every row this host can register,
/// in the profile list's own order.
///
/// The profile listing itself is read through
/// [`load_role_and_profile_state_blocking`], which reaches `profile::list_profiles`
/// only through `RoleFiles` (`disallowed-methods` in `clippy.toml`) under
/// `role_and_profile_reads`; the
/// per-row read that follows (each row's own `[mcp_registration]` table) is a
/// second, unrelated pass of blocking file reads and runs on its own
/// blocking thread.
async fn build_listing(
    config: &DaemonConfig,
    report: &ReportView,
    role_and_profile_reads: &Semaphore,
) -> ListingBuilt {
    let bridge = config
        .mcp_bridge
        .as_ref()
        .and_then(|path| path.to_str())
        .map(str::to_string);
    let (_roles, profile_listing) =
        load_role_and_profile_state_blocking(config, role_and_profile_reads).await;

    let config = config.clone();
    let report = report.clone();
    let bridge_for_rows = bridge.clone();
    let (rows, sources) = tokio::task::spawn_blocking(move || {
        build_rows(
            &config,
            &report,
            profile_listing,
            bridge_for_rows.as_deref(),
        )
    })
    .await
    // Unreachable in practice (`build_rows` does not panic); an empty
    // listing is reported rather than propagating a join error through a
    // type that carries none.
    .unwrap_or_default();

    ListingBuilt {
        bridge,
        rows,
        sources,
    }
}

/// Builds every row `profile_listing` carries a usable
/// [`mcp_registration::McpRegistrationSpec`] for. Blocking: run this off an
/// async runtime.
fn build_rows(
    config: &DaemonConfig,
    report: &ReportView,
    profile_listing: profile::ProfileListing,
    bridge: Option<&str>,
) -> (Vec<McpRegistrationRow>, Vec<RowSource>) {
    let target = mcp_registration::RegistrationTarget::for_instance(config.instance_id.as_deref());

    let mut rows = Vec::new();
    let mut sources = Vec::new();
    for entry in profile_listing.profiles {
        let Some((spec, env)) = row_essentials(config, &entry.id) else {
            continue;
        };

        // A probed row's bridge is not known before its probe runs, so the
        // listing keeps the `{bridge}` placeholder even when this daemon's
        // own bridge is known.
        let bridge_for_listing = if spec.converts_paths() { None } else { bridge };
        let (add, remove) =
            row_commands(&spec, &target, &entry.command, bridge_for_listing).unzip();
        let toml_set = spec
            .toml_set()
            .map(|toml_set| to_wire_toml_set(toml_set, &target));
        let entries = entries_preview(config, report, &spec, &target, bridge_for_listing);

        rows.push(McpRegistrationRow {
            profile: entry.id.clone(),
            display_name: entry.display_name.clone(),
            group: spec.group().map(str::to_string),
            add,
            remove,
            toml_set,
            entries,
            notice: spec.notice().map(str::to_string),
        });

        sources.push(RowSource {
            profile: entry.id,
            spec,
            target: target.clone(),
            launch_argv: entry.command,
            env,
        });
    }

    (rows, sources)
}

/// Reads `profile_id`'s file again (the listing pass that produced its
/// [`profile::ProfileEntry`] does not keep the parsed [`profile::Profile`])
/// and resolves its registration table and environment -- the two pieces
/// both [`build_rows`] and [`resolve_row_source`] need beyond what
/// [`profile::list_profiles`] already gave them. `None` when the profile
/// cannot be read again, or resolves to no usable
/// [`mcp_registration::McpRegistrationSpec`].
fn row_essentials(
    config: &DaemonConfig,
    profile_id: &str,
) -> Option<(
    mcp_registration::McpRegistrationSpec,
    Vec<(OsString, OsString)>,
)> {
    let listed = profile::read_listed_profile(config, profile_id)?;
    let spec = listed
        .profile
        .mcp_registration
        .clone()
        .filter(|spec| spec.registers_on(config.host_os))?;
    let env = listed
        .profile
        .env
        .iter()
        .map(|(key, value)| (OsString::from(key), OsString::from(value)))
        .collect();
    Some((spec, env))
}

/// Finds and builds the one row `profile_id` names, the same way each of
/// [`build_rows`]'s rows is. `None` when [`profile::list_profiles`] does not
/// report the id (unknown, disabled by its own character set, or excluded
/// for this host) or the profile resolves to no usable registration table;
/// the caller answers either case alike (`invalid_argument`), rather than
/// letting a caller distinguish "no such profile" from "no registration
/// table" over an otherwise-unauthenticated-feeling channel.
async fn resolve_row_source(
    config: &DaemonConfig,
    role_and_profile_reads: &Semaphore,
    profile_id: &str,
) -> Option<RowSource> {
    let target = mcp_registration::RegistrationTarget::for_instance(config.instance_id.as_deref());
    let (_roles, profile_listing) =
        load_role_and_profile_state_blocking(config, role_and_profile_reads).await;
    let config = config.clone();
    let profile_id = profile_id.to_string();
    tokio::task::spawn_blocking(move || {
        let entry = profile_listing
            .profiles
            .into_iter()
            .find(|entry| entry.id == profile_id)?;
        let (spec, env) = row_essentials(&config, &entry.id)?;
        Some(RowSource {
            profile: entry.id,
            spec,
            target,
            launch_argv: entry.command,
            env,
        })
    })
    .await
    // Unreachable in practice (the closure above does not panic); treated
    // as "no such row" rather than propagating a join error through a type
    // that carries none.
    .unwrap_or(None)
}

/// Renders one row's `add` and `remove` commands, prefixed with
/// `launch_argv` (the CLI's own launch command), the way every registration
/// child is started. `bridge` is `None` while the bridge this row would
/// register is not yet known here -- no configured bridge, or a row whose
/// probe has not run -- which keeps the `{bridge}` placeholder in the
/// rendered `add` rather than guessing at it. `None` for a row whose CLI has
/// no such commands.
fn row_commands(
    spec: &mcp_registration::McpRegistrationSpec,
    target: &mcp_registration::RegistrationTarget,
    launch_argv: &[String],
    bridge: Option<&str>,
) -> Option<(McpRegistrationCommand, McpRegistrationCommand)> {
    if !spec.has_commands() {
        return None;
    }
    let program_at = program_at_for(launch_argv);
    let bridge = bridge.unwrap_or("{bridge}");
    let add = McpRegistrationCommand {
        argv: full_argv(launch_argv, spec.render_add_lossy(target, bridge)),
        program_at,
    };
    let remove = McpRegistrationCommand {
        argv: full_argv(launch_argv, spec.render_remove(target)),
        program_at,
    };
    Some((add, remove))
}

/// `launch_argv` followed by `rendered`, as a run that opens no window runs
/// it ([`profile::without_door`]).
fn full_argv(launch_argv: &[String], rendered: Vec<String>) -> Vec<String> {
    let mut argv = profile::without_door(launch_argv.to_vec());
    argv.extend(rendered);
    argv
}

/// The index in `launch_argv` at which the CLI's own executable starts, once
/// `launch_argv` (the profile's launch command) precedes a rendered `add` /
/// `remove` argv (the same convention `full_argv` follows).
fn program_at_for(launch_argv: &[String]) -> u32 {
    // A whole `{daemon}` after the CLI is its launch statement's argument.
    let doors = launch_argv
        .iter()
        .rev()
        .take_while(|arg| *arg == profile::DAEMON_PLACEHOLDER)
        .count();
    u32::try_from(launch_argv.len().saturating_sub(doors + 1)).unwrap_or(u32::MAX)
}

/// `spec`'s settings-file edit, for display: the values in TOML notation, in
/// key order.
fn to_wire_toml_set(
    spec: &mcp_registration::TomlSetSpec,
    target: &mcp_registration::RegistrationTarget,
) -> McpRegistrationTomlSet {
    let mut values: Vec<McpRegistrationTomlValue> = spec
        .values()
        .iter()
        .map(|(key, value)| McpRegistrationTomlValue {
            key: key.clone(),
            value: value.to_string(),
        })
        .collect();
    values.sort_by(|a, b| a.key.cmp(&b.key));
    McpRegistrationTomlSet {
        file: spec.file().to_string(),
        table: spec.table(target),
        values,
    }
}

/// The entries `spec` owns in its settings files, for display: each as
/// registration would write it on this host. A row whose daemon path is
/// converted by its probe keeps the `{daemon}` placeholder, as its `add`
/// keeps `{bridge}`; `bridge` is `None` while the bridge is not known.
fn entries_preview(
    config: &DaemonConfig,
    report: &ReportView,
    spec: &mcp_registration::McpRegistrationSpec,
    target: &mcp_registration::RegistrationTarget,
    bridge: Option<&str>,
) -> Vec<McpRegistrationEntry> {
    let daemon = if spec.converts_paths() {
        None
    } else {
        hook_daemon_path(report).ok().flatten()
    };
    let context = EditContext {
        target: target.clone(),
        os: config.host_os,
        daemon,
        bridge: bridge.map(str::to_string),
        shared: SharedRemoval::Unchecked,
    };
    SettingsEdit::of(spec, target)
        .iter()
        .flat_map(|edit| edit.preview(&context))
        .collect()
}

/// [`mcp_registration::RegistrationState`] as the wire enum.
fn to_wire_state(state: mcp_registration::RegistrationState) -> McpRegistrationState {
    match state {
        mcp_registration::RegistrationState::Registered => McpRegistrationState::Registered,
        mcp_registration::RegistrationState::Differs => McpRegistrationState::Differs,
        mcp_registration::RegistrationState::NotRegistered => McpRegistrationState::NotRegistered,
        mcp_registration::RegistrationState::NotInstalled => McpRegistrationState::NotInstalled,
        mcp_registration::RegistrationState::Unknown => McpRegistrationState::Unknown,
    }
}

/// Reads one row's registration state from its own CLI: a probe first (when
/// the row has one), then the status itself, both under `config`'s limits.
/// A registration another value holds the claim of is marked as refused.
///
/// With `writes` (a listing), out-of-date entries this instance consented to
/// are rewritten first; a Register / Update reads its own result without.
async fn compute_status(
    config: &DaemonConfig,
    report: &ReportView,
    source: &RowSource,
    bridge: &str,
    writes: Option<&Semaphore>,
) -> McpRegistrationStatusInfo {
    let mut status = compute_state(config, report, source, bridge, writes).await;
    if let ClaimCheck::Held(pointer) = check_claim(config, source).await {
        status.refused_by_claim = Some(pointer);
    }
    status
}

async fn compute_state(
    config: &DaemonConfig,
    report: &ReportView,
    source: &RowSource,
    bridge: &str,
    writes: Option<&Semaphore>,
) -> McpRegistrationStatusInfo {
    let (derived, observed_bridge) = registration_status(config, source, bridge).await;
    // `with_entries_status` leaves every state but registered or differing as it is.
    let derived =
        with_entries_status(config, report, source, derived, &observed_bridge, writes).await;
    build_status_info(source, derived, &observed_bridge)
}

/// What `source`'s CLI says about this daemon's registration, from its probe
/// and its own status command alone (the entries the row owns are not read),
/// with the bridge path as the row's own environment sees it.
async fn registration_status(
    config: &DaemonConfig,
    source: &RowSource,
    bridge: &str,
) -> (mcp_registration::DerivedStatus, String) {
    let observed =
        |observation: mcp_registration::StatusObservation| derive(source, &observation, bridge);
    // Only these two outcomes go on to read the CLI's own status; the rest are
    // answered by the probe alone, with the bridge path as it was given.
    let observed_bridge = match resolve_probe(config, source, bridge).await {
        ProbeOutcome::NoProbe => bridge.to_string(),
        ProbeOutcome::Bridge(probed) => probed,
        ProbeOutcome::Refused(reason) => return (refused_status(reason), bridge.to_string()),
        ProbeOutcome::NotInstalled => {
            let derived = observed(mcp_registration::StatusObservation::NotInstalled);
            return (derived, bridge.to_string());
        }
        ProbeOutcome::Unusable => {
            return (
                mcp_registration::probe_output_unusable(),
                bridge.to_string(),
            );
        }
        ProbeOutcome::TimedOut => {
            let derived = observed(mcp_registration::StatusObservation::TimedOut);
            return (derived, bridge.to_string());
        }
        ProbeOutcome::OutputTooLarge => {
            let derived = observed(mcp_registration::StatusObservation::OutputTooLarge);
            return (derived, bridge.to_string());
        }
    };
    let derived = match read_status_observation(config, source).await {
        Ok(observation) => derive(source, &observation, &observed_bridge),
        Err(reason) => refused_status(reason),
    };
    (derived, observed_bridge)
}

/// `derived`, with the entries the row owns (a `toml_set`'s `entries`, a
/// `json_entry`) read back from their settings files: a row the CLI reports
/// as registered (or differing) also differs while one of them is missing or
/// changed, and is unknown when a file cannot be read. Any other state is
/// left as it is.
///
/// With `writes`, out-of-date entries this instance's registration consented
/// to are rewritten first ([`reconcile_entries`]), and what is read back
/// afterwards is merged the same way: a bridge that differs still shows.
async fn with_entries_status(
    config: &DaemonConfig,
    report: &ReportView,
    source: &RowSource,
    mut derived: mcp_registration::DerivedStatus,
    bridge: &str,
    writes: Option<&Semaphore>,
) -> mcp_registration::DerivedStatus {
    if !source.spec.owns_entries(config.host_os) {
        return derived;
    }
    if !matches!(
        derived.state,
        mcp_registration::RegistrationState::Registered
            | mcp_registration::RegistrationState::Differs
    ) {
        return derived;
    }
    let row = RowFiles::of(source, report);
    let read = match writes {
        Some(writes) => {
            let reconciled = reconcile_entries(
                config,
                writes,
                &source.profile,
                row,
                &source.target,
                Some(bridge),
            )
            .await;
            if let Rewrite::Failed(reason) = reconciled.rewrite {
                tracing::warn!(
                    profile = %source.profile,
                    reason,
                    "could not rewrite this instance's out-of-date registration entries; register \
                     the CLI again to restore them"
                );
            }
            reconciled.read
        }
        None => {
            read_entries(config, row, &source.target, Some(bridge))
                .await
                .read
        }
    };
    match read {
        EntriesRead::Hold => {}
        EntriesRead::Differ(labels) => {
            derived.state = mcp_registration::RegistrationState::Differs;
            derived.differs_in.extend(labels);
        }
        EntriesRead::Unreadable => {
            derived = refused_status("the settings file could not be read");
        }
    }
    derived
}

/// Reads the entries `spec` owns from their settings files the way a status
/// reads them, rewriting them first when they are out of date and this
/// instance's registration is there ([`reconcile_entries`]). A launch counts
/// on the CLI running yagura's hooks only while they all hold: the entries
/// are either the hooks themselves or what the CLI needs before it runs
/// injected ones. Reading the files -- not the CLI's own status command --
/// keeps the check to one file read per owned file on the host.
pub(super) async fn read_launch_entries(
    config: &DaemonConfig,
    report: &ReportView,
    writes: &Semaphore,
    profile: &str,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
) -> Reconciled {
    let target = mcp_registration::RegistrationTarget::for_instance(config.instance_id.as_deref());
    reconcile_entries(
        config,
        writes,
        profile,
        RowFiles { spec, env, report },
        &target,
        None,
    )
    .await
}

/// What reading a row's owned entries back found.
pub(super) enum EntriesRead {
    Hold,
    /// A file, or entries of it, are missing or hold other values: the
    /// labels of the edits that differ.
    Differ(Vec<String>),
    Unreadable,
}

/// What [`reconcile_entries`] ended with: the entries as last read, and
/// whether they were rewritten.
pub(super) struct Reconciled {
    pub(super) read: EntriesRead,
    pub(super) rewrite: Rewrite,
}

/// Whether out-of-date entries were written back as current.
pub(super) enum Rewrite {
    /// Nothing differed, or nothing could be read.
    NotNeeded,
    /// No key of this instance's is in the files: the user never registered
    /// it, or removed it, so nothing is written.
    NotConsented,
    Done,
    /// They were not written, or do not read back as written: the fixed
    /// reason.
    Failed(&'static str),
}

const REASON_CLAIM_HELD: &str = "the claimed entry holds another value";
const REASON_CLAIM_UNREAD: &str = "the file holding the claim was not read";
const REASON_NO_WRITE_SLOT: &str = "no slot to write them in";
const REASON_NOT_WRITTEN: &str = "the entries could not be written";
const REASON_DOES_NOT_HOLD: &str = "the rewritten entries do not read back as written";

/// Reads the row's owned entries and, when they are out of date, rewrites
/// them as Register would -- the owned entries alone ([`SetScope::OwnedEntries`]),
/// no `add` or `remove` -- then reads them back. Written only with consent:
/// a key this instance's Remove takes out is in the files
/// ([`SettingsEdit::holds_instance_key`]), and the claim, if any, is free.
///
/// The write waits for `writes` (the slot a user's Register / Update / Remove
/// also takes) for `config.mcp_listing_timeout` at most, and reads the files
/// again once it has it. Starts no process beyond the file reads and path
/// conversions a status read already makes.
async fn reconcile_entries(
    config: &DaemonConfig,
    writes: &Semaphore,
    profile: &str,
    row: RowFiles<'_>,
    target: &mcp_registration::RegistrationTarget,
    bridge: Option<&str>,
) -> Reconciled {
    let first = read_entries(config, row, target, bridge).await;
    if let Some(rewrite) = unwritten(&first) {
        return first.ended(rewrite);
    }
    let labels = match &first.read {
        EntriesRead::Differ(labels) => labels.join(","),
        _ => String::new(),
    };
    let Some(context) = first.context.clone() else {
        return first.ended(Rewrite::Failed(REASON_NOT_WRITTEN));
    };
    if row.spec.check_names_server().is_err() {
        return first.ended(Rewrite::Failed(mcp_registration::INSTANCE_NOT_CARRIED));
    }
    let Ok(Ok(_slot)) = tokio::time::timeout(config.mcp_listing_timeout, writes.acquire()).await
    else {
        return first.ended(Rewrite::Failed(REASON_NO_WRITE_SLOT));
    };
    // Another launch, or the user's own change, may have written them meanwhile.
    let again = read_entries_with(config, row, context.clone()).await;
    if let Some(rewrite) = unwritten(&again) {
        return again.ended(rewrite);
    }
    let mut steps = Vec::new();
    let written = set_edits(config, row, &context, SetScope::OwnedEntries, &mut steps).await;
    let after = read_entries_with(config, row, context).await;
    match (written, &after.read) {
        (Ok(()), EntriesRead::Hold) => {
            tracing::info!(
                profile,
                entries = %labels,
                "rewrote this instance's out-of-date registration entries"
            );
            after.ended(Rewrite::Done)
        }
        (Ok(()), _) => after.ended(Rewrite::Failed(REASON_DOES_NOT_HOLD)),
        (Err(_), _) => after.ended(Rewrite::Failed(REASON_NOT_WRITTEN)),
    }
}

/// The one rule deciding whether a reading's entries are rewritten: `None`
/// to write them, otherwise what is reported instead.
fn unwritten(reading: &EntriesReading) -> Option<Rewrite> {
    if !matches!(reading.read, EntriesRead::Differ(_)) {
        return Some(Rewrite::NotNeeded);
    }
    if !reading.consented {
        return Some(Rewrite::NotConsented);
    }
    match reading.claim {
        ClaimRead::Free => None,
        ClaimRead::Held => Some(Rewrite::Failed(REASON_CLAIM_HELD)),
        ClaimRead::Unread => Some(Rewrite::Failed(REASON_CLAIM_UNREAD)),
    }
}

/// One read of a row's owned entries, with what deciding a rewrite needs
/// from the same contents.
struct EntriesReading {
    read: EntriesRead,
    /// Whether a file holds a key this instance's Remove takes out.
    consented: bool,
    claim: ClaimRead,
    /// What the entries were compared against: what writing them renders
    /// with. `None` when nothing was compared.
    context: Option<EditContext>,
}

/// The claim as the reading found it.
#[derive(Debug, Clone, Copy)]
enum ClaimRead {
    /// There is no claim, or its entry is absent or holds this value.
    Free,
    Held,
    /// The file holding the claim is not among the files read; nothing is
    /// written rather than writing without knowing.
    Unread,
}

impl EntriesReading {
    fn settled(read: EntriesRead) -> Self {
        Self {
            read,
            consented: false,
            claim: ClaimRead::Unread,
            context: None,
        }
    }

    fn ended(self, rewrite: Rewrite) -> Reconciled {
        Reconciled {
            read: self.read,
            rewrite,
        }
    }
}

/// `bridge` is the path to the bridge the entries are compared against, as
/// the row's environment sees it; `None` resolves the configured one.
async fn read_entries(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    target: &mcp_registration::RegistrationTarget,
    bridge: Option<&str>,
) -> EntriesReading {
    match entries_context(config, row, target, bridge).await {
        Ok(Some(context)) => read_entries_with(config, row, context).await,
        Ok(None) => EntriesReading::settled(EntriesRead::Hold),
        Err(()) => EntriesReading::settled(EntriesRead::Unreadable),
    }
}

/// What the row's owned entries on this host are rendered with: `Ok(None)`
/// when it owns none here, `Err` when a path they name cannot be converted.
async fn entries_context(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    target: &mcp_registration::RegistrationTarget,
    bridge: Option<&str>,
) -> Result<Option<EditContext>, ()> {
    let os = config.host_os;
    let edits: Vec<SettingsEdit> = SettingsEdit::of(row.spec, target)
        .into_iter()
        .filter(|edit| edit.owns_entries_on(os))
        .collect();
    if edits.is_empty() {
        return Ok(None);
    }
    let daemon = if names_daemon(os, row.spec, target) {
        resolve_status_daemon(config, row.report, row.spec, row.env).await?
    } else {
        None
    };
    let bridge = match bridge {
        Some(bridge) => Some(bridge.to_string()),
        None if edits.iter().any(|edit| edit.names_bridge(os)) => {
            resolve_status_bridge(config, row.spec, row.env).await?
        }
        None => None,
    };
    Ok(Some(EditContext {
        target: target.clone(),
        os,
        daemon,
        bridge,
        shared: SharedRemoval::Unchecked,
    }))
}

/// Reads each file holding the row's owned entries once, and decides from
/// those contents alone whether the entries hold, whether this instance's
/// key is there, and whether the claim is free.
async fn read_entries_with(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    context: EditContext,
) -> EntriesReading {
    let os = context.os;
    let target = &context.target;
    let edits: Vec<SettingsEdit> = SettingsEdit::of(row.spec, target)
        .into_iter()
        .filter(|edit| edit.owns_entries_on(os))
        .collect();
    let absent_exit = row.spec.files_absent_exit();
    let has_claim = row
        .spec
        .json_entry()
        .and_then(mcp_registration::JsonEntrySpec::claim)
        .is_some();
    let mut claim = if has_claim {
        ClaimRead::Unread
    } else {
        ClaimRead::Free
    };
    let places = row.spec.registration_places(target, os);
    let mut consented = false;
    let mut differ = Vec::new();
    for edit in &edits {
        let Ok(observation) = read_file_observation(config, row.spec, row.env, edit.file()).await
        else {
            return EntriesReading::settled(EntriesRead::Unreadable);
        };
        let content = match observation {
            mcp_registration::StatusObservation::FileMissing => None,
            mcp_registration::StatusObservation::Exited { code, .. }
                if absent_exit.is_some() && code == absent_exit =>
            {
                None
            }
            mcp_registration::StatusObservation::Exited {
                code: Some(0),
                stdout,
                ..
            } => match String::from_utf8(stdout) {
                Ok(text) => Some(text),
                Err(_) => return EntriesReading::settled(EntriesRead::Unreadable),
            },
            _ => return EntriesReading::settled(EntriesRead::Unreadable),
        };
        let holds = match content
            .as_deref()
            .map(|text| edit.entries_hold(&context, text))
        {
            None => false,
            Some(Ok(holds)) => holds,
            // No daemon path the entries could name: they cannot hold.
            Some(Err(EditError::NoDaemon | EditError::NoBridge)) => false,
            Some(Err(_)) => return EntriesReading::settled(EntriesRead::Unreadable),
        };
        if let Some(text) = content.as_deref() {
            consented |= edit.holds_instance_key(places.as_deref(), target, os, text);
        }
        if let Some(file_claim) = edit.claim() {
            claim = match content.as_deref().map(parse_json_document) {
                None => ClaimRead::Free,
                Some(Some(document)) if file_claim.is_held_by_another(&document) => ClaimRead::Held,
                Some(Some(_)) => ClaimRead::Free,
                Some(None) => return EntriesReading::settled(EntriesRead::Unreadable),
            };
        }
        if !holds {
            differ.push(edit.entries_label(target, os).unwrap_or_default());
        }
    }
    EntriesReading {
        read: if differ.is_empty() {
            EntriesRead::Hold
        } else {
            EntriesRead::Differ(differ)
        },
        consented,
        claim,
        context: Some(context),
    }
}

/// The daemon path an owned entry names, as the row's own environment sees
/// it, for reading a status: `Ok(None)` when there is none to name, `Err`
/// when the row's probe could not convert it.
async fn resolve_status_daemon(
    config: &DaemonConfig,
    report: &ReportView,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
) -> Result<Option<String>, ()> {
    // A path the entries cannot carry is read as entries that cannot hold.
    let Ok(Some(daemon)) = hook_daemon_path(report) else {
        return Ok(None);
    };
    match probe_path(config, spec, env, &daemon).await {
        ProbeOutcome::NoProbe => Ok(Some(daemon)),
        ProbeOutcome::Bridge(converted) => {
            Ok(usable_in_hook_command(&converted).then_some(converted))
        }
        _ => Err(()),
    }
}

/// The bridge an owned entry names, as the row's own environment sees it, for
/// reading a status: `Ok(None)` when none is configured, `Err` when the row's
/// probe could not convert it.
async fn resolve_status_bridge(
    config: &DaemonConfig,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
) -> Result<Option<String>, ()> {
    let Some(bridge) = config.mcp_bridge.as_deref().and_then(Path::to_str) else {
        return Ok(None);
    };
    match probe_path(config, spec, env, bridge).await {
        ProbeOutcome::NoProbe => Ok(Some(bridge.to_string())),
        ProbeOutcome::Bridge(converted) => Ok(Some(converted)),
        _ => Err(()),
    }
}

/// The daemon's own copy in the report folder, the one a hook command runs,
/// by the one name both writing an entry and reading it back use: `Ok(None)`
/// when there is no report folder. The name is the same whether or not the
/// copy stands there yet: an entry never changes the name it points at.
///
/// A path holding whitespace is named by [`yagura_os::spaceless_path`], since
/// a CLI escapes any quotes around it. `Err` when no such name exists, or the
/// path cannot be written into a command unquoted for another reason.
fn hook_daemon_path(report: &ReportView) -> Result<Option<String>, String> {
    let Some(dir) = report.folder.as_ref() else {
        return Ok(None);
    };
    let path =
        yagura_os::spaceless_path(&dir.join(REPORT_EXE_NAME)).map_err(|err| err.to_string())?;
    if usable_in_hook_command(&path) {
        Ok(Some(path))
    } else {
        Err(HOOK_DAEMON_NEEDS_QUOTING.to_string())
    }
}

const HOOK_DAEMON_NEEDS_QUOTING: &str =
    "the daemon's path holds a character a hook command would need quoted";

/// Whether `path` can start a hook command as is. The CLI hands the command
/// to a shell (`sh -c`, `cmd /c`), and how it would quote is not known, so a
/// path that needs quoting is not written at all.
fn usable_in_hook_command(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(char::is_whitespace)
        && !yagura_os::program::contains_cmd_metacharacter(path)
        && !path.contains(['\'', '`', '$'])
}

/// A row whose status command was refused before it started
/// ([`profile::resolve_spawn_argv`]): nothing was read, so the state is
/// unknown, with the refusal's own fixed reason.
fn refused_status(reason: &str) -> mcp_registration::DerivedStatus {
    mcp_registration::DerivedStatus {
        state: mcp_registration::RegistrationState::Unknown,
        differs_in: Vec::new(),
        reason: Some(reason.to_string()),
    }
}

/// [`mcp_registration::derive_status`], filled in with `source`'s own spec
/// and target.
fn derive(
    source: &RowSource,
    observation: &mcp_registration::StatusObservation,
    bridge: &str,
) -> mcp_registration::DerivedStatus {
    mcp_registration::derive_status(
        &source.spec,
        observation,
        &source.target,
        bridge,
        yagura_os::program::Platform::host(),
    )
}

/// The wire reply for `derived`, carrying `add` and `remove` rendered with
/// `observed_bridge` (a probed row's own environment path once its probe has
/// run, otherwise the bridge this daemon would register).
fn build_status_info(
    source: &RowSource,
    derived: mcp_registration::DerivedStatus,
    observed_bridge: &str,
) -> McpRegistrationStatusInfo {
    let (add, remove) = row_commands(
        &source.spec,
        &source.target,
        &source.launch_argv,
        Some(observed_bridge),
    )
    .unzip();
    McpRegistrationStatusInfo {
        profile: source.profile.clone(),
        state: to_wire_state(derived.state),
        differs_in: derived.differs_in,
        reason: derived.reason,
        add,
        remove,
        refused_by_claim: None,
    }
}

/// What converting a path through a profile's `[host_paths]` came back with.
enum ProbeOutcome {
    /// The row has no probe; `bridge` is used as given.
    NoProbe,
    /// The probe succeeded: this environment's own path to the bridge.
    Bridge(String),
    /// The probe was refused before it started, with this fixed reason.
    Refused(&'static str),
    /// The probe could not be run, or exited unsuccessfully.
    NotInstalled,
    /// The probe exited successfully, but its output was not a usable path.
    Unusable,
    TimedOut,
    OutputTooLarge,
}

/// Converts `bridge` through `source`'s `[host_paths]`, when its profile has
/// one.
async fn resolve_probe(config: &DaemonConfig, source: &RowSource, bridge: &str) -> ProbeOutcome {
    probe_path(config, &source.spec, &source.env, bridge).await
}

/// Converts `path` through `spec`'s `[host_paths]`, when its profile has one:
/// the same conversion serves every daemon-side path a row writes into its
/// CLI's environment.
async fn probe_path(
    config: &DaemonConfig,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
    path: &str,
) -> ProbeOutcome {
    let Some(argv) = spec.render_probe(path) else {
        return ProbeOutcome::NoProbe;
    };
    run_conversion(config, argv, env, config.mcp_registration_timeout).await
}

/// Runs one `[host_paths]` conversion command and validates what it printed
/// ([`mcp_registration::validate_probe_output`]): the one way both a
/// registration and a launch turn a daemon-side path into the CLI's own.
async fn run_conversion(
    config: &DaemonConfig,
    argv: Vec<String>,
    env: &[(OsString, OsString)],
    timeout: std::time::Duration,
) -> ProbeOutcome {
    match run_captured_within(config, argv, env, None, timeout).await {
        SpawnOutcome::Refused(reason) => ProbeOutcome::Refused(reason),
        SpawnOutcome::SpawnFailed => ProbeOutcome::NotInstalled,
        SpawnOutcome::Exited { code, stdout, .. } => {
            if code != Some(0) {
                return ProbeOutcome::NotInstalled;
            }
            match mcp_registration::validate_probe_output(&stdout) {
                Some(path) => ProbeOutcome::Bridge(path),
                None => ProbeOutcome::Unusable,
            }
        }
        SpawnOutcome::TimedOut => ProbeOutcome::TimedOut,
        SpawnOutcome::OutputTooLarge => ProbeOutcome::OutputTooLarge,
    }
}

/// Reads `source`'s status: a command's output, or a settings file's
/// content, whichever [`mcp_registration::McpRegistrationSpec::render_status`]
/// says. `Err` carries the fixed reason a command was refused with before it
/// started.
async fn read_status_observation(
    config: &DaemonConfig,
    source: &RowSource,
) -> Result<mcp_registration::StatusObservation, &'static str> {
    match source.spec.render_status(&source.target) {
        mcp_registration::StatusPlan::Run(args) => {
            let argv = full_argv(&source.launch_argv, args);
            Ok(match run_captured(config, argv, &source.env, None).await {
                SpawnOutcome::Refused(reason) => return Err(reason),
                SpawnOutcome::SpawnFailed => mcp_registration::StatusObservation::NotInstalled,
                SpawnOutcome::Exited {
                    code,
                    stdout,
                    stderr,
                } => mcp_registration::StatusObservation::Exited {
                    code,
                    stdout,
                    stderr,
                },
                SpawnOutcome::TimedOut => mcp_registration::StatusObservation::TimedOut,
                SpawnOutcome::OutputTooLarge => mcp_registration::StatusObservation::OutputTooLarge,
            })
        }
        mcp_registration::StatusPlan::ReadFile { file } => {
            read_file_observation(config, &source.spec, &source.env, &file).await
        }
    }
}

/// Reads a file-form status: through the row's own `files.read` tool when it
/// has one, otherwise directly under the configured home directory. `Err` as
/// [`read_status_observation`]'s.
async fn read_file_observation(
    config: &DaemonConfig,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
    file: &str,
) -> Result<mcp_registration::StatusObservation, &'static str> {
    read_file_with(
        config,
        spec.file_tools(),
        env,
        file,
        config.mcp_registration_timeout,
    )
    .await
}

/// Reads `file` through `tools` when given, otherwise directly under the
/// configured home directory, a tool bounded by `timeout`.
async fn read_file_with(
    config: &DaemonConfig,
    tools: Option<&FileTools>,
    env: &[(OsString, OsString)],
    file: &str,
    timeout: std::time::Duration,
) -> Result<mcp_registration::StatusObservation, &'static str> {
    let Some(argv) = tools.map(|tools| tools.render_read(file)) else {
        return Ok(read_host_file_observation(config, file).await);
    };
    let outcome = run_captured_within(config, argv, env, None, timeout).await;
    Ok(match outcome {
        SpawnOutcome::Refused(reason) => return Err(reason),
        SpawnOutcome::SpawnFailed => mcp_registration::StatusObservation::NotInstalled,
        SpawnOutcome::Exited { code, stdout, .. } => mcp_registration::StatusObservation::Exited {
            code,
            stdout,
            stderr: Vec::new(),
        },
        SpawnOutcome::TimedOut => mcp_registration::StatusObservation::TimedOut,
        SpawnOutcome::OutputTooLarge => mcp_registration::StatusObservation::OutputTooLarge,
    })
}

/// Reads a host settings file directly under the configured home directory.
/// `None` (no configured home) reads as an unreadable exit rather than
/// falling back to the daemon's own current directory.
async fn read_host_file_observation(
    config: &DaemonConfig,
    file: &str,
) -> mcp_registration::StatusObservation {
    let Some(home) = config.home_dir.clone() else {
        return unreadable_file();
    };
    let path = home.join(file);
    tokio::task::spawn_blocking(move || read_host_file(&path))
        .await
        // Unreachable in practice (`read_host_file` does not panic).
        .unwrap_or_else(|_join_err| unreadable_file())
}

fn read_host_file(path: &Path) -> mcp_registration::StatusObservation {
    match crate::config_file::read_regular_bytes(path) {
        Ok(bytes) => mcp_registration::StatusObservation::Exited {
            code: Some(0),
            stdout: bytes,
            stderr: Vec::new(),
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            mcp_registration::StatusObservation::FileMissing
        }
        Err(_) => unreadable_file(),
    }
}

/// A host file that exists but could not be read (permission denied, and the
/// like): reads as an exit without a code, which
/// [`mcp_registration::derive_status`] reports as
/// [`mcp_registration::RegistrationState::Unknown`].
fn unreadable_file() -> mcp_registration::StatusObservation {
    mcp_registration::StatusObservation::Exited {
        code: None,
        stdout: Vec::new(),
        stderr: Vec::new(),
    }
}

/// What running one registration command came back with.
enum SpawnOutcome {
    /// Refused before anything started, with [`profile::resolve_spawn_argv`]'s
    /// fixed reason.
    Refused(&'static str),
    SpawnFailed,
    Exited {
        code: Option<i32>,
        stdout: Vec<u8>,
        stderr: Vec<u8>,
    },
    TimedOut,
    OutputTooLarge,
}

/// Runs `argv` as a `[mcp_registration]` command: in
/// [`DaemonConfig::registration_cwd`] so the CLI reads no project's settings,
/// with `config.child_base_env` plus `env` as its environment,
/// `stdin` written and closed on its own thread when given (a `files.replace`
/// step's new file content), and `config`'s registration limits. `argv` is
/// resolved the way a window's launch is ([`profile::resolve_spawn_argv`]).
async fn run_captured(
    config: &DaemonConfig,
    argv: Vec<String>,
    env: &[(OsString, OsString)],
    stdin: Option<Vec<u8>>,
) -> SpawnOutcome {
    run_captured_within(config, argv, env, stdin, config.mcp_registration_timeout).await
}

/// Refuses a registration command when the daemon resolved
/// no home directory at start-up.
const REASON_NO_HOME: &str = "no home directory was resolved when the daemon started";

/// Refuses a registration command when its empty working
/// directory cannot be had.
const REASON_NO_REGISTRATION_CWD: &str =
    "the empty directory registration commands start in could not be prepared";

/// Blocking: [`DaemonConfig::registration_cwd`], prepared again first. `Err` carries the fixed
/// reason the command is refused with; neither the home directory nor the
/// daemon's own working directory ever stands in.
fn command_cwd(config: &DaemonConfig) -> Result<PathBuf, &'static str> {
    let dir = config.registration_cwd.as_ref();
    if config.home_dir.is_none() {
        return Err(REASON_NO_HOME);
    }
    let dir = dir.ok_or(REASON_NO_REGISTRATION_CWD)?;
    dir.ensure().map_err(|reason| {
        tracing::warn!("{reason}; the registration command is refused");
        REASON_NO_REGISTRATION_CWD
    })?;
    Ok(dir.path().to_path_buf())
}

/// [`run_captured`] with its own time limit in place of
/// `config.mcp_registration_timeout`.
async fn run_captured_within(
    config: &DaemonConfig,
    argv: Vec<String>,
    env: &[(OsString, OsString)],
    stdin: Option<Vec<u8>>,
    timeout: std::time::Duration,
) -> SpawnOutcome {
    // Both probe the filesystem, so they run off the async runtime.
    let resolve_config = config.clone();
    let resolved = tokio::task::spawn_blocking(move || {
        let spawn_argv = profile::resolve_spawn_argv(&resolve_config, &argv)?;
        Ok::<_, &'static str>((spawn_argv, command_cwd(&resolve_config)?))
    })
    .await;
    let (spawn_argv, cwd) = match resolved {
        Ok(Ok(resolved)) => resolved,
        Ok(Err(reason)) => return SpawnOutcome::Refused(reason),
        // Unreachable in practice (neither step panics).
        Err(_join_err) => return SpawnOutcome::SpawnFailed,
    };
    let captured = match pty::spawn_one_shot(
        spawn_argv,
        Some(cwd),
        pty::CaptureChildEnv::Based {
            base: config.child_base_env.clone(),
            overlay: env.to_vec(),
        },
        stdin,
    )
    .await
    {
        Ok(captured) => captured,
        Err(_) => return SpawnOutcome::SpawnFailed,
    };
    let limits = yagura_os::CaptureLimits {
        timeout,
        max_output_bytes: config.mcp_registration_max_output_bytes,
    };
    let outcome = tokio::task::spawn_blocking(move || captured.collect(limits))
        .await
        // Unreachable in practice (`collect` does not panic); treated as a
        // timeout rather than propagating a join error through a type that
        // carries none.
        .unwrap_or(yagura_os::CaptureOutcome::TimedOut);
    match outcome {
        yagura_os::CaptureOutcome::Exited {
            code,
            stdout,
            stderr,
        } => SpawnOutcome::Exited {
            code,
            stdout,
            stderr,
        },
        yagura_os::CaptureOutcome::TimedOut => SpawnOutcome::TimedOut,
        yagura_os::CaptureOutcome::OutputTooLarge => SpawnOutcome::OutputTooLarge,
    }
}

/// What a window launch needs to turn the other instances' bridge
/// registrations off in its CLI ([`disable_other_bridges`]).
pub(super) struct BridgeScan {
    pub(super) list: mcp_registration::ListSpec,
    /// The profile's launch argv without the launch's options: the listing
    /// needs no model or effort.
    pub(super) launch_argv: Vec<String>,
    pub(super) env: Vec<(OsString, OsString)>,
    /// The file name of this daemon's bridge. A registration counts as a
    /// bridge when its command ends in this bridge in the form of either side
    /// of WSL ([`mcp_registration::ListSpec::other_bridges`]).
    pub(super) bridge_file_name: String,
    /// The registration the window's own injection is named for; it stays on.
    pub(super) keep: String,
    /// Bounds how many launches read their CLI's registrations at once.
    pub(super) permits: Arc<Semaphore>,
}

/// Launch arguments that turn the other instances' bridges off. Whether the
/// launch keeps them is judged on the spawn argv they end up in
/// (`window::launch_argv`).
pub(super) struct TurnedOff {
    layer: mcp_registration::DisableLayer,
    args: Vec<String>,
    /// How many bridges `args` turn off.
    servers: usize,
}

impl TurnedOff {
    /// The arguments as the injection that carries them to the spawn.
    pub(super) fn into_injection(self) -> CliInjection {
        CliInjection {
            kind: InjectionKind::BridgesOff {
                layer: self.layer,
                servers: self.servers,
            },
            args: self.args,
            config_file: None,
            config_dir: None,
        }
    }
}

/// Reads the CLI's registrations and returns the launch arguments that turn
/// off, for this window only, every yagura bridge registration except
/// `scan.keep`: a CLI that passes the window only the variables its own
/// configuration names would otherwise connect it to another instance's
/// daemon as an outside client.
///
/// The listing reads only the CLI's own registrations (it runs in the empty
/// registration directory): a CLI cannot turn off, by a launch argument, a
/// server that only a folder's settings define.
///
/// The wait for a slot and the listing together stay within
/// `config.mcp_listing_timeout`. `None` when there is nothing to turn off, or
/// when the listing cannot be had in time or cannot be read: the window then
/// opens as it would have, with a warning saying so.
pub(super) async fn disable_other_bridges(
    config: &DaemonConfig,
    scan: BridgeScan,
) -> Option<TurnedOff> {
    let deadline = Instant::now() + config.mcp_listing_timeout;
    let Ok(Ok(_slot)) = tokio::time::timeout_at(deadline, scan.permits.acquire()).await else {
        warn_left_on("no slot to read them in");
        return None;
    };
    let argv = full_argv(&scan.launch_argv, scan.list.args().to_vec());
    let within = deadline.saturating_duration_since(Instant::now());
    let listed = run_captured_within(config, argv, &scan.env, None, within).await;
    let stdout = match listed {
        SpawnOutcome::Exited {
            code: Some(0),
            stdout,
            ..
        } => stdout,
        SpawnOutcome::Exited { .. } => {
            warn_left_on("the listing command failed");
            return None;
        }
        SpawnOutcome::Refused(reason) => {
            warn_left_on(reason);
            return None;
        }
        SpawnOutcome::SpawnFailed => {
            warn_left_on("the listing command could not be started");
            return None;
        }
        SpawnOutcome::TimedOut => {
            warn_left_on("the listing command timed out");
            return None;
        }
        SpawnOutcome::OutputTooLarge => {
            warn_left_on("the listing was larger than accepted");
            return None;
        }
    };
    let Some(names) = scan
        .list
        .other_bridges(&stdout, &scan.bridge_file_name, &scan.keep)
    else {
        warn_left_on("the listing was not in the declared shape");
        return None;
    };
    if names.is_empty() {
        return None;
    }
    tracing::info!(
        disabled = %names.join(","),
        "turned off the other instances' bridge registrations for this window"
    );
    Some(TurnedOff {
        layer: mcp_registration::DisableLayer::List,
        args: scan.list.render_disable(&names),
        servers: names.len(),
    })
}

fn warn_left_on(reason: &str) {
    tracing::warn!(
        reason,
        "could not read the CLI's registrations; the window opens without turning the other \
         instances' bridge registrations off"
    );
}

/// What a window launch needs to name, in its `[hooks]` or its arguments,
/// the bridges of the other instances its CLI must not start
/// ([`denied_bridges`]).
pub(super) struct DenyScan {
    pub(super) deny: mcp_registration::DenySpec,
    /// The registration the window's own injection is named for; it stays on.
    pub(super) keep: String,
    /// Bounds how many launches read the host's files at once.
    pub(super) permits: Arc<Semaphore>,
}

/// The bridges of every instance of this host but `scan.keep`, read once
/// for every place a launch names them: the instances under
/// [`DaemonConfig::data_base_dir`] and the default one. Names alone: the CLI
/// turns a server off by its name, whatever it is registered to run.
///
/// The instances that cannot be listed in time are left out with a warning,
/// and the window still opens; a missing base directory holds none.
pub(super) async fn denied_bridges(config: &DaemonConfig, scan: DenyScan) -> DeniedBridges {
    let names = other_instance_bridges_of_host(config, &scan).await;
    DeniedBridges {
        deny: scan.deny,
        names,
    }
}

/// The other instances' bridges a launch turns off by name
/// ([`denied_bridges`]).
pub(super) struct DeniedBridges {
    deny: mcp_registration::DenySpec,
    names: Vec<String>,
}

impl DeniedBridges {
    /// The JSON array, drawn by the deny table's `item`, a `[hooks]` table's
    /// `{denied_bridges}` takes.
    pub(super) fn in_settings(&self) -> String {
        self.deny.render(&self.names)
    }

    /// The launch arguments that turn the bridges off apart from the
    /// launch's `[hooks]`: the deny table's `args`, or its `without_hooks`.
    /// `None` when there is nothing to turn off or no such arguments.
    pub(super) fn turned_off(&self) -> Option<TurnedOff> {
        if self.names.is_empty() {
            return None;
        }
        let (layer, args) = if self.deny.draws_settings() {
            (
                mcp_registration::DisableLayer::DenySettings,
                self.deny.render_without_hooks(&self.names),
            )
        } else {
            (
                mcp_registration::DisableLayer::DenyArgs,
                self.deny.render_args(&self.names),
            )
        };
        (!args.is_empty()).then_some(TurnedOff {
            layer,
            args,
            servers: self.names.len(),
        })
    }
}

/// The registration names of every instance of this host but `scan.keep`
/// ([`mcp_registration::other_instance_bridges`]).
async fn other_instance_bridges_of_host(config: &DaemonConfig, scan: &DenyScan) -> Vec<String> {
    let instances = match config.data_base_dir.clone() {
        Some(base) => list_instances_within(config, base, &scan.permits)
            .await
            .unwrap_or_else(|reason| {
                tracing::warn!(
                    reason,
                    "could not list this host's instances; the window turns off only the \
                     default instance's bridge besides its own"
                );
                Vec::new()
            }),
        None => Vec::new(),
    };
    mcp_registration::other_instance_bridges(&instances, &scan.keep)
}

/// [`yagura_os::list_instances`] off the async runtime, taking a slot of
/// `permits` for as long as the read runs, both within
/// `config.mcp_listing_timeout`.
async fn list_instances_within(
    config: &DaemonConfig,
    base: PathBuf,
    permits: &Arc<Semaphore>,
) -> Result<Vec<yagura_os::InstanceNamespace>, &'static str> {
    let deadline = Instant::now() + config.mcp_listing_timeout;
    let Ok(Ok(slot)) = tokio::time::timeout_at(deadline, Arc::clone(permits).acquire_owned()).await
    else {
        return Err("no slot to read them in");
    };
    let read = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        yagura_os::list_instances(&base)
    });
    match tokio::time::timeout_at(deadline, read).await {
        Ok(Ok(Ok(instances))) => Ok(instances),
        Ok(Ok(Err(err))) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Ok(Ok(Err(_))) => Err("the base directory could not be read"),
        Ok(Err(_)) => Err("the read stopped"),
        Err(_) => Err("the read did not finish in time"),
    }
}

/// What a window launch reads to tell whether the CLI's own settings already
/// name the server its `[mcp]` injection adds ([`mcp_injection_conflicts`]).
pub(super) struct AbsentRead {
    /// The settings file, relative to the CLI environment's home directory.
    pub(super) file: String,
    /// The JSON Pointer naming the injected server, already rendered.
    pub(super) pointer: String,
    /// The profile's `[host_paths]` file tools; `None` reads on the host.
    pub(super) tools: Option<FileTools>,
    pub(super) env: Vec<(OsString, OsString)>,
    /// Bounds how many launches run a conversion or a listing at once.
    pub(super) permits: Arc<Semaphore>,
}

/// Why a launch leaves its `[mcp]` injection out, or `None` to keep it: the
/// file is missing or does not name the server. A CLI that refuses to start
/// on a second definition of one name would leave a window that cannot open,
/// so a file that cannot be read in time drops the injection too.
///
/// The wait for a slot and the read together stay within
/// `config.mcp_listing_timeout`.
pub(super) async fn mcp_injection_conflicts(
    config: &DaemonConfig,
    read: AbsentRead,
) -> Option<&'static str> {
    let deadline = Instant::now() + config.mcp_listing_timeout;
    let Ok(Ok(_slot)) = tokio::time::timeout_at(deadline, read.permits.acquire()).await else {
        return Some("no slot to read the CLI's settings in");
    };
    let within = deadline.saturating_duration_since(Instant::now());
    match read_json_with(config, read.tools.as_ref(), &read.env, &read.file, within).await {
        JsonFile::Missing => None,
        JsonFile::Document(document) if document.pointer(&read.pointer).is_none() => None,
        JsonFile::Document(_) => Some("the CLI's settings already define a server of that name"),
        JsonFile::Unreadable => Some("the CLI's settings could not be read"),
    }
}

/// How a window launch converts the daemon-side paths its injections name
/// ([`render_profile_injections`]).
pub(super) struct PathConversion {
    /// The profile's `[host_paths]` table.
    pub(super) host_paths: HostPaths,
    pub(super) env: Vec<(OsString, OsString)>,
    /// Bounds how many launches run a conversion or a listing at once.
    pub(super) permits: Arc<Semaphore>,
}

impl PathConversion {
    /// `argv`, one of the table's standalone tools, run as this conversion's
    /// commands are.
    pub(super) fn tool(&self, argv: &[String]) -> crate::guest_tool::GuestTool {
        crate::guest_tool::GuestTool {
            argv: argv.to_vec(),
            env: self.env.clone(),
            permits: Arc::clone(&self.permits),
        }
    }
}

/// Renders a launch's `[mcp]` and `[hooks]` injections, in order, with every
/// daemon-side path they name converted through `conversion` first, and
/// draws each whole `{daemon}` element of the window's `command` as the path
/// its overlay door runs the daemon by: the one a registration's `{daemon}`
/// names, converted the same way. Without a conversion, or when nothing names
/// a path, nothing is run.
///
/// The wait for a slot and the conversions together stay within
/// `config.mcp_listing_timeout`. A table whose path cannot be converted is
/// left out of the launch with a warning; the window still opens.
///
/// # Errors
///
/// The fixed reason the daemon's path could not be drawn for the command:
/// the command cannot be left out as a table can, so the window does not
/// open.
pub(super) async fn render_profile_injections(
    config: &DaemonConfig,
    report: &ReportView,
    injections: Vec<profile::UnrenderedInjection>,
    command: &mut [String],
    conversion: Option<PathConversion>,
) -> Result<Vec<CliInjection>, &'static str> {
    let door = if command.iter().any(|arg| arg == profile::DAEMON_PLACEHOLDER) {
        match hook_daemon_path(report) {
            // A command runs the copy at once, unlike a hook, which can fall
            // through to a later `PATH` entry: it must stand there.
            Ok(Some(path)) if report.placed => Some(PathBuf::from(path)),
            Ok(Some(_) | None) => return Err("the daemon has no copy for a window to run"),
            Err(_) => return Err(HOOK_DAEMON_NEEDS_QUOTING),
        }
    } else {
        None
    };
    let mut wanted: BTreeSet<PathBuf> = injections
        .iter()
        .flat_map(profile::UnrenderedInjection::host_paths)
        .collect();
    wanted.extend(door.clone());
    let converted = match conversion.filter(|_| !wanted.is_empty()) {
        Some(conversion) => Some(convert_paths(config, &conversion, wanted).await),
        None => None,
    };
    if let Some(door) = door {
        let drawn = match converted.as_ref().map(|converted| converted.get(&door)) {
            Some(Some(Ok(seen))) => seen.clone(),
            Some(Some(Err(reason))) => return Err(reason),
            Some(None) => return Err("the conversion could not be run, or failed"),
            None => door.to_string_lossy().into_owned(),
        };
        for arg in command
            .iter_mut()
            .filter(|arg| *arg == profile::DAEMON_PLACEHOLDER)
        {
            arg.clone_from(&drawn);
        }
    }
    let Some(converted) = converted else {
        return Ok(injections
            .into_iter()
            .filter_map(|injection| injection.render(Path::to_path_buf))
            .collect());
    };
    Ok(injections
        .into_iter()
        .filter_map(|injection| {
            let failure = injection
                .host_paths()
                .iter()
                .find_map(|path| converted.get(path).and_then(|seen| seen.as_ref().err()))
                .copied();
            if let Some(reason) = failure {
                tracing::warn!(
                    table = injection.kind().label(),
                    reason,
                    "a path could not be converted for the CLI; the window opens without this \
                     injection"
                );
                return None;
            }
            injection.render(|path| match converted.get(path) {
                Some(Ok(seen)) => PathBuf::from(seen),
                _ => path.to_path_buf(),
            })
        })
        .collect())
}

/// Converts each of `paths` through `conversion`, one child at a time under
/// one launch slot, keeping each one's converted path or the fixed reason it
/// could not be had.
async fn convert_paths(
    config: &DaemonConfig,
    conversion: &PathConversion,
    paths: BTreeSet<PathBuf>,
) -> BTreeMap<PathBuf, Result<String, &'static str>> {
    let deadline = Instant::now() + config.mcp_listing_timeout;
    let Ok(Ok(_slot)) = tokio::time::timeout_at(deadline, conversion.permits.acquire()).await
    else {
        return paths
            .into_iter()
            .map(|path| (path, Err("no slot to convert it in")))
            .collect();
    };
    let mut converted = BTreeMap::new();
    for path in paths {
        let seen = match path.to_str() {
            Some(text) => {
                let argv = conversion.host_paths.render(text);
                let within = deadline.saturating_duration_since(Instant::now());
                conversion_result(run_conversion(config, argv, &conversion.env, within).await)
            }
            None => Err("the path is not valid UTF-8"),
        };
        converted.insert(path, seen);
    }
    converted
}

/// A conversion's converted path, or the fixed reason it has none.
fn conversion_result(outcome: ProbeOutcome) -> Result<String, &'static str> {
    match outcome {
        ProbeOutcome::Bridge(path) => Ok(path),
        ProbeOutcome::Refused(reason) => Err(reason),
        ProbeOutcome::NoProbe | ProbeOutcome::NotInstalled => {
            Err("the conversion could not be run, or failed")
        }
        ProbeOutcome::Unusable => Err("the conversion returned an unusable path"),
        ProbeOutcome::TimedOut => Err("the conversion timed out"),
        ProbeOutcome::OutputTooLarge => Err("the conversion's output was larger than accepted"),
    }
}

// ---------------------------------------------------------------------
// `run_mcp_registration`: register, update or remove one profile's
// registration.
// ---------------------------------------------------------------------

/// A `run_mcp_registration` request's own fields, grouped so
/// [`handle_run_mcp_registration`] takes one argument for them instead of
/// three.
pub(super) struct RunRequest {
    /// The profile being changed.
    pub(super) profile: String,
    /// The action to run.
    pub(super) action: McpRegistrationAction,
    /// The request this operation answers.
    pub(super) request_id: u64,
}

/// Answers `run_mcp_registration`: registers, updates or removes one
/// profile's registration, running every child through
/// [`pty::spawn_one_shot`]. The immediate
/// `mcp_registration_requested` answer is sent once the change slot
/// (`gates.change_permits`, capacity 1 across the whole daemon) is
/// admitted; the operation itself then runs from a detached task, as
/// [`handle_list_mcp_registrations`]'s row reads do, so a caller reading its
/// own connection is never blocked on another connection's operation. The operation's outcome is pushed to every
/// registered approver as a [`DaemonMessage::McpRegistrationResult`], and the
/// change is on `gates.changes` from before the answer until then.
///
/// `gates.change_permits` only refuses a second user operation; the operation's
/// writes wait, without a time limit, for `gates.writes`, which a launch or listing
/// rewriting out-of-date entries holds for one bounded write at a time.
pub(super) async fn handle_run_mcp_registration(
    config: &DaemonConfig,
    gates: &RegistrationGates<'_>,
    outbound: &Arc<Outbound>,
    state: &ConnectionState,
    request: RunRequest,
) {
    let RunRequest {
        profile,
        action,
        request_id,
    } = request;
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }
    let Some(source) = resolve_row_source(config, gates.role_and_profile_reads, &profile).await
    else {
        outbound.reply(&error_msg(
            "invalid_argument",
            "no such profile, or it has no mcp registration table",
        ));
        return;
    };
    let needs_bridge = matches!(
        action,
        McpRegistrationAction::Register | McpRegistrationAction::Update
    );
    if needs_bridge && config.mcp_bridge.is_none() {
        outbound.reply(&error_msg(
            "invalid_state",
            "no bridge is configured beside this daemon",
        ));
        return;
    }
    let report = crate::config::ensure(config).await;
    // Before any step runs: a registration that names a copy that is not there
    // would be left half done.
    if needs_bridge && !report.placed && names_daemon(config.host_os, &source.spec, &source.target)
    {
        outbound.reply(&error_msg("invalid_state", REASON_DAEMON_COPY_NOT_PLACED));
        return;
    }
    let Ok(permit) = Arc::clone(gates.change_permits).try_acquire_owned() else {
        outbound.reply(&error_msg(
            "resource_exhausted",
            "another mcp registration change is already running",
        ));
        return;
    };

    // Recorded before the answer, so a listing read after the answer sees it.
    let running = gates.changes.begin(
        permit,
        McpRunningChange {
            request_id,
            profile: source.profile.clone(),
            action,
        },
    );
    outbound.reply(&DaemonMessage::McpRegistrationRequested {
        request_id,
        profile: source.profile.clone(),
        action,
    });

    let config = config.clone();
    let broker = Arc::clone(gates.broker);
    let writes = Arc::clone(gates.writes);
    tokio::spawn(async move {
        // Holds the change slot and the ledger's record until the operation
        // below, and the status re-read that follows it, both finish.
        let (steps, error) = match writes.acquire().await {
            Ok(_slot) => run_operation(&config, &report, &source, action).await,
            // Unreachable in practice: the semaphore is never closed.
            Err(_closed) => (Vec::new(), Some(REASON_NO_WRITE_SLOT.to_string())),
        };
        let bridge = config
            .mcp_bridge
            .as_ref()
            .and_then(|path| path.to_str())
            .unwrap_or_default();
        let status = compute_status(&config, &report, &source, bridge, None).await;
        let error =
            error.or_else(|| unconfirmed_toml_set(&source, config.host_os, action, &status));
        running.finish(
            McpChangeOutcome {
                request_id,
                profile: source.profile,
                action,
                steps,
                error,
                status,
            },
            &broker,
        );
    });
}

/// The fixed refusal of a Register / Update whose entries name the daemon's
/// copy while it is not in the report folder.
const REASON_DAEMON_COPY_NOT_PLACED: &str =
    "the daemon's copy for hooks is not in place yet; try again";

/// Whether any of the settings edits `spec` makes for `target` writes a path to
/// the daemon's copy on `os`: the one place that decides it.
fn names_daemon(
    os: yagura_os::program::HostOs,
    spec: &mcp_registration::McpRegistrationSpec,
    target: &mcp_registration::RegistrationTarget,
) -> bool {
    SettingsEdit::of(spec, target)
        .iter()
        .any(|edit| edit.names_daemon(os))
}

/// The fixed failure for a Register / Update whose settings-file edit was
/// written, yet the status re-read afterwards still lists one of
/// `toml_set`'s keys in `differs_in`: the CLI does not read the value set.
const REASON_TOML_SET_UNCONFIRMED: &str = "the CLI does not report the value that was set";

/// [`REASON_TOML_SET_UNCONFIRMED`] when `action` wrote `source`'s
/// `toml_set` but `status` (read after it) still differs in one of its keys.
fn unconfirmed_toml_set(
    source: &RowSource,
    os: yagura_os::program::HostOs,
    action: McpRegistrationAction,
    status: &McpRegistrationStatusInfo,
) -> Option<String> {
    if matches!(action, McpRegistrationAction::Remove) {
        return None;
    }
    let values = source
        .spec
        .toml_set()
        .map(mcp_registration::TomlSetSpec::values);
    let labels: Vec<String> = SettingsEdit::of(&source.spec, &source.target)
        .iter()
        .filter_map(|edit| edit.entries_label(&source.target, os))
        .collect();
    status
        .differs_in
        .iter()
        .any(|key| values.is_some_and(|values| values.contains_key(key)) || labels.contains(key))
        .then(|| REASON_TOML_SET_UNCONFIRMED.to_string())
}

/// What [`remove_rows_registering`] did.
#[cfg(windows)]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct RowsRemoved {
    /// Rows whose registration was read again after its removal and is gone.
    pub(crate) removed: usize,
    /// The registrations that may still point at the bridge, each with why.
    pub(crate) left: Vec<LeftRegistration>,
}

/// A registration [`remove_rows_registering`] could not show to be gone: it
/// could not be read, could not be removed, or was still there afterwards.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LeftRegistration {
    /// The profile's id; `None` when the profiles could not be told.
    pub(crate) profile: Option<String>,
    /// The profile's display name; `None` when the profiles could not be told.
    pub(crate) display_name: Option<String>,
    /// Why the registration may remain.
    pub(crate) reason: String,
}

/// What [`registers_bridge`] found out about one row.
#[cfg(windows)]
#[derive(Debug, Clone, PartialEq, Eq)]
enum BridgeRegistration {
    /// The CLI's own record names this bridge, so removing it is the row's job.
    Removable,
    /// Nothing to remove: no registration, no CLI to hold one, or one that
    /// names another bridge.
    NothingToRemove,
    /// The state could not be read, for the reason given.
    Unreadable(String),
}

#[cfg(windows)]
const REASON_STILL_REGISTERED: &str = "the registration was still there after its removal";
#[cfg(windows)]
const REASON_PROFILES_NOT_LISTED: &str = "the profiles could not be listed";

/// Removes the registration of every row `config`'s profiles describe whose CLI
/// has this instance registered with `bridge`, then reads each one again. A row
/// that registers another bridge, or whose CLI is not there, has nothing to
/// remove. A row whose state cannot be read is left alone (it may register
/// another bridge) and, like a removal that failed or did not take, is named in
/// [`RowsRemoved::left`]; so are the profile files that could not be read.
///
/// This is the installer's way to remove registrations once the install folder
/// is gone, so it never goes through a connection's approval: the registrations
/// it removes name an executable that no longer exists. It reads each row's
/// registration only, never the entries the row owns, so no read rewrites a
/// settings file.
// Only the Windows installer removes registrations; no other platform has one.
#[cfg(windows)]
pub(crate) async fn remove_rows_registering(config: &DaemonConfig, bridge: &str) -> RowsRemoved {
    let permits = Semaphore::new(1);
    let (_roles, profile_listing) = load_role_and_profile_state_blocking(config, &permits).await;
    let mut done = RowsRemoved::default();
    // The step has no log, so a profile file that could not be read is told to the
    // caller like any other registration that may remain.
    done.left.extend(
        profile_listing
            .warnings
            .iter()
            .map(|warning| LeftRegistration {
                profile: None,
                display_name: None,
                reason: warning.clone(),
            }),
    );
    let built = {
        let config = config.clone();
        let bridge = bridge.to_string();
        // A removal names no copy of the daemon.
        tokio::task::spawn_blocking(move || {
            build_rows(
                &config,
                &ReportView::default(),
                profile_listing,
                Some(&bridge),
            )
        })
        .await
    };
    let Ok((rows, sources)) = built else {
        done.left.push(LeftRegistration {
            profile: None,
            display_name: None,
            reason: REASON_PROFILES_NOT_LISTED.to_string(),
        });
        return done;
    };
    // `build_rows` pushes a row and its source together, so the two line up.
    for (row, source) in rows.iter().zip(&sources) {
        let left = |reason: String| LeftRegistration {
            profile: Some(source.profile.clone()),
            display_name: Some(row.display_name.clone()),
            reason,
        };
        match registers_bridge(config, source, bridge).await {
            BridgeRegistration::NothingToRemove => continue,
            BridgeRegistration::Unreadable(reason) => {
                done.left.push(left(reason));
                continue;
            }
            BridgeRegistration::Removable => {}
        }
        if let Some(reason) = run_operation(
            config,
            &ReportView::default(),
            source,
            McpRegistrationAction::Remove,
        )
        .await
        .1
        {
            done.left.push(left(reason));
            continue;
        }
        // The removal command's exit code says nothing about whether it took.
        match registers_bridge(config, source, bridge).await {
            BridgeRegistration::NothingToRemove => done.removed += 1,
            BridgeRegistration::Removable => done.left.push(left(REASON_STILL_REGISTERED.into())),
            BridgeRegistration::Unreadable(reason) => done.left.push(left(reason)),
        }
    }
    done
}

/// What `source`'s CLI says about `bridge`, as the row's own environment sees
/// the path: [`BridgeRegistration::Removable`] when the registration names it
/// (even with another value differing, such as an old timeout, which still
/// calls the removed executable). It reads the state the way a status does, so
/// a row whose state cannot be told is [`BridgeRegistration::Unreadable`] and
/// not "nothing to remove".
#[cfg(windows)]
async fn registers_bridge(
    config: &DaemonConfig,
    source: &RowSource,
    bridge: &str,
) -> BridgeRegistration {
    let (derived, _) = registration_status(config, source, bridge).await;
    match derived.state {
        mcp_registration::RegistrationState::Registered => BridgeRegistration::Removable,
        mcp_registration::RegistrationState::Differs => {
            if derived
                .differs_in
                .iter()
                .any(|part| part == mcp_registration::DIFFERS_IN_COMMAND)
            {
                BridgeRegistration::NothingToRemove
            } else {
                BridgeRegistration::Removable
            }
        }
        // A CLI that cannot be started holds no registration this step can remove.
        mcp_registration::RegistrationState::NotRegistered
        | mcp_registration::RegistrationState::NotInstalled => BridgeRegistration::NothingToRemove,
        mcp_registration::RegistrationState::Unknown => BridgeRegistration::Unreadable(
            derived
                .reason
                .unwrap_or_else(|| "the registration could not be read".to_string()),
        ),
    }
}

/// Runs one operation against `source`:
/// - Register: the claim check -> `[probe]` (when the row has one) -> `add`
///   (when the CLI has commands) -> `[daemon probe]` (when an edit names the
///   daemon and the row has a probe) -> each settings-file edit.
/// - Update: the claim check -> the steps of Remove -> the steps of Register.
/// - Remove: `remove` (when the CLI has commands) -> the removal of each
///   edit's owned entries.
///
/// A step that fails stops the operation there -- no later step runs -- and
/// nothing already done is undone: a settings-file edit that later fails
/// leaves the row `differs`, fixable by running Update.
///
/// Files are written in an order that keeps that safe. The file holding the
/// claim names the others' entries (or is read together with them), so it is
/// written last and emptied first: whichever step fails, no file points at
/// one that was never written, and what is left over is unreferenced.
async fn run_operation(
    config: &DaemonConfig,
    report: &ReportView,
    source: &RowSource,
    action: McpRegistrationAction,
) -> (Vec<McpRegistrationStep>, Option<String>) {
    let mut steps = Vec::new();
    let os = config.host_os;

    let carries_registration = matches!(
        action,
        McpRegistrationAction::Register | McpRegistrationAction::Update
    );
    // Checked before any step runs (a bridge not told its server could not
    // step down in another instance's window), and before anything is
    // written: the claim a registration is refused over, once for the whole
    // operation.
    if carries_registration {
        if let Err(err) = source.spec.check_names_server() {
            return (steps, Some(err.to_string()));
        }
        match check_claim(config, source).await {
            ClaimCheck::Free => {}
            ClaimCheck::Held(pointer) => return (steps, Some(claim_refusal(source, &pointer))),
            ClaimCheck::Unreadable(file) => {
                return (steps, Some(format!("`{file}` could not be read")));
            }
        }
    }

    if matches!(
        action,
        McpRegistrationAction::Update | McpRegistrationAction::Remove
    ) {
        if source.spec.has_commands() {
            match run_remove_step(config, source).await {
                Ok(step) => steps.push(step),
                Err((step, reason)) => {
                    steps.push(step);
                    return (steps, Some(reason));
                }
            }
        }
        // Decided before the first removal: it reads the files as they are.
        let context = EditContext {
            target: source.target.clone(),
            os,
            daemon: None,
            bridge: None,
            shared: shared_removal(config, source).await,
        };
        let edits = ordered(
            SettingsEdit::of(&source.spec, &source.target),
            EditChange::RemoveEntries,
        );
        // Only a Remove deletes a file it leaves empty: an Update's removal is
        // followed by the registration written again.
        let empty = if matches!(action, McpRegistrationAction::Remove) {
            EmptyFile::Delete
        } else {
            EmptyFile::Keep
        };
        for edit in edits.iter().filter(|edit| edit.owns_entries(os)) {
            match run_edit(
                config,
                RowFiles::of(source, report),
                edit,
                EditChange::RemoveEntries,
                empty,
                &context,
            )
            .await
            {
                EditOutcome::Applied(mut edit_steps) => steps.append(&mut edit_steps),
                EditOutcome::Failed(mut edit_steps, reason) => {
                    steps.append(&mut edit_steps);
                    return (steps, Some(reason));
                }
            }
        }
        if matches!(action, McpRegistrationAction::Remove) {
            return (steps, None);
        }
    }

    // Register, or Update continuing after its own removal: `run_operation`
    // was only ever called after the caller (`handle_run_mcp_registration`)
    // confirmed `config.mcp_bridge` is configured for one of these two
    // actions, so its absence here is unreachable in practice.
    let Some(configured_bridge) = config.mcp_bridge.as_ref().and_then(|path| path.to_str()) else {
        return (
            steps,
            Some("no bridge is configured beside this daemon".to_string()),
        );
    };
    let bridge = match resolve_operation_path(config, source, configured_bridge, &mut steps).await {
        Ok(bridge) => bridge,
        Err(reason) => return (steps, Some(reason)),
    };

    if source.spec.has_commands() {
        match run_add_step(config, source, &bridge).await {
            Ok(step) => steps.push(step),
            Err((step, reason)) => {
                steps.push(step);
                return (steps, Some(reason));
            }
        }
    }

    let daemon = if names_daemon(os, &source.spec, &source.target) {
        match resolve_operation_daemon(config, report, source, &mut steps).await {
            Ok(daemon) => daemon,
            Err(reason) => return (steps, Some(reason)),
        }
    } else {
        None
    };
    let context = EditContext {
        target: source.target.clone(),
        os,
        daemon,
        bridge: Some(bridge),
        shared: SharedRemoval::Unchecked,
    };
    let set = set_edits(
        config,
        RowFiles::of(source, report),
        &context,
        SetScope::Everything,
        &mut steps,
    )
    .await;
    (steps, set.err())
}

/// Which of a row's edits [`set_edits`] writes, and how.
#[derive(Debug, Clone, Copy)]
enum SetScope {
    /// Register / Update: every edit with something to write, values included.
    Everything,
    /// A rewrite: the owned entries alone, selected the way removal selects
    /// them.
    OwnedEntries,
}

impl SetScope {
    fn selects(self, edit: &SettingsEdit, os: yagura_os::program::HostOs) -> bool {
        match self {
            Self::Everything => edit.writes_on(os),
            Self::OwnedEntries => edit.owns_entries(os),
        }
    }

    fn change(self) -> EditChange {
        match self {
            Self::Everything => EditChange::Set,
            Self::OwnedEntries => EditChange::SetEntries,
        }
    }
}

/// Writes `scope`'s edits of `row` rendered with `context`, the file holding
/// the claim last: the one Set both a Register / Update and a rewrite run.
/// `Err` carries the fixed reason of the first edit that failed; no later
/// edit runs.
async fn set_edits(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    context: &EditContext,
    scope: SetScope,
    steps: &mut Vec<McpRegistrationStep>,
) -> Result<(), String> {
    let edits = ordered(SettingsEdit::of(row.spec, &context.target), EditChange::Set);
    for edit in edits.iter().filter(|edit| scope.selects(edit, context.os)) {
        match run_edit(config, row, edit, scope.change(), EmptyFile::Keep, context).await {
            EditOutcome::Applied(mut edit_steps) => steps.append(&mut edit_steps),
            EditOutcome::Failed(mut edit_steps, reason) => {
                steps.append(&mut edit_steps);
                return Err(reason);
            }
        }
    }
    Ok(())
}

/// `edits` in the order `change` makes them: the edit holding the claim last
/// when setting, first when removing; the rest keep the profile's order.
fn ordered(mut edits: Vec<SettingsEdit>, change: EditChange) -> Vec<SettingsEdit> {
    match change {
        EditChange::Set | EditChange::SetEntries => edits.sort_by_key(SettingsEdit::holds_claim),
        EditChange::RemoveEntries => edits.sort_by_key(|edit| !edit.holds_claim()),
    }
    edits
}

/// What a settings file read as JSON came back with.
enum JsonFile {
    /// The file is not there.
    Missing,
    Document(JsonValue),
    /// It could not be read, or is not JSON.
    Unreadable,
}

/// Reads `file` as a JSON document, through the row's own `files.read` tool
/// when it has one.
async fn read_json_file(
    config: &DaemonConfig,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
    file: &str,
) -> JsonFile {
    read_json_with(
        config,
        spec.file_tools(),
        env,
        file,
        config.mcp_registration_timeout,
    )
    .await
}

/// [`read_json_file`] through `tools` alone, a tool bounded by `timeout`.
async fn read_json_with(
    config: &DaemonConfig,
    tools: Option<&FileTools>,
    env: &[(OsString, OsString)],
    file: &str,
    timeout: std::time::Duration,
) -> JsonFile {
    match read_text_with(config, tools, env, file, timeout).await {
        TextFile::Missing => JsonFile::Missing,
        TextFile::Text(text) => {
            parse_json_document(&text).map_or(JsonFile::Unreadable, JsonFile::Document)
        }
        TextFile::Unreadable => JsonFile::Unreadable,
    }
}

/// What a settings file read as text came back with.
enum TextFile {
    /// The file is not there.
    Missing,
    Text(String),
    /// It could not be read, or is not UTF-8.
    Unreadable,
}

/// Reads `file` as text, through the row's own `files.read` tool when it has
/// one.
async fn read_text_file(
    config: &DaemonConfig,
    spec: &mcp_registration::McpRegistrationSpec,
    env: &[(OsString, OsString)],
    file: &str,
) -> TextFile {
    read_text_with(
        config,
        spec.file_tools(),
        env,
        file,
        config.mcp_registration_timeout,
    )
    .await
}

/// [`read_text_file`] through `tools` alone, a tool bounded by `timeout`.
async fn read_text_with(
    config: &DaemonConfig,
    tools: Option<&FileTools>,
    env: &[(OsString, OsString)],
    file: &str,
    timeout: std::time::Duration,
) -> TextFile {
    let absent_exit = tools.and_then(FileTools::absent_exit);
    match read_file_with(config, tools, env, file, timeout).await {
        Ok(mcp_registration::StatusObservation::FileMissing) => TextFile::Missing,
        Ok(mcp_registration::StatusObservation::Exited { code, .. })
            if absent_exit.is_some() && code == absent_exit =>
        {
            TextFile::Missing
        }
        Ok(mcp_registration::StatusObservation::Exited {
            code: Some(0),
            stdout,
            ..
        }) => String::from_utf8(stdout).map_or(TextFile::Unreadable, TextFile::Text),
        _ => TextFile::Unreadable,
    }
}

/// Whether a registration may write into the entry it claims.
enum ClaimCheck {
    /// There is no claim, or the entry is absent or holds this registration's
    /// own value.
    Free,
    /// The entry holds another value: the claimed pointer.
    Held(String),
    /// The claimed file could not be read: its path.
    Unreadable(String),
}

async fn check_claim(config: &DaemonConfig, source: &RowSource) -> ClaimCheck {
    let Some(claim) = source
        .spec
        .json_entry()
        .and_then(mcp_registration::JsonEntrySpec::claim)
    else {
        return ClaimCheck::Free;
    };
    match read_json_file(config, &source.spec, &source.env, claim.file()).await {
        JsonFile::Missing => ClaimCheck::Free,
        JsonFile::Document(document) if claim.is_held_by_another(&document) => {
            ClaimCheck::Held(claim.pointer().to_string())
        }
        JsonFile::Document(_) => ClaimCheck::Free,
        JsonFile::Unreadable => ClaimCheck::Unreadable(claim.file().to_string()),
    }
}

/// The fixed failure for a Register / Update the claim refuses.
fn claim_refusal(source: &RowSource, pointer: &str) -> String {
    let file = source
        .spec
        .json_entry()
        .and_then(mcp_registration::JsonEntrySpec::claim)
        .map_or("", mcp_registration::Claim::file);
    format!("`{file}` already holds another value at `{pointer}`; nothing was written")
}

/// What a removal does with the entries every instance shares: they go only
/// while nothing is left to serve another instance, that is, while no
/// other instance's registration is in any of the row's registration places
/// ([`mcp_registration::McpRegistrationSpec::registration_places`], the same
/// places [`SettingsEdit::holds_instance_key`] reads this instance from) and,
/// when the row claims an entry, the claim holds this registration's own
/// value. Any doubt (a place that cannot be derived or read, a claim that
/// cannot be told) keeps them.
async fn shared_removal(config: &DaemonConfig, source: &RowSource) -> SharedRemoval {
    let Some(places) = source
        .spec
        .registration_places(&source.target, config.host_os)
    else {
        return SharedRemoval::Unchecked;
    };
    if places.is_empty() {
        // Nothing here is shared: there is no other instance to serve.
        return SharedRemoval::Remove;
    }
    if let Some(claim) = source
        .spec
        .json_entry()
        .and_then(mcp_registration::JsonEntrySpec::claim)
    {
        match read_json_file(config, &source.spec, &source.env, claim.file()).await {
            JsonFile::Document(document) if claim.is_held_by_us(&document) => {}
            JsonFile::Document(document) if claim.is_held_by_another(&document) => {
                return SharedRemoval::ClaimHeld(claim.file().to_string());
            }
            JsonFile::Document(_) | JsonFile::Missing | JsonFile::Unreadable => {
                return SharedRemoval::Unchecked;
            }
        }
    }
    let mut remaining = BTreeSet::new();
    for place in &places {
        let TextFile::Text(content) =
            read_text_file(config, &source.spec, &source.env, place.file()).await
        else {
            return SharedRemoval::Unchecked;
        };
        let Some(others) = place.other_instances_in(&content, source.target.server()) else {
            return SharedRemoval::Unchecked;
        };
        remaining.extend(others);
    }
    if remaining.is_empty() {
        SharedRemoval::Remove
    } else {
        SharedRemoval::OthersRemain(remaining.into_iter().collect())
    }
}

/// The daemon path the row's owned entries name, as its CLI's environment
/// sees it: converted by the row's probe the way the bridge is (its step
/// pushed onto `steps`). `Ok(None)` when there is no path the entries can
/// carry.
async fn resolve_operation_daemon(
    config: &DaemonConfig,
    report: &ReportView,
    source: &RowSource,
    steps: &mut Vec<McpRegistrationStep>,
) -> Result<Option<String>, String> {
    let Some(daemon) = hook_daemon_path(report)? else {
        return Ok(None);
    };
    let converted = resolve_operation_path(config, source, &daemon, steps).await?;
    Ok(usable_in_hook_command(&converted).then_some(converted))
}

/// Resolves a daemon-side path (the bridge `add` registers, the daemon a
/// hook runs) as the row's environment sees it: `path` directly for a row
/// with no [`mcp_registration::McpRegistrationSpec::render_probe`] tool, or
/// -- for one that has it -- that tool's own converted path, once its step
/// (pushed onto `steps` either way) exits zero and its output passes
/// [`mcp_registration::validate_probe_output`].
async fn resolve_operation_path(
    config: &DaemonConfig,
    source: &RowSource,
    path: &str,
    steps: &mut Vec<McpRegistrationStep>,
) -> Result<String, String> {
    let Some(argv) = source.spec.render_probe(path) else {
        return Ok(path.to_string());
    };
    let run = run_step(config, &source.env, argv, 0, true, None).await;
    let exit_code = run.exit_code;
    let stdout = run.stdout.clone();
    let failure = run.failure_reason("the environment probe failed");
    steps.push(run.step);
    if exit_code != Some(0) {
        return Err(failure);
    }
    match mcp_registration::validate_probe_output(&stdout) {
        Some(path) => Ok(path),
        None => Err("the environment probe returned an unusable path".to_string()),
    }
}

/// Runs the `add` step against `bridge`. `Err` carries the step (still
/// reported) alongside a fixed reason: [`RenderError::InstanceNotCarried`]
/// (unreachable here in practice -- `run_operation` already checked this
/// before any step ran) or a non-zero exit.
async fn run_add_step(
    config: &DaemonConfig,
    source: &RowSource,
    bridge: &str,
) -> Result<McpRegistrationStep, (McpRegistrationStep, String)> {
    let rendered = match source.spec.render_add(&source.target, bridge) {
        Ok(rendered) => rendered,
        Err(err) => {
            return Err((
                McpRegistrationStep {
                    argv: Vec::new(),
                    program_at: 0,
                    exit_code: None,
                    output: String::new(),
                },
                err.to_string(),
            ));
        }
    };
    let argv = full_argv(&source.launch_argv, rendered);
    let program_at = program_at_for(&source.launch_argv);
    let run = run_step(config, &source.env, argv, program_at, true, None).await;
    if run.exit_code == Some(0) {
        Ok(run.step)
    } else {
        let reason = run.failure_reason("the registration command failed");
        Err((run.step, reason))
    }
}

/// Runs the `remove` step. Unlike `add`, any exit the command reports (not
/// only zero) is accepted: removing a registration that is already gone is
/// the goal state, not a failure, and re-reading status afterwards is what
/// tells the caller whether the row ended up `not_registered`. Only a step
/// that could not be run at all (no exit code -- a spawn failure, a timeout,
/// or output over the limit) stops the operation.
async fn run_remove_step(
    config: &DaemonConfig,
    source: &RowSource,
) -> Result<McpRegistrationStep, (McpRegistrationStep, String)> {
    let argv = full_argv(
        &source.launch_argv,
        source.spec.render_remove(&source.target),
    );
    let program_at = program_at_for(&source.launch_argv);
    let run = run_step(config, &source.env, argv, program_at, true, None).await;
    if run.exit_code.is_some() {
        Ok(run.step)
    } else {
        let reason = run.failure_reason("the removal command could not be run");
        Err((run.step, reason))
    }
}

/// What running a settings-file edit came back with: the steps it ran
/// (possibly none, for a direct host edit) either way, paired with success
/// or a fixed failure reason.
enum EditOutcome {
    Applied(Vec<McpRegistrationStep>),
    Failed(Vec<McpRegistrationStep>, String),
}

/// One settings file a row edits beside its CLI's own registration command.
/// The kinds differ only in the file format they parse and write; reading,
/// writing back and deciding whether the owned entries hold are shared.
#[derive(Debug, Clone)]
enum SettingsEdit {
    Toml(mcp_registration::TomlSetSpec),
    /// The file spec and its path for the target, `{server}` replaced.
    Json(mcp_registration::JsonFileSpec, String),
}

/// What a [`SettingsEdit`] renders its values with, beyond the file itself.
#[derive(Debug, Clone)]
struct EditContext {
    target: mcp_registration::RegistrationTarget,
    os: yagura_os::program::HostOs,
    /// The path a hook command runs the daemon by, as the CLI's own
    /// environment sees it. `None` when there is none to name.
    daemon: Option<String>,
    /// The path to the bridge, as the CLI's own environment sees it. `None`
    /// when it is not known.
    bridge: Option<String>,
    /// What a removal does with the entries every instance shares. Read by a
    /// removal alone; every other context leaves it [`SharedRemoval::Unchecked`].
    shared: SharedRemoval,
}

/// What a removal does with the entries every instance shares, decided once
/// for the row ([`shared_removal`]) and read by every edit of it, whatever
/// the file format.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SharedRemoval {
    /// They go with this instance's own: nothing shared is left to serve
    /// another instance.
    Remove,
    /// They stay: these other instances' registrations remain (sorted, without
    /// repeats).
    OthersRemain(Vec<String>),
    /// They stay: the claim in this file holds another value.
    ClaimHeld(String),
    /// They stay: whether another instance still uses them could not be told.
    Unchecked,
}

impl SharedRemoval {
    fn takes_shared(&self) -> bool {
        matches!(self, Self::Remove)
    }

    /// Why the shared entries stay, for a step's output; `None` when they go.
    fn kept_because(&self) -> Option<String> {
        match self {
            Self::Remove => None,
            Self::OthersRemain(names) => Some(format!(
                "since other instances' registrations remain: {}",
                names.join(", ")
            )),
            Self::ClaimHeld(file) => Some(format!("since its claim in {file} holds another value")),
            Self::Unchecked => Some(
                "since whether another instance still uses them could not be checked".to_string(),
            ),
        }
    }
}

impl EditContext {
    fn vars(&self) -> mcp_registration::EntryVars<'_> {
        mcp_registration::EntryVars {
            target: &self.target,
            os: self.os,
            daemon: self.daemon.as_deref(),
            bridge: self.bridge.as_deref(),
        }
    }
}

/// Why a settings-file edit could not be made.
#[derive(Debug, Clone, Copy)]
enum EditError {
    Toml(toml_set::TomlSetError),
    Json(json_entry::JsonEntryError),
    /// The entries name the daemon, but there is no path to it they can
    /// carry.
    NoDaemon,
    /// The entries name the bridge, but there is no path to it they can
    /// carry.
    NoBridge,
}

impl From<mcp_registration::MissingPath> for EditError {
    fn from(missing: mcp_registration::MissingPath) -> Self {
        match missing {
            mcp_registration::MissingPath::Daemon => Self::NoDaemon,
            mcp_registration::MissingPath::Bridge => Self::NoBridge,
        }
    }
}

/// Which change an edit step makes to its settings file.
#[derive(Debug, Clone, Copy)]
enum EditChange {
    /// Sets the edit's values and adds the entries it owns.
    Set,
    /// Adds the entries the edit owns, leaving its values alone: what an
    /// out-of-date registration is rewritten with.
    SetEntries,
    /// Takes out the entries the edit owns.
    RemoveEntries,
}

/// What a removal does with an owned settings file it leaves holding nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyFile {
    /// The file stays, holding an empty object.
    Keep,
    /// The file is deleted when the edit's file is wholly the registration's
    /// own (`owned_file`).
    Delete,
}

/// How deleting an emptied owned file ended; none of these fails the
/// operation, since the entries were already taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Deletion {
    Deleted,
    /// The file is still there.
    Remains,
    /// The file is a symbolic link, which is the user's arrangement.
    IsLink,
    /// The row's replace tool cannot be asked to delete.
    NoTool,
    /// Whether the file is gone could not be found out.
    Unchecked,
}

/// What an edit step does when its settings file is not there.
#[derive(Debug, Clone, Copy)]
enum MissingFile {
    /// Nothing to do: the goal is already met.
    Done,
    /// The file is not the one the CLI reads; nothing is written.
    Fail,
    /// The file is created, starting from this content.
    StartFrom(&'static str),
}

impl SettingsEdit {
    /// Every settings file `spec` edits for `target`, in the order the profile
    /// declares them.
    fn of(
        spec: &mcp_registration::McpRegistrationSpec,
        target: &mcp_registration::RegistrationTarget,
    ) -> Vec<Self> {
        let mut edits = Vec::new();
        if let Some(toml_set) = spec.toml_set() {
            edits.push(Self::Toml(toml_set.clone()));
        }
        if let Some(json_entry) = spec.json_entry() {
            edits.extend(
                json_entry
                    .files()
                    .iter()
                    .map(|file| Self::Json(file.clone(), file.file(target))),
            );
        }
        edits
    }

    fn file(&self) -> &str {
        match self {
            Self::Toml(toml_set) => toml_set.file(),
            Self::Json(_, file) => file,
        }
    }

    /// The claim the edit's file holds, when it does.
    fn claim(&self) -> Option<&mcp_registration::Claim> {
        match self {
            Self::Toml(_) => None,
            Self::Json(file, _) => file.claim(),
        }
    }

    /// Whether the edit holds the claim: the file that names, or is read
    /// together with, the files written before it.
    fn holds_claim(&self) -> bool {
        matches!(self, Self::Json(file, _) if file.claim().is_some())
    }

    /// Whether the edit has anything to write on `os`.
    fn writes_on(&self, os: yagura_os::program::HostOs) -> bool {
        match self {
            Self::Toml(_) => true,
            Self::Json(file, _) => file.owns_entries_on(os),
        }
    }

    /// Whether the edit owns entries that removal takes out again on `os`.
    fn owns_entries(&self, os: yagura_os::program::HostOs) -> bool {
        match self {
            Self::Toml(toml_set) => toml_set.has_entries(),
            Self::Json(file, _) => file.owns_entries_on(os),
        }
    }

    /// Whether the edit owns entries on `os`.
    fn owns_entries_on(&self, os: yagura_os::program::HostOs) -> bool {
        match self {
            Self::Toml(toml_set) => toml_set.shares_entries_on(os),
            Self::Json(file, _) => file.owns_entries_on(os),
        }
    }

    /// Whether the edit's values written on `os` name the daemon.
    fn names_daemon(&self, os: yagura_os::program::HostOs) -> bool {
        matches!(self, Self::Json(file, _) if file.names_daemon(os))
    }

    /// Whether the edit's values written on `os` name the bridge.
    fn names_bridge(&self, os: yagura_os::program::HostOs) -> bool {
        matches!(self, Self::Json(file, _) if file.names_bridge(os))
    }

    /// Whether the edit's entries are shared by every instance on `os`.
    fn shares_entries(&self, os: yagura_os::program::HostOs) -> bool {
        match self {
            Self::Toml(toml_set) => toml_set.shares_entries_on(os),
            Self::Json(file, _) => file.shares_entries_on(os),
        }
    }

    /// Whether `content` holds a key this instance's Remove takes out, which is
    /// what lets a rewrite put the entries back. For a shared edit that is
    /// this instance's name among the registrations in `places`, the one
    /// place [`shared_removal`] reads the other instances from; `None` places
    /// (none could be derived) hold no key. For an edit of the instance's own
    /// file, one of the JSON file's own entries.
    fn holds_instance_key(
        &self,
        places: Option<&[mcp_registration::RegistrationPlace]>,
        target: &mcp_registration::RegistrationTarget,
        os: yagura_os::program::HostOs,
        content: &str,
    ) -> bool {
        if self.shares_entries(os) {
            return places.is_some_and(|places| {
                places.iter().any(|place| {
                    place.file() == self.file() && place.registers(content, target.server())
                })
            });
        }
        match self {
            // A TOML edit that owns entries on `os` always shares them.
            Self::Toml(_) => false,
            Self::Json(file, _) => {
                json_entry::any_present(content, &file.removal_keys(target, os, false)) == Ok(true)
            }
        }
    }

    /// The name [`mcp_registration::DerivedStatus::differs_in`] gives the
    /// owned entries.
    fn entries_label(
        &self,
        target: &mcp_registration::RegistrationTarget,
        os: yagura_os::program::HostOs,
    ) -> Option<String> {
        match self {
            Self::Toml(toml_set) => toml_set.entries_label(),
            Self::Json(file, _) => Some(file.label(target, os)),
        }
    }

    fn json_entries(
        file: &mcp_registration::JsonFileSpec,
        context: &EditContext,
    ) -> Result<Vec<(String, JsonValue)>, EditError> {
        Ok(file.entries(&context.vars())?)
    }

    /// The entries the edit owns on `context.os`, each named and written in
    /// the file's own notation as [`SettingsEdit::rewrite`] adds it.
    fn preview(&self, context: &EditContext) -> Vec<McpRegistrationEntry> {
        let file = self.file().to_string();
        match self {
            Self::Toml(toml_set) => toml_set
                .entry_edits(context.os)
                .into_iter()
                .filter_map(|edit| {
                    Some(McpRegistrationEntry {
                        file: file.clone(),
                        name: edit.table.last()?.clone(),
                        content: toml::Value::Table(edit.values.clone()).to_string(),
                    })
                })
                .collect(),
            Self::Json(spec, _) => spec
                .preview(&context.vars())
                .into_iter()
                .map(|(name, value)| McpRegistrationEntry {
                    file: file.clone(),
                    name,
                    content: value.to_string(),
                })
                .collect(),
        }
    }

    /// The rewritten text of `content`, `Ok(None)` when nothing changes.
    fn rewrite(
        &self,
        change: EditChange,
        context: &EditContext,
        content: &str,
    ) -> Result<Option<String>, EditError> {
        let updated = match (self, change) {
            (Self::Toml(toml_set), EditChange::Set | EditChange::SetEntries) => {
                // Retired keys go first so a key both retired and current ends up written.
                let retired = toml_set.retired_tables(context.os);
                let cleared = if retired.is_empty() {
                    content.to_string()
                } else {
                    toml_set::remove_tables(content, &retired).map_err(EditError::Toml)?
                };
                let edits = if matches!(change, EditChange::Set) {
                    toml_set.edits(&context.target, context.os)
                } else {
                    toml_set.entry_edits(context.os)
                };
                toml_set::apply_edits(&cleared, &edits).map_err(EditError::Toml)?
            }
            (Self::Toml(toml_set), EditChange::RemoveEntries) => {
                // Retired keys are no instance's current ones: they always go.
                let mut tables = toml_set.retired_tables(context.os);
                if context.shared.takes_shared() {
                    tables.extend(
                        toml_set
                            .entry_edits(context.os)
                            .into_iter()
                            .map(|edit| edit.table),
                    );
                }
                toml_set::remove_tables(content, &tables).map_err(EditError::Toml)?
            }
            (Self::Json(file, _), EditChange::Set | EditChange::SetEntries) => {
                json_entry::set_entries(content, &Self::json_entries(file, context)?)
                    .map_err(EditError::Json)?
            }
            (Self::Json(file, _), EditChange::RemoveEntries) => json_entry::remove_entries(
                content,
                &file.removal_keys(&context.target, context.os, context.shared.takes_shared()),
            )
            .map_err(EditError::Json)?,
        };
        Ok((updated != content).then_some(updated))
    }

    /// Whether every entry the edit owns is in `content` as it would write
    /// it.
    fn entries_hold(&self, context: &EditContext, content: &str) -> Result<bool, EditError> {
        match self {
            Self::Toml(toml_set) => {
                toml_set::edits_hold(content, &toml_set.entry_edits(context.os))
                    .map_err(EditError::Toml)
            }
            Self::Json(file, _) => {
                json_entry::entries_hold(content, &Self::json_entries(file, context)?)
                    .map_err(EditError::Json)
            }
        }
    }

    /// A TOML settings file that is not there is not the one the CLI reads;
    /// a JSON one holding only entries the row owns is created.
    fn missing_file(&self, change: EditChange) -> MissingFile {
        match (self, change) {
            (_, EditChange::RemoveEntries) => MissingFile::Done,
            (Self::Toml(_), EditChange::Set | EditChange::SetEntries) => MissingFile::Fail,
            (Self::Json(..), EditChange::Set | EditChange::SetEntries) => {
                MissingFile::StartFrom("{}\n")
            }
        }
    }

    /// Whether the whole file is the registration's own, so a removal that
    /// leaves it empty may delete it.
    fn owned_file(&self) -> bool {
        matches!(self, Self::Json(file, _) if file.owned_file())
    }

    /// Whether a removal that leaves `content` behind deletes the file.
    fn deletes_when_left(&self, empty: EmptyFile, content: &str) -> bool {
        empty == EmptyFile::Delete && self.owned_file() && json_entry::is_empty_object(content)
    }

    /// The step output of a removal that left the file empty and tried to
    /// delete it.
    fn describe_deletion(&self, context: &EditContext, deletion: Deletion) -> String {
        let file = self.file();
        let removed = self.describe(EditChange::RemoveEntries, context);
        match deletion {
            Deletion::Deleted => format!("{removed}, then deleted {file}, which held nothing else"),
            Deletion::Remains => {
                format!("{removed}; {file} holds nothing else but could not be deleted")
            }
            Deletion::IsLink => {
                format!(
                    "{removed}; {file} holds nothing else and stays, since it is a symbolic link"
                )
            }
            Deletion::NoTool => format!(
                "{removed}; {file} holds nothing else and stays, since the profile's replace tool cannot delete it"
            ),
            Deletion::Unchecked => format!(
                "{removed}; {file} holds nothing else, and whether it was deleted could not be checked"
            ),
        }
    }

    /// The step output naming what changed and where, never the values.
    fn describe(&self, change: EditChange, context: &EditContext) -> String {
        let file = self.file();
        let target = &context.target;
        match self {
            Self::Toml(toml_set) => {
                let entries = toml_set.entries_label();
                match change {
                    EditChange::Set => {
                        let keys: Vec<&str> =
                            toml_set.values().keys().map(String::as_str).collect();
                        let table = toml_set.table(target).join(".");
                        let owned = entries
                            .map(|under| format!(" and its entries under [{under}]"))
                            .unwrap_or_default();
                        format!("set {} in [{table}]{owned} of {file}", keys.join(", "))
                    }
                    EditChange::SetEntries => format!(
                        "set its entries under [{}] of {file}",
                        entries.unwrap_or_default()
                    ),
                    EditChange::RemoveEntries => {
                        let under = entries.unwrap_or_default();
                        match context.shared.kept_because() {
                            None => format!("removed its entries under [{under}] of {file}"),
                            Some(reason) => format!(
                                "left the shared entries under [{under}] in {file}, {reason}"
                            ),
                        }
                    }
                }
            }
            Self::Json(spec, _) => match change {
                EditChange::Set | EditChange::SetEntries => format!(
                    "set its entries {} in {file}",
                    spec.label(target, context.os)
                ),
                EditChange::RemoveEntries => {
                    let keys = spec.removal_keys(target, context.os, context.shared.takes_shared());
                    match context.shared.kept_because() {
                        Some(reason) if keys.is_empty() => format!(
                            "left the shared entries {} in {file}, {reason}",
                            spec.label(target, context.os)
                        ),
                        _ => format!("removed its entries {} from {file}", keys.join(", ")),
                    }
                }
            },
        }
    }

    /// The fixed reason the edit failed. In every case nothing about the
    /// file is written.
    fn failed(&self, err: Option<EditError>) -> String {
        let file = self.file();
        match (self, err) {
            (_, Some(EditError::Toml(toml_set::TomlSetError::NotATable))) => {
                format!("a value in `{file}` is in the way of a table to write")
            }
            (_, Some(EditError::Json(json_entry::JsonEntryError::Unparsable))) => {
                format!("`{file}` is not valid JSON")
            }
            (_, Some(EditError::Json(json_entry::JsonEntryError::NotAnObject))) => {
                format!("`{file}` does not hold a JSON object")
            }
            (_, Some(EditError::Json(json_entry::JsonEntryError::ParentNotAnObject))) => {
                format!(
                    "a value in `{file}` that is not an object is in the way of an entry to write"
                )
            }
            (_, Some(EditError::Json(json_entry::JsonEntryError::InvalidPointer))) => {
                format!("an entry name for `{file}` is not a valid JSON Pointer")
            }
            (_, Some(EditError::NoDaemon)) => {
                format!("no path to the daemon can be written into `{file}`")
            }
            (_, Some(EditError::NoBridge)) => {
                format!("no path to the bridge can be written into `{file}`")
            }
            (Self::Json(..), _) => format!("`{file}` could not be read"),
            (Self::Toml(_), _) => format!("the table was not found in `{file}`"),
        }
    }
}

/// Makes `change` to `edit`'s settings file: through the row's own
/// `files.read` / `files.replace` tools when it has them, directly under the
/// configured home directory otherwise (the same `files`-or-not split
/// [`read_file_observation`] uses for reading status).
async fn run_edit(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    edit: &SettingsEdit,
    change: EditChange,
    empty: EmptyFile,
    context: &EditContext,
) -> EditOutcome {
    match row.spec.render_file_read(edit.file()) {
        None => run_edit_host(config, edit, change, empty, context).await,
        Some(read_argv) => {
            run_edit_via_files(config, row, edit, change, empty, context, read_argv).await
        }
    }
}

/// What editing a row's settings files needs of the row: its registration
/// table and the environment its file tools run under.
#[derive(Clone, Copy)]
struct RowFiles<'a> {
    spec: &'a mcp_registration::McpRegistrationSpec,
    env: &'a [(OsString, OsString)],
    /// The report folder an entry that names the daemon's copy points into.
    report: &'a ReportView,
}

impl<'a> RowFiles<'a> {
    fn of(source: &'a RowSource, report: &'a ReportView) -> Self {
        Self {
            spec: &source.spec,
            env: &source.env,
            report,
        }
    }
}

/// A host settings file, read and replaced directly (no `files` tool): one
/// combined step, carrying no argv (design: "a step that reads or writes a
/// file rather than running a command carries an empty `argv`") and no part
/// of the value it wrote.
async fn run_edit_host(
    config: &DaemonConfig,
    edit: &SettingsEdit,
    change: EditChange,
    empty: EmptyFile,
    context: &EditContext,
) -> EditOutcome {
    let Some(home) = config.home_dir.clone() else {
        return EditOutcome::Failed(Vec::new(), edit.failed(None));
    };
    let path = home.join(edit.file());
    let missing = edit.missing_file(change);
    let owned_edit = edit.clone();
    let owned_context = context.clone();
    let applied =
        tokio::task::spawn_blocking(move || -> Result<Option<Deletion>, Option<EditError>> {
            let left = rewrite_host_file(&path, missing, |content| {
                owned_edit.rewrite(change, &owned_context, content)
            })?;
            // The entries are written out first; a deletion that fails after that
            // leaves the file holding what the edit wrote.
            Ok(left
                .filter(|content| owned_edit.deletes_when_left(empty, content))
                .map(|_| delete_host_file(&path)))
        })
        .await
        // Unreachable in practice (`rewrite_host_file` does not panic).
        .unwrap_or(Err(None));
    match applied {
        Ok(deletion) => {
            let output = match deletion {
                None => edit.describe(change, context),
                Some(deletion) => {
                    if deletion != Deletion::Deleted {
                        tracing::warn!(?deletion, "an emptied settings file was not deleted");
                    }
                    edit.describe_deletion(context, deletion)
                }
            };
            EditOutcome::Applied(vec![McpRegistrationStep {
                argv: Vec::new(),
                program_at: 0,
                exit_code: None,
                output,
            }])
        }
        Err(err) => EditOutcome::Failed(Vec::new(), edit.failed(err)),
    }
}

/// Deletes the host settings file at `path` unless it is a symbolic link,
/// which stays as the user arranged it.
fn delete_host_file(path: &Path) -> Deletion {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Deletion::IsLink,
        Ok(_) => match std::fs::remove_file(path) {
            Ok(()) => Deletion::Deleted,
            Err(_) => match std::fs::symlink_metadata(path) {
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => Deletion::Deleted,
                Ok(_) => Deletion::Remains,
                Err(_) => Deletion::Unchecked,
            },
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Deletion::Deleted,
        Err(_) => Deletion::Unchecked,
    }
}

/// Reads `path`, rewrites it with `rewrite`, and writes the result back
/// ([`yagura_os::replace_existing_file`], a temporary file renamed over the
/// original). A missing file is handled as `missing` says; a rewrite that
/// changes an existing file in nothing writes nothing. `Err` for any failure
/// along the way -- carrying the edit's own error when it was the edit that
/// failed -- leaves the original file untouched. `Ok` carries the content the
/// file holds now, `None` when there is no file.
fn rewrite_host_file(
    path: &Path,
    missing: MissingFile,
    rewrite: impl FnOnce(&str) -> Result<Option<String>, EditError>,
) -> Result<Option<String>, Option<EditError>> {
    let (content, exists) = match crate::config_file::read_regular_text(path) {
        Ok(content) => (content, true),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => match missing {
            MissingFile::Done => return Ok(None),
            MissingFile::Fail => return Err(None),
            MissingFile::StartFrom(seed) => (seed.to_string(), false),
        },
        Err(_) => return Err(None),
    };
    let updated = rewrite(&content).map_err(Some)?;
    match (updated, exists) {
        (Some(updated), true) => {
            yagura_os::replace_existing_file(path, &updated).map_err(|_| None)?;
            Ok(Some(updated))
        }
        (None, true) => Ok(Some(content)),
        (updated, false) => {
            let created = updated.unwrap_or(content);
            create_host_file(path, &created).map_err(|_| None)?;
            Ok(Some(created))
        }
    }
}

/// Creates the settings file at `path`, and any missing directory above it,
/// holding `content`: written to a temporary file beside it and renamed into
/// place, so the CLI never reads a partly written file.
fn create_host_file(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write as _;
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the settings file has no parent directory or file name",
        ));
    };
    std::fs::create_dir_all(dir)?;
    let mut temp_name = OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".tmp-{}", std::process::id()));
    let temp_path = dir.join(temp_name);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    // The file holds commands a CLI will run: owner-only from creation on.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&temp_path).and_then(|mut temp| {
        temp.write_all(content.as_bytes())
            .and_then(|()| temp.sync_all())
    });
    let result = written.and_then(|()| std::fs::rename(&temp_path, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp_path);
    }
    result
}

/// A foreign-environment settings file, edited through the row's own
/// `files.read` / `files.replace` tools: two steps, each carrying its own
/// argv but never its content (design: a file step's output is never shown).
async fn run_edit_via_files(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    edit: &SettingsEdit,
    change: EditChange,
    empty: EmptyFile,
    context: &EditContext,
    read_argv: Vec<String>,
) -> EditOutcome {
    let mut steps = Vec::new();
    let verify_argv = read_argv.clone();
    let read = run_step(config, row.env, read_argv, 0, false, None).await;
    let read_code = read.exit_code;
    let read_stdout = read.stdout.clone();
    let read_failure = read.failure_reason(&edit.failed(None));
    steps.push(read.step);
    let absent_exit = row.spec.files_absent_exit();
    let absent = absent_exit.is_some() && read_code == absent_exit;
    let content = if absent {
        match edit.missing_file(change) {
            MissingFile::Done => {
                describe_on_last(&mut steps, edit.describe(change, context));
                return EditOutcome::Applied(steps);
            }
            MissingFile::Fail => return EditOutcome::Failed(steps, read_failure),
            MissingFile::StartFrom(seed) => seed.to_string(),
        }
    } else {
        if read_code != Some(0) {
            return EditOutcome::Failed(steps, read_failure);
        }
        let Ok(content) = String::from_utf8(read_stdout) else {
            return EditOutcome::Failed(steps, edit.failed(None));
        };
        content
    };
    let updated = match edit.rewrite(change, context, &content) {
        Ok(Some(updated)) => updated,
        Ok(None) if !absent => {
            // Nothing to write; a file already left empty is still deleted.
            if edit.deletes_when_left(empty, &content) {
                delete_via_files(config, row, edit, context, verify_argv, &mut steps).await;
            } else {
                describe_on_last(&mut steps, edit.describe(change, context));
            }
            return EditOutcome::Applied(steps);
        }
        Ok(None) => content,
        Err(err) => return EditOutcome::Failed(steps, edit.failed(Some(err))),
    };
    let Some(replace_argv) = row.spec.render_file_replace(edit.file()) else {
        return EditOutcome::Failed(steps, edit.failed(None));
    };
    let deletes = edit.deletes_when_left(empty, &updated);
    let replace = run_step(
        config,
        row.env,
        replace_argv,
        0,
        false,
        Some(updated.into_bytes()),
    )
    .await;
    let replace_ok = replace.exit_code == Some(0);
    let replace_failure = replace.failure_reason(&format!("could not write `{}`", edit.file()));
    steps.push(replace.step);
    if !replace_ok {
        return EditOutcome::Failed(steps, replace_failure);
    }
    if deletes {
        delete_via_files(config, row, edit, context, verify_argv, &mut steps).await;
    } else {
        describe_on_last(&mut steps, edit.describe(change, context));
    }
    EditOutcome::Applied(steps)
}

/// Puts what the edit changed on the last file step, as a host edit's single
/// step carries it; the file's content never appears there.
fn describe_on_last(steps: &mut [McpRegistrationStep], output: String) {
    if let Some(last) = steps.last_mut() {
        last.output = output;
    }
}

/// Deletes the emptied owned file through the row's replace tool and reads it
/// again to see whether it is gone: the delete step's own exit code says
/// nothing the read does not. The outcome is written onto the last step (the
/// read, or the write when the tool cannot delete); a failure here never fails
/// the operation.
async fn delete_via_files(
    config: &DaemonConfig,
    row: RowFiles<'_>,
    edit: &SettingsEdit,
    context: &EditContext,
    read_argv: Vec<String>,
    steps: &mut Vec<McpRegistrationStep>,
) {
    let deletion = match row.spec.render_file_delete(edit.file()) {
        None => Deletion::NoTool,
        Some(delete_argv) => {
            let delete = run_step(
                config,
                row.env,
                delete_argv,
                0,
                false,
                Some(b"{}\n".to_vec()),
            )
            .await;
            steps.push(delete.step);
            let verify = run_step(config, row.env, read_argv, 0, false, None).await;
            let absent = row.spec.files_absent_exit();
            let deletion = if absent.is_some() && verify.exit_code == absent {
                Deletion::Deleted
            } else if verify.exit_code == Some(0) {
                Deletion::Remains
            } else {
                Deletion::Unchecked
            };
            steps.push(verify.step);
            deletion
        }
    };
    if deletion != Deletion::Deleted {
        tracing::warn!(?deletion, "an emptied settings file was not deleted");
    }
    describe_on_last(steps, edit.describe_deletion(context, deletion));
}

/// One step's own child-process outcome: the wire
/// [`McpRegistrationStep`] for the result push, plus the raw exit code and
/// stdout a multi-step edit (`toml_set` through `files.read`) needs but must
/// never itself put in the step's own `output` (design: a file step never
/// carries its content).
struct StepRun {
    step: McpRegistrationStep,
    exit_code: Option<i32>,
    stdout: Vec<u8>,
    /// The fixed reason the step was refused with before it started.
    refused: Option<&'static str>,
}

impl StepRun {
    /// The reason this step failed: its refusal's own reason when it was
    /// refused before starting, `otherwise` for any other failure.
    fn failure_reason(&self, otherwise: &str) -> String {
        self.refused.unwrap_or(otherwise).to_string()
    }
}

/// Runs one operation step: `argv` as a child, `stdin` written and closed
/// when given. `show_output` decides whether the step's own sanitized,
/// combined stdout and stderr reach [`McpRegistrationStep::output`] (an
/// operation step's own output is shown to the caller who ran it; a
/// `files.read` / `files.replace` tool's is not, so a settings file's
/// content never leaves the daemon through this path).
async fn run_step(
    config: &DaemonConfig,
    env: &[(OsString, OsString)],
    argv: Vec<String>,
    program_at: u32,
    show_output: bool,
    stdin: Option<Vec<u8>>,
) -> StepRun {
    let display_argv = argv.clone();
    let outcome = run_captured(config, argv, env, stdin).await;
    let refused = match outcome {
        SpawnOutcome::Refused(reason) => Some(reason),
        _ => None,
    };
    let (exit_code, stdout, raw_output): (Option<i32>, Vec<u8>, Vec<u8>) = match outcome {
        SpawnOutcome::Refused(reason) => (None, Vec::new(), reason.as_bytes().to_vec()),
        SpawnOutcome::Exited {
            code,
            stdout,
            stderr,
        } => {
            let mut combined = stdout.clone();
            combined.extend_from_slice(&stderr);
            (code, stdout, combined)
        }
        SpawnOutcome::SpawnFailed => (
            None,
            Vec::new(),
            b"the executable could not be started".to_vec(),
        ),
        SpawnOutcome::TimedOut => (
            None,
            Vec::new(),
            b"the command did not finish within its time limit".to_vec(),
        ),
        SpawnOutcome::OutputTooLarge => (
            None,
            Vec::new(),
            b"the command's output was larger than accepted".to_vec(),
        ),
    };
    // A refusal's fixed sentence carries nothing the child produced, so it is
    // shown even where the child's own output is not.
    let output = if show_output || refused.is_some() {
        mcp_registration::sanitize_output(&raw_output, mcp_registration::STEP_OUTPUT_MAX_BYTES)
    } else {
        String::new()
    };
    StepRun {
        step: McpRegistrationStep {
            argv: display_argv,
            program_at,
            exit_code,
            output,
        },
        exit_code,
        stdout,
        refused,
    }
}
