//! The plan ledger's IPC surface: [`PlanRuntime`] (store lifecycle, per-plan
//! lock table) and the `create_plan` / `update_plan` / `get_plan` /
//! `list_plans` / `delete_plan` handlers, plus the approver-only assignment,
//! owner and role-table handlers.
//!
//! Authorization is never derived here: every handler passes the connection's
//! [`RequestOrigin`] to [`plan_permit`]'s `issue_*` functions and writes only
//! through the permit they return. A structural change (`update_plan` /
//! `delete_plan`) first confirms the plan still exists, then takes that
//! plan's lock, then re-derives the grant from inside it --
//! `issue_change` decides relation and liveness fresh every time, so a grant
//! from a moment ago is never replayed as though it still held.

use std::collections::HashSet;
use std::sync::Arc;

use tokio::sync::Semaphore;

use yagura_protocol::{
    DaemonMessage, DaemonPush, PlanInfo, PlanTaskInfo, PlanTaskSpec, PromptCarry, RoleEntry,
    RoleListEntry, RolePromptSummary, TaskAssignment, validate_launch_option_value,
};

use crate::approval::ApprovalBroker;
use crate::config::DaemonConfig;
use crate::control::{self, RequestOrigin};
use crate::handoff::compose_plan_approved_notice;
use crate::inbox::Parcel;
use crate::live_policy::PolicyCell;
use crate::plan;
use crate::plan_permit::{self, ChangeKind, LockTable, PermitError, ReadScope};
use crate::plan_store::{
    ApproveOutcome, ClearOutcome, PlanDetail, PlanStore, PlanStoreError, PlanTaskInstructionNotice,
    PlanTaskRecord, PlanTaskReport,
};
use crate::profile;
use crate::role_prompt::{RolePrompt, ValidPrompt};
use crate::role_save::{Convergence, SaveOutcome};
use crate::roles::{self, RoleChoice, RoleRow, RolesError, RolesTable, is_valid_role_name};
use crate::store::StoreError;
use crate::window::task_report::ReportChange;
use crate::window::{WindowLiveness, WindowRegistry};

use super::role_files::{RoleFiles, with_role_files, with_settled_role_files};
use super::store_gate::{StoreAccessError, StoreGate};
use super::window_role::{no_such_role_msg, role_name_not_valid_msg};
use super::{Outbound, approver_only_msg, error_msg, window_not_found_msg};

/// [`super::chat::ChatRuntime`]'s counterpart for the plan ledger: the store
/// gate and the per-plan lock table, together.
pub struct PlanRuntime {
    store: StoreGate<PlanStore>,
    locks: Arc<LockTable>,
}

impl PlanRuntime {
    /// A disabled runtime: every plan tool answers `unsupported`.
    /// [`super::IpcServer::new`] uses this so its own construction never
    /// touches a database.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            store: StoreGate::disabled(),
            locks: Arc::new(LockTable::new()),
        }
    }

    /// [`Self::disabled`], logging why (once) first.
    fn disabled_with_reason(reason: &str) -> Self {
        tracing::warn!("plan ledger disabled: {reason}");
        Self::disabled()
    }

    /// Opens the plan store after a restart (clearing every plan's owner and
    /// task window binding that names a window not in `remaining`), or
    /// returns a disabled runtime when no store path is resolved or the open
    /// fails.
    ///
    /// A caller in an async context must run this on a blocking thread
    /// (`tokio::task::spawn_blocking`): opening a database is blocking I/O.
    #[must_use]
    pub fn from_config(config: &DaemonConfig, remaining: &[String]) -> Self {
        let Some(db_path) = config.store_db_path_resolved.as_ref() else {
            return Self::disabled_with_reason("no store database path is resolved");
        };
        match PlanStore::open_as_new_boot(db_path, remaining) {
            Ok(store) => {
                tracing::info!("plan store: {}", db_path.display());
                Self {
                    store: StoreGate::opened(store),
                    locks: Arc::new(LockTable::new()),
                }
            }
            Err(err) => {
                Self::disabled_with_reason(&format!("failed to open the plan store: {err}"))
            }
        }
    }

    /// The lock table this runtime's own handlers acquire a plan's guard
    /// from -- the same table a caller holding a guard across a request (a
    /// test, typically) inspects through [`LockTable::len`].
    #[must_use]
    pub fn locks(&self) -> Arc<LockTable> {
        Arc::clone(&self.locks)
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.store.is_enabled()
    }

    pub(super) async fn with_store<R, F>(&self, f: F) -> Result<R, StoreAccessError>
    where
        F: FnOnce(&mut PlanStore) -> R + Send + 'static,
        R: Send + 'static,
    {
        self.store.with_store(f).await
    }
}

/// Reads the role table and the profile listing together, on a blocking
/// thread, admitted only by `permits`: both are blocking
/// file-system reads that a request-path handler must never perform on its
/// own async task, the same discipline `workspace_walks`
/// (`window.rs`'s `open_impl`) holds for `resolve_key_blocking`.
///
/// When the access cannot run at all, it reads as an empty table and no
/// profiles.
pub(super) async fn load_role_and_profile_state_blocking(
    config: &DaemonConfig,
    permits: &Semaphore,
) -> (Result<RolesTable, RolesError>, profile::ProfileListing) {
    with_role_files(config, permits, |files| (files.roles(), files.profiles()))
        .await
        .unwrap_or_else(|| {
            (
                Ok(RolesTable {
                    rows: Vec::new(),
                    default_role: None,
                }),
                profile::ProfileListing {
                    profiles: Vec::new(),
                    warnings: Vec::new(),
                },
            )
        })
}

/// [`plan::validate_plan`] on a blocking thread admitted by `permits`: its
/// work grows with the plan's size, and on the async runtime it would hold up
/// every other request for as long as it runs.
///
/// Returns `None` when the check could not run (the runtime is shutting down).
async fn validate_plan_blocking(
    spec: plan::PlanSpec,
    profile_ids: HashSet<String>,
    permits: &Semaphore,
) -> Option<Result<plan::ValidatedPlan, Vec<plan::PlanError>>> {
    let _permit = permits.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || plan::validate_plan(&spec, |id| profile_ids.contains(id)))
        .await
        .ok()
}

// --- create_plan ---------------------------------------------------------

/// Why `create_plan`'s write failed, beyond a permit refusal.
enum CreateOutcome {
    Create(PlanStoreError),
    ReadBack(StoreError),
    /// The row `create_plan` just inserted was gone by the time this same
    /// call read it back. Unreachable in practice: the store's own mutex is
    /// held for the whole closure, so nothing else could have deleted it in
    /// between.
    Vanished,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_create_plan(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    policy: &PolicyCell,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    title: String,
    tasks: Vec<PlanTaskSpec>,
    ticket_ref: Option<String>,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }

    let create_permit = match plan_permit::issue_create(state.origin(), registry) {
        Ok(permit) => permit,
        Err(err) => {
            outbound.reply(&permit_error_msg(err));
            return;
        }
    };

    let (roles_result, profile_listing) =
        load_role_and_profile_state_blocking(config, permits).await;
    let profile_ids: HashSet<String> = profile_listing
        .profiles
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    let spec = plan::PlanSpec {
        title,
        tasks: tasks.into_iter().map(to_task_spec).collect(),
        ticket_ref,
    };
    let validated = match validate_plan_blocking(spec, profile_ids, permits).await {
        Some(Ok(validated)) => validated,
        Some(Err(errors)) => {
            outbound.reply(&invalid_argument_msg(&errors));
            return;
        }
        None => {
            outbound.reply(&internal_msg());
            return;
        }
    };

