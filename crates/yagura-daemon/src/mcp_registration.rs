//! The `[mcp_registration]` launch profile table: how the daemon registers
//! its own MCP bridge with a CLI outside any window, and how it reads back
//! whether that registration is still in place.
//!
//! Everything here is I/O-free: parsing validates a table read from a
//! profile document, the `render_*` methods turn it into argv the caller
//! spawns, and [`derive_status`] turns a captured command's output (or a
//! read file's content) into one of five states. No vendor name appears
//! anywhere in this module; the difference between CLIs lives only in the
//! table's own values.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value as JsonValue;
use thiserror::Error;
use yagura_os::program::{self, HostOs, Platform};

use crate::host_paths::{FileTools, HostPaths};
use crate::model_choices::{COMMAND_NOT_FOUND_STATUS, output_lines, parse_json_document};
use crate::profile;
use crate::toml_set::TableEdit;

/// The most bytes [`sanitize_output`] keeps of one operation step's output.
pub const STEP_OUTPUT_MAX_BYTES: usize = 16 * 1024;

/// Why a `[mcp_registration]` table was rejected. Carried only as the
/// `source()` of [`crate::profile::ProfileParseError::InvalidMcpRegistration`],
/// so it reaches the daemon's log without appearing in that variant's fixed,
/// document-independent `Display`.
#[derive(Debug, Clone, Error)]
pub enum McpRegistrationError {
    /// The table failed to decode: an unknown key, a missing required key,
    /// or a value of the wrong shape.
    #[error("could not be parsed")]
    Decode(#[from] toml::de::Error),
    /// The table decoded, but breaks a rule this module enforces itself (an
    /// unrecognized placeholder, an invalid JSON Pointer, a settings-file
    /// path leaving the home directory, an invalid `group` heading, or a
    /// `status` naming neither or both of `args` / `file`).
    #[error("the table breaks its rule")]
    InvalidShape,
}

/// What [`RenderError::InstanceNotCarried`] reads as, also the reason a
/// rewrite of the registration's entries gives for the same refusal.
pub(crate) const INSTANCE_NOT_CARRIED: &str = "this profile's registration does not pass      `--for-instance {server}` to the bridge; update the profile";

/// Why [`McpRegistrationSpec::render_add`] could not render argv.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RenderError {
    /// The bridge the table registers is not told which instance's
    /// registration it is (`--for-instance {server}` after the bridge), so a
    /// bridge started in another instance's window could not step down.
    #[error("{}", INSTANCE_NOT_CARRIED)]
    InstanceNotCarried,
}

/// The registration name one instance registers under.
#[derive(Debug, Clone)]
pub struct RegistrationTarget {
    server: String,
}

impl RegistrationTarget {
    /// The target for `instance_id`: `None` (the default instance) registers
    /// as `yagura`, `Some(id)` as `yagura-<id>` -- so a development instance
    /// never overwrites, or is overwritten by, the default instance's own
    /// registration. The name is [`yagura_os::bridge_server_name`].
    #[must_use]
    pub fn for_instance(instance_id: Option<&str>) -> Self {
        Self {
            server: yagura_os::bridge_server_name(instance_id),
        }
    }

    /// Whether `name` is the bridge of an instance other than the one named
    /// `keep`: one [`yagura_os::is_bridge_server`] accepts, but not `keep`.
    /// The one name rule every way of finding the other instances' bridges
    /// applies.
    #[must_use]
    pub fn is_other_bridge_server(name: &str, keep: &str) -> bool {
        name != keep && yagura_os::is_bridge_server(name)
    }

    /// The registration name.
    #[must_use]
    pub fn server(&self) -> &str {
        &self.server
    }
}

/// Where a `status` reads its answer from.
#[derive(Debug, Clone)]
enum StatusSource {
    /// Run `args` (with `{server}` substituted) and read its output.
    Command(Vec<String>),
    /// Read the content of a settings file (`{file}`-templated tools read
    /// and replace it; a plain home-relative path is read directly).
    File(String),
}

/// How a `status`'s output is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusFormat {
    Json,
    Lines,
}

/// A validated `[mcp_registration.status]` table.
#[derive(Debug, Clone)]
struct StatusSpec {
    source: StatusSource,
    format: StatusFormat,
    /// `json` only: the array the registration is picked out of by name.
    /// When set, `command`, `args_pointer` and `toml_set.confirm` point into
    /// the picked element instead of the document's root.
    servers: Option<NamedItems>,
    /// `json`: a JSON Pointer (may contain `{server}`) to the registered
    /// executable. `lines`: the line prefix preceding it.
    command: String,
    /// `json` only: a JSON Pointer (may contain `{server}`) to the
    /// registered arguments, compared with the ones the registration renders
    /// after the server's command.
    args_pointer: Option<String>,
    /// `lines` only: the line prefix preceding the registered arguments,
    /// which the CLI prints joined by single spaces.
    args_line: Option<String>,
    /// `lines` only: line prefix -> the word its value must start with.
    require: BTreeMap<String, String>,
    /// `args`-sourced status only: a substring whose presence in the output
    /// means "not registered".
    absent: Option<String>,
}

/// A validated `[mcp_registration.toml_set]` table: an in-place edit made to
/// an existing table of a settings file once registration succeeds, plus the
/// tables of that file the registration owns outright.
#[derive(Debug, Clone)]
pub struct TomlSetSpec {
    file: String,
    table: Vec<String>,
    values: toml::Table,
    confirm: BTreeMap<String, String>,
    entries: Option<EntriesSpec>,
}

/// A validated `toml_set.entries` table: tables registration creates under
/// `under` (one per key, holding that key's values) and removal deletes,
/// read back from the file itself. The set differs by the operating system
/// the CLI runs on, chosen the way `[command]`'s argv is.
#[derive(Debug, Clone)]
struct EntriesSpec {
    under: Vec<String>,
    default: Option<toml::Table>,
    windows: Option<toml::Table>,
    macos: Option<toml::Table>,
    linux: Option<toml::Table>,
    retired: Option<RetiredKeys>,
}

/// Keys under `toml_set.entries.under` that an earlier version wrote and this
/// one no longer does, chosen per operating system like the entries. Opaque
/// names: the daemon never reads meaning into their shape.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RetiredKeys {
    #[serde(default)]
    default: Option<Vec<String>>,
    #[serde(default)]
    windows: Option<Vec<String>>,
    #[serde(default)]
    macos: Option<Vec<String>>,
    #[serde(default)]
    linux: Option<Vec<String>>,
}

impl TomlSetSpec {
    /// The settings file's path, home-relative.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The table path to edit, with `{server}` substituted.
    #[must_use]
    pub fn table(&self, target: &RegistrationTarget) -> Vec<String> {
        substitute_all(&self.table, "{server}", target.server())
    }

    /// The keys and values to set, exactly as the profile declared them.
    #[must_use]
    pub fn values(&self) -> &toml::Table {
        &self.values
    }

    /// Key -> JSON Pointer (may contain `{server}`) checked, once the edit
    /// is made, against the corresponding key in [`TomlSetSpec::values`].
    pub(crate) fn confirm(&self) -> &BTreeMap<String, String> {
        &self.confirm
    }

    /// Whether this edit owns tables of its own (`toml_set.entries`).
    #[must_use]
    pub fn has_entries(&self) -> bool {
        self.entries.is_some()
    }

    /// The name [`DerivedStatus::differs_in`] gives the owned tables: the
    /// dotted path they live under.
    #[must_use]
    pub fn entries_label(&self) -> Option<String> {
        self.entries.as_ref().map(|entries| entries.under.join("."))
    }

    /// Every edit registration makes for `target` on `os`: the existing
    /// table's values first, then each owned table (created when missing).
    #[must_use]
    pub fn edits(&self, target: &RegistrationTarget, os: HostOs) -> Vec<TableEdit<'_>> {
        let mut edits = vec![TableEdit {
            table: self.table(target),
            values: &self.values,
            create: false,
        }];
        edits.extend(self.entry_edits(os));
        edits
    }

    /// The owned tables on `os`, as edits that create them. Empty when this
    /// edit owns none, or none for `os`.
    #[must_use]
    pub fn entry_edits(&self, os: HostOs) -> Vec<TableEdit<'_>> {
        let Some(entries) = &self.entries else {
            return Vec::new();
        };
        let Some(selected) = program::select_for_os(
            os,
            entries.windows.as_ref(),
            entries.macos.as_ref(),
            entries.linux.as_ref(),
            entries.default.as_ref(),
        ) else {
            return Vec::new();
        };
        selected
            .iter()
            .filter_map(|(key, value)| {
                let mut table = entries.under.clone();
                table.push(key.clone());
                Some(TableEdit {
                    table,
                    values: value.as_table()?,
                    create: true,
                })
            })
            .collect()
    }

    /// The tables of the keys retired on `os`, which both writing and removal
    /// take out. Empty when there are none. Not part of the status read: a
    /// leftover retired table does not make the entries differ.
    #[must_use]
    pub fn retired_tables(&self, os: HostOs) -> Vec<Vec<String>> {
        let Some(entries) = &self.entries else {
            return Vec::new();
        };
        let Some(retired) = &entries.retired else {
            return Vec::new();
        };
        let Some(selected) = program::select_for_os(
            os,
            retired.windows.as_deref(),
            retired.macos.as_deref(),
            retired.linux.as_deref(),
            retired.default.as_deref(),
        ) else {
            return Vec::new();
        };
        selected
            .iter()
            .map(|key| {
                let mut table = entries.under.clone();
                table.push(key.clone());
                table
            })
            .collect()
    }

    /// Whether the entries this edit owns on `os` are shared by every
    /// instance: a `toml_set` entry carries no `{server}`, whichever instance
    /// writes it.
    #[must_use]
    pub fn shares_entries_on(&self, os: HostOs) -> bool {
        !self.entry_edits(os).is_empty()
    }

    /// The table holding every instance's registration when `table` ends in
    /// exactly `{server}` below tables that name no instance (`mcp_servers`
    /// for `["mcp_servers", "{server}"]`). `None` when it does not, so no
    /// table tells which instances are registered.
    #[must_use]
    pub fn registrations_table(&self) -> Option<Vec<String>> {
        let (last, parent) = self.table.split_last()?;
        (last == SERVER_PLACEHOLDER
            && !parent.is_empty()
            && !parent
                .iter()
                .any(|segment| segment.contains(SERVER_PLACEHOLDER)))
        .then(|| parent.to_vec())
    }
}

const SERVER_PLACEHOLDER: &str = "{server}";

/// The placeholder that stands for a whole object value: the variables a
/// window passes to the bridge, each named for the CLI to fill in.
const ENV_REFS_PLACEHOLDER: &str = "{env_refs}";

