//! A profile's top-level `[host_paths]` table: how the daemon reaches the
//! environment the profile's CLI runs in, for a CLI that runs in another
//! environment (a WSL distribution started from Windows, say).
//!
//! The table is one fact about the whole profile, so both the paths a launch
//! injects and the paths a registration writes go through the one converter
//! it declares, and every read or write of the CLI's own settings files goes
//! through the one pair of file tools it declares. Without the table, paths
//! are handed over unchanged and files are read on the host.

use serde::Deserialize;
use thiserror::Error;

use crate::profile;

/// The placeholder [`HostPaths::convert`] must spell: the daemon-side path.
const PATH_PLACEHOLDER: &str = "{path}";
/// The placeholder a file tool's argv may spell: the settings file's path,
/// relative to the CLI environment's home directory.
const FILE_PLACEHOLDER: &str = "{file}";
/// The placeholder only a `replace` argv may spell: the operation the tool is
/// asked to perform.
const ACTION_PLACEHOLDER: &str = "{action}";
/// The placeholder an [`EnvironmentTools`] argv spells: the name of the
/// environment the path is of.
const ENVIRONMENT_PLACEHOLDER: &str = "{environment}";
/// What `{action}` stands for when the tool writes the file's new content.
const ACTION_WRITE: &str = "write";
/// What `{action}` stands for when the tool deletes the file.
const ACTION_DELETE: &str = "delete";

/// A validated `[host_paths]` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPaths {
    convert: Vec<String>,
    files: Option<FileTools>,
    state_base: Option<Vec<String>>,
    home: Option<Vec<String>>,
    environment: Option<EnvironmentTools>,
}

impl HostPaths {
    /// The command that prints `path` as the CLI's environment sees it: the
    /// table's `convert` argv with `{path}` replaced by `path`.
    #[must_use]
    pub fn render(&self, path: &str) -> Vec<String> {
        self.convert
            .iter()
            .map(|arg| arg.replace(PATH_PLACEHOLDER, path))
            .collect()
    }

    /// The tools that read and replace a settings file in the CLI's
    /// environment, `None` when the table declares no `read`.
    #[must_use]
    pub fn file_tools(&self) -> Option<&FileTools> {
        self.files.as_ref()
    }

    /// The command that prints the CLI environment's state base: the path its
    /// own environment names it by on the first line, the path the daemon
    /// reaches it by on the second. `None` when the table declares none.
    #[must_use]
    pub fn state_base(&self) -> Option<&[String]> {
        self.state_base.as_deref()
    }

    /// The command that prints the CLI environment's home folder as the
    /// daemon reaches it, where a window opened without a folder starts.
    /// `None` when the table declares none.
    #[must_use]
    pub fn home(&self) -> Option<&[String]> {
        self.home.as_deref()
    }

    /// The tools that name the CLI's environment and look at its files there.
    /// `None` when the table declares none.
    #[must_use]
    pub fn environment(&self) -> Option<&EnvironmentTools> {
        self.environment.as_ref()
    }
}

/// The `[host_paths.environment]` table: how the daemon tells which
/// environment a window's CLI runs in, and what stands at a path there. Each
/// tool but `identity` is given the environment by name, so a path is never
/// looked for in another one than it is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentTools {
    identity: Vec<String>,
    mounts: Vec<String>,
    look: Vec<String>,
    to_host: Vec<String>,
}

impl EnvironmentTools {
    /// The command that prints the name of the environment a launch of the
    /// profile runs in on its first line, and its home folder on the second.
    #[must_use]
    pub fn identity(&self) -> &[String] {
        &self.identity
    }

    /// The command that prints the mount table of `environment`, in the form
    /// of Linux's `/proc/self/mountinfo`.
    #[must_use]
    pub fn mounts(&self, environment: &str) -> Vec<String> {
        substitute_placeholders(&self.mounts, &[(ENVIRONMENT_PLACEHOLDER, environment)])
    }

    /// The command that prints what stands at `path` in `environment`
    /// ([`crate::transcript_place::printed_look`]).
    #[must_use]
    pub fn look(&self, environment: &str, path: &str) -> Vec<String> {
        Self::of_path(&self.look, environment, path)
    }

    /// The command that prints `path` of `environment` as the daemon's host
    /// names it.
    #[must_use]
    pub fn to_host(&self, environment: &str, path: &str) -> Vec<String> {
        Self::of_path(&self.to_host, environment, path)
    }

    fn of_path(argv: &[String], environment: &str, path: &str) -> Vec<String> {
        substitute_placeholders(
            argv,
            &[
                (ENVIRONMENT_PLACEHOLDER, environment),
                (PATH_PLACEHOLDER, path),
            ],
        )
    }
}

