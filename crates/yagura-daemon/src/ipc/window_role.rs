//! Which role a window has, and the prompt that goes with it.
//!
//! [`IpcServer::resolve_role`] holds every step: where the window's role comes
//! from, whether that still holds, which table row it names, and the read of
//! that row's prompt. A failure to find out is kept apart from "no role", so
//! a window that should have a role is never told it has none by mistake.

use crate::control::RequestOrigin;
use crate::inbox::{DeliverySpec, DoorRead};
use crate::plan_permit::{TaskBindingRead, read_task_binding};
use crate::role_prompt::{RoleLead, RolePrompt, StartupText};
use crate::roles::{RoleChoice, RoleRow, RolesError};
use crate::window::{RejectedArgument, RoleOrigin, WindowEntry};
use yagura_protocol::DaemonMessage;

use super::role_files::with_settled_role_files;
use super::store_gate::StoreAccessError;
use super::{IpcServer, Outbound, error_msg, plan};

/// What a role is asked for.
pub(super) enum RoleQuery<'a> {
    /// The role of this window (a request that names no role).
    Window(&'a WindowEntry),
    /// The role of this exact name.
    Named(&'a str),
}

/// A role found: its table row and its prompt.
pub(super) struct ResolvedRole {
    pub(super) row: RoleRow,
    pub(super) prompt: RolePrompt,
}

/// Why the role could not be found out, as opposed to there being none.
pub(super) enum RoleResolveError {
    /// `roles.toml` cannot be read.
    Roles(RolesError),
    /// The plan store could not be read.
    Store,
    /// The role files could not be accessed at all.
    Gate,
}

impl RoleResolveError {
    /// What went wrong, without any value from the files.
    fn kind(&self) -> &'static str {
        match self {
            Self::Roles(_) => "roles",
            Self::Store => "store",
            Self::Gate => "gate",
        }
    }
}

/// The row a query selects, owned so it can cross to the blocking pool.
enum Selection {
    Named(String),
    Task(Option<String>),
}

impl IpcServer {
    /// Finds the role a query asks for, `Ok(None)` when there is none.
    ///
    /// A named query selects that row only. A window's role comes from
    /// where the window was opened from: a window opened for a plan task has
    /// the task's role (else the table's default role), as long as the task is
    /// still bound to the window; a window that has no origin, or whose plan
    /// store is off, has none.
    pub(super) async fn resolve_role(
        &self,
        query: RoleQuery<'_>,
    ) -> Result<Option<ResolvedRole>, RoleResolveError> {
        let selection = match query {
            RoleQuery::Named(name) => Selection::Named(name.to_string()),
            RoleQuery::Window(entry) => match window_role_origin(entry) {
                None => return Ok(None),
                Some(RoleOrigin::Chosen(name)) => Selection::Named(name),
                Some(RoleOrigin::Task(origin)) => {
                    let read = self
                        .ledger
                        .with_store({
                            let window_id = entry.window_id().to_string();
                            move |store| {
                                read_task_binding(
                                    store,
                                    &origin.plan_id,
                                    &origin.task_id,
                                    &window_id,
                                )
                            }
                        })
                        .await;
                    match read {
                        Err(StoreAccessError::Disabled) => return Ok(None),
                        Err(StoreAccessError::Failed(err)) => {
                            tracing::warn!(error = %err, "plan store access task failed while resolving a role");
                            return Err(RoleResolveError::Store);
                        }
                        Ok(TaskBindingRead::Bound { role }) => Selection::Task(role),
                        Ok(TaskBindingRead::NotBound | TaskBindingRead::PlanNotFound) => {
                            return Ok(None);
                        }
                        Ok(TaskBindingRead::ReadFailed(err)) => {
                            tracing::warn!(error = %err, "plan read failed while resolving a role");
                            return Err(RoleResolveError::Store);
                        }
                    }
                }
            },
        };
        let found = with_settled_role_files(
            &self.config,
            &self.role_and_profile_reads,
            &self.role_files_write,
            move |files, _settling| -> Result<Option<ResolvedRole>, RolesError> {
                let table = files.roles()?;
                let choice = match &selection {
                    Selection::Named(name) => RoleChoice::Named(name),
                    Selection::Task(role) => RoleChoice::Task(role.as_deref()),
                };
                Ok(table.select(choice).cloned().map(|row| {
                    let prompt = files.prompt(&row.name);
                    ResolvedRole { row, prompt }
                }))
            },
        )
        .await
        .ok_or(RoleResolveError::Gate)?;
        found.map_err(RoleResolveError::Roles)
    }