/// The one entry of a `json_entry` that a registration's CLI reads the
/// bridge from.
#[derive(Debug, Clone)]
struct BridgeEntry {
    /// JSON Pointer to the object holding every instance's bridge entry; empty
    /// when they are top-level entries of the document.
    items: String,
    /// The arguments beside the bridge's command (its sibling `args`), as
    /// templates.
    args: Vec<String>,
}

/// The entry a registration is refused over when it already holds another
/// value, and whose own value marks the shared entries as this
/// registration's.
#[derive(Debug, Clone)]
pub struct Claim {
    file: String,
    pointer: String,
    value: JsonValue,
}

impl Claim {
    /// The home-relative path of the file holding the claimed entry.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The claimed entry, as the profile spells it.
    #[must_use]
    pub fn pointer(&self) -> &str {
        &self.pointer
    }

    /// Whether `document` holds a value at the claimed entry other than the
    /// one this registration writes.
    #[must_use]
    pub fn is_held_by_another(&self, document: &JsonValue) -> bool {
        document
            .pointer(&as_pointer(&self.pointer))
            .is_some_and(|held| *held != self.value)
    }

    /// Whether `document` holds exactly the value this registration writes.
    #[must_use]
    pub fn is_held_by_us(&self, document: &JsonValue) -> bool {
        document.pointer(&as_pointer(&self.pointer)) == Some(&self.value)
    }
}

/// A path a `json_entry` value names that the caller has none for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingPath {
    /// `{daemon}`.
    Daemon,
    /// `{bridge}`.
    Bridge,
}

/// What a `json_entry` value is rendered with.
#[derive(Debug, Clone, Copy)]
pub struct EntryVars<'a> {
    /// The instance the entries are written for (`{server}`, `{env_refs}`).
    pub target: &'a RegistrationTarget,
    /// The operating system the CLI runs on (the `by_os` set to use).
    pub os: HostOs,
    /// `{daemon}`: the path a hook command runs the daemon by.
    pub daemon: Option<&'a str>,
    /// `{bridge}`: the path to the bridge.
    pub bridge: Option<&'a str>,
}

/// Entries per operating system, chosen the way `[command]`'s argv is.
#[derive(Debug, Clone, Default)]
struct EntriesByOs {
    default: Option<Vec<(String, JsonValue)>>,
    windows: Option<Vec<(String, JsonValue)>>,
    macos: Option<Vec<(String, JsonValue)>>,
    linux: Option<Vec<(String, JsonValue)>>,
}

impl EntriesByOs {
    fn selected(&self, os: HostOs) -> &[(String, JsonValue)] {
        program::select_for_os(
            os,
            self.windows.as_deref(),
            self.macos.as_deref(),
            self.linux.as_deref(),
            self.default.as_deref(),
        )
        .unwrap_or_default()
    }

    fn all(&self) -> impl Iterator<Item = &(String, JsonValue)> {
        [&self.default, &self.windows, &self.macos, &self.linux]
            .into_iter()
            .flatten()
            .flatten()
    }
}

/// One settings file a `json_entry` writes: the entries it owns there, and
/// the entry (if any) it claims.
#[derive(Debug, Clone)]
pub struct JsonFileSpec {
    file: String,
    entries: Vec<(String, JsonValue)>,
    by_os: EntriesByOs,
    claim: Option<Claim>,
    owned_file: bool,
}

impl JsonFileSpec {
    /// The settings file's path for `target`, home-relative, with `{server}`
    /// replaced. The profile's raw value never leaves this type.
    #[must_use]
    pub fn file(&self, target: &RegistrationTarget) -> String {
        self.file.replace(SERVER_PLACEHOLDER, target.server())
    }

    /// Whether the file's name carries `{server}`: every entry in it then
    /// belongs to one instance, whatever its key says.
    fn is_per_instance(&self) -> bool {
        self.file.contains(SERVER_PLACEHOLDER)
    }

    /// The entry this file claims, when it does.
    #[must_use]
    pub fn claim(&self) -> Option<&Claim> {
        self.claim.as_ref()
    }

    /// Whether the registration owns the whole file: it is per-instance and
    /// holds nothing but this registration, so removal may delete it.
    #[must_use]
    pub fn owned_file(&self) -> bool {
        self.owned_file
    }

    /// Every entry written on `os`: the `entries` first, then the chosen
    /// `by_os` set.
    fn selected(&self, os: HostOs) -> impl Iterator<Item = &(String, JsonValue)> {
        self.entries.iter().chain(self.by_os.selected(os))
    }

    /// Every entry written on some operating system.
    fn written(&self) -> impl Iterator<Item = &(String, JsonValue)> {
        self.entries.iter().chain(self.by_os.all())
    }

    /// Whether the file has entries to write on `os`.
    #[must_use]
    pub fn owns_entries_on(&self, os: HostOs) -> bool {
        self.selected(os).next().is_some()
    }

    /// Whether an entry written on `os` names the daemon.
    #[must_use]
    pub fn names_daemon(&self, os: HostOs) -> bool {
        self.selected(os)
            .any(|(_, value)| json_contains(value, "{daemon}"))
    }

    /// Whether an entry written on `os` names the bridge.
    #[must_use]
    pub fn names_bridge(&self, os: HostOs) -> bool {
        self.selected(os)
            .any(|(_, value)| json_contains(value, "{bridge}"))
    }

    /// The entries written on `vars.os`, each key and value rendered.
    ///
    /// # Errors
    ///
    /// Returns the [`MissingPath`] of the first path a value names that
    /// `vars` has none for.
    pub fn entries(&self, vars: &EntryVars<'_>) -> Result<Vec<(String, JsonValue)>, MissingPath> {
        self.selected(vars.os)
            .map(|(key, value)| Ok((fill(key, vars, false)?, render_json(value, vars, false)?)))
            .collect()
    }

    /// [`JsonFileSpec::entries`] for display: a path `vars` has none for stays
    /// as its placeholder.
    #[must_use]
    pub fn preview(&self, vars: &EntryVars<'_>) -> Vec<(String, JsonValue)> {
        self.selected(vars.os)
            .filter_map(|(key, value)| {
                Some((
                    fill(key, vars, true).ok()?,
                    render_json(value, vars, true).ok()?,
                ))
            })
            .collect()
    }

    /// Whether the file holds entries written on `os` that every instance
    /// shares: it is not one instance's own file, and an entry has no
    /// `{server}` in its key.
    #[must_use]
    pub fn shares_entries_on(&self, os: HostOs) -> bool {
        !self.is_per_instance()
            && self
                .selected(os)
                .any(|(key, _)| !key.contains(SERVER_PLACEHOLDER))
    }

    /// The keys a removal takes out on `os`: the entries of this instance
    /// alone, plus the shared ones when `shared` says they go too.
    #[must_use]
    pub fn removal_keys(
        &self,
        target: &RegistrationTarget,
        os: HostOs,
        shared: bool,
    ) -> Vec<String> {
        self.selected(os)
            .filter(|(key, _)| shared || self.is_per_instance() || key.contains(SERVER_PLACEHOLDER))
            .map(|(key, _)| key.replace(SERVER_PLACEHOLDER, target.server()))
            .collect()
    }

    /// The name [`DerivedStatus::differs_in`] gives this file's entries.
    #[must_use]
    pub fn label(&self, target: &RegistrationTarget, os: HostOs) -> String {
        self.removal_keys(target, os, true).join(", ")
    }
}

/// A validated `[[mcp_registration.json_entry]]` array: entries of JSON
/// settings files the registration owns outright -- added by registration,
/// taken out by removal, read back from the files themselves. A key starting
/// with `/` is a JSON Pointer, any other a top-level name; both may carry
/// `{server}`. String values may carry `{daemon}` (the path a hook command
/// runs the daemon by), `{bridge}` and `{server}`; a value that is exactly
/// `{env_refs}` stands for the variables a window passes to the bridge.
///
/// Entries without `{server}` are shared by every instance. One of them is
/// the `claim`: while the file holds another value there, nothing is written
/// or taken out of the shared entries.
#[derive(Debug, Clone)]
pub struct JsonEntrySpec {
    files: Vec<JsonFileSpec>,
    bridge_entry: Option<BridgeEntry>,
}

impl JsonEntrySpec {
    /// The files, in the order the profile declares them.
    #[must_use]
    pub fn files(&self) -> &[JsonFileSpec] {
        &self.files
    }

    /// The claim, when the registration has one.
    #[must_use]
    pub fn claim(&self) -> Option<&Claim> {
        self.files.iter().find_map(JsonFileSpec::claim)
    }

    /// Whether a bridge entry (see `is_bridge_entry`) is written on `os`.
    #[must_use]
    pub fn writes_bridge_entry_on(&self, os: HostOs) -> bool {
        self.files.iter().any(|file| {
            file.selected(os)
                .any(|(key, value)| is_bridge_entry(key, value))
        })
    }

    /// The file holding the bridge entries of every instance, as `target`
    /// names it.
    #[must_use]
    pub fn bridge_file(&self, target: &RegistrationTarget) -> Option<String> {
        self.files
            .iter()
            .find(|file| {
                file.written()
                    .any(|(key, value)| is_bridge_entry(key, value))
            })
            .map(|file| file.file(target))
    }

    /// Whether some file holds entries written on `os` that every instance
    /// shares.
    #[must_use]
    pub fn shares_entries_on(&self, os: HostOs) -> bool {
        self.files.iter().any(|file| file.shares_entries_on(os))
    }

    /// The object holding every instance's bridge entry, in the file holding
    /// it. `None` when the registration has no bridge entry.
    #[must_use]
    fn registrations_place(&self, target: &RegistrationTarget) -> Option<RegistrationPlace> {
        let entry = self.bridge_entry.as_ref()?;
        Some(RegistrationPlace::Json {
            file: self.bridge_file(target)?,
            items: entry.items.clone(),
        })
    }
}

/// Where a settings file keeps the registrations of every instance: the one
/// place both "this instance is registered" (what lets a rewrite put its
/// entries back) and "another instance still is" (what keeps the shared
/// entries on a removal) are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationPlace {
    /// The tables directly under `table` of the TOML file `file`.
    Toml { file: String, table: Vec<String> },
    /// The members of the object at the JSON Pointer `items` of `file`.
    Json { file: String, items: String },
}

impl RegistrationPlace {
    /// The home-relative path of the file holding the registrations.
    #[must_use]
    pub fn file(&self) -> &str {
        match self {
            Self::Toml { file, .. } | Self::Json { file, .. } => file,
        }
    }

