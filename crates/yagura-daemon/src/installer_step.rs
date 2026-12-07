//! The steps the installer runs through `yagura-daemon --installer-step` to find,
//! stop and move aside what stands in the way of the files it writes into the
//! install folder, and to take the app's registrations out of the CLIs once that
//! folder is gone.
//!
//! A step names the folder it works on and the file it writes its findings to
//! (`key=value` lines); it resolves no instance and creates none. The operating
//! system's part is `yagura_os::install_dir`; this module only orders it. The
//! steps exist on Windows alone, the one platform where a file in use is locked
//! against being written.

use std::process::ExitCode;

use crate::cli::InstallerStep;

/// Runs `step` and returns the exit code the installer reads: 0 done, 1 does
/// not apply, was refused or failed, 2 something is left in the way.
#[must_use]
pub fn run(step: &InstallerStep) -> ExitCode {
    #[cfg(windows)]
    {
        windows::run(step)
    }
    #[cfg(not(windows))]
    {
        let _ = step;
        eprintln!("installer steps are supported on Windows only");
        ExitCode::from(1)
    }
}

#[cfg(windows)]
mod windows {
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::time::Duration;

    use anyhow::{Context, Result, bail};
    use tokio::io::AsyncWriteExt;
    use yagura_os::install_dir::{self, InstallerMode, SHIPPED_FILE_NAMES};
    use yagura_os::{
        InstanceNamespace, IpcTransport, PeerAuth, PlatformIpc, ProcessHandle, retired_files,
    };
    use yagura_protocol::{ClientMessage, encode_client_message, frame_encode};

    use crate::child_env::ChildBaseEnv;
    use crate::cli::{InstallerStep, InstallerStepKind, StopMode};
    use crate::config::{DaemonConfig, OwnedEmptyDir, REPORT_EXE_NAME, report_dir};
    use crate::ipc::mcp_registration::remove_rows_registering;

    const GUI: &str = "yagura-gui.exe";
    const DAEMON: &str = "yagura-daemon.exe";
    const HOLDER: &str = "yagura-holder.exe";
    const OPEN_CONSOLE: &str = "OpenConsole.exe";
    const RELAY: &str = "yagura-mcp.exe";

    /// The limits a stop step falls back to when the installer names none: the
    /// daemon's end after it is asked to, the windows' processes' end, and the
    /// end of any other process running a file of the folder.
    const DEFAULT_DAEMON_GRACE: Duration = Duration::from_secs(5);
    const DEFAULT_HOLDER_GRACE: Duration = Duration::from_secs(3);
    const DEFAULT_IMAGE_GRACE: Duration = Duration::from_secs(3);

    /// Inside an instance's directory of the materials: present when the
    /// instance's copy of the daemon was the installed daemon itself.
    const LINKED_MARKER: &str = "report-copy-linked";

    /// What a step ended with.
    const DONE: u8 = 0;
    const REFUSED: u8 = 1;
    const LEFT: u8 = 2;

