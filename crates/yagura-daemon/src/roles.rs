//! The role -> assignment table (`roles.toml`): read/save and the mapping
//! into a [`crate::plan::Assignment`] a caller resolves a task's role name
//! against.
//!
//! `read_roles` and `prepare_save` (and `save_roles`, which writes what it prepares) share the same row-shape rules (schema,
//! token shape, duplicate names, launch-option-value shape, the
//! [`MAX_ROLE_ROWS`] limit); only `prepare_save` also checks that `profile`
//! names a profile that actually exists, since a reader must not go down
//! because one row references a profile that was since removed.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use yagura_protocol::{is_reserved_device_name, is_valid_token, validate_launch_option_value};

use crate::config_file::{ConfigFileError, read_config_file};
use crate::config_rewrite::{self, RewriteError};
use crate::plan::Assignment;

/// Maximum number of `[[role]]` rows a table may declare.
pub const MAX_ROLE_ROWS: usize = 64;

/// Largest `roles.toml` [`read_roles`] reads, in bytes.
pub const MAX_ROLES_FILE_BYTES: usize = crate::config_file::MAX_CONFIG_FILE_BYTES;

/// Schema version [`read_roles`] / [`prepare_save`] accept.
const SUPPORTED_SCHEMA: u32 = 1;

/// One `[[role]]` row: a role name mapped to a launch profile and,
/// optionally, a model/effort override.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleRow {
    /// Role name, validated against [`is_valid_role_name`].
    pub name: String,
    /// Launch profile id this role resolves to.
    pub profile: String,
    /// Optional model override, validated against
    /// [`validate_launch_option_value`].
    pub model: Option<String>,
    /// Optional effort override, same validation as `model`.
    pub effort: Option<String>,
}

/// Which row [`RolesTable::select`] is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleChoice<'a> {
    /// The row with this exact name. A name with no row selects nothing; it
    /// never falls to the `default_role` row, so a caller that named a role
    /// is not handed a different one.
    Named(&'a str),
    /// The row a task asking for this role is given: the role's row, else the
    /// `default_role` row.
    Task(Option<&'a str>),
}

/// Whether `name` may be a role's name: a token that does not name a Windows
/// device, because the name becomes the file name `roles/<name>.md`.
///
/// The one rule for a role name wherever one is read, saved or asked for.
#[must_use]
pub fn is_valid_role_name(name: &str) -> bool {
    is_valid_token(name) && !is_reserved_device_name(name)
}

/// A validated `roles.toml` document: every row's name is unique and passed
/// shape validation, and `default_role` (when set) names one of the rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolesTable {
    /// Rows in document order.
    pub rows: Vec<RoleRow>,
    /// The row a task falls back to when it names no role, or names one this
    /// table has no row for.
    pub default_role: Option<String>,
}

impl RolesTable {
    /// The one place a row is chosen: by name, or for a task (see
    /// [`RoleChoice`]).
    #[must_use]
    pub fn select(&self, choice: RoleChoice<'_>) -> Option<&RoleRow> {
        match choice {
            RoleChoice::Named(name) => self.named_row(name),
            RoleChoice::Task(role) => self.task_row(role),
        }
    }

    fn named_row(&self, name: &str) -> Option<&RoleRow> {
        self.rows.iter().find(|row| row.name == name)
    }

    /// The role's row when the table has one, otherwise the `default_role`
    /// row. The one place a role falls back to the default.
    fn task_row(&self, role: Option<&str>) -> Option<&RoleRow> {
        role.and_then(|name| self.named_row(name)).or_else(|| {
            self.default_role
                .as_deref()
                .and_then(|name| self.named_row(name))
        })
    }

    /// Looks up a task's `role` in the shape [`crate::plan::resolve_assignment`]
    /// takes as its `role` and `default` arguments: the role's row when the
    /// table has one, otherwise the `default_role` row (if any).
    #[must_use]
    pub fn role_and_default_for(
        &self,
        role: Option<&str>,
    ) -> (Option<Assignment>, Option<Assignment>) {
        match self.task_row(role) {
            Some(row) if Some(row.name.as_str()) == role => (Some(assignment_of(row)), None),
            Some(row) => (None, Some(assignment_of(row))),
            None => (None, None),
        }
    }
}

fn assignment_of(row: &RoleRow) -> Assignment {
    Assignment {
        profile: row.profile.clone(),
        model: row.model.clone(),
        effort: row.effort.clone(),
    }
}