    /// The names registered here in `content`, the text of [`Self::file`].
    /// None are registered when the table or object is not there; `None`
    /// when `content` does not parse or holds something other than a table
    /// or an object where the registrations belong.
    #[must_use]
    pub fn names_in(&self, content: &str) -> Option<Vec<String>> {
        match self {
            Self::Toml { table, .. } => crate::toml_set::table_keys(content, table).ok(),
            Self::Json { items, .. } => {
                let document = parse_json_document(content)?;
                match document.pointer(items) {
                    None => Some(Vec::new()),
                    Some(members) => Some(members.as_object()?.keys().cloned().collect()),
                }
            }
        }
    }

    /// Whether `name` is registered here in `content`.
    #[must_use]
    pub fn registers(&self, content: &str, name: &str) -> bool {
        self.names_in(content)
            .is_some_and(|names| names.iter().any(|registered| registered == name))
    }

    /// The names registered here in `content` that are the bridge of an
    /// instance other than the one named `keep`, sorted and without repeats
    /// ([`RegistrationTarget::is_other_bridge_server`]). `None` as
    /// [`Self::names_in`].
    #[must_use]
    pub fn other_instances_in(&self, content: &str, keep: &str) -> Option<Vec<String>> {
        Some(sorted_other_bridges(self.names_in(content)?, keep))
    }
}

/// The key every instance's bridge entry has: the instance's name as the last
/// token of the pointer.
fn is_bridge_key(key: &str) -> bool {
    key == SERVER_PLACEHOLDER || key.ends_with(&format!("/{SERVER_PLACEHOLDER}"))
}

/// Whether `key`'s entry is the one that registers the bridge: it is named
/// for the instance and holds `{bridge}` as a string of its own.
fn is_bridge_entry(key: &str, value: &JsonValue) -> bool {
    is_bridge_key(key) && bridge_pointer(value).is_some()
}

/// The JSON Pointer to the string that is exactly `{bridge}` inside `value`.
fn bridge_pointer(value: &JsonValue) -> Option<String> {
    match value {
        JsonValue::String(text) => (text == "{bridge}").then(String::new),
        JsonValue::Array(items) => items
            .iter()
            .enumerate()
            .find_map(|(index, item)| Some(format!("/{index}{}", bridge_pointer(item)?))),
        JsonValue::Object(map) => map.iter().find_map(|(key, item)| {
            let token = key.replace('~', "~0").replace('/', "~1");
            Some(format!("/{token}{}", bridge_pointer(item)?))
        }),
        _ => None,
    }
}

/// `key` as a JSON Pointer: a key starting with `/` already is one, any other
/// names a top-level entry.
fn as_pointer(key: &str) -> String {
    if key.starts_with('/') {
        key.to_string()
    } else {
        format!("/{}", key.replace('~', "~0").replace('/', "~1"))
    }
}

/// Whether a string `value` holds contains `needle`.
fn json_contains(value: &JsonValue, needle: &str) -> bool {
    match value {
        JsonValue::String(text) => text.contains(needle),
        JsonValue::Array(items) => items.iter().any(|item| json_contains(item, needle)),
        JsonValue::Object(map) => map.values().any(|item| json_contains(item, needle)),
        _ => false,
    }
}

/// The bridge's environment in a registered entry, which every session of the
/// CLI reads, inside a window or not: the window's own variables, each a
/// reference that falls back to empty, so a session outside a window still
/// starts its MCP servers (an unset plain reference disables them all). The
/// instance is a reference too: a value would name this instance inside
/// another instance's window, where the bridge reads it as the window's.
fn env_refs() -> JsonValue {
    let names = [
        yagura_protocol::WINDOW_ID_ENV,
        yagura_protocol::STATUS_TOKEN_ENV,
        yagura_protocol::WINDOW_SERVER_ENV,
        yagura_protocol::INSTANCE_ENV,
    ];
    JsonValue::Object(
        names
            .into_iter()
            .map(|name| {
                (
                    name.to_string(),
                    JsonValue::String(format!("${{{name}:-}}")),
                )
            })
            .collect(),
    )
}

/// `text` with `{server}`, `{daemon}` and `{bridge}` replaced in one pass, so
/// a substituted path that spells a placeholder is never rewritten. A path
/// `vars` has none for is an error, or stays as its placeholder when `lossy`.
fn fill(text: &str, vars: &EntryVars<'_>, lossy: bool) -> Result<String, MissingPath> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let (before, after) = rest.split_at(open);
        out.push_str(before);
        let hit = [
            (SERVER_PLACEHOLDER, Some(vars.target.server()), None),
            ("{daemon}", vars.daemon, Some(MissingPath::Daemon)),
            ("{bridge}", vars.bridge, Some(MissingPath::Bridge)),
        ]
        .into_iter()
        .find(|(placeholder, _, _)| after.starts_with(placeholder));
        let Some((placeholder, value, missing)) = hit else {
            out.push('{');
            rest = after.strip_prefix('{').unwrap_or_default();
            continue;
        };
        match (value, missing) {
            (Some(value), _) => out.push_str(value),
            (None, Some(missing)) if !lossy => return Err(missing),
            (None, _) => out.push_str(placeholder),
        }
        rest = after.strip_prefix(placeholder).unwrap_or_default();
    }
    out.push_str(rest);
    Ok(out)
}

/// `value` with every placeholder in its strings replaced ([`fill`]), and a
/// string that is exactly `{env_refs}` replaced by the object it stands for.
fn render_json(
    value: &JsonValue,
    vars: &EntryVars<'_>,
    lossy: bool,
) -> Result<JsonValue, MissingPath> {
    Ok(match value {
        JsonValue::String(text) if text == ENV_REFS_PLACEHOLDER => env_refs(),
        JsonValue::String(text) => JsonValue::String(fill(text, vars, lossy)?),
        JsonValue::Array(items) => JsonValue::Array(
            items
                .iter()
                .map(|item| render_json(item, vars, lossy))
                .collect::<Result<_, _>>()?,
        ),
        JsonValue::Object(map) => JsonValue::Object(
            map.iter()
                .map(|(key, item)| Ok((key.clone(), render_json(item, vars, lossy)?)))
                .collect::<Result<_, MissingPath>>()?,
        ),
        other => other.clone(),
    })
}

/// A validated `[mcp_registration.list]` table: how to read every server the
/// CLI has registered, and how to turn one of them off for a single launch.
#[derive(Debug, Clone)]
pub struct ListSpec {
    args: Vec<String>,
    servers: NamedItems,
    command: String,
    disable: Vec<String>,
}

/// Where a JSON document keeps its registered servers, and how each is named.
/// Shared by `list` and a `json` `status` so both pick a server the same way.
#[derive(Debug, Clone)]
struct NamedItems {
    /// JSON Pointer to the array (or table) of servers.
    items: String,
    name: ItemName,
}

/// Where a listed server's name is read from.
#[derive(Debug, Clone)]
enum ItemName {
    /// `items` is an array; the name is at this JSON Pointer inside each
    /// element.
    Pointer(String),
    /// `items` is a table; each member is one server, named by its key.
    Key,
}

impl NamedItems {
    /// Every server in `document` with its name, in document order. `None`
    /// when `items` is missing or not an array (a table, for [`ItemName::Key`]).
    fn named<'a>(&self, document: &'a JsonValue) -> Option<Vec<(&'a str, &'a JsonValue)>> {
        let items = document.pointer(&self.items)?;
        Some(match &self.name {
            ItemName::Pointer(pointer) => items
                .as_array()?
                .iter()
                .filter_map(|item| Some((item.pointer(pointer)?.as_str()?, item)))
                .collect(),
            ItemName::Key => items
                .as_object()?
                .iter()
                .map(|(name, item)| (name.as_str(), item))
                .collect(),
        })
    }
}

impl ListSpec {
    /// The arguments (after the CLI's own launch argv) that list the
    /// registrations.
    #[must_use]
    pub fn args(&self) -> &[String] {
        &self.args
    }

    /// The names, in the order the listing holds them, of the registered
    /// servers that are yagura's bridge for some instance other than the one
    /// named `keep`: the name is one [`yagura_os::is_bridge_server`]
    /// accepts and the registered command's file name is the bridge
    /// `bridge_file_name` names in the form of either side of WSL
    /// ([`yagura_os::is_executable_on_either_side`]), since a Windows and a
    /// WSL install register into the same CLI configuration. A server of the
    /// user's own, or a bridge-named one that runs something else, is never in
    /// the result.
    ///
    /// `None` when `stdout` is not the declared shape: not UTF-8, not JSON,
    /// or `items` does not point at an array (at a table, when the names are
    /// its keys).
    #[must_use]
    pub fn other_bridges(
        &self,
        stdout: &[u8],
        bridge_file_name: &str,
        keep: &str,
    ) -> Option<Vec<String>> {
        let document = parse_json_document(std::str::from_utf8(stdout).ok()?)?;
        let named = self.servers.named(&document)?;
        Some(other_bridge_names(
            named.into_iter(),
            &self.command,
            bridge_file_name,
            keep,
        ))
    }

    /// The launch arguments that turn `servers` off, in order.
    #[must_use]
    pub fn render_disable(&self, servers: &[String]) -> Vec<String> {
        servers
            .iter()
            .flat_map(|server| substitute_all(&self.disable, "{server}", server))
            .collect()
    }
}

/// The names, in order, of the servers in `named` that are yagura's bridge
/// for some instance other than `keep`: the name is one
/// [`yagura_os::is_bridge_server`] accepts and the command found at
/// the JSON Pointer `command` inside the server ends in the bridge
/// `bridge_file_name` names, with or without `.exe`. A server of the user's
/// own, or a bridge-named one that runs something else, is never in the
/// result.
fn other_bridge_names<'a>(
    named: impl Iterator<Item = (&'a str, &'a JsonValue)>,
    command: &str,
    bridge_file_name: &str,
    keep: &str,
) -> Vec<String> {
    let bridge = yagura_os::executable_stem(bridge_file_name);
    named
        .filter_map(|(name, item)| {
            let registered = item.pointer(command)?.as_str()?;
            let file_name = registered.rsplit(['/', '\\']).next().unwrap_or(registered);
            (RegistrationTarget::is_other_bridge_server(name, keep)
                && yagura_os::is_executable_on_either_side(file_name, bridge))
            .then(|| name.to_string())
        })
        .collect()
}

/// The registration names of every instance in `instances` and of the
/// default one (whether or not its directory exists) other than `keep`,
/// sorted and without repeats. Decided by name alone, by
/// [`RegistrationTarget::is_other_bridge_server`]; what a name is registered
/// to run is never read.
#[must_use]
pub fn other_instance_bridges(
    instances: &[yagura_os::InstanceNamespace],
    keep: &str,
) -> Vec<String> {
    sorted_other_bridges(
        std::iter::once(RegistrationTarget::for_instance(None))
            .chain(
                instances
                    .iter()
                    .map(|namespace| RegistrationTarget::for_instance(namespace.id())),
            )
            .map(|target| target.server),
        keep,
    )
}

