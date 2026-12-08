//! The connection budget after the GUI spawns the daemon, measured against the
//! constants `gui/src-tauri` exposes as a public library item.
//!
//! Also the activator CLSID and start argument the Windows installer
//! registers, measured against the ones the code serves and reads.

// The daemon reads the login shell's environment before it binds its
// endpoint, so the wait right after a spawn must outlast that read on top of
// the ordinary connection budget. Each attempt is preceded by one interval
// (the first by the wait before the first attempt).
#[test]
fn post_spawn_connect_budget_covers_login_env_read_and_ordinary_budget() {
    use yagura_gui::constants::{
        CONNECT_RETRY_INTERVAL, CONNECT_RETRY_LIMIT, POST_SPAWN_CONNECT_RETRY_LIMIT,
    };
    let covered = CONNECT_RETRY_INTERVAL * POST_SPAWN_CONNECT_RETRY_LIMIT;
    let required = yagura_os::LOGIN_ENV_READ_TIMEOUT + CONNECT_RETRY_INTERVAL * CONNECT_RETRY_LIMIT;
    assert!(
        covered >= required,
        "post-spawn connection attempts cover {covered:?}, less than the login environment read plus the ordinary budget ({required:?})"
    );
}

// A failed start is reported only once this budget runs out, so it must not
// outlast the login environment read and the ordinary budget by a whole attempt.
#[test]
fn post_spawn_connect_budget_is_the_fewest_attempts_that_cover_the_wait() {
    use yagura_gui::constants::{
        CONNECT_RETRY_INTERVAL, CONNECT_RETRY_LIMIT, POST_SPAWN_CONNECT_RETRY_LIMIT,
    };
    let one_fewer = CONNECT_RETRY_INTERVAL * (POST_SPAWN_CONNECT_RETRY_LIMIT - 1);
    let required = yagura_os::LOGIN_ENV_READ_TIMEOUT + CONNECT_RETRY_INTERVAL * CONNECT_RETRY_LIMIT;
    assert!(
        one_fewer < required,
        "one attempt fewer still covers {one_fewer:?}, at least the {required:?} required"
    );
}

/// The installer hook that registers the notice activator, beside the manifest.
#[cfg(windows)]
const NOTICE_ACTIVATOR_HOOK: &str = "windows/notice-activator.nsh";

/// The file the bundle names as its installer hooks: it includes the
/// activator hook, beside it, and the hooks that stop what runs from the
/// install directory.
#[cfg(windows)]
const INSTALLER_HOOKS_ENTRY: &str = "windows/installer-hooks.nsh";

/// The name the hook defines the activator CLSID under and builds every
/// `CLSID\` registry path from.
#[cfg(windows)]
const HOOK_CLSID_DEFINE: &str = "NOTICE_ACTIVATOR_CLSID";

