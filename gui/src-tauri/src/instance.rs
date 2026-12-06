//! The GUI's own copy of the "instance" fact: which yagura instance this
//! process belongs to, decided once at start-up and carried from then on as
//! a value rather than re-read from the environment.
//!
//! [`StartupContext::resolve_from`] reads no environment variable itself
//! (every input arrives as an argument, matching the `*_from` seam / `*_env`
//! wrapper idiom `yagura_os` already uses); `main.rs`'s `main` is the only
//! place in this crate that calls it with the process environment, before the
//! Tauri application is built, and the result is handed to every command and
//! background task through Tauri's managed state instead of a second env read
//! of their own.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Why this process could not resolve which instance it belongs to.
///
/// The specific allow-list rule an identifier broke is not carried here,
/// because this value reaches a banner, a log line and the recovery report,
/// none of which should echo attacker-influenced input (the same rule
/// [`yagura_os::InstanceIdError`] already follows for its own `Display`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupEnvFailure {
    /// `YAGURA_INSTANCE` did not pass the identifier allow-list.
    InvalidInstanceId,
    /// A named instance was combined with `YAGURA_STORE_DB`.
    StoreOverrideWithNamedInstance,
    /// This system cannot capture a connection's peer (a Linux kernel older
    /// than 6.5), so no daemon of this instance could serve this GUI.
    UnsupportedKernel,
}

impl From<yagura_os::StartupEnvError> for StartupEnvFailure {
    fn from(error: yagura_os::StartupEnvError) -> Self {
        match error {
            yagura_os::StartupEnvError::InvalidInstanceId(_) => Self::InvalidInstanceId,
            yagura_os::StartupEnvError::StoreOverrideWithNamedInstance => {
                Self::StoreOverrideWithNamedInstance
            }
            yagura_os::StartupEnvError::PeerCaptureUnavailable { .. } => Self::UnsupportedKernel,
        }
    }
}

/// The instance this process resolved to, or why it could not.
pub type InstanceResolution = Result<yagura_os::InstanceNamespace, StartupEnvFailure>;

/// The fact this process decided once at start-up: which instance it
/// belongs to, and the configuration base directory that instance's root is
/// composed under.
///
/// Managed as Tauri state (`.manage()`), the same way `ConnectionPool` and
/// `RecoverySupervisorState` are, rather than a `OnceLock`: a Tauri
/// application already has a place to keep a value decided once and read
/// from many commands, and reusing it means the resolution stays a plain
/// value that tests can construct directly instead of a process-global that
/// only `std::env::set_var` could exercise.
pub struct StartupContext {
    resolution: InstanceResolution,
    config_base: Option<PathBuf>,
}

impl StartupContext {
    /// Resolves the start-up fact from explicit inputs. Reads no
    /// environment variable: `instance_id` and `store_path_override` are
    /// compared against the allow-list and the store-override rule exactly
    /// as `yagura_os::resolve_startup_env` defines them, `peer_capture` is
    /// the result of `yagura_os::peer_capture::check_peer_capture_available`
    /// (any error refuses the instance), and `config_base` is used as given.
    #[must_use]
    pub fn resolve_from(
        instance_id: Option<&OsStr>,
        store_path_override: Option<&OsStr>,
        config_base: Option<PathBuf>,
        peer_capture: std::io::Result<()>,
    ) -> Self {
        let resolution = yagura_os::resolve_startup_env(instance_id, store_path_override)
            .and_then(|namespace| {
                peer_capture
                    .map(|()| namespace)
                    .map_err(|error| yagura_os::StartupEnvError::peer_capture_unavailable(&error))
            })
            .map_err(StartupEnvFailure::from);
        Self {
            resolution,
            config_base,
        }
    }

    /// The resolved instance, or the reason resolution failed.
    pub fn resolution(&self) -> &InstanceResolution {
        &self.resolution
    }

    /// This instance's configuration root: `config_base` joined with the
    /// resolved namespace. `None` when either half is missing, so a failed
    /// resolution never falls back to the default instance's root.
    #[must_use]
    pub fn config_root(&self) -> Option<PathBuf> {
        let base = self.config_base.as_deref()?;
        let namespace = self.resolution.as_ref().ok()?;
        Some(crate::config_paths::config_root(base, namespace))
    }