/// Why [`read_roles`] or [`prepare_save`] rejected a `roles.toml` document.
///
/// Every variant's [`std::fmt::Display`] is a fixed message: a rejected
/// row's name, profile, model or effort value is never echoed back (the
/// same contract [`crate::plan::PlanError`] holds for a plan document).
#[derive(Debug, Error)]
pub enum RolesError {
    /// The file could not be read, or (on save) the replacement could not
    /// be written.
    #[error("roles.toml could not be read or written")]
    Io(#[source] std::io::Error),
    /// The file is larger than [`MAX_ROLES_FILE_BYTES`].
    #[error("roles.toml exceeds the {max}-byte limit")]
    TooLarge {
        /// The limit that was exceeded.
        max: usize,
    },
    /// The document failed to parse as TOML, or carries an unknown key
    /// (`#[serde(deny_unknown_fields)]`).
    #[error("roles.toml could not be parsed")]
    Toml(#[source] toml::de::Error),
    /// `schema` is not [`SUPPORTED_SCHEMA`].
    #[error("unsupported schema version")]
    UnsupportedSchema,
    /// A row's `name` failed [`is_valid_role_name`].
    #[error("role name is invalid")]
    InvalidName,
    /// Two rows share the same `name`.
    #[error("role name is duplicated")]
    DuplicateName,
    /// A row's `model` or `effort` failed [`validate_launch_option_value`].
    #[error("model or effort value is invalid")]
    InvalidLaunchOptionValue,
    /// The table declares more than [`MAX_ROLE_ROWS`] rows.
    #[error("table declares {actual} rows, exceeding the {max}-row limit")]
    TooManyRows {
        /// The limit that was exceeded ([`MAX_ROLE_ROWS`]).
        max: usize,
        /// The table's actual row count.
        actual: usize,
    },
    /// (save only) A row's `profile` does not satisfy the caller's
    /// `profile_exists` predicate.
    #[error("profile does not exist")]
    UnknownProfile,
    /// `default_role` does not name one of the table's own rows. Rejected on
    /// read as well as on save, since it is an inconsistency inside the
    /// document rather than drift from another store.
    #[error("default role does not name a role in the table")]
    UnknownDefaultRole,
}

/// Pre-validation representation of a `roles.toml` document. Structural
/// rejection (a missing `schema`, or an unknown key anywhere in the
/// document) happens here, through `serde`/`toml`, and surfaces as
/// [`RolesError::Toml`].
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawRolesTable {
    schema: u32,
    // Omitted when absent so a build that predates the key still reads the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    default_role: Option<String>,
    #[serde(default, rename = "role")]
    rows: Vec<RawRoleRow>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct RawRoleRow {
    name: String,
    profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
}

/// Validates `raw`'s rows against the shape rules shared by [`read_roles`]
/// and [`prepare_save`], additionally checking `profile_exists` when it is
/// given (save only).
///
/// Every violation stops validation immediately: a single bad row takes the
/// whole table down rather than being dropped while the rest are kept.
fn validate_rows(
    raw: &RawRolesTable,
    profile_exists: Option<&dyn Fn(&str) -> bool>,
) -> Result<Vec<RoleRow>, RolesError> {
    if raw.schema != SUPPORTED_SCHEMA {
        return Err(RolesError::UnsupportedSchema);
    }
    if raw.rows.len() > MAX_ROLE_ROWS {
        return Err(RolesError::TooManyRows {
            max: MAX_ROLE_ROWS,
            actual: raw.rows.len(),
        });
    }

    let mut seen_names: HashSet<&str> = HashSet::with_capacity(raw.rows.len());
    let mut rows = Vec::with_capacity(raw.rows.len());
    for row in &raw.rows {
        if !is_valid_role_name(&row.name) {
            return Err(RolesError::InvalidName);
        }
        if !seen_names.insert(row.name.as_str()) {
            return Err(RolesError::DuplicateName);
        }
        if let Some(model) = &row.model
            && validate_launch_option_value(model).is_err()
        {
            return Err(RolesError::InvalidLaunchOptionValue);
        }
        if let Some(effort) = &row.effort
            && validate_launch_option_value(effort).is_err()
        {
            return Err(RolesError::InvalidLaunchOptionValue);
        }
        if let Some(exists) = profile_exists
            && !exists(&row.profile)
        {
            return Err(RolesError::UnknownProfile);
        }
        rows.push(RoleRow {
            name: row.name.clone(),
            profile: row.profile.clone(),
            model: row.model.clone(),
            effort: row.effort.clone(),
        });
    }
    if let Some(default_role) = raw.default_role.as_deref()
        && !rows.iter().any(|row| row.name == default_role)
    {
        return Err(RolesError::UnknownDefaultRole);
    }
    Ok(rows)
}

/// A `roles.toml` as it was read: the table, and the text it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolesSource {
    /// The validated table.
    pub table: RolesTable,
    /// The file's text, or `None` when there is no file.
    pub text: Option<String>,
}

/// Reads and validates `roles.toml` at `path`.
///
/// A missing file reads as an empty table rather than an error: `roles.toml`
/// is never seeded, so "not configured yet" must not be
/// indistinguishable from "misconfigured". Profile existence is never
/// checked here -- a single row referencing a profile that has since been
/// removed must not take the whole table down; the caller resolves that at
/// use time instead.
///
/// # Errors
///
/// Returns [`RolesError::Io`] for a read failure other than the file being
/// absent or for a file that is not UTF-8, [`RolesError::TooLarge`] for a
/// file over [`MAX_ROLES_FILE_BYTES`], [`RolesError::Toml`] for malformed
/// TOML or an unknown key,
/// [`RolesError::UnsupportedSchema`] for a `schema` other than `1`, and
/// [`RolesError::InvalidName`] / [`RolesError::DuplicateName`] /
/// [`RolesError::InvalidLaunchOptionValue`] / [`RolesError::TooManyRows`]
/// for a row failing shape validation, and [`RolesError::UnknownDefaultRole`]
/// when `default_role` names no row. Any single violation rejects the whole
/// table.
pub fn read_roles(path: &Path) -> Result<RolesTable, RolesError> {
    read_source(path).map(|source| source.table)
}

/// [`read_roles`], keeping the text the table was read from, so a save can put
/// the file back exactly as it was.
///
/// # Errors
///
/// The same as [`read_roles`].
pub fn read_roles_source(path: &Path) -> Result<RolesSource, RolesError> {
    read_source(path)
}

fn read_source(path: &Path) -> Result<RolesSource, RolesError> {
    let bytes = match read_config_file(path) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            return Ok(RolesSource {
                table: RolesTable {
                    rows: Vec::new(),
                    default_role: None,
                },
                text: None,
            });
        }
        Err(ConfigFileError::Io(err)) => return Err(RolesError::Io(err)),
        Err(ConfigFileError::TooLarge) => {
            return Err(RolesError::TooLarge {
                max: MAX_ROLES_FILE_BYTES,
            });
        }
    };
    let content = String::from_utf8(bytes)
        .map_err(|err| RolesError::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, err)))?;
    let raw: RawRolesTable = toml::from_str(&content).map_err(RolesError::Toml)?;
    let rows = validate_rows(&raw, None)?;
    Ok(RolesSource {
        table: RolesTable {
            rows,
            default_role: raw.default_role,
        },
        text: Some(content),
    })
}

