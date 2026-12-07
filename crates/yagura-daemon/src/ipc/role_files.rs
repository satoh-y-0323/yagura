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

use tokio::sync::{Mutex, Semaphore};

use crate::config::DaemonConfig;
use crate::profile::{self, ProfileListing};
use crate::role_prompt::{self, RolePrompt, ValidPrompt};
use crate::role_save::{self, Convergence, DiskOps, MovePlan, SaveOps, SaveOutcome};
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

/// What a read learned about the save record: either it settled the record
/// itself, or it lost the write lock and only looked.
pub(super) enum Settling {
    /// The write lock was taken and the record settled; the rows still
    /// waiting for their place.
    Settled(Vec<String>),
    /// The write lock was held by someone else, so nothing was moved.
    Lost,
}

impl Settling {
    /// The rows whose file waits in `roles/removed/` for its place, from the
    /// settling or, when it was lost, from the record and the disk as they
    /// stand.
    pub(super) fn waiting(self, files: &RoleFiles) -> Vec<String> {
        match self {
            Self::Settled(waiting) => waiting,
            Self::Lost => files.waiting_saves(),
        }
    }
}

/// Runs a read of the role files after settling a save that stopped part way,
/// when `write_lock` can be taken without waiting.
///
/// The lock is tried before the permit is asked for, the order a writer takes
/// them in. A read that loses the lock does not wait for the writer: it reads
/// the places as they are, which may hold a file the winner is still moving
/// (the text is never lost), and its [`Settling`] says so.
pub(super) async fn with_settled_role_files<R, F>(
    config: &DaemonConfig,
    permits: &Semaphore,
    write_lock: &Mutex<()>,
    f: F,
) -> Option<R>
where
    R: Send + 'static,
    F: FnOnce(&RoleFiles, Settling) -> R + Send + 'static,
{
    // The guard stays in this future, not in the blocking closure, which must
    // be `'static`; the lock is held until the read has answered either way.
    let guard = write_lock.try_lock().ok();
    let holds_lock = guard.is_some();
    let answer = with_role_files(config, permits, move |files| {
        let settling = if holds_lock {
            match files.settle_saves() {
                Convergence::Settled => Settling::Settled(Vec::new()),
                Convergence::Unfinished { waiting } => Settling::Settled(waiting),
            }
        } else {
            Settling::Lost
        };
        f(files, settling)
    })
    .await;
    drop(guard);
    answer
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
    /// did; see [`role_save::converge`]. `Unfinished` while a record is still
    /// left, which a new save must not be started over.
    ///
    /// Folders that cannot be resolved count as settled: the save itself
    /// resolves them next and answers with its own error.
    pub(super) fn settle_saves(&self) -> Convergence {
        let Some(path) = self.roles_path() else {
            return Convergence::Settled;
        };
        let Ok(ops) = DiskOps::new(path) else {
            return Convergence::Settled;
        };
        role_save::converge(&ops)
    }

    /// The rows whose file waits in `roles/removed/` for its place, from the
    /// save record and the disk as they stand; moves nothing.
    pub(super) fn waiting_saves(&self) -> Vec<String> {
        let Some(path) = self.roles_path() else {
            return Vec::new();
        };
        let Ok(ops) = DiskOps::new(path) else {
            return Vec::new();
        };
        role_save::pending_waiting(&ops)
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
        let ops = DiskOps::new(path)?;
        let Some(previous) = previous else {
            return Ok(role_save::execute(&ops, &MovePlan::default(), None, write));
        };
        let old_names: HashSet<String> = previous
            .table
            .rows
            .iter()
            .map(|row| row.name.clone())
            .collect();
        let plan = match MovePlan::resolve(
            ops.places(),
            &old_names,
            new_names,
            carry,
            SystemTime::now(),
        ) {
            Ok(plan) => plan,
            Err(err) => {
                tracing::warn!(error = %err, "the prompt files a save touches could not be inspected");
                return Ok(SaveOutcome::NotSaved { files_left: false });
            }
        };
        Ok(role_save::execute(
            &ops,
            &plan,
            previous.text.as_deref(),
            write,
        ))
    }

    /// Writes the prompt of role `name`, which must be a valid role name, over
    /// the text `seen_text` names; returns whether a file was moved aside.
    pub(super) fn write_prompt(
        &self,
        name: &str,
        prompt: &ValidPrompt,
        seen_text: Option<&str>,
    ) -> std::io::Result<bool> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        role_prompt::write_prompt(path, name, prompt, seen_text)
    }

    /// Deletes the prompt of role `name`, which must be a valid role name, when
    /// it is the text `seen_text` names; returns whether a file was moved aside.
    pub(super) fn remove_prompt(
        &self,
        name: &str,
        seen_text: Option<&str>,
    ) -> std::io::Result<bool> {
        let path = self.roles_path().ok_or_else(no_roles_path_io)?;
        role_prompt::remove_prompt(path, name, seen_text)
    }

    fn roles_path(&self) -> Option<&Path> {
        self.config.roles_path.as_deref()
    }
}

