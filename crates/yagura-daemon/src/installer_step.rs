//! The steps the installer runs through `yagura-daemon --installer-step` to find,
//! stop and move aside what stands in the way of the files it writes into the
//! install folder, and to take the app's registrations out of the CLIs once that
//! folder is gone.
//!
//! A step names the folder it works on and the file it writes its findings to
//! (`key=value` lines, UTF-16LE without a byte order mark, which the installer
//! reads whatever the code page); it resolves no instance and creates none.
//! The operating system's part is `yagura_os::install_dir`; this module only
//! orders it. The steps exist on Windows alone, the one platform where a file
//! in use is locked against being written.
//!
//! The stop steps open no daemon's pipe. A process that could start a file of the
//! folder from a name outside it is chosen before that name changes, held across
//! the rename and ended afterwards (`HeldImages` → `Renamed::end`), so the end does
//! not depend on what the operating system reports for a renamed image. The names
//! outside the folder an outside process could start the daemon from are cut off,
//! and the copies the cut leaves are removed even while a process runs them (the
//! file keeps the folder's name). A file name other distributions ship too is
//! ended only in a folder the app's own files show to be the app's.

use std::process::ExitCode;

use crate::cli::InstallerStep;

/// Runs `step` and returns the exit code the installer reads: 0 what was asked
/// holds, 1 the step did not do what was asked (it refused, or failed), 2 something
/// is left in the way and named by `left=` in the result file.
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
    use yagura_os::install_dir::{
        self, APP_ONLY_FILE_NAMES, ChosenProcess, CutOff, HeldImages, InstallerMode,
        SHIPPED_FILE_NAMES, UncutReason, cut_off_links,
    };
    use yagura_os::{InstanceNamespace, PeerAuth, PlatformIpc, TreeEndRest, retired_files};

    use crate::child_env::ChildBaseEnv;
    use crate::cli::{InstallerStep, InstallerStepKind, StopMode};
    use crate::config::{
        DaemonConfig, LockMode, OwnedEmptyDir, REPORT_EXE_NAME, report_dir, report_lock_path,
        with_report_lock,
    };
    use crate::ipc::mcp_registration::{LeftRegistration, remove_rows_registering};

    use install_dir::{
        DAEMON_EXE_NAME as DAEMON, GUI_EXE_NAME as GUI, HOLDER_EXE_NAME as HOLDER,
        OPEN_CONSOLE_EXE_NAME as OPEN_CONSOLE, RELAY_EXE_NAME as RELAY,
    };

    /// The limits a stop step falls back to when the installer names none: how
    /// long a process ended may take to end, for the daemons (and what runs a
    /// name of the daemon), the windows' processes, and the relays. Each is an
    /// upper bound; the wait is for the end itself.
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
        // A value can carry text no step controls (a reason names a file); no
        // control character may start a line of its own.
        let mut text = lines
            .iter()
            .map(|line| line.replace(char::is_control, " "))
            .collect::<Vec<_>>()
            .join("\n");
        if !text.is_empty() {
            text.push('\n');
        }
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        if let Err(error) = std::fs::write(&step.result_file, bytes) {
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
            InstallerStepKind::Stop(mode) => stop(step, mode, lines),
            InstallerStepKind::CopyMaterials => copy_materials(step),
            InstallerStepKind::Unregister => unregister(step, lines).await,
        }
    }

    // --- looking -----------------------------------------------------------

    fn survey(dir: &Path, lines: &mut Vec<String>) -> Result<u8> {
        let running = |name: &str| -> Result<usize> {
            Ok(install_dir::select_image_processes(&[dir.join(name)])?.len())
        };
        lines.push(format!("gui={}", running(GUI)?));
        lines.push(format!("windows={}", running(HOLDER)?));
        Ok(DONE)
    }

    // --- stopping ----------------------------------------------------------

    fn stop(step: &InstallerStep, mode: StopMode, lines: &mut Vec<String>) -> Result<u8> {
        let dir = step.install_dir.as_path();
        // Ending the files of the folder would end this very step.
        let own = std::env::current_exe().context("cannot read the step's own executable")?;
        if SHIPPED_FILE_NAMES
            .iter()
            .any(|name| install_dir::same_file(&own, &dir.join(name)))
        {
            bail!("the step runs from a file of the install folder");
        }
        // Asked once: no step writes the folder in between.
        let ours = holds_the_app(dir);
        let daemon = dir.join(DAEMON);
        let daemon_grace = grace(step.daemon_grace_ms, DEFAULT_DAEMON_GRACE);
        let holder_grace = grace(step.holder_grace_ms, DEFAULT_HOLDER_GRACE);
        let image_grace = grace(step.image_grace_ms, DEFAULT_IMAGE_GRACE);

        // Stage 0: what an earlier update moved aside and nothing runs now. Only the
        // relay's name is ever moved aside in this folder (stage 6), so only its
        // copies are the app's to sweep, whatever else the folder holds.
        sweep_retired(dir, &[RELAY]);
        // Stage 1: the GUI, asked to close the way a session end does.
        install_dir::shut_down_gui_images(&[dir.join(GUI)]).context("cannot close the GUI")?;
        // Stages 1b to 2a run under every instance's report lock, so a daemon's
        // placement of its copy cannot land between a cut and the end of the processes.
        let mut cut_dirs: Vec<PathBuf> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        let locks = instance_locks();
        let cut = with_locks(&locks, &mut skipped, &mut || {
            cut_and_end_daemons(&daemon, dir, daemon_grace, &mut cut_dirs, lines)
        });
        lines.extend(
            skipped
                .into_iter()
                .map(|name| format!("report_lock=skipped:{name}")),
        );
        cut?;
        // Stage 2b: the copies the cut left go even while a process runs one; the
        // file keeps another name, so only a name is removed.
        for cut_dir in &cut_dirs {
            sweep_retired(cut_dir, &[REPORT_EXE_NAME]);
        }
        // Stage 3: the windows' processes.
        let mut windows = vec![dir.join(HOLDER)];
        if ours {
            windows.push(dir.join(OPEN_CONSOLE));
        }
        let rest = install_dir::end_image_processes(&windows, holder_grace)
            .context("cannot end the windows' processes")?;
        note_rest("the windows' processes", &rest);
        // Stage 4a: a relay an external CLI runs, by its name or a name it was moved
        // aside to.
        if mode == StopMode::Uninstall {
            let mut images = vec![dir.join(RELAY)];
            images.extend(retired_in(dir, &[RELAY]));
            let rest = install_dir::end_image_processes(&images, image_grace)
                .context("cannot end the relays")?;
            note_rest("the relays", &rest);
        }
        // Stage 5: what is still in the way.
        let left = left_in_the_way(dir, mode);
        if !left.is_empty() {
            lines.extend(left.into_iter().map(|name| format!("left={name}")));
            return Ok(LEFT);
        }
        // Stage 6: the relay's name, which an external CLI reaches, is freed.
        let left = free_relay_name(dir, mode, image_grace)?;
        let found = !left.is_empty();
        lines.extend(left.into_iter().map(|name| format!("left={name}")));
        Ok(if found { LEFT } else { DONE })
    }

    /// Stages 1b and 2: what runs the daemon is chosen before a name outside the
    /// folder is cut off, and ended after. Stage 2a repeats it for a daemon that had
    /// not placed its copy, or an earlier version's that does not take the lock.
    fn cut_and_end_daemons(
        daemon: &Path,
        dir: &Path,
        daemon_grace: Duration,
        cut_dirs: &mut Vec<PathBuf>,
        lines: &mut Vec<String>,
    ) -> Result<()> {
        let first = cut_off_links(
            HeldImages::of(daemon).context("cannot choose the daemon's processes")?,
            dir,
            REPORT_EXE_NAME,
        );
        record_cuts(first.outcome(), cut_dirs, lines);
        let rest = first
            .end(std::slice::from_ref(&daemon.to_path_buf()), daemon_grace)
            .context("cannot end the daemon's processes")?;
        note_rest("the daemon's processes", &rest);
        let second = cut_off_links(
            HeldImages::of(daemon).context("cannot choose the daemon's processes")?,
            dir,
            REPORT_EXE_NAME,
        );
        record_cuts(second.outcome(), cut_dirs, lines);
        if second.outcome().cut.is_empty() {
            drop(second);
        } else {
            let rest = second
                .end(std::slice::from_ref(&daemon.to_path_buf()), daemon_grace)
                .context("cannot end the daemon's processes")?;
            note_rest("the daemon's processes", &rest);
        }
        Ok(())
    }

    /// The lock file of each instance that has a folder now, by the folder's name.
    /// None when the host names no report base: nothing is placed then either.
    fn instance_locks() -> Vec<(String, PathBuf)> {
        let Some(base) = yagura_os::default_report_base_dir() else {
            return Vec::new();
        };
        let mut locks: Vec<(String, PathBuf)> = yagura_os::list_instances(&base)
            .unwrap_or_default()
            .iter()
            .map(|instance| {
                let name = yagura_os::instance_dir(&base, instance)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (name, report_lock_path(&base, instance))
            })
            .collect();
        // A fixed order of taking is what keeps two steps from waiting on each other.
        locks.sort();
        locks
    }

    /// Runs `f` holding the lock of each of `locks`, taken in order and all let go
    /// when `f` returns. A lock that cannot be taken is skipped by name (it is not
    /// a reason to stop: the daemon does not place where it cannot lock either).
    fn with_locks<R>(
        locks: &[(String, PathBuf)],
        skipped: &mut Vec<String>,
        f: &mut dyn FnMut() -> R,
    ) -> R {
        let Some(((name, path), rest)) = locks.split_first() else {
            return f();
        };
        // `f` does not run when the lock is refused, so it is still ours to run.
        match with_report_lock(path, LockMode::Exclusive, || with_locks(rest, skipped, f)) {
            Ok(done) => done,
            Err(error) => {
                eprintln!("{error}; going on without the lock of {name}");
                skipped.push(name.clone());
                with_locks(rest, skipped, f)
            }
        }
    }

    /// Whether `dir` holds a file only the app ships: the folder is the app's, so
    /// the names other distributions ship too may be ended in it.
    fn holds_the_app(dir: &Path) -> bool {
        APP_ONLY_FILE_NAMES
            .iter()
            .any(|name| dir.join(name).exists())
    }

    /// Says on the error output which processes an end could not finish; the
    /// files they hold are named by stage 5.
    fn note_rest(what: &str, rest: &TreeEndRest) {
        if *rest != TreeEndRest::default() {
            eprintln!(
                "{what}: could not be sent to {:?}, did not end in time {:?}, could not be waited for {}",
                rest.unsent, rest.unended, rest.unwaited
            );
        }
    }

    fn grace(milliseconds: Option<u64>, default: Duration) -> Duration {
        milliseconds.map_or(default, Duration::from_millis)
    }

    /// Notes what a cut did: the folders its copies were left in (their
    /// `.old-<n>` names are removed at stage 2b), and each name that stayed as it
    /// was, in the result file and with its reason on the error output.
    fn record_cuts(cut: &CutOff, cut_dirs: &mut Vec<PathBuf>, lines: &mut Vec<String>) {
        let mut note_dir = |path: &Path| {
            if let Some(parent) = path.parent()
                && !cut_dirs.iter().any(|known| known == parent)
            {
                cut_dirs.push(parent.to_path_buf());
            }
        };
        for path in &cut.cut {
            note_dir(path);
        }
        for uncut in &cut.uncut {
            eprintln!(
                "cannot cut off {}: {:?}",
                uncut.path.display(),
                uncut.reason
            );
            // The name was moved aside and nothing took its place: its copy is
            // nobody's to start, so it is swept like the others.
            if uncut.reason == UncutReason::NotPlacedNotRestored {
                note_dir(&uncut.path);
            }
            let line = format!("uncut={}", uncut.path.display());
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
    }

    /// The names of the folder's files that stand in the way of being written
    /// (an install) or deleted (an uninstall): a file that cannot be opened for it.
    /// An update's relay is not asked: stage 6 moves its name aside. No `.old-<n>`
    /// copy is asked here: only stage 6 moves a name aside in this folder (the
    /// relay's), and it names what it cannot remove.
    fn left_in_the_way(dir: &Path, mode: StopMode) -> Vec<String> {
        let uninstall = mode == StopMode::Uninstall;
        let files: Vec<PathBuf> = SHIPPED_FILE_NAMES
            .iter()
            .filter(|name| uninstall || **name != RELAY)
            .map(|name| dir.join(name))
            .collect();
        let mut left: Vec<String> = Vec::new();
        for path in files.iter().filter(|path| path.exists()) {
            let free = if uninstall {
                install_dir::can_delete(path)
            } else {
                install_dir::can_write(path)
            };
            if free {
                continue;
            }
            let running = install_dir::select_image_processes(std::slice::from_ref(path))
                .map(|chosen| chosen.iter().map(ChosenProcess::pid).collect::<Vec<_>>());
            eprintln!(
                "{} is in the way; processes running it: {running:?}",
                path.display()
            );
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            if let Some(name) = name
                && !left.contains(&name)
            {
                left.push(name);
            }
        }
        left
    }

    /// Moves the relay's name aside (or, in an uninstall, aside and out), so an
    /// external CLI that starts the relay from it meets no file. The names left
    /// in the way are returned.
    fn free_relay_name(dir: &Path, mode: StopMode, image_grace: Duration) -> Result<Vec<String>> {
        let relay = dir.join(RELAY);
        if mode != StopMode::Uninstall {
            return match retired_files::move_aside(&relay) {
                Ok(_) => {
                    sweep_retired(dir, &[RELAY]);
                    Ok(Vec::new())
                }
                Err(error) => {
                    eprintln!("cannot move the relay's name aside: {error}");
                    Ok(vec![RELAY.to_string()])
                }
            };
        }
        // The processes that run the name are chosen before it changes, so what
        // starts in the gap and what runs the moved file are ended alike.
        let moved = HeldImages::of(&relay)
            .context("cannot choose the relay's processes")?
            .rename_with(retired_files::move_aside);
        let retired = match moved.outcome() {
            Ok(retired) => retired.clone(),
            Err(error) => {
                eprintln!("cannot move the relay's name aside: {error}");
                return Ok(vec![RELAY.to_string()]);
            }
        };
        match &retired {
            Some(retired) => match moved.end(std::slice::from_ref(retired), image_grace) {
                Ok(rest) => note_rest("the relays", &rest),
                Err(error) => eprintln!("cannot end the relay's processes: {error}"),
            },
            None => drop(moved),
        }
        sweep_retired(dir, &[RELAY]);
        let mut left = retired_in(dir, &[RELAY])
            .into_iter()
            .filter_map(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .collect::<Vec<_>>();
        if left.is_empty() {
            return Ok(left);
        }
        // Something still runs the moved file: the name goes back, so an uninstall
        // that stops here leaves the relay as it was found.
        if let Some(retired) = retired
            && retired.exists()
        {
            match retired_files::move_back(&retired, &relay) {
                Ok(()) => {
                    let moved_name = retired
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    left.retain(|name| Some(name) != moved_name.as_ref());
                    left.push(RELAY.to_string());
                }
                Err(error) => eprintln!("cannot put the relay's name back: {error}"),
            }
        }
        Ok(left)
    }

    /// The `<name>.old-<n>` files of `names` in `dir`; a folder that cannot be read
    /// has none to name.
    fn retired_in(dir: &Path, names: &[&str]) -> Vec<PathBuf> {
        retired_files::list_retired(dir, names).unwrap_or_default()
    }

    /// Removes the `.old-<n>` copies of `names` in `dir` that can be removed: one
    /// no process runs, or one whose file keeps another name.
    fn sweep_retired(dir: &Path, names: &[&str]) {
        if let Err(error) = retired_files::remove_retired(dir, names) {
            eprintln!(
                "cannot sweep the retired copies in {}: {error}",
                dir.display()
            );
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
    ///
    /// Each registration that may remain (one that could not be read, could not be
    /// removed or was still there on a second read) is told by `unremoved=` (the
    /// profile's display name, once) and `unremoved-row=`, and ends the step with
    /// [`REFUSED`].
    async fn unregister(step: &InstallerStep, lines: &mut Vec<String>) -> Result<u8> {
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
        let mut left: Vec<(&InstanceNamespace, LeftRegistration)> = Vec::new();
        for instance in &instances {
            let config = registration_config(instance, &bridge, profiles_base.as_deref(), &cwd);
            let removal = remove_rows_registering(&config, &bridge_text).await;
            if removal.removed > 0 {
                removed_for.push(instance);
            }
            left.extend(removal.left.into_iter().map(|row| (instance, row)));
        }
        let _ = std::fs::remove_dir(cwd.path());

        if let Some(report_base) = report_base {
            remove_report_copies(&report_base, &instances, &removed_for, materials);
        }
        record_left(&left, lines);
        Ok(if left.is_empty() { DONE } else { REFUSED })
    }

    /// Notes each registration that may remain: the display names (the installer
    /// shows these, each once, in the order they first appear) and one row per
    /// registration with its instance, profile and reason (for the log).
    fn record_left(left: &[(&InstanceNamespace, LeftRegistration)], lines: &mut Vec<String>) {
        let mut names: Vec<&str> = Vec::new();
        for (_, row) in left {
            if let Some(name) = row.display_name.as_deref()
                && !names.contains(&name)
            {
                names.push(name);
            }
        }
        lines.extend(names.into_iter().map(|name| format!("unremoved={name}")));
        // The default instance has no id; a name for it is only a label here.
        lines.extend(left.iter().map(|(instance, row)| {
            format!(
                "unremoved-row={} {}: {}",
                instance.id().unwrap_or("default"),
                row.profile.as_deref().unwrap_or("-"),
                row.reason
            )
        }));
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
            sweep_retired(&dir, &[REPORT_EXE_NAME]);
        }
    }
}