/// The names in `names` that are the bridge of an instance other than the one
/// named `keep` ([`RegistrationTarget::is_other_bridge_server`]), sorted and
/// without repeats.
fn sorted_other_bridges(names: impl IntoIterator<Item = String>, keep: &str) -> Vec<String> {
    let mut others: Vec<String> = names
        .into_iter()
        .filter(|name| RegistrationTarget::is_other_bridge_server(name, keep))
        .collect();
    others.sort();
    others.dedup();
    others
}

/// A validated `[mcp_registration.deny]` table: how the CLI spells one server
/// it must not start, so a launch can turn the other instances' bridges off
/// by name.
#[derive(Debug, Clone)]
pub struct DenySpec {
    form: DenyForm,
}

/// Where a deny table names each server.
#[derive(Debug, Clone)]
enum DenyForm {
    /// One JSON value naming its server by `{server}`, for the launch's
    /// `[hooks]` settings (`{denied_bridges}`), and the launch arguments that
    /// carry the same array in settings of their own (`without_hooks`) for a
    /// launch those hooks are not in.
    Item {
        item: String,
        without_hooks: Option<Vec<String>>,
    },
    /// Launch arguments naming their server by `{server}`, drawn once per
    /// server.
    Args(Vec<String>),
}

impl DenySpec {
    /// `servers` as a JSON array, each drawn by the profile's `item`. An
    /// `args` table spells nothing in settings, so it draws `[]`.
    #[must_use]
    pub fn render(&self, servers: &[String]) -> String {
        let DenyForm::Item { item, .. } = &self.form else {
            return "[]".to_string();
        };
        let items: Vec<String> = servers
            .iter()
            .map(|server| item.replace(SERVER_PLACEHOLDER, server))
            .collect();
        format!("[{}]", items.join(","))
    }

    /// The launch arguments that turn `servers` off, in order, each drawn by
    /// the profile's `args`. Empty for an `item` table.
    #[must_use]
    pub fn render_args(&self, servers: &[String]) -> Vec<String> {
        let DenyForm::Args(args) = &self.form else {
            return Vec::new();
        };
        servers
            .iter()
            .flat_map(|server| substitute_all(args, SERVER_PLACEHOLDER, server))
            .collect()
    }

    /// Whether the table names each server in the launch's settings
    /// (`item`) rather than in its arguments (`args`).
    #[must_use]
    pub fn draws_settings(&self) -> bool {
        matches!(self.form, DenyForm::Item { .. })
    }

    /// The `without_hooks` launch arguments with `servers` drawn into their
    /// `{denied_bridges}` by [`Self::render`]. Empty without that key.
    #[must_use]
    pub fn render_without_hooks(&self, servers: &[String]) -> Vec<String> {
        let DenyForm::Item {
            without_hooks: Some(args),
            ..
        } = &self.form
        else {
            return Vec::new();
        };
        substitute_all(
            args,
            profile::DENIED_BRIDGES_PLACEHOLDER,
            &self.render(servers),
        )
    }

    /// Whether the table carries its names in settings of their own for a
    /// launch whose `[hooks]` do not (`without_hooks`).
    #[must_use]
    pub fn carries_without_hooks(&self) -> bool {
        matches!(
            self.form,
            DenyForm::Item {
                without_hooks: Some(_),
                ..
            }
        )
    }
}

/// Which layer turns the other instances' bridges off at a launch. The
/// launch's spawn argv carries them as one group of arguments, kept whole or
/// left out whole by what its start takes: a deny table's are left out, a
/// listing's refuse the launch (`window::launch_argv`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisableLayer {
    /// `[mcp_registration.deny]` `args`: names from the host's instances,
    /// which grow with every data directory left behind.
    DenyArgs,
    /// `[mcp_registration.deny]` `without_hooks`: the same names in settings
    /// of their own, for a launch whose `[hooks]` did not carry them.
    DenySettings,
    /// `[mcp_registration.list]` `disable`: names from the CLI's own
    /// registrations.
    List,
}

/// Whether every string `value` holds is free of placeholders outside
/// `allowed`.
fn json_placeholders_allowed(value: &JsonValue, allowed: &[&str]) -> bool {
    match value {
        JsonValue::String(text) => !profile::contains_placeholder_outside(text, allowed),
        JsonValue::Array(items) => items
            .iter()
            .all(|item| json_placeholders_allowed(item, allowed)),
        JsonValue::Object(map) => map.iter().all(|(key, item)| {
            !profile::contains_placeholder_outside(key, &[])
                && json_placeholders_allowed(item, allowed)
        }),
        _ => true,
    }
}

/// A validated `[mcp_registration]` table: how to register, unregister and
/// read back the daemon's own MCP bridge with one CLI.
#[derive(Debug, Clone)]
pub struct McpRegistrationSpec {
    group: Option<String>,
    notice: Option<String>,
    commands: Option<RegistrationCommands>,
    host_paths: Option<HostPaths>,
    /// The row's own `files` table, or else its profile's `[host_paths]`
    /// file tools: the one way this row reads and writes the CLI's files.
    files: Option<FileTools>,
    status: StatusSpec,
    toml_set: Option<TomlSetSpec>,
    json_entry: Option<JsonEntrySpec>,
    list: Option<ListSpec>,
    deny: Option<DenySpec>,
    /// The argv the registration has the CLI run as its server, as
    /// templates ([`server_argv_template`]).
    server_argv: Vec<String>,
    /// Whether the bridge's arguments name the registration to it
    /// ([`names_server_to_bridge`]).
    names_server: bool,
}

/// The CLI's own commands for registering and unregistering a server. A
/// registration without them is made entirely by editing settings files.
#[derive(Debug, Clone)]
struct RegistrationCommands {
    add: Vec<String>,
    remove: Vec<String>,
}

impl McpRegistrationSpec {
    /// The heading this row is shown under in the GUI (`None` for the host
    /// environment's own group).
    #[must_use]
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// The one line the profile asks to be shown with this row.
    #[must_use]
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The `toml_set` table, when this row edits a settings file after
    /// registering.
    #[must_use]
    pub fn toml_set(&self) -> Option<&TomlSetSpec> {
        self.toml_set.as_ref()
    }

    /// The `json_entry` table, when this row owns entries of a JSON settings
    /// file.
    #[must_use]
    pub fn json_entry(&self) -> Option<&JsonEntrySpec> {
        self.json_entry.as_ref()
    }

    /// The `list` table, when this row can name the CLI's registered servers
    /// and turn one off for a launch.
    #[must_use]
    pub fn list(&self) -> Option<&ListSpec> {
        self.list.as_ref()
    }

    /// The `deny` table, when this row says how the CLI turns one server off
    /// by name, in its settings or its launch arguments.
    #[must_use]
    pub fn deny(&self) -> Option<&DenySpec> {
        self.deny.as_ref()
    }

    /// Whether this row owns settings-file entries of its own on `os` (a
    /// `toml_set` with `entries`, or a `json_entry` with entries written
    /// there): what a launch of the profile depends on for its CLI to run
    /// yagura's hooks.
    #[must_use]
    pub fn owns_entries(&self, os: HostOs) -> bool {
        self.toml_set.as_ref().is_some_and(TomlSetSpec::has_entries)
            || self.owns_json_entries_on(os)
    }

    /// The places this row keeps the registrations of every instance, derived
    /// from the entries it shares on `os`: none when it shares none. `None`
    /// when it shares entries but some edit does not say where the
    /// registrations are, so nothing tells whether another instance still
    /// uses them.
    #[must_use]
    pub fn registration_places(
        &self,
        target: &RegistrationTarget,
        os: HostOs,
    ) -> Option<Vec<RegistrationPlace>> {
        let mut places = Vec::new();
        if let Some(toml_set) = self
            .toml_set
            .as_ref()
            .filter(|set| set.shares_entries_on(os))
        {
            places.push(RegistrationPlace::Toml {
                file: toml_set.file().to_string(),
                table: toml_set.registrations_table()?,
            });
        }
        if let Some(json_entry) = self
            .json_entry
            .as_ref()
            .filter(|entry| entry.shares_entries_on(os))
        {
            places.push(json_entry.registrations_place(target)?);
        }
        Some(places)
    }

    /// Whether the `json_entry` writes an entry on `os`.
    #[must_use]
    pub fn owns_json_entries_on(&self, os: HostOs) -> bool {
        self.json_entry
            .as_ref()
            .is_some_and(|entry| entry.files.iter().any(|file| file.owns_entries_on(os)))
    }

    /// Whether registering on `os` does anything: the CLI has commands for
    /// it, or the row writes settings-file entries there. A row that does
    /// nothing on `os` is no row there.
    #[must_use]
    pub fn registers_on(&self, os: HostOs) -> bool {
        self.commands.is_some() || self.owns_entries(os)
    }

    /// Whether a registration made on `os` can hand a window's CLI the
    /// bridge: the same fact [`Self::check_names_server`] gates a
    /// registration on, and, for a settings-file registration, that a bridge
    /// entry is written on `os`.
    #[must_use]
    pub fn bridges_on(&self, os: HostOs) -> bool {
        self.names_server
            && (self.commands.is_some()
                || self
                    .json_entry
                    .as_ref()
                    .is_some_and(|entry| entry.writes_bridge_entry_on(os)))
    }

    /// Whether this row's profile converts daemon-side paths through its
    /// `[host_paths]` tool ([`McpRegistrationSpec::render_probe`]) rather
    /// than using them directly.
    #[must_use]
    pub fn converts_paths(&self) -> bool {
        self.host_paths.is_some()
    }

    /// Whether the CLI has commands that register and unregister a server;
    /// without them a registration only edits settings files.
    #[must_use]
    pub fn has_commands(&self) -> bool {
        self.commands.is_some()
    }

    /// Checks that the table tells its bridge which instance's registration
    /// it is: `--for-instance {server}` after the
    /// bridge in `add`, or among the bridge entry's arguments when the
    /// registration is written to a settings file. Every instance's
    /// registration needs it, the default one too: without it the bridge
    /// takes a named window's instance for its own and serves there.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::InstanceNotCarried`] when it does not.
    pub fn check_names_server(&self) -> Result<(), RenderError> {
        if self.names_server {
            Ok(())
        } else {
            Err(RenderError::InstanceNotCarried)
        }
    }

    /// Renders the command that registers `target` with `bridge`; empty when
    /// the table has no commands.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::InstanceNotCarried`] when the table does not
    /// tell the bridge its server ([`Self::check_names_server`]).
    pub fn render_add(
        &self,
        target: &RegistrationTarget,
        bridge: &str,
    ) -> Result<Vec<String>, RenderError> {
        if self.commands.is_none() {
            return Ok(Vec::new());
        }
        self.check_names_server()?;
        Ok(self.render_add_lossy(target, bridge))
    }

