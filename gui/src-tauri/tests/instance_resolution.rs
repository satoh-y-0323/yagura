#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Integration test: the GUI-side instance resolution surface --
//! `StartupContext`, the config-root and write-seed seams in
//! `config_paths.rs`, `compose_window_title`, and the `current_endpoint_with`
//! seam in `ipc_client.rs`. The sections below cover the config root's
//! default-name freeze and non-default divergence, the window-title
//! composer, the failure reasons, and the write seams.
//!
//! `StartupContext::resolve_from` never reads the environment (only
//! `main.rs` does): every input below is a literal argument, so both the
//! success and the failure sides are constructed directly rather than
//! through `std::env::set_var`.

use std::path::{Path, PathBuf};

use yagura_gui::client_config::{ClientConfigLoadResult, ReconnectConfig};
use yagura_gui::config_paths::{config_root, ensure_default_playbook_in};
use yagura_gui::instance::{StartupContext, StartupEnvFailure, compose_window_title};
use yagura_gui::ipc_client::{IpcError, current_endpoint_with};
use yagura_gui::recovery_state::RecoveryState;
use yagura_os::{InstanceNamespace, resolve_instance_from};
use yagura_test_support::paths::TempDir;

/// The default instance, obtained the same way production code must
/// (`InstanceNamespace` has no public constructor).
fn default_namespace() -> InstanceNamespace {
    resolve_instance_from(None).expect("None must resolve to the default instance")
}

/// A named instance, for the "differs from default" half of the freeze test.
fn dev_namespace() -> InstanceNamespace {
    resolve_instance_from(Some(std::ffi::OsStr::new("dev")))
        .expect("\"dev\" is a valid identifier and must resolve")
}

/// A `StartupContext` built from an identifier the allow-list rejects.
fn invalid_identifier_context() -> StartupContext {
    StartupContext::resolve_from(Some(std::ffi::OsStr::new("Not Valid!")), None, None, Ok(()))
}

/// A `StartupContext` built from a named instance combined with a
/// store-path override -- a combination start-up refuses.
fn store_override_with_named_instance_context() -> StartupContext {
    StartupContext::resolve_from(
        Some(std::ffi::OsStr::new("dev")),
        Some(std::ffi::OsStr::new("C:/tmp/shared.db")),
        None,
        Ok(()),
    )
}

/// A `StartupContext` whose inputs would otherwise resolve, built with the
/// start-up check reporting that this system cannot capture a connection's
/// peer (a Linux kernel older than 6.5).
fn unsupported_kernel_context(config_base: Option<PathBuf>) -> StartupContext {
    StartupContext::resolve_from(
        None,
        None,
        config_base,
        Err(std::io::Error::from_raw_os_error(92)),
    )
}

// ---------------------------------------------------------------------
// The config root's default name is frozen, and a named
// instance's config root never collides with it.
// ---------------------------------------------------------------------

/// The default instance's directory name: the bundle identifier on Windows.
#[cfg(windows)]
const DEFAULT_DIR: &str = "io.github.satoh-y-0323.yagura";
#[cfg(not(windows))]
const DEFAULT_DIR: &str = "yagura";

#[test]
fn config_root_matches_todays_layout_for_the_default_instance() {
    let base = Path::new("fixed-config-base");
    assert_eq!(
        config_root(base, &default_namespace()),
        base.join(DEFAULT_DIR),
        "the default instance's config root must stay <config_base>/{DEFAULT_DIR}"
    );
}

#[test]
fn the_bundle_identifier_is_the_one_the_data_directory_is_named_after() {
    let conf_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tauri.conf.json");
    let conf: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(conf_path).unwrap()).unwrap();
    assert_eq!(
        conf["identifier"].as_str(),
        Some(yagura_os::APP_IDENTIFIER),
        "the uninstaller deletes the identifier's directory as the app's data, so the \
         identifier must name the directory yagura keeps its data in"
    );
}

#[test]
fn config_root_diverges_from_the_default_for_a_named_instance() {
    let base = Path::new("fixed-config-base");
    assert_ne!(
        config_root(base, &dev_namespace()),
        config_root(base, &default_namespace()),
        "a named instance's config root must not collide with the default one's "
    );
}

// ---------------------------------------------------------------------
// The window-title composer takes its stem as an argument and holds
// no "yagura" literal of its own.
// ---------------------------------------------------------------------