    // A plan created while the operator must confirm plans starts waiting
    // for that confirmation; `plan_permit::issue_change` reads this same
    // column back to gate `open_task_window` on it.
    let review = policy
        .snapshot()
        .plans_require_approval
        .then_some(crate::plan_store::PlanReview::Pending);
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, CreateOutcome> {
            let plan_id = store
                .create_plan(&create_permit, &validated, review)
                .map_err(CreateOutcome::Create)?;
            store
                .get_plan(&plan_id)
                .map_err(CreateOutcome::ReadBack)?
                .ok_or(CreateOutcome::Vanished)
        })
        .await;

    match result {
        Ok(Ok(detail)) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: info.plan_id.clone(),
            });
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(CreateOutcome::Create(PlanStoreError::ResourceExhausted(_)))) => {
            outbound.reply(&resource_exhausted_msg());
        }
        Ok(Err(CreateOutcome::Create(PlanStoreError::AttachmentNotFound))) => {
            outbound.reply(&attachment_not_found_msg());
        }
        Ok(Err(CreateOutcome::Create(PlanStoreError::Store(store_err)))) => {
            tracing::warn!(error = %store_err, "plan create failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(CreateOutcome::ReadBack(store_err))) => {
            tracing::warn!(error = %store_err, "plan read-back after create failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(CreateOutcome::Vanished)) => {
            tracing::warn!("plan create succeeded but the row could not be read back");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

// --- update_plan -----------------------------------------------------------

/// Why `update_plan`'s write failed, beyond a permit refusal.
enum UpdateOutcome {
    Permit(PermitError),
    Write(StoreError),
    AttachmentNotFound,
    /// Unreachable in practice, the same way [`CreateOutcome::Vanished`] is.
    Vanished,
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_update_plan(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    title: Option<String>,
    tasks: Vec<PlanTaskSpec>,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if matches!(state.origin(), RequestOrigin::External) {
        outbound.reply(&auth_failed_msg());
        return;
    }

    let (roles_result, profile_listing) =
        load_role_and_profile_state_blocking(config, permits).await;

    // Doubles as the existence check every change request needs before a
    // lock is ever taken: a `plan_id` nobody ever created must
    // never grow the lock table.
    let existing_title = {
        let plan_id = plan_id.clone();
        match ledger
            .with_store(move |store| store.get_plan(&plan_id))
            .await
        {
            Ok(Ok(Some(detail))) => detail.title,
            Ok(Ok(None)) => {
                outbound.reply(&plan_not_found_msg());
                return;
            }
            Ok(Err(store_err)) => {
                tracing::warn!(error = %store_err, "plan read-before-update failed");
                outbound.reply(&internal_msg());
                return;
            }
            Err(access_err) => {
                outbound.reply(&map_access_error(access_err));
                return;
            }
        }
    };

    let profile_ids: HashSet<String> = profile_listing
        .profiles
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    let spec = plan::PlanSpec {
        title: title.unwrap_or(existing_title),
        tasks: tasks.into_iter().map(to_task_spec).collect(),
        ticket_ref: None,
    };
    let validated = match validate_plan_blocking(spec, profile_ids, permits).await {
        Some(Ok(validated)) => validated,
        Some(Err(errors)) => {
            outbound.reply(&invalid_argument_msg(&errors));
            return;
        }
        None => {
            outbound.reply(&internal_msg());
            return;
        }
    };

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, UpdateOutcome> {
            let permit =
                plan_permit::issue_change(&origin, ChangeKind::UpdatePlan, guard, store, &registry)
                    .map_err(UpdateOutcome::Permit)?;
            let bound_before =
                bound_windows(store, permit.plan_id()).map_err(UpdateOutcome::Write)?;
            store
                .replace_tasks(&permit, &validated)
                .map_err(|error| match error {
                    PlanStoreError::Store(error) => UpdateOutcome::Write(error),
                    // A replace is never refused on a resource limit.
                    PlanStoreError::AttachmentNotFound | PlanStoreError::ResourceExhausted(_) => {
                        UpdateOutcome::AttachmentNotFound
                    }
                })?;
            // Still under the plan's lock: a task left out of the plan
            // unbinds its window.
            let dropped: Vec<String> = bound_before
                .into_iter()
                .filter(|(task_id, _)| !validated.tasks.iter().any(|task| &task.task_id == task_id))
                .map(|(_, window_id)| window_id)
                .collect();
            registry.change_task_reports(&dropped, ReportChange::Unbound);
            store
                .get_plan(permit.plan_id())
                .map_err(UpdateOutcome::Write)?
                .ok_or(UpdateOutcome::Vanished)
        })
        .await;

    match result {
        Ok(Ok(detail)) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: info.plan_id.clone(),
            });
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(UpdateOutcome::Permit(PermitError::PlanNotFound))) => {
            // Discovered gone only once the lock was finally taken (a
            // concurrent delete raced this request): the entry a moment ago
            // named a real plan, so it is removed now rather than left
            // behind.
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Err(UpdateOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(UpdateOutcome::Write(store_err))) => {
            tracing::warn!(error = %store_err, "plan update failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(UpdateOutcome::AttachmentNotFound)) => {
            outbound.reply(&attachment_not_found_msg());
        }
        Ok(Err(UpdateOutcome::Vanished)) => {
            tracing::warn!("plan update succeeded but the row could not be read back");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

/// `(task_id, window_id)` of every task of `plan_id` that has a window bound,
/// read under the plan's lock.
fn bound_windows(
    store: &crate::plan_store::PlanStore,
    plan_id: &str,
) -> Result<Vec<(String, String)>, StoreError> {
    Ok(store.get_plan(plan_id)?.map_or_else(Vec::new, |detail| {
        detail
            .tasks
            .into_iter()
            .filter_map(|task| task.window_id.map(|window_id| (task.task_id, window_id)))
            .collect()
    }))
}

// --- get_plan / list_plans -------------------------------------------------

/// Why `get_plan`'s read failed, beyond a permit refusal.
enum ReadOutcome {
    Permit(PermitError),
    Store(StoreError),
    /// The permit was granted (an approver reaches every id unconditionally)
    /// but the id names nothing: the same refusal a window's own
    /// out-of-range read gets.
    NotFound,
}

pub(super) async fn handle_get_plan(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if matches!(state.origin(), RequestOrigin::External) {
        outbound.reply(&auth_failed_msg());
        return;
    }

    let (roles_result, _profiles) = load_role_and_profile_state_blocking(config, permits).await;

    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, ReadOutcome> {
            let permit = plan_permit::issue_read(&origin, &plan_id, store, &registry)
                .map_err(ReadOutcome::Permit)?;
            let mut detail = store
                .get_plan(permit.plan_id())
                .map_err(ReadOutcome::Store)?
                .ok_or(ReadOutcome::NotFound)?;
            narrow_to_scope(&mut detail, permit.scope());
            Ok(detail)
        })
        .await;

    match result {
        Ok(Ok(detail)) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(ReadOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(ReadOutcome::NotFound)) => outbound.reply(&plan_not_found_msg()),
        Ok(Err(ReadOutcome::Store(store_err))) => {
            tracing::warn!(error = %store_err, "plan read failed");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

/// Drops from `detail` what `scope` does not let its reader see: the
/// instructions and reports of the tasks bound to another window or to none.
fn narrow_to_scope(detail: &mut PlanDetail, scope: &ReadScope) {
    let ReadScope::Bound { window_id } = scope else {
        return;
    };
    for task in &mut detail.tasks {
        if task.window_id.as_deref() != Some(window_id.as_str()) {
            task.instruction = None;
            task.instruction_attachment_id = None;
            task.report = None;
        }
    }
}

pub(super) async fn handle_list_plans(
    ledger: &PlanRuntime,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if matches!(state.origin(), RequestOrigin::External) {
        outbound.reply(&auth_failed_msg());
        return;
    }
    let origin = state.origin().clone();
    let result = ledger
        .with_store(move |store| list_visible_plans(store, &origin))
        .await;
    match result {
        Ok(Ok(plans)) => outbound.reply(&DaemonMessage::PlanList { plans }),
        Ok(Err(store_err)) => {
            tracing::warn!(error = %store_err, "plan listing failed");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

/// The plans `origin` may see: every plan for an approver, and for a window
/// only those it owns or holds a task binding in.
fn list_visible_plans(
    store: &PlanStore,
    origin: &RequestOrigin,
) -> Result<Vec<yagura_protocol::PlanSummary>, StoreError> {
    let summaries = store.list_plans()?;
    let mut visible = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let include = match origin {
            RequestOrigin::Approver => true,
            RequestOrigin::Window(window_id) => {
                summary.owner_window.as_deref() == Some(window_id.as_str())
                    || store.get_plan(&summary.plan_id)?.is_some_and(|detail| {
                        detail
                            .tasks
                            .iter()
                            .any(|task| task.window_id.as_deref() == Some(window_id.as_str()))
                    })
            }
            RequestOrigin::External => false,
        };
        if include {
            visible.push(yagura_protocol::PlanSummary {
                plan_id: summary.plan_id,
                title: summary.title,
                owner_window: summary.owner_window,
                task_count: u32::try_from(summary.task_count).unwrap_or(u32::MAX),
                review: summary.review,
                unseen_changes: summary.unseen_changes,
                ticket_ref: summary.ticket_ref,
            });
        }
    }
    Ok(visible)
}

// --- delete_plan -----------------------------------------------------------

/// Why `delete_plan`'s write failed, beyond a permit refusal.
enum ChangeOutcome {
    Permit(PermitError),
    Write(StoreError),
}

/// Whether `plan_id` currently names a stored plan, or the reply to send in
/// its place when the check itself could not run.
// The error is the wire message itself, as in `validate_task_assignment`.
#[allow(clippy::result_large_err)]
pub(super) async fn plan_exists(
    ledger: &PlanRuntime,
    plan_id: &str,
) -> Result<bool, DaemonMessage> {
    let plan_id = plan_id.to_string();
    match ledger
        .with_store(move |store| store.get_plan(&plan_id).map(|detail| detail.is_some()))
        .await
    {
        Ok(Ok(exists)) => Ok(exists),
        Ok(Err(store_err)) => {
            tracing::warn!(error = %store_err, "plan existence check failed");
            Err(internal_msg())
        }
        Err(access_err) => Err(map_access_error(access_err)),
    }
}

/// Why a task notice state was not recorded under the plan's lock.
enum NoticeRefusal {
    Permit(PermitError),
    Write(StoreError),
}

/// Records `state` for `task_id`'s instruction notice while the task is still
/// bound to `window_id`, and tells the approvers the plan changed. A task
/// rebound elsewhere since is left to its new window.
pub(super) async fn record_task_notice(
    ledger: &PlanRuntime,
    broker: &ApprovalBroker,
    window_id: &str,
    plan_id: &str,
    task_id: &str,
    state: yagura_protocol::InstructionNoticeState,
) {
    // Checked before locking: locking an id creates its lock-table entry.
    if !matches!(plan_exists(ledger, plan_id).await, Ok(true)) {
        return;
    }
    let guard = ledger.locks().lock(plan_id).await;
    let window_id = window_id.to_string();
    let task_id = task_id.to_string();
    let recorded = ledger
        .with_store(move |store| {
            let permit = plan_permit::issue_notice(&window_id, &task_id, guard, store)
                .map_err(NoticeRefusal::Permit)?;
            store
                .write_instruction_notice(&permit, state)
                .map_err(NoticeRefusal::Write)
        })
        .await;
    match recorded {
        Ok(Ok(())) => {
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: plan_id.to_string(),
            });
        }
        Ok(Err(NoticeRefusal::Permit(PermitError::PlanNotFound))) => {
            // Deleted between the existence check and the lock.
            ledger.locks().remove(plan_id);
        }
        Ok(Err(NoticeRefusal::Permit(_))) => {}
        Ok(Err(NoticeRefusal::Write(err))) => {
            tracing::warn!(error = %err, "task notice state write failed");
        }
        Err(_) => {
            tracing::warn!("the plan store became unavailable while recording a task notice");
        }
    }
}

pub(super) async fn handle_delete_plan(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if matches!(state.origin(), RequestOrigin::External) {
        outbound.reply(&auth_failed_msg());
        return;
    }

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(msg) => {
            outbound.reply(&msg);
            return;
        }
    }

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let result = ledger
        .with_store(move |store| -> Result<(), ChangeOutcome> {
            let permit =
                plan_permit::issue_change(&origin, ChangeKind::DeletePlan, guard, store, &registry)
                    .map_err(ChangeOutcome::Permit)?;
            let unbound: Vec<String> = bound_windows(store, permit.plan_id())
                .map_err(ChangeOutcome::Write)?
                .into_iter()
                .map(|(_, window_id)| window_id)
                .collect();
            store.delete_plan(permit).map_err(ChangeOutcome::Write)?;
            registry.change_task_reports(&unbound, ReportChange::Unbound);
            Ok(())
        })
        .await;

    match result {
        Ok(Ok(())) => {
            ledger.locks().remove(&plan_id);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: plan_id.clone(),
            });
            outbound.reply(&DaemonMessage::PlanDeleted { plan_id });
        }
        Ok(Err(ChangeOutcome::Permit(PermitError::PlanNotFound))) => {
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Err(ChangeOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(ChangeOutcome::Write(store_err))) => {
            tracing::warn!(error = %store_err, "plan delete failed");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

// --- user assignment override / owner nomination --------------------------

/// Turns a `ChangeKind`-guarded write's result into a reply plus the
/// `plan_changed` push every structural change makes, shared by
/// [`handle_set_task_assignment`], [`handle_clear_task_assignment`] and
/// [`handle_set_plan_owner`]. [`handle_update_plan`] and [`handle_delete_plan`]
/// answer this same shape themselves, since each also has its own
/// argument-validation or id-echoing step around it.
async fn reply_with_changed_plan(
    ledger: &PlanRuntime,
    broker: &Arc<ApprovalBroker>,
    outbound: &Arc<Outbound>,
    plan_id: &str,
    roles_result: Result<RolesTable, RolesError>,
    result: Result<Result<PlanDetail, UpdateOutcome>, StoreAccessError>,
) {
    match result {
        Ok(Ok(detail)) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: info.plan_id.clone(),
            });
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(UpdateOutcome::Permit(PermitError::PlanNotFound))) => {
            // The same race `handle_update_plan` guards against: a plan_id
            // that named a real plan a moment ago is gone by the time the
            // lock was actually taken.
            ledger.locks().remove(plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Err(UpdateOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(UpdateOutcome::Write(store_err))) => {
            tracing::warn!(error = %store_err, "plan change failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(UpdateOutcome::AttachmentNotFound)) => {
            outbound.reply(&attachment_not_found_msg());
        }
        Ok(Err(UpdateOutcome::Vanished)) => {
            tracing::warn!("plan change succeeded but the row could not be read back");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

/// Validates a lone [`TaskAssignment`] the way [`plan::validate_plan`]
/// validates a task's own `profile`/`model`/`effort` triple: `profile` must
/// be one `profile_exists` reports, `model`/`effort` must each pass
/// [`validate_launch_option_value`]. Never echoes the rejected value back.
// The error is the wire message itself, the same reason
// `IpcServer::plan_from_profile` carries the same allow.
#[allow(clippy::result_large_err)]
fn validate_task_assignment(
    assignment: &TaskAssignment,
    profile_exists: impl Fn(&str) -> bool,
) -> Result<plan::Assignment, DaemonMessage> {
    if !profile_exists(&assignment.profile) {
        return Err(error_msg("invalid_argument", "profile does not exist"));
    }
    if let Some(model) = &assignment.model
        && validate_launch_option_value(model).is_err()
    {
        return Err(error_msg("invalid_argument", "model value is invalid"));
    }
    if let Some(effort) = &assignment.effort
        && validate_launch_option_value(effort).is_err()
    {
        return Err(error_msg("invalid_argument", "effort value is invalid"));
    }
    Ok(plan::Assignment {
        profile: assignment.profile.clone(),
        model: assignment.model.clone(),
        effort: assignment.effort.clone(),
    })
}

/// Sets a task's user override, approver-only regardless of the plan's
/// state or existence (a write only the GUI may make never reveals to any
/// other caller whether a plan_id is real).
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_set_task_assignment(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    task_id: String,
    assignment: TaskAssignment,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }

    let (roles_result, profile_listing) =
        load_role_and_profile_state_blocking(config, permits).await;
    let profile_ids: HashSet<&str> = profile_listing
        .profiles
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    let validated = match validate_task_assignment(&assignment, |id| profile_ids.contains(id)) {
        Ok(assignment) => assignment,
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    };

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    }

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let task_id_for_write = task_id.clone();
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, UpdateOutcome> {
            let permit = plan_permit::issue_change(
                &origin,
                ChangeKind::SetTaskAssignment,
                guard,
                store,
                &registry,
            )
            .map_err(UpdateOutcome::Permit)?;
            store
                .set_user_override(&permit, &task_id_for_write, Some(validated))
                .map_err(UpdateOutcome::Write)?;
            store
                .get_plan(permit.plan_id())
                .map_err(UpdateOutcome::Write)?
                .ok_or(UpdateOutcome::Vanished)
        })
        .await;

    reply_with_changed_plan(ledger, broker, outbound, &plan_id, roles_result, result).await;
}

/// Clears a task's user override. Same approver-only, existence-then-lock
/// order as [`handle_set_task_assignment`]; unlike setting one, there is
/// nothing to validate.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_clear_task_assignment(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    task_id: String,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    }

    let (roles_result, _profiles) = load_role_and_profile_state_blocking(config, permits).await;

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let task_id_for_write = task_id.clone();
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, UpdateOutcome> {
            let permit = plan_permit::issue_change(
                &origin,
                ChangeKind::ClearTaskAssignment,
                guard,
                store,
                &registry,
            )
            .map_err(UpdateOutcome::Permit)?;
            store
                .set_user_override(&permit, &task_id_for_write, None)
                .map_err(UpdateOutcome::Write)?;
            store
                .get_plan(permit.plan_id())
                .map_err(UpdateOutcome::Write)?
                .ok_or(UpdateOutcome::Vanished)
        })
        .await;

    reply_with_changed_plan(ledger, broker, outbound, &plan_id, roles_result, result).await;
}

/// Names a new owner for a plan. Approver-only; the target's own liveness is
/// re-read from inside the plan's lock by [`plan_permit::issue_nominate`],
/// so a candidate closed while a concurrent nomination is in
/// flight is judged by what is true once the lock is actually granted.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_set_plan_owner(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    window_id: String,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    }

    let (roles_result, _profiles) = load_role_and_profile_state_blocking(config, permits).await;

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let result = ledger
        .with_store(move |store| -> Result<PlanDetail, UpdateOutcome> {
            let permit = plan_permit::issue_nominate(&origin, guard, &window_id, &registry)
                .map_err(UpdateOutcome::Permit)?;
            let nominated_plan_id = permit.plan_id().to_string();
            let bound: Vec<String> = bound_windows(store, &nominated_plan_id)
                .map_err(UpdateOutcome::Write)?
                .into_iter()
                .map(|(_, window_id)| window_id)
                .collect();
            store.set_owner(permit).map_err(UpdateOutcome::Write)?;
            registry.change_task_reports(&bound, ReportChange::NewOwner(&window_id));
            store
                .get_plan(&nominated_plan_id)
                .map_err(UpdateOutcome::Write)?
                .ok_or(UpdateOutcome::Vanished)
        })
        .await;

    reply_with_changed_plan(ledger, broker, outbound, &plan_id, roles_result, result).await;
}

// --- approve_plan / mark_plan_seen ----------------------------------------

/// Why `approve_plan`'s write failed, beyond a permit refusal.
enum ApproveWriteOutcome {
    Permit(PermitError),
    Write(StoreError),
    /// Unreachable in practice, the same way [`CreateOutcome::Vanished`] is.
    Vanished,
}

/// What `approve_plan`'s locked write found, if it got that far.
struct ApproveResult {
    outcome: ApproveOutcome,
    detail: PlanDetail,
    /// The plan's alive owner, read inside the same lock the write was
    /// decided under, only when `outcome` is [`ApproveOutcome::Approved`]:
    /// `None` for every other outcome, since nothing is queued for them.
    notify_owner: Option<String>,
}

/// Settles a plan the operator has been asked to review, approver-only.
/// Origin is checked before the plan's existence, the same order
/// [`handle_set_task_assignment`] uses, so a caller who is not an approver
/// never learns whether `plan_id` names a real plan.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_approve_plan(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    version: u64,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    }

    let (roles_result, _profiles) = load_role_and_profile_state_blocking(config, permits).await;

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry_for_store = Arc::clone(registry);
    let result = ledger
        .with_store(move |store| -> Result<ApproveResult, ApproveWriteOutcome> {
            let permit = plan_permit::issue_change(
                &origin,
                ChangeKind::ApprovePlan,
                guard,
                store,
                &registry_for_store,
            )
            .map_err(ApproveWriteOutcome::Permit)?;
            let outcome = store
                .approve_plan(&permit, version)
                .map_err(ApproveWriteOutcome::Write)?;
            let notify_owner = matches!(outcome, ApproveOutcome::Approved)
                .then(|| {
                    plan_permit::resolve_owner_parent(store, &registry_for_store, permit.plan_id())
                })
                .flatten();
            let detail = store
                .get_plan(permit.plan_id())
                .map_err(ApproveWriteOutcome::Write)?
                .ok_or(ApproveWriteOutcome::Vanished)?;
            Ok(ApproveResult {
                outcome,
                detail,
                notify_owner,
            })
        })
        .await;

    match result {
        Ok(Ok(ApproveResult {
            outcome: ApproveOutcome::PlanGone,
            ..
        })) => {
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Ok(ApproveResult {
            outcome: ApproveOutcome::NotReviewable | ApproveOutcome::VersionMismatch,
            ..
        })) => {
            outbound.reply(&invalid_state_msg());
        }
        Ok(Ok(ApproveResult {
            outcome: ApproveOutcome::AlreadyApproved,
            detail,
            ..
        })) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Ok(ApproveResult {
            outcome: ApproveOutcome::Approved,
            detail,
            notify_owner,
        })) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: info.plan_id.clone(),
            });
            if let Some(owner_window) = notify_owner
                && let WindowLiveness::Alive(entry) = registry.liveness(&owner_window)
                && entry.delivers()
            {
                let key = format!("plan:{}", info.plan_id);
                // One notice per approved plan, however often it is approved.
                if !entry.inbox().holds(&key) {
                    let notice = Parcel::notice(key, compose_plan_approved_notice(&info.plan_id));
                    let (deposited, saving) = entry.inbox().deposit_saved(notice.clone());
                    // Refused only once the owner's window has ended; the owner
                    // still reads the plan through get_plan.
                    let _ = super::notice_queue::after_deposit(registry, &entry, deposited);
                    // A notice whose row cannot be written never shows: the
                    // owner is told from memory instead, which a restart ends.
                    let registry = Arc::clone(registry);
                    tokio::spawn(async move {
                        if saving.outcome().await == crate::inbox::SaveOutcome::Failed {
                            tracing::warn!(
                                "a plan approval notice could not be kept; telling the owner from memory"
                            );
                            let _ =
                                super::notice_queue::deposit(&registry, &entry, notice.unsaved());
                        }
                    });
                }
            }
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(ApproveWriteOutcome::Permit(PermitError::PlanNotFound))) => {
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Err(ApproveWriteOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(ApproveWriteOutcome::Write(store_err))) => {
            tracing::warn!(error = %store_err, "plan approve failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(ApproveWriteOutcome::Vanished)) => {
            tracing::warn!("plan approve succeeded but the row could not be read back");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

/// Why `mark_plan_seen`'s write failed, beyond a permit refusal.
enum MarkSeenOutcome {
    Permit(PermitError),
    Write(StoreError),
    /// Unreachable in practice, the same way [`CreateOutcome::Vanished`] is.
    Vanished,
}

/// Clears every task's review mark on an approved plan, approver-only, but
/// only while the plan's task list is still at `version`: a stale call
/// leaves every mark in place and answers with the plan as it stands now,
/// carrying whatever marks the operator has not seen yet.
#[allow(clippy::too_many_arguments)]
pub(super) async fn handle_mark_plan_seen(
    ledger: &PlanRuntime,
    registry: &Arc<WindowRegistry>,
    broker: &Arc<ApprovalBroker>,
    config: &DaemonConfig,
    permits: &Semaphore,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    plan_id: String,
    version: u64,
) {
    if !ledger.is_enabled() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }

    match plan_exists(ledger, &plan_id).await {
        Ok(true) => {}
        Ok(false) => {
            outbound.reply(&plan_not_found_msg());
            return;
        }
        Err(message) => {
            outbound.reply(&message);
            return;
        }
    }

    let (roles_result, _profiles) = load_role_and_profile_state_blocking(config, permits).await;

    let guard = ledger.locks().lock(&plan_id).await;
    let origin = state.origin().clone();
    let registry = Arc::clone(registry);
    let result = ledger
        .with_store(
            move |store| -> Result<(ClearOutcome, PlanDetail), MarkSeenOutcome> {
                let permit = plan_permit::issue_change(
                    &origin,
                    ChangeKind::MarkPlanSeen,
                    guard,
                    store,
                    &registry,
                )
                .map_err(MarkSeenOutcome::Permit)?;
                let outcome = store
                    .clear_review_marks(&permit, version)
                    .map_err(MarkSeenOutcome::Write)?;
                let detail = store
                    .get_plan(permit.plan_id())
                    .map_err(MarkSeenOutcome::Write)?
                    .ok_or(MarkSeenOutcome::Vanished)?;
                Ok((outcome, detail))
            },
        )
        .await;

    match result {
        Ok(Ok((ClearOutcome::PlanGone, _))) => {
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Ok((ClearOutcome::VersionMismatch, detail))) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Ok((ClearOutcome::Cleared, detail))) => {
            let (roles, roles_warning) = split_roles_result(roles_result);
            let info = build_plan_info_from_detail(detail, roles.as_ref(), roles_warning);
            broker.notify_approvers(&DaemonPush::PlanChanged {
                plan_id: info.plan_id.clone(),
            });
            outbound.reply(&DaemonMessage::PlanDetail { plan: info });
        }
        Ok(Err(MarkSeenOutcome::Permit(PermitError::PlanNotFound))) => {
            ledger.locks().remove(&plan_id);
            outbound.reply(&plan_not_found_msg());
        }
        Ok(Err(MarkSeenOutcome::Permit(err))) => outbound.reply(&permit_error_msg(err)),
        Ok(Err(MarkSeenOutcome::Write(store_err))) => {
            tracing::warn!(error = %store_err, "plan mark-seen failed");
            outbound.reply(&internal_msg());
        }
        Ok(Err(MarkSeenOutcome::Vanished)) => {
            tracing::warn!("plan mark-seen succeeded but the row could not be read back");
            outbound.reply(&internal_msg());
        }
        Err(access_err) => outbound.reply(&map_access_error(access_err)),
    }
}

// --- role table: list/save ------------------------------------------------

fn from_wire_role(entry: &RoleEntry) -> RoleRow {
    RoleRow {
        name: entry.name.clone(),
        profile: entry.profile.clone(),
        model: entry.model.clone(),
        effort: entry.effort.clone(),
    }
}

/// The wire form of a role row.
pub(super) fn wire_role(row: &RoleRow) -> RoleEntry {
    RoleEntry {
        name: row.name.clone(),
        profile: row.profile.clone(),
        model: row.model.clone(),
        effort: row.effort.clone(),
    }
}

/// Reads the role table, readable by any identified connection (a window
/// resolving its own tasks, an approver editing it) but not `External`. Does
/// not depend on the plan ledger being enabled -- `roles.toml` is a
/// separate store from the plan database, so a daemon with no plan store
/// still answers this from the filesystem.
///
/// Each row carries the state of its prompt file, read in the same pass. A
/// read that can take `write_lock` first settles a save that stopped part way;
/// one that cannot answers from the places as they are (see
/// [`with_settled_role_files`]).
pub(super) async fn handle_list_roles(
    config: &DaemonConfig,
    permits: &Semaphore,
    write_lock: &tokio::sync::Mutex<()>,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
) {
    if matches!(state.origin(), RequestOrigin::External) {
        outbound.reply(&auth_failed_msg());
        return;
    }
    let listed = with_settled_role_files(config, permits, write_lock, |files, settling| {
        files.roles().map(|table| {
            let waiting = settling.waiting(files);
            let roles = listed_rows(files, table.rows.iter().map(wire_role), &waiting);
            (roles, table.default_role)
        })
    })
    .await;
    match listed {
        Some(Ok((roles, default_role))) => {
            outbound.reply(&DaemonMessage::RoleList {
                roles,
                default_role,
            });
        }
        Some(Err(err)) => outbound.reply(&error_msg("invalid_state", &err.to_string())),
        None => outbound.reply(&internal_msg()),
    }
}

/// The rows of a role list, the one place their prompt state is made. A row
/// named in `waiting` has its file in `roles/removed/`, not yet at its place,
/// so its place is not read.
fn listed_rows(
    files: &RoleFiles,
    rows: impl IntoIterator<Item = RoleEntry>,
    waiting: &[String],
) -> Vec<RoleListEntry> {
    rows.into_iter()
        .map(|role| {
            let prompt = if waiting.contains(&role.name) {
                RolePromptSummary::Waiting
            } else {
                files.prompt(&role.name).summary()
            };
            RoleListEntry { role, prompt }
        })
        .collect()
}

/// What a `save_roles` request asks for.
pub(super) struct SaveRolesRequest {
    pub(super) roles: Vec<RoleEntry>,
    pub(super) default_role: Option<String>,
    pub(super) carry_prompts: Vec<PromptCarry>,
}

/// Why a `save_roles` request saved nothing.
enum RolesSaveFailure {
    /// A `carry_prompts` entry breaks its rules.
    BadCarry,
    /// The table before the save cannot be read, so a carry cannot be checked.
    OldTableUnreadable,
    /// The table was refused before anything was touched.
    Table(RolesError),
    /// The save could not start.
    Io(std::io::Error),
    /// The save began and was undone; `files_left` is true when some freed
    /// prompt files could not be put back and are in `roles/removed/`.
    NotSaved { files_left: bool },
    /// An earlier save stopped part way and could not be settled.
    EarlierSaveUnfinished,
}

/// Whether `carry` is well formed against the table being saved: names pass
/// the role-name rule, `from != to`, `to` is a row of the new table, and no
/// name is `from` or `to` twice.
fn carry_is_well_formed(carry: &[PromptCarry], new_names: &HashSet<&str>) -> bool {
    let mut froms = HashSet::new();
    let mut tos = HashSet::new();
    carry.iter().all(|c| {
        is_valid_role_name(&c.from)
            && is_valid_role_name(&c.to)
            && c.from != c.to
            && new_names.contains(c.to.as_str())
            && froms.insert(c.from.as_str())
            && tos.insert(c.to.as_str())
    })
}

/// Replaces the whole role table, approver-only. Validation runs before
/// anything moves, so a rejected table never touches `roles.toml` or a prompt
/// file. The answer is the table with each row's prompt state read after the
/// save; a row whose file could not yet be carried to its place is `waiting`.
///
/// The prompt files under the names the save touches (the old table, the new
/// table and `carry_prompts`) move to `roles/removed/` unless a row keeps its
/// name, the table is written, and each `carry_prompts` entry's file moves to
/// its new name (see [`crate::role_save`]). A file under any other name stays.
/// A failure before the table is written is undone, and the answer then says
/// the table was not saved. A failure after it is not undone: the answer says
/// the table is saved, and a file that could not be moved yet is `waiting` in
/// `roles/removed/` until the next request that uses the role files moves it.
/// Refusals say nothing of the names.
///
/// `write_lock` is held from the first read to the answer, so no other write
/// to the role files runs in between.
pub(super) async fn handle_save_roles(
    config: &DaemonConfig,
    permits: &Semaphore,
    write_lock: &tokio::sync::Mutex<()>,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    request: SaveRolesRequest,
) {
    let SaveRolesRequest {
        roles,
        default_role,
        carry_prompts,
    } = request;
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }
    if config.roles_path.is_none() {
        outbound.reply(&unsupported_msg());
        return;
    }
    let new_names: HashSet<&str> = roles.iter().map(|role| role.name.as_str()).collect();
    if !carry_is_well_formed(&carry_prompts, &new_names) {
        outbound.reply(&bad_carry_msg());
        return;
    }

    let table = RolesTable {
        rows: roles.iter().map(from_wire_role).collect(),
        default_role: default_role.clone(),
    };
    let _writing = write_lock.lock().await;
    let saved = with_role_files(config, permits, move |files| {
        if files.settle_saves() != Convergence::Settled {
            return Err(RolesSaveFailure::EarlierSaveUnfinished);
        }
        // Read before the write: the rows a carry may name, and the names the
        // old table had.
        let before = files.roles_source();
        let previous = match &before {
            Ok(old) => {
                if !carry_prompts
                    .iter()
                    .all(|c| old.table.select(RoleChoice::Named(&c.from)).is_some())
                {
                    return Err(RolesSaveFailure::BadCarry);
                }
                Some(old)
            }
            Err(_) if !carry_prompts.is_empty() => {
                return Err(RolesSaveFailure::OldTableUnreadable);
            }
            Err(_) => None,
        };

        let profile_ids: HashSet<String> = files
            .profiles()
            .profiles
            .into_iter()
            .map(|entry| entry.id)
            .collect();
        let write = roles::prepare_save(&table, |id| profile_ids.contains(id))
            .map_err(RolesSaveFailure::Table)?;
        let new_names: HashSet<String> = roles.iter().map(|role| role.name.clone()).collect();
        let waiting = match files
            .save_table(previous, &write, &new_names, &carry_prompts)
            .map_err(RolesSaveFailure::Io)?
        {
            SaveOutcome::NotSaved { files_left } => {
                return Err(RolesSaveFailure::NotSaved { files_left });
            }
            // Past the commit point the new table is in effect, and the answer
            // says so; a file not yet carried is a `waiting` row.
            SaveOutcome::Saved { waiting } => waiting,
        };
        let listed = listed_rows(files, roles, &waiting);
        Ok(listed)
    })
    .await;
    match saved {
        Some(Ok(roles)) => outbound.reply(&DaemonMessage::RoleList {
            roles,
            default_role,
        }),
        Some(Err(RolesSaveFailure::BadCarry)) => outbound.reply(&bad_carry_msg()),
        Some(Err(RolesSaveFailure::OldTableUnreadable)) => outbound.reply(&error_msg(
            "invalid_state",
            "the role table cannot be read, so a prompt cannot be carried",
        )),
        Some(Err(RolesSaveFailure::Table(RolesError::Io(io_err)))) => {
            tracing::warn!(error = %io_err, "role table save failed");
            outbound.reply(&internal_msg());
        }
        Some(Err(RolesSaveFailure::Table(err))) => {
            outbound.reply(&error_msg("invalid_argument", &err.to_string()));
        }
        Some(Err(RolesSaveFailure::Io(io_err))) => {
            tracing::warn!(error = %io_err, "role table save failed");
            outbound.reply(&internal_msg());
        }
        Some(Err(RolesSaveFailure::NotSaved { files_left })) => {
            outbound.reply(&error_msg("internal", not_saved_message(files_left)));
        }
        Some(Err(RolesSaveFailure::EarlierSaveUnfinished)) => {
            outbound.reply(&earlier_save_unfinished_msg());
        }
        None => {
            tracing::warn!("role table save could not run");
            outbound.reply(&internal_msg());
        }
    }
}

/// The two fixed answers for a save that was undone; neither names a file.
fn not_saved_message(files_left: bool) -> &'static str {
    if files_left {
        "the role table was not saved; some prompt files could not be put back and are in roles/removed/"
    } else {
        "the role table was not saved"
    }
}

/// The answer to a write while an earlier save's record is still left; the
/// daemon log names the files.
fn earlier_save_unfinished_msg() -> DaemonMessage {
    error_msg(
        "internal",
        "an earlier save of the roles is not finished; the daemon log names the files",
    )
}

fn bad_carry_msg() -> DaemonMessage {
    error_msg("invalid_argument", "the prompt carry is not valid")
}

/// The three fields of a `save_role_prompt` request.
pub(super) struct RolePromptWrite {
    pub name: String,
    /// `None` deletes the prompt file.
    pub text: Option<String>,
    /// The prompt the sender last saw; `None` means it saw none.
    pub seen_text: Option<String>,
}

/// What a `save_role_prompt` request came to.
enum PromptSave {
    /// `roles.toml` cannot be read.
    Roles(RolesError),
    /// No row of the table has that name.
    NoRow,
    /// The text failed the checks a prompt file passes.
    Invalid,
    /// The prompt file could not be written or deleted.
    Io(std::io::Error),
    /// Written or deleted: the row, the prompt read back, and whether a file
    /// was moved aside to make room.
    Saved(RoleRow, RolePrompt, bool),
}

/// Writes (`text`) or deletes (`None`) one role's prompt file, approver-only.
/// The answer is the row and the prompt as it reads after the change.
///
/// Refusals say nothing of the name or the text.
pub(super) async fn handle_save_role_prompt(
    config: &DaemonConfig,
    permits: &Semaphore,
    write_lock: &tokio::sync::Mutex<()>,
    outbound: &Arc<Outbound>,
    state: &super::ConnectionState,
    write: RolePromptWrite,
) {
    let RolePromptWrite {
        name,
        text,
        seen_text,
    } = write;
    if let Err(refusal) = control::require_approver(state.origin()) {
        outbound.reply(&approver_only_msg(refusal));
        return;
    }
    if config.roles_path.is_none() {
        outbound.reply(&unsupported_msg());
        return;
    }
    if !is_valid_role_name(&name) {
        outbound.reply(&role_name_not_valid_msg(None));
        return;
    }

    let _writing = write_lock.lock().await;
    let saved = with_role_files(config, permits, move |files| {
        // An unsettled earlier save does not refuse this one: the prompt rule
        // moves aside whatever the sender has not seen.
        let _ = files.settle_saves();
        let table = match files.roles() {
            Ok(table) => table,
            Err(err) => return PromptSave::Roles(err),
        };
        let Some(row) = table.select(RoleChoice::Named(&name)).cloned() else {
            return PromptSave::NoRow;
        };
        let seen = seen_text.as_deref();
        let written = match text.as_deref().map(ValidPrompt::new) {
            Some(Ok(prompt)) => files.write_prompt(&name, &prompt, seen),
            Some(Err(_)) => return PromptSave::Invalid,
            None => files.remove_prompt(&name, seen),
        };
        match written {
            Ok(moved_aside) => {
                let prompt = files.prompt(&name);
                PromptSave::Saved(row, prompt, moved_aside)
            }
            Err(err) => PromptSave::Io(err),
        }
    })
    .await;
    match saved {
        Some(PromptSave::Saved(row, prompt, moved_aside)) => {
            outbound.reply(&DaemonMessage::RoleDetail {
                role: wire_role(&row),
                prompt: prompt.into_detail(),
                moved_aside,
            });
        }
        Some(PromptSave::Roles(err)) => {
            outbound.reply(&error_msg("invalid_state", &err.to_string()));
        }
        Some(PromptSave::NoRow) => {
            outbound.reply(&no_such_role_msg(None));
        }
        Some(PromptSave::Invalid) => outbound.reply(&error_msg(
            "invalid_argument",
            "the prompt is empty, too large or holds a forbidden character",
        )),
        Some(PromptSave::Io(io_err)) => {
            tracing::warn!(error = %io_err, "role prompt save failed");
            outbound.reply(&internal_msg());
        }
        None => {
            tracing::warn!("role prompt save could not run");
            outbound.reply(&internal_msg());
        }
    }
}

// --- shared conversions ------------------------------------------------

fn to_task_spec(spec: PlanTaskSpec) -> plan::TaskSpec {
    plan::TaskSpec {
        task_id: spec.task_id,
        title: spec.title,
        role: spec.role,
        profile: spec.profile,
        model: spec.model,
        effort: spec.effort,
        depends_on: spec.depends_on,
        writes: spec.writes,
        instruction: spec.instruction,
        instruction_attachment_id: spec.instruction_attachment_id,
    }
}

/// A stored [`PlanTaskReport`] as the wire's [`yagura_protocol::TaskReport`].
/// `reported_at` degrades to `0` on the (unreachable in practice) case of a
/// negative stored epoch-seconds value, the same fallback
/// `list_visible_plans`' `task_count` conversion uses for an out-of-range
/// count.
fn wire_task_report(report: PlanTaskReport) -> yagura_protocol::TaskReport {
    yagura_protocol::TaskReport {
        outcome: report.outcome,
        summary: report.summary,
        attachment_id: report.attachment_id,
        reported_at: u64::try_from(report.reported_at).unwrap_or(0),
    }
}

/// A stored [`PlanTaskInstructionNotice`] as the wire's
/// [`yagura_protocol::InstructionNotice`], degrading a negative stored `at`
/// to `0` the same way [`wire_task_report`] does.
fn wire_instruction_notice(
    notice: PlanTaskInstructionNotice,
) -> yagura_protocol::InstructionNotice {
    yagura_protocol::InstructionNotice {
        state: notice.state,
        at: notice.at.map(|at| u64::try_from(at).unwrap_or(0)),
    }
}

fn wire_assignment(assignment: &plan::Assignment) -> TaskAssignment {
    TaskAssignment {
        profile: assignment.profile.clone(),
        model: assignment.model.clone(),
        effort: assignment.effort.clone(),
    }
}

fn wire_assignment_source(source: plan::AssignmentSource) -> yagura_protocol::AssignmentSource {
    match source {
        plan::AssignmentSource::User => yagura_protocol::AssignmentSource::User,
        plan::AssignmentSource::Parent => yagura_protocol::AssignmentSource::Parent,
        plan::AssignmentSource::Role => yagura_protocol::AssignmentSource::Role,
        plan::AssignmentSource::Default => yagura_protocol::AssignmentSource::Default,
        plan::AssignmentSource::Unassigned => yagura_protocol::AssignmentSource::Unassigned,
    }
}

pub(super) fn wire_resolved(
    resolved: plan::ResolvedAssignment,
) -> yagura_protocol::ResolvedAssignment {
    yagura_protocol::ResolvedAssignment {
        source: wire_assignment_source(resolved.source),
        assignment: resolved.assignment.as_ref().map(wire_assignment),
    }
}

/// A stored task's `depends_on` and writes are already normalized (they
/// passed [`plan::validate_plan`] on the way in), so rebuilding a
/// [`plan::TaskSpec`] from a read-back row and re-running
/// [`plan::compute_waves`] reproduces the same wave numbers
/// [`plan::validate_plan`] would have derived at write time -- without this
/// module re-deriving the dependency-chain judgment itself.
fn task_spec_from_record(record: &PlanTaskRecord) -> plan::TaskSpec {
    let (profile, model, effort) = match &record.parent {
        Some(assignment) => (
            Some(assignment.profile.clone()),
            assignment.model.clone(),
            assignment.effort.clone(),
        ),
        None => (None, None, None),
    };
    plan::TaskSpec {
        task_id: record.task_id.clone(),
        title: record.title.clone(),
        role: record.role.clone(),
        profile,
        model,
        effort,
        depends_on: record.depends_on.clone(),
        writes: record.writes.clone(),
        instruction: record.instruction.clone(),
        instruction_attachment_id: record.instruction_attachment_id.clone(),
    }
}

/// Builds the wire [`PlanInfo`] for a stored plan, resolving each task's
/// assignment against `roles` (`None` when the table could not be read,
/// `roles_warning` carrying why).
fn build_plan_info_from_detail(
    detail: PlanDetail,
    roles: Option<&RolesTable>,
    roles_warning: Option<String>,
) -> PlanInfo {
    let specs: Vec<plan::TaskSpec> = detail.tasks.iter().map(task_spec_from_record).collect();
    let wave_numbers = plan::compute_waves(&specs);
    let task_ids: Vec<String> = detail
        .tasks
        .iter()
        .map(|task| task.task_id.clone())
        .collect();
    let waves = plan::group_waves(&task_ids, &wave_numbers);

    let tasks = detail
        .tasks
        .into_iter()
        .zip(wave_numbers)
        .map(|(record, wave)| {
            let PlanTaskRecord {
                task_id,
                title,
                role,
                depends_on,
                writes,
                parent,
                user,
                window_id,
                window_opened,
                report,
                instruction,
                instruction_attachment_id,
                instruction_notice,
                review_mark,
                ..
            } = record;
            let (role_assignment, default_assignment) = roles
                .map(|table| table.role_and_default_for(role.as_deref()))
                .unwrap_or_default();
            let resolved = plan::resolve_assignment(
                user.as_ref(),
                parent.as_ref(),
                role_assignment.as_ref(),
                default_assignment.as_ref(),
            );
            PlanTaskInfo {
                task_id,
                title,
                role,
                depends_on,
                writes,
                wave,
                parent: parent.as_ref().map(wire_assignment),
                user: user.as_ref().map(wire_assignment),
                resolved: wire_resolved(resolved),
                window_id,
                window_opened,
                report: report.map(wire_task_report),
                instruction,
                instruction_attachment_id,
                instruction_notice: instruction_notice.map(wire_instruction_notice),
                review_mark,
            }
        })
        .collect();

    PlanInfo {
        plan_id: detail.plan_id,
        title: detail.title,
        cwd: detail.cwd,
        owner_window: detail.owner_window,
        waves,
        tasks,
        roles_warning,
        review: detail.review,
        version: detail.version,
        ticket_ref: detail.ticket_ref,
    }
}

fn split_roles_result(
    result: Result<RolesTable, RolesError>,
) -> (Option<RolesTable>, Option<String>) {
    match result {
        Ok(table) => (Some(table), None),
        Err(err) => (None, Some(err.to_string())),
    }
}

pub(super) fn map_access_error(err: StoreAccessError) -> DaemonMessage {
    match err {
        StoreAccessError::Disabled => unsupported_msg(),
        StoreAccessError::Failed(join_err) => {
            tracing::warn!(error = %join_err, "plan store access task failed");
            internal_msg()
        }
    }
}

pub(super) fn permit_error_msg(err: PermitError) -> DaemonMessage {
    match err {
        PermitError::AuthFailed => auth_failed_msg(),
        PermitError::ApproverOnly(refusal) => approver_only_msg(refusal),
        PermitError::PlanNotFound => plan_not_found_msg(),
        PermitError::NotPlanOwner => not_plan_owner_msg(),
        PermitError::InvalidState => invalid_state_msg(),
        PermitError::WindowNotFound => window_not_found_msg(),
        PermitError::PlanNotApproved => plan_not_approved_msg(),
    }
}

fn invalid_argument_msg(errors: &[plan::PlanError]) -> DaemonMessage {
    DaemonMessage::Error {
        code: "invalid_argument".to_string(),
        message: plan_error_message(errors),
        rejected_argument: Some(plan_error_argument(errors).to_string()),
    }
}

/// The first argument, in `create_plan`'s order (`title`, `tasks`,
/// `ticket_ref`), that any violation belongs to.
fn plan_error_argument(errors: &[plan::PlanError]) -> &'static str {
    let any = |wanted: fn(&plan::PlanError) -> bool| errors.iter().any(wanted);
    if any(|err| matches!(err, plan::PlanError::InvalidTitle)) {
        "title"
    } else if any(|err| !matches!(err, plan::PlanError::InvalidTicketRef)) {
        "tasks"
    } else {
        "ticket_ref"
    }
}