    /// The argv the registration of `target` with `bridge` has the CLI run as
    /// its server, rendered the way [`Self::render_add`] renders it; empty
    /// when the table names none.
    fn render_server_argv(&self, target: &RegistrationTarget, bridge: &str) -> Vec<ServerArg> {
        let mut argv = Vec::with_capacity(self.server_argv.len());
        for element in &self.server_argv {
            argv.push(ServerArg {
                text: render_element(element, target, bridge),
                bridge: element == "{bridge}",
            });
        }
        argv
    }

    /// Renders the command that unregisters `target`; empty when the table has
    /// no commands.
    #[must_use]
    pub fn render_remove(&self, target: &RegistrationTarget) -> Vec<String> {
        self.commands.as_ref().map_or_else(Vec::new, |commands| {
            substitute_all(&commands.remove, "{server}", target.server())
        })
    }

    /// Renders how `target`'s status should be read: either a command to
    /// run or a settings file to read.
    #[must_use]
    pub fn render_status(&self, target: &RegistrationTarget) -> StatusPlan {
        match &self.status.source {
            StatusSource::Command(args) => {
                StatusPlan::Run(substitute_all(args, "{server}", target.server()))
            }
            StatusSource::File(file) => StatusPlan::ReadFile { file: file.clone() },
        }
    }

    /// Renders the command that turns the daemon-side `path` into this
    /// environment's own path to it (the profile's `[host_paths]`), `None`
    /// when the profile has no such tool (it uses `path` directly).
    #[must_use]
    pub fn render_probe(&self, path: &str) -> Option<Vec<String>> {
        self.host_paths
            .as_ref()
            .map(|host_paths| host_paths.render(path))
    }

    /// The tools this row reads and replaces settings files with, `None`
    /// when it reads them directly on the host.
    #[must_use]
    pub fn file_tools(&self) -> Option<&FileTools> {
        self.files.as_ref()
    }

    /// Renders the command that reads `file`'s content, `None` when the row
    /// reads settings files directly rather than through a tool.
    #[must_use]
    pub fn render_file_read(&self, file: &str) -> Option<Vec<String>> {
        self.files.as_ref().map(|files| files.render_read(file))
    }

    /// Renders the command that replaces `file`'s content (the new content
    /// is passed on its standard input), `None` when the row has no such
    /// tool.
    #[must_use]
    pub fn render_file_replace(&self, file: &str) -> Option<Vec<String>> {
        self.files
            .as_ref()
            .and_then(|files| files.render_replace(file))
    }

    /// Renders the command that deletes `file` (its standard input is
    /// ignored), `None` when the row's replace tool cannot be asked to delete.
    #[must_use]
    pub fn render_file_delete(&self, file: &str) -> Option<Vec<String>> {
        self.files
            .as_ref()
            .and_then(|files| files.render_delete(file))
    }

    /// The exit code the row's read tool uses for "the file is not there",
    /// when it declares one.
    #[must_use]
    pub fn files_absent_exit(&self) -> Option<i32> {
        self.files.as_ref().and_then(FileTools::absent_exit)
    }

    /// Like [`McpRegistrationSpec::render_add`], but never fails: a table
    /// that does not tell its bridge the server is rendered as it stands, for
    /// previewing a row a caller has already decided not to run. Running the
    /// row still goes through `render_add` and is refused there.
    #[must_use]
    pub fn render_add_lossy(&self, target: &RegistrationTarget, bridge: &str) -> Vec<String> {
        self.commands.as_ref().map_or_else(Vec::new, |commands| {
            commands
                .add
                .iter()
                .map(|element| render_element(element, target, bridge))
                .collect()
        })
    }
}

/// Replaces every occurrence of `placeholder` in each of `args` with
/// `value`, leaving every other character untouched.
fn substitute_all(args: &[String], placeholder: &str, value: &str) -> Vec<String> {
    args.iter()
        .map(|arg| arg.replace(placeholder, value))
        .collect()
}

/// How [`McpRegistrationSpec::render_status`] says a status should be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusPlan {
    /// Run this command and read its output.
    Run(Vec<String>),
    /// Read this settings file's content (home-relative path).
    ReadFile {
        /// The file's path, home-relative.
        file: String,
    },
}

/// What reading a status came back with, independent of how it was read (a
/// command's exit, or a settings file's content).
#[derive(Debug, Clone)]
pub enum StatusObservation {
    /// The CLI itself could not be found, or the row's probe tool failed.
    NotInstalled,
    /// The settings file this row reads directly does not exist.
    FileMissing,
    /// A command ran to completion (or was killed after producing this much
    /// output).
    Exited {
        /// The exit code, `None` when the process ended without reporting
        /// one.
        code: Option<i32>,
        /// Standard output, or a settings file's content read through a
        /// tool.
        stdout: Vec<u8>,
        /// Standard error.
        stderr: Vec<u8>,
    },
    /// The command ran past its time limit and was stopped.
    TimedOut,
    /// The command wrote more output than accepted.
    OutputTooLarge,
}

/// The five states a registration row can be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationState {
    /// The CLI's own record names exactly this bridge, with every required
    /// value in place.
    Registered,
    /// The CLI's own record exists, but names a different bridge or has a
    /// required value this daemon did not set.
    Differs,
    /// The CLI's own record has no such registration.
    NotRegistered,
    /// The CLI itself is not present.
    NotInstalled,
    /// The status could not be read (an unreadable format, a timeout, an
    /// output over the limit, or an unrecognized failure).
    Unknown,
}

/// What [`derive_status`] found: the state, which parts (if any) differ from
/// what this daemon would register, and why an [`RegistrationState::Unknown`]
/// state could not be read further -- a fixed phrase naming no path and
/// quoting no output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedStatus {
    /// The state.
    pub state: RegistrationState,
    /// The names of the parts that differ (`"command"`, [`DIFFERS_IN_ARGS`],
    /// a `require` key with its trailing `:` stripped, or a
    /// `toml_set.confirm` key), empty unless `state` is
    /// [`RegistrationState::Differs`].
    pub differs_in: Vec<String>,
    /// Why the state is [`RegistrationState::Unknown`], `None` otherwise.
    pub reason: Option<String>,
}

/// The [`DerivedStatus::differs_in`] name of the server's registered
/// executable: present when the registration names another bridge.
pub const DIFFERS_IN_COMMAND: &str = "command";

/// The [`DerivedStatus::differs_in`] name of the server's registered
/// arguments.
pub const DIFFERS_IN_ARGS: &str = "args";

const REASON_UNREADABLE_OUTPUT: &str = "the output could not be read as the profile's declared \
                                         format";
const REASON_COMMAND_UNREADABLE: &str =
    "the registered executable could not be read from the output";

fn not_installed() -> DerivedStatus {
    DerivedStatus {
        state: RegistrationState::NotInstalled,
        differs_in: Vec::new(),
        reason: Some("the executable was not found".to_string()),
    }
}

fn not_registered() -> DerivedStatus {
    DerivedStatus {
        state: RegistrationState::NotRegistered,
        differs_in: Vec::new(),
        reason: None,
    }
}

fn unknown(reason: &str) -> DerivedStatus {
    DerivedStatus {
        state: RegistrationState::Unknown,
        differs_in: Vec::new(),
        reason: Some(reason.to_string()),
    }
}

/// The state a row settles into when its [`McpRegistrationSpec::render_probe`]
/// command succeeded but its output failed [`validate_probe_output`]:
/// readable, but not a path this daemon can compare a registration against.
#[must_use]
pub fn probe_output_unusable() -> DerivedStatus {
    unknown("the environment probe returned an unusable path")
}

/// Derives a row's [`RegistrationState`] from `observed`, comparing what the
/// CLI itself reports against `expected_bridge` (the bridge this daemon
/// would register) for `target`.
///
/// `platform` decides how the registered command path is compared to
/// `expected_bridge` when the row's profile has no `[host_paths]` (Windows
/// compares case-insensitively and normalizes `/` to `\`; every other host
/// compares exactly). A row whose profile converts paths always compares
/// exactly, on every host: the conversion already rendered the path the way
/// that environment itself sees it.
#[must_use]
pub fn derive_status(
    spec: &McpRegistrationSpec,
    observed: &StatusObservation,
    target: &RegistrationTarget,
    expected_bridge: &str,
    platform: Platform,
) -> DerivedStatus {
    match observed {
        StatusObservation::NotInstalled => not_installed(),
        StatusObservation::FileMissing => not_registered(),
        StatusObservation::TimedOut => unknown("the command did not finish within its time limit"),
        StatusObservation::OutputTooLarge => {
            unknown("the command's output was larger than accepted")
        }
        StatusObservation::Exited {
            code,
            stdout,
            stderr,
        } => derive_from_exit(
            spec,
            *code,
            stdout,
            stderr,
            target,
            expected_bridge,
            platform,
        ),
    }
}

fn derive_from_exit(
    spec: &McpRegistrationSpec,
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    target: &RegistrationTarget,
    expected_bridge: &str,
    platform: Platform,
) -> DerivedStatus {
    if code == Some(COMMAND_NOT_FOUND_STATUS) {
        return not_installed();
    }
    match &spec.status.source {
        StatusSource::File(_) => {
            derive_file_status(spec, code, stdout, target, expected_bridge, platform)
        }
        StatusSource::Command(_) => derive_command_status(
            spec,
            code,
            stdout,
            stderr,
            target,
            expected_bridge,
            platform,
        ),
    }
}

fn derive_command_status(
    spec: &McpRegistrationSpec,
    code: Option<i32>,
    stdout: &[u8],
    stderr: &[u8],
    target: &RegistrationTarget,
    expected_bridge: &str,
    platform: Platform,
) -> DerivedStatus {
    if let Some(absent) = &spec.status.absent {
        let stdout_text = String::from_utf8_lossy(stdout);
        let stderr_text = String::from_utf8_lossy(stderr);
        if stdout_text.contains(absent.as_str()) || stderr_text.contains(absent.as_str()) {
            return not_registered();
        }
    }
    if code != Some(0) {
        return unknown(
            "the command exited in a way this profile does not recognize as registered or not",
        );
    }
    derive_from_output(spec, stdout, target, expected_bridge, platform, false)
}

fn derive_file_status(
    spec: &McpRegistrationSpec,
    code: Option<i32>,
    stdout: &[u8],
    target: &RegistrationTarget,
    expected_bridge: &str,
    platform: Platform,
) -> DerivedStatus {
    let absent_exit = spec.files_absent_exit();
    if absent_exit.is_some() && code == absent_exit {
        return not_registered();
    }
    if code != Some(0) {
        return unknown("the settings file could not be read");
    }
    derive_from_output(spec, stdout, target, expected_bridge, platform, true)
}