#[test]
fn compose_window_title_follows_the_stem_the_instance_id_and_the_waiting_count() {
    // Rows: (stem, instance id, waiting count, title). A stem other than
    // "yagura" still drives the output, so the function holds no product
    // name of its own; the count is prefixed only when it is not zero.
    let cases = [
        ("yagura", None, 0, "yagura"),
        ("yagura", Some("dev"), 0, "yagura [dev]"),
        ("Example", None, 0, "Example"),
        ("Example", Some("dev"), 0, "Example [dev]"),
        ("yagura", None, 3, "(3) yagura"),
        ("yagura", Some("dev"), 3, "(3) yagura [dev]"),
        ("Example", Some("dev"), 12, "(12) Example [dev]"),
    ];
    for (stem, id, count, expected) in cases {
        assert_eq!(compose_window_title(stem, id, count), expected);
    }
}

// ---------------------------------------------------------------------
// The two failure inputs -- an invalid identifier, and a named
// instance combined with a store-path override -- resolve to
// distinguishable reasons, and `RecoveryStatusReport` carries the
// distinction rather than collapsing both into one bit.
// ---------------------------------------------------------------------

#[test]
fn resolve_from_rejects_an_invalid_identifier() {
    assert!(
        invalid_identifier_context().resolution().is_err(),
        "an identifier the allow-list rejects must not resolve"
    );
}

#[test]
fn resolve_from_rejects_a_named_instance_combined_with_a_store_path_override() {
    assert!(
        store_override_with_named_instance_context()
            .resolution()
            .is_err(),
        "a named instance plus a store-path override must be refused"
    );
}

#[test]
fn resolve_from_rejects_a_system_whose_peer_capture_check_failed() {
    let base = TempDir::new("yagura-gui-instance-resolution", "unsupported-kernel");
    assert_eq!(
        unsupported_kernel_context(Some(base.path().to_path_buf()))
            .resolution()
            .as_ref()
            .err()
            .copied(),
        Some(StartupEnvFailure::UnsupportedKernel),
        "a failed peer-capture check must refuse the instance even when every other input resolves"
    );
}

#[test]
fn the_two_failure_reasons_are_distinguishable_from_each_other() {
    let invalid_id = invalid_identifier_context()
        .resolution()
        .as_ref()
        .err()
        .cloned()
        .expect("an invalid identifier must fail");
    let store_override = store_override_with_named_instance_context()
        .resolution()
        .as_ref()
        .err()
        .cloned()
        .expect("a named instance plus a store override must fail");

    assert_ne!(
        invalid_id, store_override,
        "the two rejection reasons must not collapse into the same value"
    );
}

#[test]
fn recovery_status_report_carries_the_startup_env_failure_it_was_built_with() {
    let config = ClientConfigLoadResult {
        failure: None,
        reconnect: ReconnectConfig::default(),
    };
    let invalid_id = invalid_identifier_context()
        .resolution()
        .as_ref()
        .err()
        .cloned();
    let store_override = store_override_with_named_instance_context()
        .resolution()
        .as_ref()
        .err()
        .cloned();
    let unsupported_kernel = unsupported_kernel_context(None)
        .resolution()
        .as_ref()
        .err()
        .cloned();

    let report_a = RecoveryState::new(config, invalid_id).snapshot();
    let report_b = RecoveryState::new(config, store_override).snapshot();
    let report_c = RecoveryState::new(config, unsupported_kernel).snapshot();

    assert_eq!(report_a.startup_env_failure, invalid_id);
    assert_eq!(report_b.startup_env_failure, store_override);
    assert_eq!(
        report_c.startup_env_failure,
        Some(StartupEnvFailure::UnsupportedKernel)
    );
    assert_ne!(
        report_a.startup_env_failure, report_b.startup_env_failure,
        "the report must not collapse the two reasons into the same value"
    );
    assert_eq!(
        serde_json::to_value(report_c.startup_env_failure).unwrap(),
        serde_json::json!("unsupported_kernel"),
        "the WebView reads the reason by its wire name"
    );
}

// ---------------------------------------------------------------------
// A failed resolution yields no endpoint and no config root, for
// either rejection reason. A successful resolution is the counterpart
// that keeps this from being vacuously true.
// ---------------------------------------------------------------------