fn no_roles_path_io() -> std::io::Error {
    std::io::Error::other("no roles file is resolved")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use yagura_test_support::paths::TempDir;

    use super::*;

    const STAMP: &str = "20261206-225110";
    const LEAF: &str = "alpha-20261206-225110.md";

    /// A save of `alpha` renamed to `gamma` that stopped after the table was
    /// written and before the file was carried.
    fn stopped_save() -> (TempDir, DaemonConfig) {
        let dir = TempDir::new("yagura", "role-files-settling");
        let new = "schema = 1\n\n[[role]]\nname = \"gamma\"\nprofile = \"p\"\n";
        let old = "schema = 1\n\n[[role]]\nname = \"alpha\"\nprofile = \"p\"\n";
        let roles_path = dir.path().join("roles.toml");
        std::fs::write(&roles_path, new).expect("write the table");
        let removed = dir.path().join("roles").join("removed");
        std::fs::create_dir_all(&removed).expect("create removed/");
        std::fs::write(removed.join(LEAF), "alpha body").expect("place the freed file");
        let record = json!({
            "version": 1,
            "stage": "committed",
            "stamp": STAMP,
            "old_roles": old,
            "new_roles": new,
            "aside": [{"name": "alpha", "leaf": LEAF}],
            "carry": [{"from": "alpha", "to": "gamma"}],
        });
        std::fs::write(
            dir.path().join("roles").join(".save-in-progress.json"),
            serde_json::to_vec(&record).expect("serialize the record"),
        )
        .expect("write the record");
        let config = DaemonConfig {
            roles_path: Some(roles_path),
            ..DaemonConfig::default()
        };
        (dir, config)
    }

    #[tokio::test]
    async fn a_read_that_takes_the_lock_settles_the_save_before_it_reads() {
        let (dir, config) = stopped_save();
        let (settled, waiting) = with_settled_role_files(
            &config,
            &Semaphore::new(1),
            &Mutex::new(()),
            |files, settling| {
                let settled = matches!(settling, Settling::Settled(_));
                (settled, settling.waiting(files))
            },
        )
        .await
        .expect("the read runs");
        assert!(settled);
        assert!(waiting.is_empty());
        assert!(!dir.path().join("roles/.save-in-progress.json").exists());
        assert_eq!(
            std::fs::read(dir.path().join("roles/gamma.md")).expect("the carried file"),
            b"alpha body"
        );
    }

    #[tokio::test]
    async fn a_read_that_loses_the_lock_moves_nothing_and_names_the_waiting_row() {
        let (dir, config) = stopped_save();
        let write_lock = Mutex::new(());
        let _held = write_lock.lock().await;
        let (lost, waiting) = with_settled_role_files(
            &config,
            &Semaphore::new(1),
            &write_lock,
            |files, settling| {
                let lost = matches!(settling, Settling::Lost);
                (lost, settling.waiting(files))
            },
        )
        .await
        .expect("the read runs");
        assert!(lost);
        assert_eq!(waiting, ["gamma"]);
        assert!(dir.path().join("roles/.save-in-progress.json").exists());
        assert!(dir.path().join("roles/removed").join(LEAF).exists());
        assert!(!dir.path().join("roles/gamma.md").exists());
    }
}