/// The commands that read and replace one of the CLI's settings files in its
/// own environment: `read` prints the file, `replace` takes its new content on
/// standard input, and `absent_exit` is the exit code `read` uses for "the
/// file is not there".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTools {
    read: Vec<String>,
    replace: Option<Vec<String>>,
    absent_exit: Option<i32>,
}

impl FileTools {
    /// Validates the three keys both `[host_paths]` and
    /// `[mcp_registration.files]` spell: `read` may name only `{file}`;
    /// `replace` may name `{file}` and `{action}`.
    pub(crate) fn new(
        read: Vec<String>,
        replace: Option<Vec<String>>,
        absent_exit: Option<i32>,
    ) -> Result<Self, HostPathsError> {
        let names_other = |argv: &[String], allowed: &[&str]| {
            argv.iter()
                .any(|arg| profile::contains_placeholder_outside(arg, allowed))
        };
        if names_other(&read, &[FILE_PLACEHOLDER])
            || replace
                .as_deref()
                .is_some_and(|argv| names_other(argv, &[FILE_PLACEHOLDER, ACTION_PLACEHOLDER]))
        {
            return Err(HostPathsError::UnknownFilePlaceholder);
        }
        Ok(Self {
            read,
            replace,
            absent_exit,
        })
    }

    /// The command that prints `file`'s content.
    #[must_use]
    pub fn render_read(&self, file: &str) -> Vec<String> {
        substitute_placeholders(&self.read, &[(FILE_PLACEHOLDER, file)])
    }

    /// The command that replaces `file`'s content, `None` when there is no
    /// `replace` tool.
    #[must_use]
    pub fn render_replace(&self, file: &str) -> Option<Vec<String>> {
        self.replace.as_deref().map(|argv| {
            substitute_placeholders(
                argv,
                &[(FILE_PLACEHOLDER, file), (ACTION_PLACEHOLDER, ACTION_WRITE)],
            )
        })
    }

    /// The command that deletes `file`: the `replace` tool asked to delete.
    /// `None` when there is no `replace` tool or it does not spell `{action}`
    /// (so it cannot tell a delete from a write).
    #[must_use]
    pub fn render_delete(&self, file: &str) -> Option<Vec<String>> {
        let argv = self.replace.as_deref()?;
        argv.iter()
            .any(|arg| arg.contains(ACTION_PLACEHOLDER))
            .then(|| {
                substitute_placeholders(
                    argv,
                    &[
                        (FILE_PLACEHOLDER, file),
                        (ACTION_PLACEHOLDER, ACTION_DELETE),
                    ],
                )
            })
    }

    /// The exit code `read` uses for "the file is not there", when declared.
    #[must_use]
    pub fn absent_exit(&self) -> Option<i32> {
        self.absent_exit
    }
}

/// `argv` with each placeholder of `values` replaced by its value. Every
/// element is scanned once, left to right, so a value that spells another
/// placeholder is kept as it is.
fn substitute_placeholders(argv: &[String], values: &[(&str, &str)]) -> Vec<String> {
    argv.iter()
        .map(|arg| {
            let mut out = String::with_capacity(arg.len());
            let mut rest = arg.as_str();
            while let Some(c) = rest.chars().next() {
                match values.iter().find(|(name, _)| rest.starts_with(name)) {
                    Some((name, value)) => {
                        out.push_str(value);
                        rest = &rest[name.len()..];
                    }
                    None => {
                        out.push(c);
                        rest = &rest[c.len_utf8()..];
                    }
                }
            }
            out
        })
        .collect()
}

/// Why a `[host_paths]` table was refused. Carried only as the `source()` of
/// [`profile::ProfileParseError::InvalidHostPaths`].
#[derive(Debug, Clone, Error)]
pub enum HostPathsError {
    /// `convert` is empty, or has an empty or NUL-holding element.
    #[error("`convert` must be a non-empty argv")]
    InvalidArgv,
    /// No element of `convert` spells `{path}`.
    #[error("`convert` does not name `{{path}}`")]
    MissingPath,
    /// An element of `convert` spells a placeholder other than `{path}`.
    #[error("`convert` names an unknown placeholder")]
    UnknownPlaceholder,
    /// An element of `read` spells a placeholder other than `{file}`, or an
    /// element of `replace` one other than `{file}` and `{action}`.
    #[error("a file tool names an unknown placeholder")]
    UnknownFilePlaceholder,
    /// `replace` or `absent_exit` is declared without the `read` tool.
    #[error("`replace` and `absent_exit` need `read`")]
    FileToolsWithoutRead,
    /// `state_base` is empty, has an empty or NUL-holding element, or names
    /// a placeholder.
    #[error("`state_base` must be a non-empty argv naming no placeholder")]
    InvalidStateBase,
    /// `home` is empty, has an empty or NUL-holding element, or names a
    /// placeholder.
    #[error("`home` must be a non-empty argv naming no placeholder")]
    InvalidHome,
    /// A tool of `[host_paths.environment]` is empty, has an empty or
    /// NUL-holding element, leaves out a placeholder it is given, or names
    /// another.
    #[error(
        "`environment`: each tool must be a non-empty argv; `identity` names no placeholder, \
         `mounts` names `{{environment}}`, and `look` and `to_host` name `{{environment}}` and \
         `{{path}}`"
    )]
    InvalidEnvironment,
}