    pub(super) fn run(step: &InstallerStep) -> ExitCode {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                eprintln!("cannot build the runtime of the installer step: {error}");
                return ExitCode::from(REFUSED);
            }
        };
        let mut lines = Vec::new();
        let mut code = match runtime.block_on(execute(step, &mut lines)) {
            Ok(code) => code,
            Err(error) => {
                eprintln!("installer step failed: {error:#}");
                REFUSED
            }
        };
        let mut text = lines.join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        if let Err(error) = std::fs::write(&step.result_file, text) {
            eprintln!("cannot write the result file: {error}");
            code = REFUSED;
        }
        // A wait still running on a thread of the pool must not keep the step open.
        runtime.shutdown_background();
        ExitCode::from(code)
    }

    async fn execute(step: &InstallerStep, lines: &mut Vec<String>) -> Result<u8> {
        match step.kind {
            InstallerStepKind::Mode => {
                let mode = match install_dir::installer_mode_here() {
                    InstallerMode::Update => "update",
                    InstallerMode::Uninstall => "uninstall",
                };
                lines.push(format!("mode={mode}"));
                Ok(DONE)
            }
            InstallerStepKind::Survey => survey(&step.install_dir, lines),
            InstallerStepKind::Stop(mode) => stop(step, mode, lines).await,
            InstallerStepKind::CopyMaterials => copy_materials(step),
            InstallerStepKind::Unregister => unregister(step).await,
        }
    }

    // --- looking -----------------------------------------------------------

    fn survey(dir: &Path, lines: &mut Vec<String>) -> Result<u8> {
        let running = |name: &str| -> Result<usize> {
            Ok(install_dir::select_image_processes(&[dir.join(name)])?.len())
        };
        lines.push(format!("gui={}", running(GUI)?));
        lines.push(format!(
            "servers={}",
            find_servers(&dir.join(DAEMON))?.len()
        ));
        lines.push(format!("windows={}", running(HOLDER)?));
        Ok(DONE)
    }

    /// A daemon of the install folder that serves an endpoint.
    struct Server {
        pipe: String,
        pid: u32,
    }

    /// The daemons running `daemon` that serve an endpoint of the calling user.
    /// A daemon that has not bound its endpoint yet is not found, and a hook
    /// running the same file serves nothing.
    fn find_servers(daemon: &Path) -> Result<Vec<Server>> {
        let images = install_dir::select_image_processes(&[daemon.to_path_buf()])?;
        let mut servers: Vec<Server> = Vec::new();
        if images.is_empty() {
            return Ok(servers);
        }
        for pipe in install_dir::daemon_endpoint_pipes()? {
            if let Some(pid) = install_dir::pipe_server_process_id(&pipe)
                && images.contains(&pid)
                && !servers.iter().any(|server| server.pid == pid)
            {
                servers.push(Server { pipe, pid });
            }
        }
        Ok(servers)
    }

    // --- stopping ----------------------------------------------------------

    async fn stop(step: &InstallerStep, mode: StopMode, lines: &mut Vec<String>) -> Result<u8> {
        let dir = step.install_dir.as_path();
        let daemon = dir.join(DAEMON);
        if !daemon.is_file() {
            eprintln!("the install folder holds no {DAEMON}: nothing to stop");
            return Ok(REFUSED);
        }
        // Ending the files of the folder would end this very step.
        let own = std::env::current_exe().context("cannot read the step's own executable")?;
        if SHIPPED_FILE_NAMES
            .iter()
            .any(|name| install_dir::same_file(&own, &dir.join(name)))
        {
            bail!("the step runs from a file of the install folder");
        }
        let daemon_grace = grace(step.daemon_grace_ms, DEFAULT_DAEMON_GRACE);
        let holder_grace = grace(step.holder_grace_ms, DEFAULT_HOLDER_GRACE);
        let image_grace = grace(step.image_grace_ms, DEFAULT_IMAGE_GRACE);

        // Stage 0: what an earlier update moved aside and nothing runs now.
        sweep_retired(dir);
        // Stage 1: the GUI, asked to close the way a session end does.
        install_dir::shut_down_gui_images(&[dir.join(GUI)]).context("cannot close the GUI")?;
        // Stage 2: the daemons that serve an endpoint, asked before anything is ended.
        stop_servers(find_servers(&daemon)?, daemon_grace).await?;
        // Stage 3: the windows' processes.
        install_dir::end_image_processes(&[dir.join(HOLDER), dir.join(OPEN_CONSOLE)], holder_grace)
            .context("cannot end the windows' processes")?;
        // Stage 4a: a relay an external CLI runs.
        match mode {
            StopMode::Uninstall => {
                let mut images = vec![dir.join(RELAY)];
                images.extend(retired_in(dir));
                install_dir::end_image_processes(&images, image_grace)
                    .context("cannot end the relays")?;
            }
            StopMode::Install | StopMode::Update => {
                let relay = dir.join(RELAY);
                if !install_dir::select_image_processes(std::slice::from_ref(&relay))?.is_empty() {
                    install_dir::retire(&relay).context("cannot move the running relay aside")?;
                }
            }
        }
        // Stage 4b: a daemon that is no server is given time to end, and is never ended.
        install_dir::wait_image_processes_gone(&[daemon], image_grace)
            .context("cannot wait for the daemon's processes")?;
        // Stage 5: what is still in the way.
        let left = left_in_the_way(dir, mode)?;
        let found = !left.is_empty();
        lines.extend(left.into_iter().map(|name| format!("left={name}")));
        Ok(if found { LEFT } else { DONE })
    }

    fn grace(milliseconds: Option<u64>, default: Duration) -> Duration {
        milliseconds.map_or(default, Duration::from_millis)
    }

    /// Asks each server to shut down and waits for its end for up to `limit`; a
    /// server that has not ended by then is ended (I4).
    async fn stop_servers(servers: Vec<Server>, limit: Duration) -> Result<()> {
        let ipc = PlatformIpc::default();
        let frame = frame_encode(&encode_client_message(&ClientMessage::Shutdown));
        let mut asked = Vec::new();
        for server in servers {
            // Watched before the message is sent, so the end cannot be missed.
            let Some(start) = yagura_os::process_start(server.pid)? else {
                continue;
            };
            let Some(handle) = ProcessHandle::open(server.pid, &start)? else {
                continue;
            };
            let watch = handle.watch_exit()?;
            let client = match ipc.connect(&server.pipe).await {
                Ok(mut client) => client.write_all(&frame).await.is_ok().then_some(client),
                Err(_) => None,
            };
            let ended = tokio::task::spawn_blocking(move || watch.wait());
            asked.push((handle, ended, client));
        }
        let deadline = tokio::time::Instant::now() + limit;
        for (handle, ended, _client) in asked {
            if tokio::time::timeout_at(deadline, ended).await.is_err()
                && let Err(error) = handle.kill()
            {
                eprintln!("cannot end a daemon that did not shut down: {error}");
            }
        }
        Ok(())
    }

    /// The names of the folder's files that stand in the way of being written
    /// (an install) or deleted (an uninstall): a file a process still runs, and a
    /// file that cannot be opened for it.
    fn left_in_the_way(dir: &Path, mode: StopMode) -> Result<Vec<String>> {
        let uninstall = mode == StopMode::Uninstall;
        let mut files: Vec<PathBuf> = SHIPPED_FILE_NAMES
            .iter()
            .map(|name| dir.join(name))
            .collect();
        if uninstall {
            files.extend(retired_in(dir));
        }
        let mut left: Vec<String> = Vec::new();
        for path in files.iter().filter(|path| path.exists()) {
            let free = if uninstall {
                install_dir::can_delete(path)
            } else {
                install_dir::can_write(path)
            };
            let running =
                !install_dir::select_image_processes(std::slice::from_ref(path))?.is_empty();
            if !free || running {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                if let Some(name) = name
                    && !left.contains(&name)
                {
                    left.push(name);
                }
            }
        }
        Ok(left)
    }

    /// The `<shipped name>.old-<n>` files in `dir`.
    fn retired_in(dir: &Path) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                name.to_str().is_some_and(is_retired_shipped_name)
            })
            .map(|entry| entry.path())
            .collect()
    }

    fn is_retired_shipped_name(file_name: &str) -> bool {
        SHIPPED_FILE_NAMES.iter().any(|name| {
            file_name
                .strip_prefix(name)
                .and_then(|rest| rest.strip_prefix(".old-"))
                .is_some_and(|number| {
                    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
                })
        })
    }

    fn sweep_retired(dir: &Path) {
        if let Err(error) = retired_files::remove_unheld_retired(dir, SHIPPED_FILE_NAMES) {
            eprintln!("cannot sweep the retired files: {error}");
        }
    }

    // --- materials and registrations ----------------------------------------

    /// The instances of this host: the default one and every one with a directory
    /// under any of `bases`.
    fn known_instances(bases: &[&Path]) -> Vec<InstanceNamespace> {
        let mut found: Vec<InstanceNamespace> =
            yagura_os::resolve_instance_from(None).into_iter().collect();
        for base in bases {
            for instance in yagura_os::list_instances(base).unwrap_or_default() {
                if !found.contains(&instance) {
                    found.push(instance);
                }
            }
        }
        found
    }

    /// What unregistering needs and the uninstall takes away, copied into
    /// `materials`: each instance's own profiles, and a mark for an instance
    /// whose copy of the daemon is the installed one.
    fn copy_materials(step: &InstallerStep) -> Result<u8> {
        let Some(out) = step.materials.as_deref() else {
            eprintln!("copy-materials needs --materials");
            return Ok(REFUSED);
        };
        let config_base = yagura_os::default_config_base_dir();
        let report_base = yagura_os::default_report_base_dir();
        let bases: Vec<&Path> = [config_base.as_deref(), report_base.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let installed = step.install_dir.join(DAEMON);
        let mut failed = false;
        for instance in known_instances(&bases) {
            let destination = yagura_os::instance_dir(out, &instance);
            let copied = std::fs::create_dir_all(&destination).and_then(|()| {
                if let Some(profiles) = config_base
                    .as_deref()
                    .map(|base| yagura_os::instance_dir(base, &instance).join("profiles"))
                    .filter(|profiles| profiles.is_dir())
                {
                    copy_files(&profiles, &destination.join("profiles"))?;
                }
                let copy = report_base
                    .as_deref()
                    .map(|base| report_dir(base, &instance).join(REPORT_EXE_NAME));
                if copy.is_some_and(|copy| install_dir::same_file(&copy, &installed)) {
                    std::fs::write(destination.join(LINKED_MARKER), b"")?;
                }
                Ok(())
            });
            if let Err(error) = copied {
                eprintln!("cannot copy the materials of an instance: {error}");
                failed = true;
            }
        }
        Ok(if failed { REFUSED } else { DONE })
    }

    fn copy_files(from: &Path, to: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)?.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                std::fs::copy(entry.path(), to.join(entry.file_name()))?;
            }
        }
        Ok(())
    }

    /// The path of the bridge a daemon run from `dir` registers, composed the way
    /// the daemon resolves its own and without asking whether the file is still
    /// there: it is the name a registration made then holds.
    fn bridge_in(dir: &Path) -> Option<PathBuf> {
        let directory = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        yagura_os::to_plain_path(&directory.join(RELAY)).filter(|path| path.to_str().is_some())
    }

    /// Takes out of the CLIs every registration that points into `dir`, now that
    /// the daemon and the GUI are gone from it, and removes the copies of the
    /// daemon the instances kept elsewhere.
    async fn unregister(step: &InstallerStep) -> Result<u8> {
        let dir = step.install_dir.as_path();
        if dir.join(DAEMON).exists() || dir.join(GUI).exists() {
            eprintln!("the install folder still holds the app: nothing is unregistered");
            return Ok(REFUSED);
        }
        let Some(bridge) = bridge_in(dir) else {
            bail!("the install folder names no usable bridge path");
        };
        let bridge_text = bridge.to_string_lossy().into_owned();
        let materials = step.materials.as_deref().filter(|path| path.is_dir());
        let config_base = yagura_os::default_config_base_dir();
        let report_base = yagura_os::default_report_base_dir();
        // The copy of the materials answers for the data an uninstall takes away; with
        // none, what is on the host now.
        let (instances, profiles_base) = match materials {
            Some(materials) => (
                yagura_os::list_instances(materials)?,
                Some(materials.to_path_buf()),
            ),
            None => {
                let bases: Vec<&Path> = [config_base.as_deref(), report_base.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect();
                (known_instances(&bases), config_base.clone())
            }
        };

        let temp = std::env::temp_dir();
        let cwd = OwnedEmptyDir::new(
            temp.clone(),
            temp.join(format!("yagura-step-{}", std::process::id())),
        );
        let mut removed_for: Vec<&InstanceNamespace> = Vec::new();
        let mut failed = 0;
        for instance in &instances {
            let config = registration_config(instance, &bridge, profiles_base.as_deref(), &cwd);
            let removal = remove_rows_registering(&config, &bridge_text).await;
            failed += removal.failed;
            if removal.removed > 0 {
                removed_for.push(instance);
            }
        }
        let _ = std::fs::remove_dir(cwd.path());

        if let Some(report_base) = report_base {
            remove_report_copies(&report_base, &instances, &removed_for, materials);
        }
        Ok(if failed > 0 { REFUSED } else { DONE })
    }

    /// The configuration a registration is read and removed under for `instance`.
    fn registration_config(
        instance: &InstanceNamespace,
        bridge: &Path,
        profiles_base: Option<&Path>,
        cwd: &OwnedEmptyDir,
    ) -> DaemonConfig {
        let child_base_env = ChildBaseEnv::default();
        DaemonConfig {
            // The shipped profiles below and the instance's own above, as the config
            // root lays them; never the explicit form that answers alone.
            profiles_dir: profiles_base
                .map(|base| yagura_os::instance_dir(base, instance).join("profiles")),
            bundled_profiles: true,
            instance_id: instance.id().map(str::to_string),
            mcp_bridge: Some(bridge.to_path_buf()),
            home_dir: std::env::home_dir(),
            registration_cwd: Some(cwd.clone()),
            program_lookup: child_base_env.program_lookup(),
            child_base_env,
            wsl_guest: yagura_os::host_is_wsl(),
            ..DaemonConfig::default()
        }
    }

    /// The calling user's id and the endpoints some daemon serves now.
    fn served_endpoints() -> Result<(String, Vec<String>)> {
        let user = PlatformIpc::default().current_user_id()?;
        Ok((user, install_dir::daemon_endpoint_pipes()?))
    }

    /// Removes the daemon copy and its `.old-<n>` copies from the report folder of
    /// each instance that was unregistered, or whose copy was the installed daemon,
    /// unless a daemon serves it: that one runs from the copy.
    fn remove_report_copies(
        report_base: &Path,
        instances: &[InstanceNamespace],
        unregistered: &[&InstanceNamespace],
        materials: Option<&Path>,
    ) {
        let (user, pipes) = match served_endpoints() {
            Ok(served) => served,
            Err(error) => {
                // Not knowing which instance a daemon serves, none is touched.
                eprintln!("cannot tell which instances are served: {error:#}");
                return;
            }
        };
        for instance in instances {
            let linked = materials.is_some_and(|materials| {
                yagura_os::instance_dir(materials, instance)
                    .join(LINKED_MARKER)
                    .is_file()
            });
            if !(linked || unregistered.contains(&instance)) {
                continue;
            }
            if pipes.contains(&yagura_os::default_endpoint(&user, instance)) {
                continue;
            }
            let dir = report_dir(report_base, instance);
            match std::fs::remove_file(dir.join(REPORT_EXE_NAME)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => eprintln!("cannot remove a copy of the daemon: {error}"),
            }
            if let Err(error) = retired_files::remove_unheld_retired(&dir, &[REPORT_EXE_NAME]) {
                eprintln!("cannot sweep the retired copies of the daemon: {error}");
            }
        }
    }
}