fn plan_error_message(errors: &[plan::PlanError]) -> String {
    errors
        .iter()
        .map(plan_error_detail)
        .collect::<Vec<_>>()
        .join("; ")
}

/// `err`'s own [`std::fmt::Display`], except for
/// [`plan::PlanError::WriteConflict`]: its `Display` reports only a count,
/// so this spells out each colliding pair instead -- both task ids and the
/// normalized path are already-validated values, safe to echo (module doc
/// on [`plan::PlanError`]).
fn plan_error_detail(err: &plan::PlanError) -> String {
    match err {
        plan::PlanError::WriteConflict { conflicts } => conflicts
            .iter()
            .map(|conflict| {
                format!(
                    "{} and {} both write {}",
                    conflict.task_a, conflict.task_b, conflict.path
                )
            })
            .collect::<Vec<_>>()
            .join(", "),
        other => other.to_string(),
    }
}

pub(super) fn auth_failed_msg() -> DaemonMessage {
    error_msg(
        "auth_failed",
        "this connection is not authorized for the plan ledger",
    )
}

pub(super) fn attachment_not_found_msg() -> DaemonMessage {
    error_msg(
        "attachment_not_found",
        "the attachment does not exist or this window cannot read it",
    )
}

pub(super) fn plan_not_found_msg() -> DaemonMessage {
    error_msg(
        "plan_not_found",
        "no plan with this id is visible to the caller",
    )
}

