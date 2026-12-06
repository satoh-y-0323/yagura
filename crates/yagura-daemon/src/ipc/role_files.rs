//! The one place the daemon touches the role files: `roles.toml`, the profile
//! folders and `roles/<name>.md`.
//!
//! Every access is blocking file I/O, so it runs on the blocking pool under
//! one permit, and only through [`RoleFiles`], which [`with_role_files`]
//! alone can build. The functions it calls are listed in `clippy.toml`'s
//! `disallowed-methods`, so no other code can reach them.

use std::collections::HashSet;
use std::path::Path;
use std::time::SystemTime;

use tokio::sync::Semaphore;

use crate::config::DaemonConfig;
use crate::profile::{self, ProfileListing};
use crate::role_prompt::{self, PromptPlaces, RolePrompt, ValidPrompt};
use crate::role_save::{self, Convergence, DiskOps, MovePlan, SaveOutcome};
use crate::roles::{self, RolesError, RolesSource, RolesTable, TableWrite};
use yagura_protocol::PromptCarry;

/// Runs `f` with access to the role files on the blocking pool, admitted by
/// `permits`.
///
/// Returns `None` when the access could not run (the permit could not be
/// taken or the blocking task failed); each caller decides how to carry on.
/// `R: 'static` is what keeps the [`RoleFiles`] borrow from leaving `f`.
pub(super) async fn with_role_files<R, F>(
    config: &DaemonConfig,
    permits: &Semaphore,
    f: F,
) -> Option<R>
where
    R: Send + 'static,
    F: FnOnce(&RoleFiles) -> R + Send + 'static,
{
    // The semaphore is never closed in this daemon's lifetime; a closed
    // acquire (which cannot happen in practice) degrades to "read nothing"
    // rather than hanging a request-path handler forever.
    let _permit = permits.acquire().await.ok()?;
    let config = config.clone();
    tokio::task::spawn_blocking(move || f(&RoleFiles { config }))
        .await
        .ok()
}

/// Access to the role files, valid only inside the closure
/// [`with_role_files`] runs.
pub(super) struct RoleFiles {
    config: DaemonConfig,
}

// The one impl that calls the blocking file functions `clippy.toml` lists.
#[allow(clippy::disallowed_methods)]
impl RoleFiles {
    /// The role table; empty when the daemon has no `roles.toml` path.
    pub(super) fn roles(&self) -> Result<RolesTable, RolesError> {
        match self.roles_path() {
            Some(path) => roles::read_roles(path),
            None => Ok(RolesTable {
                rows: Vec::new(),
                default_role: None,
            }),
        }
    }

    /// Every launch profile the daemon resolves.
    pub(super) fn profiles(&self) -> ProfileListing {
        profile::list_profiles(&self.config)
    }

    /// The prompt of role `name`, which must be a valid role name.
    pub(super) fn prompt(&self, name: &str) -> RolePrompt {
        match self.roles_path() {
            Some(path) => role_prompt::read_prompt(path, name),
            None => RolePrompt::Absent,
        }
    }

    /// The role table with the text it was read from, so a save can put the
    /// file back exactly as it was; empty when the daemon has no `roles.toml`
    /// path.
    pub(super) fn roles_source(&self) -> Result<RolesSource, RolesError> {
        match self.roles_path() {
            Some(path) => roles::read_roles_source(path),
            None => Ok(RolesSource {
                table: RolesTable {
                    rows: Vec::new(),
                    default_role: None,
                },
                text: None,
            }),
        }
    }

    /// Finishes or undoes a save that stopped part way, if a record says one
    /// did; see [`role_save::converge`]. False while a record is still left,
    /// which a new save must not be started over.
    ///
    /// Folders that cannot be resolved count as settled: the save itself
    /// resolves them next and answers with its own error.
    pub(super) fn settle_saves(&self) -> bool {
        let Some(path) = self.roles_path() else {
            return true;
        };
        let (Ok(places), Ok(ops)) = (PromptPlaces::of_table(path), DiskOps::new(path)) else {
            return true;
        };
        role_save::converge(&ops, &places) == Convergence::Settled
    }

    /// Saves `write` as `roles.toml` and moves the prompt files the save
    /// touches: the places the old and new tables and `carry` name are freed
    /// into `roles/removed/`, and each carried file goes to its new name; see
    /// [`role_save`].
    ///
    /// `previous` is the table as it was; without it (it could not be read)
    /// no file is moved, since which files belonged to a row is not known.
    pub(super) fn save_table(
        &self,
        previous: Option<&RolesSource>,
        write: &TableWrite,
        new_names: &HashSet<String>,
        carry: &[PromptCarry],
    ) -> std::io::Result<SaveOutcome> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        let places = PromptPlaces::of_table(path)?;
        let ops = DiskOps::new(path)?;
        let Some(previous) = previous else {
            return Ok(role_save::execute(
                &ops,
                &places,
                &MovePlan::default(),
                None,
                write,
            ));
        };
        let old_names: HashSet<String> = previous
            .table
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect();
        let plan = match MovePlan::resolve(&places, &old_names, new_names, carry, SystemTime::now())
        {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!(error = %err, "the prompt files a save touches could not be inspected");
                return Ok(SaveOutcome::NotSaved { files_left: false });
            }
        };
        Ok(role_save::execute(
            &ops,
            &places,
            &plan,
            previous.text.as_deref(),
            write,
        ))
    }

    /// Writes the prompt of role `name`, which must be a valid role name.
    pub(super) fn write_prompt(&self, name: &str, prompt: &ValidPrompt) -> std::io::Result<()> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        role_prompt::write_prompt(path, name, prompt)
    }

    /// Deletes the prompt of role `name`, which must be a valid role name.
    pub(super) fn remove_prompt(&self, name: &str) -> std::io::Result<()> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        role_prompt::remove_prompt(path, name)
    }

    fn roles_path(&self) -> Option<&Path> {
        self.config.roles_path.as_deref()
    }
}

fn no_roles_path_io() -> std::io::Error {
    std::io::Error::other("no roles file is resolved")
}