    /// What a window's start-up text says of its role: `None` when it has
    /// none, the role's lead when it has, and a lead that names no role when
    /// it could not be found out, so the window is told to ask `get_role`.
    ///
    /// The one way a door learns a window's role.
    async fn startup_role_lead(&self, entry: &WindowEntry) -> Option<RoleLead> {
        match self.resolve_role(RoleQuery::Window(entry)).await {
            Ok(Some(ResolvedRole { row, prompt })) => Some(RoleLead::named(&row.name, &prompt)),
            Ok(None) => None,
            Err(err) => {
                tracing::warn!(
                    window_id = entry.window_id(),
                    failure = err.kind(),
                    "a window's role could not be found out for its start-up text"
                );
                Some(RoleLead::unresolved())
            }
        }
    }

    /// What a window's context door reads: the start-up text for its role and
    /// chat intro, then whatever parcels wait. `spec` is the delivery table of
    /// the profile that asked, `None` for the window's own.
    ///
    /// Lives here, beside [`Self::startup_role_lead`], so the hook door and
    /// the bridge door build the text the same way.
    pub(super) async fn read_startup(
        &self,
        entry: &WindowEntry,
        spec: Option<&DeliverySpec>,
    ) -> DoorRead {
        let role = self.startup_role_lead(entry).await;
        let startup = StartupText::new(role.as_ref(), self.chat.intro_for(entry));
        entry.inbox().read_context(&startup, spec)
    }

    /// Answers `get_role`: any identified connection may read a role by name;
    /// reading "my own role" is for a window.
    pub(super) async fn handle_get_role(
        &self,
        outbound: &Outbound,
        origin: &RequestOrigin,
        name: Option<String>,
    ) {
        if matches!(origin, RequestOrigin::External) {
            outbound.reply(&plan::auth_failed_msg());
            return;
        }
        let resolved = match name {
            Some(name) => {
                if !crate::roles::is_valid_role_name(&name) {
                    outbound.reply(&role_name_not_valid_msg(None));
                    return;
                }
                self.resolve_role(RoleQuery::Named(&name)).await
            }
            None => {
                let RequestOrigin::Window(window_id) = origin else {
                    outbound.reply(&error_msg(
                        "invalid_argument",
                        "only a window has a role of its own; pass a role name",
                    ));
                    return;
                };
                let Some(entry) = self.registry.get(window_id) else {
                    outbound.reply(&no_such_role_msg(None));
                    return;
                };
                self.resolve_role(RoleQuery::Window(&entry)).await
            }
        };
        match resolved {
            Ok(Some(ResolvedRole { row, prompt })) => outbound.reply(&DaemonMessage::RoleDetail {
                role: plan::wire_role(&row),
                prompt: prompt.into_detail(),
                moved_aside: false,
            }),
            Ok(None) => outbound.reply(&no_such_role_msg(None)),
            Err(err) => outbound.reply(&resolve_error_msg(err)),
        }
    }
}

/// The refusal for a role no row of `roles.toml` answers to. It names the
/// argument when there is one and never the value.
pub(super) fn no_such_role_msg(argument: Option<RejectedArgument>) -> DaemonMessage {
    role_refusal("there is no such role", argument)
}

/// The refusal for a role name that is not a valid name at all.
pub(super) fn role_name_not_valid_msg(argument: Option<RejectedArgument>) -> DaemonMessage {
    role_refusal("the role name is not valid", argument)
}

fn role_refusal(message: &str, argument: Option<RejectedArgument>) -> DaemonMessage {
    DaemonMessage::Error {
        code: "invalid_argument".to_string(),
        message: message.to_string(),
        rejected_argument: argument.map(|argument| argument.wire_name().to_string()),
    }
}

/// The answer for a role that could not be found out.
fn resolve_error_msg(err: RoleResolveError) -> DaemonMessage {
    match err {
        RoleResolveError::Roles(err) => error_msg("invalid_state", &err.to_string()),
        RoleResolveError::Store | RoleResolveError::Gate => plan::internal_msg(),
    }
}

/// The one reader of a window's role origin.
// `resolve_role` is the one place that turns an origin into a role.
#[allow(clippy::disallowed_methods)]
fn window_role_origin(entry: &WindowEntry) -> Option<RoleOrigin> {
    entry.role_origin()
}