/// Reads the registered executable (and, for `json`, `toml_set.confirm`)
/// from `stdout`, common to a command's standard output and a settings
/// file's content. `is_file_source` decides whether "the value is simply not
/// there" means [`RegistrationState::NotRegistered`] (a settings file) or [`RegistrationState::Unknown`] (a command,
/// whose own `absent` phrase is how "not registered" is normally spelled).
fn derive_from_output(
    spec: &McpRegistrationSpec,
    stdout: &[u8],
    target: &RegistrationTarget,
    expected_bridge: &str,
    platform: Platform,
    is_file_source: bool,
) -> DerivedStatus {
    let status = &spec.status;
    let has_probe = spec.converts_paths();
    let Ok(text) = std::str::from_utf8(stdout) else {
        return unknown(REASON_UNREADABLE_OUTPUT);
    };

    // A settings file a CLI leaves empty (or whitespace-only) is how that CLI
    // itself spells "no registration", not an unreadable format. A command's
    // own output being blank carries no such meaning, so this applies only to
    // file sources.
    if is_file_source && text.trim().is_empty() {
        return not_registered();
    }

    let mut differs_in = Vec::new();
    let document = match status.format {
        StatusFormat::Json => {
            let Some(document) = parse_json_document(text) else {
                return unknown(REASON_UNREADABLE_OUTPUT);
            };
            let document = match &status.servers {
                None => document,
                Some(servers) => match servers.named(&document) {
                    None if is_file_source && document.pointer(&servers.items).is_none() => {
                        return not_registered();
                    }
                    None => return unknown(REASON_COMMAND_UNREADABLE),
                    Some(named) => {
                        match named.into_iter().find(|(name, _)| *name == target.server()) {
                            Some((_, item)) => item.clone(),
                            None => return not_registered(),
                        }
                    }
                },
            };
            let pointer = status.command.replace("{server}", target.server());
            let actual = match document.pointer(&pointer) {
                None if is_file_source => return not_registered(),
                None => return unknown(REASON_COMMAND_UNREADABLE),
                Some(value) => match value.as_str() {
                    Some(actual) => actual,
                    None => return unknown(REASON_COMMAND_UNREADABLE),
                },
            };
            let argv = spec.render_server_argv(target, expected_bridge);
            let command_same = match argv.first() {
                Some(first) => first.matches(actual, has_probe, platform),
                None => command_matches(expected_bridge, actual, has_probe, platform),
            };
            if !command_same {
                differs_in.push(DIFFERS_IN_COMMAND.to_string());
            }
            if let Some(args_pointer) = &status.args_pointer {
                // A CLI may leave out an empty argument list.
                let registered: Vec<String> = document
                    .pointer(&args_pointer.replace("{server}", target.server()))
                    .and_then(JsonValue::as_array)
                    .map(|args| args.iter().map(json_text).collect())
                    .unwrap_or_default();
                let expected = argv.get(1..).unwrap_or_default();
                let same = registered.len() == expected.len()
                    && expected
                        .iter()
                        .zip(&registered)
                        .all(|(want, got)| want.matches(got, has_probe, platform));
                if !same {
                    differs_in.push(DIFFERS_IN_ARGS.to_string());
                }
            }
            Some(document)
        }
        StatusFormat::Lines => {
            let lines: Vec<&str> = output_lines(text).collect();
            let actual = match find_labeled_value(&lines, &status.command) {
                Some(actual) => actual,
                None if is_file_source => return not_registered(),
                None => return unknown(REASON_COMMAND_UNREADABLE),
            };
            if !command_matches(expected_bridge, actual, has_probe, platform) {
                differs_in.push(DIFFERS_IN_COMMAND.to_string());
            }
            if let Some(args_line) = &status.args_line {
                let argv = spec.render_server_argv(target, expected_bridge);
                let expected = argv
                    .get(1..)
                    .unwrap_or_default()
                    .iter()
                    .map(|arg| arg.text.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if find_labeled_value(&lines, args_line).unwrap_or_default() != expected {
                    differs_in.push(DIFFERS_IN_ARGS.to_string());
                }
            }
            for (label, expected) in &status.require {
                let satisfied = find_labeled_value(&lines, label)
                    .is_some_and(|value| value.starts_with(expected.as_str()));
                if !satisfied {
                    differs_in.push(strip_label(label));
                }
            }
            None
        }
    };

    if status.format == StatusFormat::Json
        && let Some(document) = &document
        && let Some(toml_set) = spec.toml_set()
    {
        for (key, pointer) in toml_set.confirm() {
            let pointer = pointer.replace("{server}", target.server());
            let matches = match (toml_set.values().get(key), document.pointer(&pointer)) {
                (Some(expected), Some(actual)) => json_value_matches(expected, actual),
                _ => false,
            };
            if !matches {
                differs_in.push(key.clone());
            }
        }
    }

    let state = if differs_in.is_empty() {
        RegistrationState::Registered
    } else {
        RegistrationState::Differs
    };
    DerivedStatus {
        state,
        differs_in,
        reason: None,
    }
}

/// Finds the first line (trimmed) starting with `label`, returning the rest
/// of it, trimmed. Every line is trimmed before comparison, so indentation
/// never keeps a label from matching.
fn find_labeled_value<'a>(lines: &[&'a str], label: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.trim().strip_prefix(label).map(str::trim))
}

/// A `require` key (for example `"Scope:"`) as it appears in
/// [`DerivedStatus::differs_in`]: its trailing `:` and surrounding
/// whitespace dropped.
fn strip_label(label: &str) -> String {
    label.trim_end_matches(':').trim().to_string()
}

/// Whether `actual` (read from the CLI's own status output) names the same
/// executable as `expected_bridge` (what this daemon would register).
fn command_matches(expected: &str, actual: &str, has_probe: bool, platform: Platform) -> bool {
    if has_probe {
        // A probe already rendered `expected_bridge` the way this
        // environment itself sees it, so no further normalization applies,
        // regardless of the host operating system.
        return expected == actual;
    }
    match platform {
        Platform::Windows => normalize_windows_path(expected) == normalize_windows_path(actual),
        Platform::Unix => expected == actual,
    }
}

/// Normalizes a Windows path for comparison: `/` folded to `\`, lower-cased.
fn normalize_windows_path(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

/// Compares a `toml_set.values` entry against the JSON value a status read
/// back, treating any TOML integer and float as equal to the JSON number
/// with the same numeric value (a CLI may round-trip an integer setting as
/// a float). Strings and booleans compare only within their own JSON type.
/// A TOML array matches a JSON array of the same length whose elements match
/// in order. A TOML table or datetime never matches.
#[must_use]
pub fn json_value_matches(expected: &toml::Value, actual: &JsonValue) -> bool {
    match expected {
        toml::Value::Integer(n) => actual.as_f64().is_some_and(|actual| actual == *n as f64),
        toml::Value::Float(n) => actual.as_f64().is_some_and(|actual| actual == *n),
        toml::Value::String(s) => actual.as_str().is_some_and(|actual| actual == s),
        toml::Value::Boolean(b) => actual.as_bool().is_some_and(|actual| actual == *b),
        toml::Value::Array(expected) => actual.as_array().is_some_and(|actual| {
            expected.len() == actual.len()
                && expected
                    .iter()
                    .zip(actual)
                    .all(|(expected, actual)| json_value_matches(expected, actual))
        }),
        toml::Value::Datetime(_) | toml::Value::Table(_) => false,
    }
}

/// The most bytes [`validate_probe_output`] accepts.
const PROBE_OUTPUT_MAX_BYTES: usize = 4 * 1024;

/// Validates a `[host_paths]` conversion's standard output as a usable path:
/// exactly one line (its trailing newline, and a preceding `\r`, are
/// dropped), starting with `/`, holding no control character and no more
/// than [`PROBE_OUTPUT_MAX_BYTES`]. `None` when any of that does not hold,
/// or the output is not UTF-8.
#[must_use]
pub fn validate_probe_output(stdout: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(stdout).ok()?;
    let trimmed = text.strip_suffix('\n').unwrap_or(text);
    let trimmed = trimmed.strip_suffix('\r').unwrap_or(trimmed);
    if trimmed.is_empty() || !trimmed.starts_with('/') {
        return None;
    }
    if trimmed.len() > PROBE_OUTPUT_MAX_BYTES {
        return None;
    }
    if trimmed.chars().any(|ch| ch.is_control()) {
        return None;
    }
    Some(trimmed.to_string())
}

/// Whether `ch` is dropped by [`sanitize_output`]: every C0 control
/// character except `\n`/`\t`, the C1 range, and the Unicode bidi format
/// characters that can be used to disguise the direction text reads in.
fn is_dropped_control(ch: char) -> bool {
    match ch {
        '\n' | '\t' => false,
        '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}' => true,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => true,
        _ => false,
    }
}

/// Cleans a captured operation step's output for display: ANSI escape
/// sequences (`ESC [ ... final-byte`) and [`is_dropped_control`]'s
/// characters are dropped, invalid UTF-8 is replaced (`U+FFFD`), and the
/// result is cut at `max_bytes` without splitting a multi-byte character.
#[must_use]
pub fn sanitize_output(bytes: &[u8], max_bytes: usize) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if is_dropped_control(ch) {
            continue;
        }
        out.push(ch);
    }
    truncate_at_char_boundary(&out, max_bytes)
}