fn not_plan_owner_msg() -> DaemonMessage {
    error_msg(
        "not_plan_owner",
        "the caller is not this plan's authorized owner",
    )
}

fn plan_not_approved_msg() -> DaemonMessage {
    error_msg(
        "plan_not_approved",
        "the operator has not approved this plan yet; wait for the [yagura plan] notice or \
         check review with get_plan, then open the task. Do not open a window by other means, \
         such as open_window, to do the task.",
    )
}

pub(super) fn invalid_state_msg() -> DaemonMessage {
    error_msg(
        "invalid_state",
        "the window is not in a state that allows this operation",
    )
}

pub(super) fn task_window_alive_msg() -> DaemonMessage {
    error_msg(
        "invalid_state",
        "the task already has a live window bound to it",
    )
}

pub(super) fn task_unassigned_msg() -> DaemonMessage {
    error_msg("invalid_state", "the task has no resolvable assignment")
}

pub(super) fn unsupported_msg() -> DaemonMessage {
    error_msg(
        "unsupported",
        "the plan ledger is not available on this daemon",
    )
}

fn resource_exhausted_msg() -> DaemonMessage {
    error_msg(
        "resource_exhausted",
        "plan creation was refused: a resource limit is already reached",
    )
}

pub(super) fn internal_msg() -> DaemonMessage {
    error_msg(
        "internal",
        "an internal error occurred while accessing the plan ledger",
    )
}