#[test]
fn a_resolution_failure_from_an_invalid_identifier_yields_no_endpoint_and_no_config_root() {
    let ctx = invalid_identifier_context();
    assert!(
        current_endpoint_with(ctx.resolution()).is_err(),
        "the endpoint seam must not synthesize an endpoint from a failed resolution"
    );
    assert_eq!(
        ctx.config_root(),
        None,
        "the config-root seam must not fall back to any base when resolution failed"
    );
}

#[test]
fn a_resolution_failure_from_a_store_override_yields_no_endpoint_and_no_config_root() {
    let ctx = store_override_with_named_instance_context();
    assert!(
        current_endpoint_with(ctx.resolution()).is_err(),
        "the endpoint seam must not synthesize an endpoint from a failed resolution"
    );
    assert_eq!(
        ctx.config_root(),
        None,
        "the config-root seam must not fall back to any base when resolution failed"
    );
}

#[test]
fn a_failed_peer_capture_check_yields_no_endpoint_and_no_config_root() {
    let base = TempDir::new(
        "yagura-gui-instance-resolution",
        "unsupported-kernel-endpoint",
    );
    let ctx = unsupported_kernel_context(Some(base.path().to_path_buf()));
    assert!(
        matches!(
            current_endpoint_with(ctx.resolution()),
            Err(IpcError::NotConnected)
        ),
        "a GUI on a system that cannot capture peers must neither connect to nor spawn a daemon"
    );
    assert_eq!(ctx.config_root(), None);
}

#[test]
fn a_successful_resolution_yields_an_endpoint_and_a_config_root() {
    let base = TempDir::new("yagura-gui-instance-resolution", "p12c-success");
    let ctx = StartupContext::resolve_from(None, None, Some(base.path().to_path_buf()), Ok(()));

    assert!(
        current_endpoint_with(ctx.resolution()).is_ok(),
        "a successful resolution must still let the endpoint seam produce a value"
    );
    let expected_root: PathBuf = base.path().join(DEFAULT_DIR);
    assert_eq!(ctx.config_root(), Some(expected_root));
}

// ---------------------------------------------------------------------
// The write seams only ever touch the named instance's directory,
// never the default one's.
// ---------------------------------------------------------------------

#[test]
fn write_seams_place_files_only_under_the_named_instances_directory() {
    let base = TempDir::new("yagura-gui-instance-resolution", "p12-prime");
    let namespace = dev_namespace();

    ensure_default_playbook_in(base.path(), &namespace);

    assert!(
        base.path()
            .join(format!("{DEFAULT_DIR}-dev"))
            .join("playbook.toml")
            .is_file(),
        "the playbook must land under the named instance's own directory"
    );
    assert!(
        !base.path().join(DEFAULT_DIR).exists(),
        "the default instance's directory must not be created as a side effect "
    );
}

// ---------------------------------------------------------------------
// A named instance's WebView keeps its data apart from every other
// instance's; the default instance leaves the location to Tauri.
// ---------------------------------------------------------------------

/// A named instance with a given id (the id is part of every expectation below).
fn namespace_of(id: &str) -> InstanceNamespace {
    resolve_instance_from(Some(std::ffi::OsStr::new(id)))
        .expect("the id used by these tests is valid and must resolve")
}

#[test]
fn the_default_instance_leaves_the_webview_location_to_tauri() {
    let base = Path::new("fixed-data-base");
    assert_eq!(
        yagura_gui::instance::webview_data_directory(&default_namespace(), base),
        None,
        "the default instance must keep Tauri's own data directory"
    );
    assert_eq!(
        yagura_gui::instance::webview_data_store_identifier(&default_namespace()),
        None,
        "the default instance must keep the system's default data store"
    );
}

// On Windows WebView2 creates its `EBWebView` folder directly inside the
// directory it is given, exactly as it does for the default instance, so the
// named instance's data directory itself is the location.
#[cfg(windows)]
#[test]
fn a_named_instances_webview_directory_is_its_data_directory_on_windows() {
    let base = Path::new("fixed-data-base");
    assert_eq!(
        yagura_gui::instance::webview_data_directory(&dev_namespace(), base),
        Some(base.join(format!("{DEFAULT_DIR}-dev")))
    );
}