/// `text` cut to at most `max_bytes` bytes, rounded down to the nearest
/// character boundary.
fn truncate_at_char_boundary(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

// ---------------------------------------------------------------------
// Parsing
// ---------------------------------------------------------------------

/// A `[mcp_registration]` table before validation.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMcpRegistrationTable {
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    notice: Option<String>,
    #[serde(default)]
    add: Option<Vec<String>>,
    #[serde(default)]
    remove: Option<Vec<String>>,
    #[serde(default)]
    files: Option<RawFiles>,
    status: RawStatusTable,
    #[serde(default)]
    toml_set: Option<RawTomlSet>,
    #[serde(default)]
    json_entry: Option<RawJsonEntries>,
    #[serde(default)]
    list: Option<RawList>,
    #[serde(default)]
    deny: Option<RawDeny>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDeny {
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    args: Option<Vec<String>>,
    #[serde(default)]
    without_hooks: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawList {
    args: Vec<String>,
    items: String,
    #[serde(default)]
    name: Option<String>,
    command: String,
    disable: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFiles {
    read: Vec<String>,
    #[serde(default)]
    replace: Option<Vec<String>>,
    #[serde(default)]
    absent_exit: Option<i32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStatusTable {
    #[serde(default)]
    args: Option<Vec<String>>,
    #[serde(default)]
    file: Option<String>,
    format: String,
    command: String,
    #[serde(default)]
    items: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    args_pointer: Option<String>,
    #[serde(default)]
    args_line: Option<String>,
    #[serde(default)]
    require: Option<BTreeMap<String, String>>,
    #[serde(default)]
    absent: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTomlSet {
    file: String,
    table: Vec<String>,
    values: toml::Table,
    confirm: BTreeMap<String, String>,
    #[serde(default)]
    entries: Option<RawEntries>,
}

/// `json_entry` as a single table or an array of tables.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawJsonEntries {
    One(RawJsonEntry),
    Many(Vec<RawJsonEntry>),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawJsonEntry {
    file: String,
    #[serde(default)]
    entries: toml::Table,
    #[serde(default)]
    by_os: Option<RawByOs>,
    #[serde(default)]
    claim: Option<String>,
    #[serde(default)]
    owned_file: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawByOs {
    #[serde(default)]
    default: Option<toml::Table>,
    #[serde(default)]
    windows: Option<toml::Table>,
    #[serde(default)]
    macos: Option<toml::Table>,
    #[serde(default)]
    linux: Option<toml::Table>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntries {
    under: Vec<String>,
    #[serde(default)]
    default: Option<toml::Table>,
    #[serde(default)]
    windows: Option<toml::Table>,
    #[serde(default)]
    macos: Option<toml::Table>,
    #[serde(default)]
    linux: Option<toml::Table>,
    #[serde(default)]
    retired: Option<RetiredKeys>,
}

/// Parses `raw` (the profile's own `[mcp_registration]` table, still
/// untyped) into a [`McpRegistrationSpec`] that converts daemon-side paths
/// through `host_paths` (the profile's own `[host_paths]`). `None` in, `None`
/// out.
///
/// # Errors
///
/// Returns [`McpRegistrationError`] for a table that fails to decode (an
/// unknown or missing key, a value of the wrong shape) or breaks a rule this
/// module enforces itself (see [`McpRegistrationError::InvalidShape`]).
pub(crate) fn parse_mcp_registration(
    raw: Option<toml::Value>,
    host_paths: Option<&HostPaths>,
) -> Result<Option<McpRegistrationSpec>, McpRegistrationError> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let table: RawMcpRegistrationTable = raw.try_into()?;
    build_spec(table, host_paths.cloned()).map(Some)
}

fn build_spec(
    raw: RawMcpRegistrationTable,
    host_paths: Option<HostPaths>,
) -> Result<McpRegistrationSpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;

    if let Some(group) = &raw.group {
        yagura_protocol::validate_display_label(group).map_err(|_| invalid())?;
    }
    if let Some(notice) = &raw.notice
        && !crate::profile_delivery::is_visible_line(notice)
    {
        return Err(invalid());
    }

    let commands = match (raw.add, raw.remove) {
        (Some(add), Some(remove)) => {
            validate_add_placeholders(&add)?;
            validate_args_placeholders(&remove, &["{server}"])?;
            Some(RegistrationCommands { add, remove })
        }
        (None, None) => None,
        _ => return Err(invalid()),
    };
    let host_tools = host_paths.as_ref().and_then(HostPaths::file_tools);
    let files = match raw.files {
        // One way to read the CLI's files, never two that could disagree.
        Some(_) if host_tools.is_some() => return Err(invalid()),
        Some(raw_files) => Some(
            FileTools::new(raw_files.read, raw_files.replace, raw_files.absent_exit)
                .map_err(|_| invalid())?,
        ),
        None => host_tools.cloned(),
    };

    let status = build_status(raw.status)?;

    let toml_set = match raw.toml_set {
        Some(raw_toml_set) => {
            if !is_safe_relative_home_path(&raw_toml_set.file) {
                return Err(invalid());
            }
            validate_args_placeholders(&raw_toml_set.table, &["{server}"])?;
            if raw_toml_set
                .confirm
                .values()
                .any(|pointer| !profile::is_json_pointer(pointer))
            {
                return Err(invalid());
            }
            let entries = raw_toml_set.entries.map(build_entries).transpose()?;
            Some(TomlSetSpec {
                file: raw_toml_set.file,
                table: raw_toml_set.table,
                values: raw_toml_set.values,
                confirm: raw_toml_set.confirm,
                entries,
            })
        }
        None => None,
    };

    let json_entry = raw.json_entry.map(build_json_entry).transpose()?;
    // Registered by editing files alone, the bridge entry is the registration.
    if commands.is_none()
        && json_entry
            .as_ref()
            .is_none_or(|entry| entry.bridge_entry.is_none())
    {
        return Err(invalid());
    }
    let list = raw.list.map(build_list).transpose()?;
    let deny = raw.deny.map(build_deny).transpose()?;
    // Both would turn the same bridges off in the launch's arguments, by two
    // sources of names that disagree, and the listing would run the CLI the
    // deny table exists to spare.
    if list.is_some() && deny.as_ref().is_some_and(|deny| !deny.draws_settings()) {
        return Err(invalid());
    }
    let server_argv = server_argv_template(commands.as_ref(), json_entry.as_ref());
    let names_server = names_server_to_bridge(commands.as_ref(), json_entry.as_ref());
    // One line joins the arguments by spaces: it cannot tell an argument
    // holding one from two, nor compare a bridge's path as a path.
    if status.args_line.is_some()
        && server_argv
            .iter()
            .skip(1)
            .any(|element| element.contains("{bridge}") || element.contains(' '))
    {
        return Err(invalid());
    }

    Ok(McpRegistrationSpec {
        group: raw.group,
        notice: raw.notice,
        commands,
        host_paths,
        files,
        status,
        toml_set,
        json_entry,
        list,
        deny,
        server_argv,
        names_server,
    })
}

/// Whether the bridge's arguments hold `--for-instance` directly followed by
/// `{server}`: in `add` after the element naming the bridge, else in the
/// bridge entry's arguments.
fn names_server_to_bridge(
    commands: Option<&RegistrationCommands>,
    json_entry: Option<&JsonEntrySpec>,
) -> bool {
    let bridge_args: &[String] = match commands {
        Some(commands) => {
            let add = &commands.add;
            add.iter()
                .position(|element| element.contains("{bridge}"))
                .map_or(&[], |at| &add[at + 1..])
        }
        None => json_entry
            .and_then(|entry| entry.bridge_entry.as_ref())
            .map_or(&[], |entry| entry.args.as_slice()),
    };
    bridge_args
        .windows(2)
        .any(|pair| pair[0] == yagura_protocol::FOR_INSTANCE_FLAG && pair[1] == SERVER_PLACEHOLDER)
}

/// The argv a registration has the CLI run as its server, as templates: what
/// follows `--` in `add` (or, without one, `add` from the element naming the
/// bridge), else the bridge entry's command and its arguments. Empty when the
/// table names none.
fn server_argv_template(
    commands: Option<&RegistrationCommands>,
    json_entry: Option<&JsonEntrySpec>,
) -> Vec<String> {
    if let Some(commands) = commands {
        let add = &commands.add;
        let start = match add.iter().position(|element| element == "--") {
            Some(at) => Some(at + 1),
            None => add.iter().position(|element| element.contains("{bridge}")),
        };
        return start.map_or_else(Vec::new, |start| add[start..].to_vec());
    }
    json_entry
        .and_then(|entry| entry.bridge_entry.as_ref())
        .map(|entry| {
            std::iter::once("{bridge}".to_string())
                .chain(entry.args.iter().cloned())
                .collect()
        })
        .unwrap_or_default()
}

/// The array beside the string `command` points to inside `value`: its
/// sibling `args`.
fn sibling_args<'a>(value: &'a JsonValue, command: &str) -> Option<&'a Vec<JsonValue>> {
    let (parent, _) = command.rsplit_once('/')?;
    value.pointer(&format!("{parent}/args"))?.as_array()
}

/// A JSON value as an argument: a string as itself, anything else as its JSON
/// text, so a non-string never reads as equal to a string argument.
fn json_text(value: &JsonValue) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_string)
}

/// One element of `add` with `{server}` and `{bridge}` filled in.
fn render_element(element: &str, target: &RegistrationTarget, bridge: &str) -> String {
    element
        .replace("{server}", target.server())
        .replace("{bridge}", bridge)
}

/// One rendered element of the argv a registration has the CLI run.
#[derive(Debug, Clone)]
struct ServerArg {
    text: String,
    /// Rendered from an element that is exactly `{bridge}`, so it is compared
    /// as the bridge's path ([`command_matches`]).
    bridge: bool,
}

impl ServerArg {
    /// Whether `actual`, as the CLI reports it, is this element.
    fn matches(&self, actual: &str, has_probe: bool, platform: Platform) -> bool {
        if self.bridge {
            command_matches(&self.text, actual, has_probe, platform)
        } else {
            self.text == actual
        }
    }
}

/// Validates `list`: arguments without placeholders, JSON Pointers for the
/// items and the fields read from each of them (no `name` when the items are
/// a table keyed by name), and a `disable` that names its server by
/// `{server}` alone.
fn build_list(raw: RawList) -> Result<ListSpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    validate_args_placeholders(&raw.args, &[])?;
    validate_args_placeholders(&raw.disable, &["{server}"])?;
    let pointers = [Some(&raw.items), raw.name.as_ref(), Some(&raw.command)];
    if raw.args.is_empty()
        || !raw.disable.iter().any(|arg| arg.contains("{server}"))
        || !pointers
            .iter()
            .flatten()
            .all(|pointer| profile::is_json_pointer(pointer))
    {
        return Err(invalid());
    }
    Ok(ListSpec {
        args: raw.args,
        servers: NamedItems {
            items: raw.items,
            name: raw.name.map_or(ItemName::Key, ItemName::Pointer),
        },
        command: raw.command,
        disable: raw.disable,
    })
}

/// Validates `deny`: exactly one of `item` and `args`. An `item` names its
/// server by `{server}` and no other placeholder, and is one JSON value once
/// a server is named in it. A name is `[a-z0-9-]` alone
/// (`yagura_os::validate_instance_id`), so no name can break the value
/// another name keeps. `without_hooks`, only beside an `item`, spells the
/// drawn array by `{denied_bridges}` and no other placeholder. `args` name
/// their server by `{server}` and no other placeholder.
fn build_deny(raw: RawDeny) -> Result<DenySpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    let form = match (raw.item, raw.args) {
        (Some(item), None) => {
            let named = item.replace(SERVER_PLACEHOLDER, &yagura_os::bridge_server_name(None));
            if !item.contains(SERVER_PLACEHOLDER)
                || profile::contains_placeholder_outside(&item, &[SERVER_PLACEHOLDER])
                || serde_json::from_str::<JsonValue>(&named).is_err()
            {
                return Err(invalid());
            }
            if let Some(args) = &raw.without_hooks {
                validate_args_placeholders(args, &[profile::DENIED_BRIDGES_PLACEHOLDER])?;
                if !args
                    .iter()
                    .any(|arg| arg.contains(profile::DENIED_BRIDGES_PLACEHOLDER))
                {
                    return Err(invalid());
                }
            }
            DenyForm::Item {
                item,
                without_hooks: raw.without_hooks,
            }
        }
        (None, Some(args)) if raw.without_hooks.is_none() => {
            validate_args_placeholders(&args, &[SERVER_PLACEHOLDER])?;
            if !args.iter().any(|arg| arg.contains(SERVER_PLACEHOLDER)) {
                return Err(invalid());
            }
            DenyForm::Args(args)
        }
        _ => return Err(invalid()),
    };
    Ok(DenySpec { form })
}

