//! The one place the daemon touches the role files: `roles.toml`, the profile
//! folders and `roles/<name>.md`.
//!
//! Every access is blocking file I/O, so it runs on the blocking pool under
//! one permit, and only through [`RoleFiles`], which [`with_role_files`]
//! alone can build. The functions it calls are listed in `clippy.toml`'s
//! `disallowed-methods`, so no other code can reach them.

use std::collections::HashSet;
use std::path::Path;

use tokio::sync::Semaphore;

use crate::config::DaemonConfig;
use crate::profile::{self, ProfileListing};
use crate::role_prompt::{self, RolePrompt, ValidPrompt};
use crate::roles::{self, RolesError, RolesTable};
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

    /// Writes `table` as `roles.toml`.
    pub(super) fn save_table(
        &self,
        table: &RolesTable,
        profile_exists: impl Fn(&str) -> bool,
    ) -> Result<(), RolesError> {
        let path = self.roles_path().ok_or_else(no_roles_path)?;
        roles::save_roles(path, table, profile_exists)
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

    /// Frees the prompt places a save touches (into `roles/removed/`) and
    /// moves each carried prompt to its new name; see
    /// [`role_prompt::settle_prompt_places`].
    pub(super) fn settle_places(
        &self,
        before: &HashSet<String>,
        after: &HashSet<String>,
        carry: &[PromptCarry],
    ) -> std::io::Result<()> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        role_prompt::settle_prompt_places(path, before, after, carry)
    }

    fn roles_path(&self) -> Option<&Path> {
        self.config.roles_path.as_deref()
    }
}

fn no_roles_path_io() -> std::io::Error {
    std::io::Error::other("no roles file is resolved")
}

fn no_roles_path() -> RolesError {
    RolesError::Io(no_roles_path_io())
}