#[cfg(all(not(windows), not(target_os = "macos")))]
#[test]
fn a_named_instances_webview_directory_is_a_child_of_its_data_directory_on_linux() {
    let base = Path::new("fixed-data-base");
    assert_eq!(
        yagura_gui::instance::webview_data_directory(&dev_namespace(), base),
        Some(base.join("yagura-dev").join("webview"))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_named_instance_on_macos_is_separated_by_identifier_not_by_directory() {
    let base = Path::new("fixed-data-base");
    assert_eq!(
        yagura_gui::instance::webview_data_directory(&dev_namespace(), base),
        None,
        "WebKit takes no data directory; the data store identifier is what separates instances"
    );
}

#[test]
fn two_named_instances_get_different_webview_directories_where_a_directory_applies() {
    let base = Path::new("fixed-data-base");
    let a = yagura_gui::instance::webview_data_directory(&namespace_of("tmp-a"), base);
    let b = yagura_gui::instance::webview_data_directory(&namespace_of("tmp-b"), base);
    if cfg!(target_os = "macos") {
        assert_eq!((a, b), (None, None));
    } else {
        assert!(a.is_some() && b.is_some());
        assert_ne!(a, b);
    }
}

// The identifier is the name of a store on disk: changing the derivation
// would silently orphan every named instance's saved preferences, so the
// value for a fixed id is pinned. The expected bytes come from an independent
// computation of FNV-1a (128 bit) over `yagura-webview-store:<id>`, big
// endian, with the version nibble set to 8 and the variant bits to 10.
#[test]
fn the_data_store_identifier_for_a_fixed_id_never_changes() {
    assert_eq!(
        yagura_gui::instance::webview_data_store_identifier(&namespace_of("dev")),
        Some([
            0x6d, 0x95, 0xe6, 0x4b, 0x52, 0x81, 0x86, 0x30, 0x8c, 0x2a, 0x31, 0xeb, 0x46, 0xf1,
            0x89, 0x59,
        ])
    );
    assert_eq!(
        yagura_gui::instance::webview_data_store_identifier(&namespace_of("tmp-a")),
        Some([
            0x65, 0x05, 0x70, 0x49, 0xd5, 0xd7, 0x87, 0xcd, 0x8e, 0xae, 0x55, 0x5f, 0xe2, 0xa7,
            0xe3, 0x75,
        ])
    );
}

#[test]
fn different_ids_get_different_data_store_identifiers() {
    assert_ne!(
        yagura_gui::instance::webview_data_store_identifier(&namespace_of("tmp-a")),
        yagura_gui::instance::webview_data_store_identifier(&namespace_of("tmp-b")),
    );
}

#[test]
fn the_derived_identifier_is_recorded_as_one_line_in_the_instances_data_directory() {
    let dir = TempDir::new("yagura-gui-instance-resolution", "store-record");
    let identifier = yagura_gui::instance::webview_data_store_identifier(&namespace_of("dev"))
        .expect("a named instance has an identifier");

    yagura_gui::instance::write_webview_store_record(dir.path(), identifier).unwrap();

    let written = std::fs::read_to_string(
        dir.path()
            .join(yagura_gui::instance::WEBVIEW_STORE_RECORD_FILE),
    )
    .unwrap();
    assert_eq!(
        written, "6d95e64b-5281-8630-8c2a-31eb46f18959\n",
        "the cleanup tool reads one hyphenated lowercase UUID per file"
    );
}

// ---------------------------------------------------------------------
// A clicked notice starts yagura only for an instance that already has
// its directory, so a notice cannot create an instance nobody made.
// ---------------------------------------------------------------------

#[test]
fn a_notice_may_start_only_an_instance_whose_data_directory_exists() {
    use yagura_gui::foreground::may_start_instance;

    let base = TempDir::new("yagura-gui-instance-resolution", "may-start");
    let default = default_namespace();
    let dev = dev_namespace();

    assert!(!may_start_instance(Some(base.path()), &default));
    assert!(!may_start_instance(Some(base.path()), &dev));

    std::fs::create_dir_all(yagura_os::instance_dir(base.path(), &dev)).unwrap();
    assert!(may_start_instance(Some(base.path()), &dev));
    assert!(
        !may_start_instance(Some(base.path()), &default),
        "a named instance's directory must not stand for the default one"
    );

    std::fs::create_dir_all(yagura_os::instance_dir(base.path(), &default)).unwrap();
    assert!(may_start_instance(Some(base.path()), &default));

    let file_only = namespace_of("tmp-file");
    std::fs::write(yagura_os::instance_dir(base.path(), &file_only), b"").unwrap();
    assert!(
        !may_start_instance(Some(base.path()), &file_only),
        "only a directory is an instance's data"
    );

    assert!(
        !may_start_instance(None, &dev),
        "with no data location nothing may be started"
    );
}