/// Validates `json_entry`: every file safe and home-relative with at least one
/// entry, keys carrying no placeholder but `{server}`, values carrying none
/// but `{daemon}`, `{bridge}`, `{server}` and a whole-value `{env_refs}`.
///
/// Entries without `{server}` are shared by every instance, so they need a
/// claim (at most one, over a shared entry holding a plain value) and a
/// bridge entry to tell whether another instance is still registered.
fn build_json_entry(raw: RawJsonEntries) -> Result<JsonEntrySpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    let elements = match raw {
        RawJsonEntries::One(element) => vec![element],
        RawJsonEntries::Many(elements) => elements,
    };
    if elements.is_empty() {
        return Err(invalid());
    }
    let files = elements
        .into_iter()
        .map(build_json_file)
        .collect::<Result<Vec<_>, _>>()?;
    if files.iter().filter(|file| file.claim.is_some()).count() > 1 {
        return Err(invalid());
    }
    let bridge_entry = files
        .iter()
        .flat_map(JsonFileSpec::written)
        .find(|(key, value)| is_bridge_entry(key, value))
        .and_then(|(key, value)| {
            let command = bridge_pointer(value)?;
            let items = key.strip_suffix(SERVER_PLACEHOLDER)?;
            let args = sibling_args(value, &command)
                .map(|args| args.iter().map(json_text).collect())
                .unwrap_or_default();
            Some(BridgeEntry {
                items: items.strip_suffix('/').unwrap_or(items).to_string(),
                args,
            })
        });
    let shared = files
        .iter()
        .filter(|file| !file.is_per_instance())
        .flat_map(|file| file.entries.iter().chain(file.by_os.all()))
        .any(|(key, _)| !key.contains(SERVER_PLACEHOLDER));
    if shared && (bridge_entry.is_none() || files.iter().all(|file| file.claim.is_none())) {
        return Err(invalid());
    }
    Ok(JsonEntrySpec {
        files,
        bridge_entry,
    })
}

/// Validates one `json_entry` element (see [`build_json_entry`]).
fn build_json_file(raw: RawJsonEntry) -> Result<JsonFileSpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    // Instance ids are restricted to `[a-z0-9-]`, so a template that is safe
    // with the default server name stays safe for every instance.
    if profile::contains_placeholder_outside(&raw.file, &[SERVER_PLACEHOLDER])
        || !is_safe_relative_home_path(
            &raw.file
                .replace(SERVER_PLACEHOLDER, &yagura_os::bridge_server_name(None)),
        )
    {
        return Err(invalid());
    }
    // Deleting a file only makes sense for one that belongs to one instance;
    // a claimed file never names `{server}`, so this also refuses a claim.
    if raw.owned_file && !raw.file.contains(SERVER_PLACEHOLDER) {
        return Err(invalid());
    }
    let entries = build_json_entries(raw.entries)?;
    let by_os = match raw.by_os {
        Some(by_os) => EntriesByOs {
            default: by_os.default.map(build_json_entries).transpose()?,
            windows: by_os.windows.map(build_json_entries).transpose()?,
            macos: by_os.macos.map(build_json_entries).transpose()?,
            linux: by_os.linux.map(build_json_entries).transpose()?,
        },
        None => EntriesByOs::default(),
    };
    if entries.is_empty() && by_os.all().next().is_none() {
        return Err(invalid());
    }
    // A set chosen for some operating system must not rewrite an entry the
    // file always writes.
    let overlaps = [HostOs::Windows, HostOs::MacOs, HostOs::Linux]
        .into_iter()
        .any(|os| {
            by_os
                .selected(os)
                .iter()
                .any(|(key, _)| entries.iter().any(|(own, _)| own == key))
        });
    if overlaps {
        return Err(invalid());
    }
    // A claim written only on some operating systems claims only there: a
    // registration elsewhere writes nothing of this file's shared entries.
    let claim = raw
        .claim
        .map(|pointer| {
            let (key, value) = entries
                .iter()
                .chain(by_os.all())
                .find(|(key, _)| *key == pointer)
                .ok_or_else(invalid)?;
            // A shared entry holding a plain value: both sides must be able
            // to compare it without knowing an instance or a path.
            if key.contains(SERVER_PLACEHOLDER)
                || raw.file.contains(SERVER_PLACEHOLDER)
                || !json_placeholders_allowed(value, &[])
            {
                return Err(invalid());
            }
            Ok(Claim {
                file: raw.file.clone(),
                pointer,
                value: value.clone(),
            })
        })
        .transpose()?;
    Ok(JsonFileSpec {
        file: raw.file,
        entries,
        by_os,
        claim,
        owned_file: raw.owned_file,
    })
}

/// Validates the entries of one table of a `json_entry` element.
fn build_json_entries(raw: toml::Table) -> Result<Vec<(String, JsonValue)>, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    let mut entries = Vec::with_capacity(raw.len());
    for (key, value) in raw {
        let value = serde_json::to_value(value).map_err(|_| invalid())?;
        if profile::contains_placeholder_outside(&key, &[SERVER_PLACEHOLDER])
            || !json_placeholders_allowed(
                &value,
                &[
                    SERVER_PLACEHOLDER,
                    "{daemon}",
                    "{bridge}",
                    ENV_REFS_PLACEHOLDER,
                ],
            )
            || !env_refs_stand_alone(&value)
        {
            return Err(invalid());
        }
        entries.push((key, value));
    }
    Ok(entries)
}

/// Whether every string of `value` that mentions `{env_refs}` is exactly it:
/// it stands for an object, which cannot be spliced into a larger string.
fn env_refs_stand_alone(value: &JsonValue) -> bool {
    match value {
        JsonValue::String(text) => {
            !text.contains(ENV_REFS_PLACEHOLDER) || text == ENV_REFS_PLACEHOLDER
        }
        JsonValue::Array(items) => items.iter().all(env_refs_stand_alone),
        JsonValue::Object(map) => map.values().all(env_refs_stand_alone),
        _ => true,
    }
}

/// Validates `toml_set.entries`: a non-empty `under` without placeholders,
/// at least one operating-system set, and every entry a non-empty table.
fn build_entries(raw: RawEntries) -> Result<EntriesSpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    if raw.under.is_empty() {
        return Err(invalid());
    }
    validate_args_placeholders(&raw.under, &[])?;
    let sets = [&raw.default, &raw.windows, &raw.macos, &raw.linux];
    if sets.iter().all(|set| set.is_none()) {
        return Err(invalid());
    }
    let well_formed = sets.iter().filter_map(|set| set.as_ref()).all(|set| {
        set.values()
            .all(|entry| entry.as_table().is_some_and(|table| !table.is_empty()))
    });
    if !well_formed {
        return Err(invalid());
    }
    let retired_named = raw.retired.as_ref().is_none_or(|retired| {
        [
            &retired.default,
            &retired.windows,
            &retired.macos,
            &retired.linux,
        ]
        .into_iter()
        .flatten()
        .flatten()
        .all(|key| !key.is_empty())
    });
    if !retired_named {
        return Err(invalid());
    }
    Ok(EntriesSpec {
        under: raw.under,
        default: raw.default,
        windows: raw.windows,
        macos: raw.macos,
        linux: raw.linux,
        retired: raw.retired,
    })
}

fn build_status(raw: RawStatusTable) -> Result<StatusSpec, McpRegistrationError> {
    let invalid = || McpRegistrationError::InvalidShape;
    let format = match raw.format.as_str() {
        "json" => StatusFormat::Json,
        "lines" => StatusFormat::Lines,
        _ => return Err(invalid()),
    };
    let source = match (raw.args, raw.file) {
        (Some(args), None) => {
            validate_args_placeholders(&args, &["{server}"])?;
            StatusSource::Command(args)
        }
        (None, Some(file)) => {
            if !is_safe_relative_home_path(&file) {
                return Err(invalid());
            }
            StatusSource::File(file)
        }
        _ => return Err(invalid()),
    };
    let servers = match (format, raw.items, raw.name) {
        (_, None, None) => None,
        // Unlike `list`, a keyed table needs no `items`: `command` already
        // reaches it through `{server}`.
        (StatusFormat::Json, Some(items), Some(name)) => Some(NamedItems {
            items,
            name: ItemName::Pointer(name),
        }),
        _ => return Err(invalid()),
    };
    if format == StatusFormat::Json && raw.args_line.is_some() {
        return Err(invalid());
    }
    if format == StatusFormat::Json {
        let pointers = [
            Some(&raw.command),
            raw.args_pointer.as_ref(),
            servers.as_ref().map(|servers| &servers.items),
            match servers.as_ref().map(|servers| &servers.name) {
                Some(ItemName::Pointer(name)) => Some(name),
                _ => None,
            },
        ];
        if !pointers
            .iter()
            .flatten()
            .all(|pointer| profile::is_json_pointer(pointer))
        {
            return Err(invalid());
        }
    }
    Ok(StatusSpec {
        source,
        format,
        servers,
        command: raw.command,
        args_pointer: raw.args_pointer,
        args_line: raw.args_line,
        require: raw.require.unwrap_or_default(),
        absent: raw.absent,
    })
}

/// Validates `add`'s elements: `{server}` and `{bridge}` anywhere, no other
/// placeholder.
fn validate_add_placeholders(add: &[String]) -> Result<(), McpRegistrationError> {
    validate_args_placeholders(add, &["{server}", "{bridge}"])
}

/// Validates that every element of `args` carries no placeholder outside
/// `allowed`.
fn validate_args_placeholders(
    args: &[String],
    allowed: &[&str],
) -> Result<(), McpRegistrationError> {
    for element in args {
        if profile::contains_placeholder_outside(element, allowed) {
            return Err(McpRegistrationError::InvalidShape);
        }
    }
    Ok(())
}

/// Whether `path` is safe to join under the home directory: relative, and
/// never climbing above it via a `..` segment. Both `/` and `\` are
/// accepted as separators, and a Windows drive letter is rejected, so the
/// check does not depend on the host operating system parsing the profile
/// (a `C:\...` path must be rejected even when the daemon runs on Linux).
pub(crate) fn is_safe_relative_home_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.starts_with('\\') || path.contains(':') {
        return false;
    }
    path.split(['/', '\\']).all(|segment| segment != "..")
}