/// A `[host_paths]` table before validation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawHostPaths {
    convert: Vec<String>,
    #[serde(default)]
    read: Option<Vec<String>>,
    #[serde(default)]
    replace: Option<Vec<String>>,
    #[serde(default)]
    absent_exit: Option<i32>,
    #[serde(default)]
    state_base: Option<Vec<String>>,
    #[serde(default)]
    home: Option<Vec<String>>,
    #[serde(default)]
    environment: Option<RawEnvironment>,
}

/// A `[host_paths.environment]` table before validation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEnvironment {
    identity: Vec<String>,
    mounts: Vec<String>,
    look: Vec<String>,
    to_host: Vec<String>,
}

impl RawEnvironment {
    fn validated(self) -> Result<EnvironmentTools, HostPathsError> {
        let names = |argv: &[String], placeholders: &[&str]| {
            yagura_protocol::validate_argv_elements(argv).is_ok()
                && placeholders
                    .iter()
                    .all(|name| argv.iter().any(|arg| arg.contains(name)))
                && !argv
                    .iter()
                    .any(|arg| profile::contains_placeholder_outside(arg, placeholders))
        };
        let of_path = [ENVIRONMENT_PLACEHOLDER, PATH_PLACEHOLDER];
        let valid = is_plain_argv(&self.identity)
            && names(&self.mounts, &[ENVIRONMENT_PLACEHOLDER])
            && names(&self.look, &of_path)
            && names(&self.to_host, &of_path);
        valid
            .then_some(EnvironmentTools {
                identity: self.identity,
                mounts: self.mounts,
                look: self.look,
                to_host: self.to_host,
            })
            .ok_or(HostPathsError::InvalidEnvironment)
    }
}

/// Validates `raw` into a [`HostPaths`] (`None` in, `None` out).
pub(crate) fn parse_host_paths(
    raw: Option<RawHostPaths>,
) -> Result<Option<HostPaths>, HostPathsError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.convert.is_empty() || yagura_protocol::validate_argv_elements(&raw.convert).is_err() {
        return Err(HostPathsError::InvalidArgv);
    }
    if raw
        .convert
        .iter()
        .any(|arg| profile::contains_placeholder_outside(arg, &[PATH_PLACEHOLDER]))
    {
        return Err(HostPathsError::UnknownPlaceholder);
    }
    if !raw.convert.iter().any(|arg| arg.contains(PATH_PLACEHOLDER)) {
        return Err(HostPathsError::MissingPath);
    }
    if raw
        .state_base
        .as_deref()
        .is_some_and(|argv| !is_plain_argv(argv))
    {
        return Err(HostPathsError::InvalidStateBase);
    }
    if raw.home.as_deref().is_some_and(|argv| !is_plain_argv(argv)) {
        return Err(HostPathsError::InvalidHome);
    }
    let files = match raw.read {
        Some(read) => Some(FileTools::new(read, raw.replace, raw.absent_exit)?),
        None if raw.replace.is_some() || raw.absent_exit.is_some() => {
            return Err(HostPathsError::FileToolsWithoutRead);
        }
        None => None,
    };
    let environment = raw.environment.map(RawEnvironment::validated).transpose()?;
    Ok(Some(HostPaths {
        convert: raw.convert,
        files,
        state_base: raw.state_base,
        home: raw.home,
        environment,
    }))
}

/// Whether `argv` is a non-empty argv of well-formed elements naming no
/// placeholder: a tool run as its own command, given nothing to fill in.
fn is_plain_argv(argv: &[String]) -> bool {
    !argv.is_empty()
        && yagura_protocol::validate_argv_elements(argv).is_ok()
        && !argv
            .iter()
            .any(|arg| profile::contains_placeholder_outside(arg, &[]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn a_value_that_spells_another_placeholder_is_kept_as_it_is_in_either_order() {
        let template = argv(&["tool", "{file}", "{action}"]);

        // The file's value spells `{action}`, and `{file}` comes first.
        assert_eq!(
            substitute_placeholders(
                &template,
                &[("{file}", "a-{action}"), ("{action}", "write")]
            ),
            argv(&["tool", "a-{action}", "write"])
        );
        // The action's value spells `{file}`, and `{action}` comes first.
        assert_eq!(
            substitute_placeholders(&template, &[("{action}", "x-{file}"), ("{file}", "f")]),
            argv(&["tool", "f", "x-{file}"])
        );
    }
}