/// A validated table, serialized and ready to be written as `roles.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableWrite {
    content: String,
}

impl TableWrite {
    /// The text to write.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.content
    }
}

/// Validates `table` and, only if every row passes, serializes it. Nothing is
/// written: a rejected table never reaches the file, and a caller that has
/// other files to move first can finish every check before it moves one.
///
/// Unlike [`read_roles`], `profile_exists` is checked for every row's
/// `profile`, since a save is the point at which the operator (through the
/// GUI) is choosing a profile, not merely reading a table that may have
/// drifted since it was written.
///
/// # Errors
///
/// Returns the same shape-validation errors [`read_roles`] does, plus
/// [`RolesError::UnknownProfile`] when a row's `profile` fails
/// `profile_exists`, and [`RolesError::Io`] when the table cannot be
/// serialized.
pub fn prepare_save(
    table: &RolesTable,
    profile_exists: impl Fn(&str) -> bool,
) -> Result<TableWrite, RolesError> {
    let raw = RawRolesTable {
        schema: SUPPORTED_SCHEMA,
        default_role: table.default_role.clone(),
        rows: table
            .rows
            .iter()
            .map(|row| RawRoleRow {
                name: row.name.clone(),
                profile: row.profile.clone(),
                model: row.model.clone(),
                effort: row.effort.clone(),
            })
            .collect(),
    };
    validate_rows(&raw, Some(&profile_exists))?;

    let content =
        toml::to_string(&raw).map_err(|err| RolesError::Io(std::io::Error::other(err)))?;
    Ok(TableWrite { content })
}

/// Validates `table` with [`prepare_save`] and, only if every row passes,
/// writes it to `path` through [`yagura_os::replace_config_file`].
///
/// `path` is made absolute first; the directory containing it is then
/// hardened as the [`yagura_os::replace_config_file`] `leaf_dir` under its
/// parent as `base_dir`, the `<config base>/<namespace>` boundary
/// `resolve_roles_path` composes.
///
/// # Errors
///
/// The errors of [`prepare_save`], and [`RolesError::Io`] when the replacement
/// write fails.
pub fn save_roles(
    path: &Path,
    table: &RolesTable,
    profile_exists: impl Fn(&str) -> bool,
) -> Result<(), RolesError> {
    let write = prepare_save(table, profile_exists)?;
    config_rewrite::replace_file("roles", path, write.as_str()).map_err(|err| match err {
        RewriteError::Io(err) => RolesError::Io(err),
        RewriteError::RewriteFailed => RolesError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "roles path has no parent directory or a non-UTF-8 file name",
        )),
    })
}