    /// The `(config_base, config_root)` pair a config write needs: the base
    /// bounds which directories may be created or secured, and the root is
    /// exactly what [`StartupContext::config_root`] returns. `None` in the
    /// same cases as `config_root`.
    #[must_use]
    pub fn config_location(&self) -> Option<(PathBuf, PathBuf)> {
        let root = self.config_root()?;
        let base = self.config_base.clone()?;
        Some((base, root))
    }
}

/// Composes a window title from `stem` (read at run time from the window's
/// startup title, never hardcoded here), the instance identifier if the
/// instance is not the default one, and a `(N) ` prefix when `waiting` things
/// wait for the user.
#[must_use]
pub fn compose_window_title(stem: &str, id: Option<&str>, waiting: u32) -> String {
    let base = match id {
        Some(id) => format!("{stem} [{id}]"),
        None => stem.to_owned(),
    };
    if waiting == 0 {
        base
    } else {
        format!("({waiting}) {base}")
    }
}

/// The name of the file in a named instance's data directory that records
/// the instance's WebView data store identifier, so that a tool removing the
/// instance can find the store without re-deriving the identifier.
pub const WEBVIEW_STORE_RECORD_FILE: &str = "webview-data-store-id";

/// Where the WebView of `namespace` keeps its data, given the data base
/// directory (`yagura_os::default_data_base_dir`). `None` leaves the location
/// to Tauri: always for the default instance, so its saved preferences stay
/// where they are, and on macOS, where WebKit takes no data directory and
/// [`webview_data_store_identifier`] separates instances instead.
///
/// Windows: the instance's data directory itself; WebView2 keeps its data in
/// an `EBWebView` folder inside it, as it does for the default instance.
/// Linux: a `webview` child, since WebKitGTK writes directly into the
/// directory it is given.
#[must_use]
pub fn webview_data_directory(
    namespace: &yagura_os::InstanceNamespace,
    data_base: &Path,
) -> Option<PathBuf> {
    if namespace.is_default() || cfg!(target_os = "macos") {
        return None;
    }
    let dir = yagura_os::instance_dir(data_base, namespace);
    if cfg!(windows) {
        Some(dir)
    } else {
        Some(dir.join("webview"))
    }
}

/// The WebKit data store identifier of `namespace`'s WebView. `None` for the
/// default instance, which keeps the system's default store.
///
/// The identifier names a store on disk, so its derivation must never
/// change: FNV-1a (128 bit) over `yagura-webview-store:<id>`, big endian,
/// with the UUID version nibble set to 8 and the variant bits to `10`.
#[must_use]
pub fn webview_data_store_identifier(namespace: &yagura_os::InstanceNamespace) -> Option<[u8; 16]> {
    const OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;

    let id = namespace.id()?;
    let hash = b"yagura-webview-store:"
        .iter()
        .chain(id.as_bytes())
        .fold(OFFSET_BASIS, |hash, byte| {
            (hash ^ u128::from(*byte)).wrapping_mul(PRIME)
        });
    let mut bytes = hash.to_be_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Some(bytes)
}

/// Writes `identifier` as one hyphenated lowercase UUID line to
/// [`WEBVIEW_STORE_RECORD_FILE`] in `instance_dir`, which must already exist.
///
/// # Errors
///
/// Returns the I/O error of writing the record; the record already there is
/// then left as it was.
pub fn write_webview_store_record(
    instance_dir: &Path,
    identifier: [u8; 16],
) -> std::io::Result<()> {
    let path = instance_dir.join(WEBVIEW_STORE_RECORD_FILE);
    let line = format!("{}\n", hyphenated_uuid(identifier));
    if record_is(&path, line.as_bytes()) {
        return Ok(());
    }
    // Written aside and renamed over the record, so a failed write never
    // empties it; the caller has already narrowed `instance_dir`.
    yagura_os::replace_config_file(instance_dir, instance_dir, WEBVIEW_STORE_RECORD_FILE, line)
}

/// Whether `path` is a regular file holding exactly `expected`. The record is
/// beside a profile the user can write, so a special file there is not read.
fn record_is(path: &Path, expected: &[u8]) -> bool {
    use std::io::Read as _;
    let Ok(file) = yagura_os::open_regular_file(path) else {
        return false;
    };
    let mut existing = Vec::new();
    let limit = u64::try_from(expected.len()).map_or(u64::MAX, |len| len.saturating_add(1));
    file.take(limit).read_to_end(&mut existing).is_ok() && existing == expected
}

fn hyphenated_uuid(bytes: [u8; 16]) -> String {
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}