// COM and the shortcut find the activator by one CLSID. Registry key names and
// `CLSIDFromString` ignore the case of the hex digits; both want the braces.
#[cfg(windows)]
#[test]
fn the_installer_hook_registers_the_activator_clsid_the_code_serves() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let hook_path = manifest.join(NOTICE_ACTIVATOR_HOOK);
    let hook = std::fs::read_to_string(&hook_path)
        .unwrap_or_else(|error| panic!("{} must be readable: {error}", hook_path.display()));

    let defined: Vec<&str> = hook
        .lines()
        .filter_map(|line| {
            let rest = line.trim_start().strip_prefix("!define")?;
            let value = rest.trim_start().strip_prefix(HOOK_CLSID_DEFINE)?;
            value
                .starts_with(char::is_whitespace)
                .then(|| value.trim().trim_matches('"'))
        })
        .collect();
    let &[defined] = defined.as_slice() else {
        panic!("the hook must define {HOOK_CLSID_DEFINE} exactly once, found {defined:?}");
    };

    let v = yagura_os::desktop_notice::NOTICE_ACTIVATOR_CLSID.to_u128();
    let served = format!(
        "{{{:08X}-{:04X}-{:04X}-{:04X}-{:012X}}}",
        v >> 96,
        (v >> 80) & 0xFFFF,
        (v >> 64) & 0xFFFF,
        (v >> 48) & 0xFFFF,
        v & 0xFFFF_FFFF_FFFF
    );
    assert!(
        defined.starts_with('{') && defined.ends_with('}') && defined.eq_ignore_ascii_case(&served),
        "the hook defines {defined}, the code serves {served}"
    );

    let reference = format!("${{{HOOK_CLSID_DEFINE}}}");
    let lowered = hook.to_ascii_lowercase();
    let keys: Vec<&str> = lowered
        .match_indices("\\clsid\\")
        .map(|(at, found)| &hook[at + found.len()..])
        .collect();
    assert!(!keys.is_empty(), "the hook must write a key under CLSID");
    for key in keys {
        assert!(
            key.starts_with(&reference),
            "every CLSID key the hook names must be {reference}: {}",
            key.lines().next().unwrap_or_default()
        );
    }

    // COM starts the activator with what `LocalServer32` names after the exe,
    // and the code tells that start from any other by its first argument.
    let servers: Vec<&str> = hook
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("WriteRegStr") && line.contains("\\LocalServer32\""))
        .collect();
    let &[server] = servers.as_slice() else {
        panic!("the hook must write LocalServer32 exactly once, found {servers:?}");
    };
    let arguments = server
        .split_once('\'')
        .and_then(|(_, rest)| rest.rsplit_once('\''))
        .and_then(|(value, _)| value.strip_prefix('"'))
        .and_then(|value| value.split_once('"'))
        .map(|(_, arguments)| arguments);
    let expected = format!(" {}", yagura_gui::foreground::NOTICE_ACTIVATOR_ARG);
    assert_eq!(
        arguments,
        Some(expected.as_str()),
        "LocalServer32 must start the quoted exe with the argument the code reads: {server}"
    );

    let conf_path = manifest.join("tauri.bundle.windows.conf.json");
    let conf: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&conf_path)
            .unwrap_or_else(|error| panic!("{} must be readable: {error}", conf_path.display())),
    )
    .unwrap_or_else(|error| panic!("{} must be JSON: {error}", conf_path.display()));
    // The installer runs the one file its bundle names, which brings the
    // activator hook in by an include relative to its own place.
    let hooks = conf["bundle"]["windows"]["nsis"]["installerHooks"]
        .as_str()
        .unwrap_or_else(|| panic!("the Windows bundle must name its installer hooks"));
    let entry_path = manifest.join(hooks);
    assert_eq!(
        std::fs::canonicalize(&entry_path).ok(),
        std::fs::canonicalize(manifest.join(INSTALLER_HOOKS_ENTRY)).ok(),
        "the bundle must name {INSTALLER_HOOKS_ENTRY} as its installer hooks"
    );
    let entry = std::fs::read_to_string(&entry_path)
        .unwrap_or_else(|error| panic!("{} must be readable: {error}", entry_path.display()));
    let activator_file = hook_path
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .unwrap();
    let activator_include = format!("${{__FILEDIR__}}\\{activator_file}");
    assert!(
        entry.lines().map(str::trim).any(|line| {
            line.strip_prefix("!include")
                .is_some_and(|rest| rest.trim().trim_matches('"') == activator_include)
        }),
        "the installer must run the hook that registers the activator: \
         {INSTALLER_HOOKS_ENTRY} must include {activator_include}"
    );

    // The names the installer writes into the install directory are the
    // names the bundle ships: the app's own binary, each sidecar and each
    // resource's destination.
    let cargo: toml::Value = toml::from_str(
        &std::fs::read_to_string(manifest.join("Cargo.toml"))
            .unwrap_or_else(|error| panic!("Cargo.toml must be readable: {error}")),
    )
    .unwrap_or_else(|error| panic!("Cargo.toml must be TOML: {error}"));
    let mut shipped: Vec<String> = Vec::new();
    for bin in cargo["bin"]
        .as_array()
        .unwrap_or_else(|| panic!("no [[bin]]"))
    {
        let name = bin["name"]
            .as_str()
            .unwrap_or_else(|| panic!("a [[bin]] must be named"));
        shipped.push(format!("{name}.exe"));
    }
    for sidecar in conf["bundle"]["externalBin"]
        .as_array()
        .unwrap_or_else(|| panic!("the bundle must list its externalBin"))
    {
        let path = sidecar
            .as_str()
            .unwrap_or_else(|| panic!("an externalBin must be a string"));
        let name = path.rsplit('/').next().unwrap_or(path);
        shipped.push(format!("{name}.exe"));
    }
    for destination in conf["bundle"]["resources"]
        .as_object()
        .unwrap_or_else(|| panic!("the bundle must map its resources to destinations"))
        .values()
    {
        shipped.push(
            destination
                .as_str()
                .unwrap_or_else(|| panic!("a resource destination must be a string"))
                .to_owned(),
        );
    }
    shipped.sort();
    let mut named: Vec<String> = yagura_os::install_dir::SHIPPED_FILE_NAMES
        .iter()
        .map(|name| (*name).to_owned())
        .collect();
    named.sort();
    assert_eq!(
        named, shipped,
        "SHIPPED_FILE_NAMES (left) must be the names the bundle ships (right)"
    );
}
