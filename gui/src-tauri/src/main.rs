//! Binary entry point for the yagura GUI.
//!
//! Everything beyond assembling the Tauri application lives in the
//! `yagura_gui` library.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context;
use tauri::{App, Manager, RunEvent, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_notification::NotificationExt;
#[cfg(windows)]
use yagura_os::InstanceNamespace;
#[cfg(windows)]
use yagura_os::desktop_notice::{
    NOTICE_ACTIVATOR_CLSID, NoticeActivator, NoticeHandler, NoticeRoute, NoticeRouteFacts,
};
use yagura_os::gui_presence::{self, GuiPresenceOutcome};
#[cfg(windows)]
use yagura_os::gui_presence::{HoldReport, HoldReporter, TryHold};

use yagura_gui::attention::{AttentionState, DesktopNoticeGate, MAIN_WINDOW_LABEL};
#[cfg(windows)]
use yagura_gui::attention::{DesktopNoticeLaunch, DesktopNoticeTarget};
use yagura_gui::connection_pool::ConnectionPool;
#[cfg(windows)]
use yagura_gui::foreground::GuiEnd;
use yagura_gui::foreground::{self, PendingDesktopNotice};
#[cfg(windows)]
use yagura_gui::instance::InstanceResolution;
use yagura_gui::instance::{self, StartupContext};
#[cfg(windows)]
use yagura_gui::single_gui::GuiPresenceStatus;
use yagura_gui::single_gui::{self, SingleGui};
use yagura_gui::{commands, config_paths, daemon_supervisor, window_list_poll};

fn main() -> anyhow::Result<()> {
    // Read before anything else: COM waits for the activator to register,
    // and a reporter's handles must not reach another child.
    #[cfg(windows)]
    let mut notice_child = match read_start() {
        Start::NoticeActivator => {
            run_notice_activator();
            return Ok(());
        }
        Start::ForNotice(child) => Some(child),
        Start::Plain => None,
    };

    // The only place this process reads `YAGURA_INSTANCE` / `YAGURA_STORE_DB`
    // / the configuration and data base directories: every command and
    // background task reaches the result through the managed `StartupContext`
    // instead of reading the environment a second time. Resolved before the
    // Tauri application exists, because the main window's WebView data
    // location depends on the instance.
    let config_base = yagura_os::default_config_base_dir();
    let data_base = yagura_os::default_data_base_dir();
    let startup = StartupContext::resolve_from(
        std::env::var_os("YAGURA_INSTANCE").as_deref(),
        std::env::var_os("YAGURA_STORE_DB").as_deref(),
        config_base.clone(),
        // The daemon makes the same check before it serves; a GUI that fails
        // it neither connects to nor starts one.
        yagura_os::peer_capture::check_peer_capture_available(),
    );

    // Decided before any window or Dock icon exists, so a later start of the
    // same instance can end without showing anything. Unix serves later
    // starts on Tauri's runtime, the one the application's tasks use.
    let single_gui = match startup.resolution() {
        Ok(namespace) => {
            #[cfg(windows)]
            let decided = match notice_child.as_mut() {
                Some(child) => hold_for_notice(namespace, child),
                None => claim_presence(namespace),
            };
            #[cfg(not(windows))]
            let decided = claim_presence(namespace);
            match decided {
                Some(single_gui) => single_gui,
                None => return Ok(()),
            }
        }
        Err(_) => SingleGui::without_instance(),
    };
    #[cfg(windows)]
    let pending = PendingDesktopNotice::new(
        notice_child
            .as_mut()
            .and_then(|child| notice_target(child.launch.take(), startup.resolution())),
    );
    #[cfg(not(windows))]
    let pending = PendingDesktopNotice::default();
    #[cfg(windows)]
    let gui_end = Arc::new(GuiEnd::default());
    #[cfg(windows)]
    let exit_end = Arc::clone(&gui_end);
    let own_namespace = startup.resolution().as_ref().ok().cloned();

    // Skipping these (and the window-list poll) on a resolution failure is an
    // optimization against pointless writes and background work for an
    // instance this process must not act as, not the guarantee that a failure
    // stays inert -- that guarantee is `ensure_default_*_in` requiring an
    // `InstanceNamespace` it cannot construct on its own. Seeded before any
    // daemon connect/spawn, so a freshly installed config root already has a
    // playbook when the daemon reads it.
    let acts_as_instance = if let (Some(base), Ok(namespace)) =
        (config_base.as_deref(), startup.resolution().as_ref())
    {
        config_paths::ensure_default_playbook_in(base, namespace);
        config_paths::ensure_default_tickets_in(base, namespace);
        true
    } else {
        false
    };
    let webview_store = prepare_webview_store(&startup, data_base.as_deref());

    // The pool is the only handle the commands get: a single `IpcClient` would
    // be one connection, and one connection serves at most one window.
    let pool = Arc::new(ConnectionPool::new());
    let poll_pool = Arc::clone(&pool);
    let supervisor_pool = Arc::clone(&pool);

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Arc::clone(pool.frames()))
        .manage(pool)
        .manage(single_gui)
        .manage(Mutex::new(DesktopNoticeGate::new()))
        .manage(commands::LastDesktopNoticeAvailability::default())
        .manage(pending)
        .on_window_event(|window, event| {
            if window.label() == MAIN_WINDOW_LABEL && matches!(event, WindowEvent::Focused(true)) {
                commands::main_window_returned_to_front(window.app_handle());
            }
        })
        .setup(move |app| {
            // Decided once, before any notice can be shown.
            #[cfg(windows)]
            let route = notice_route(app);
            #[cfg(windows)]
            app.manage(route);
            create_main_window(app, &webview_store)?;
            // Registered once: the plugin keeps Rust handlers across page
            // loads and calls every one registered.
            let notices = app.handle().clone();
            if let Err(error) = app
                .notification()
                .on_action(move |performed| foreground::open_desktop_notice(&notices, performed))
            {
                eprintln!("failed to listen for clicks on desktop notices: {error}");
            }
            // Requests that came before the window existed are answered now.
            let single = app.state::<SingleGui>();
            single.attach(single_gui::raise_on_main_thread(
                app.handle().clone(),
                own_namespace.clone(),
            ));
            single.announce_loss_to(app.handle().clone());
            #[cfg(windows)]
            {
                if let Some(child) = notice_child.take() {
                    report_shown(app, child);
                }
                let activator = own_namespace
                    .as_ref()
                    .filter(|_| route == NoticeRoute::Com)
                    .and_then(|own| register_activator(app, own, &gui_end));
                app.manage(Mutex::new(activator));
            }

            if acts_as_instance {
                tauri::async_runtime::spawn(window_list_poll::run_window_list_poll(
                    poll_pool,
                    app.handle().clone(),
                ));
            }

            // A non-default instance gets a distinguishable title so the
            // taskbar and Alt+Tab tell the GUIs apart; every later title,
            // with the waiting count, is composed from the same state.
            let instance_id = startup.resolution().as_ref().ok().and_then(|ns| ns.id());
            let attention = startup_attention_state(app, instance_id);
            if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                let _ = window.set_title(&attention.title(0));
            }
            app.manage(attention);

            // The GUI owns every shortcut it handles; the browser's own keys
            // (print, find, ...) would open browser features inside the app.
            // A failure only leaves those keys working, so startup goes on.
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                let applied = window.with_webview(|webview| {
                    if let Err(error) =
                        yagura_os::webview::turn_off_browser_accelerator_keys(&webview.controller())
                    {
                        eprintln!("{error}");
                    }
                });
                if let Err(error) = applied {
                    eprintln!(
                        "failed to reach the main webview to turn off its browser keys: {error}"
                    );
                }
            }

            // A lone Alt would put the window into its menu mode, where it
            // answers the webview nothing until the next key or click.
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
                match window.hwnd() {
                    Ok(hwnd) => {
                        if let Err(error) =
                            yagura_os::webview::keep_lone_alt_out_of_menu_mode(hwnd.0 as isize)
                        {
                            eprintln!("{error}");
                        }
                    }
                    Err(error) => eprintln!("failed to reach the main window's handle: {error}"),
                }
            }

            daemon_supervisor::install(app.handle(), supervisor_pool, &startup);
            app.manage(startup);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::attach_window,
            commands::list_windows,
            commands::list_detections,
            commands::list_profiles,
            commands::list_restore_candidates,
            commands::get_daemon_health,
            commands::update_window_layout,
            commands::open_window,
            commands::close_window,
            commands::interrupt_window,
            commands::decide_approval,
            commands::sync_approvals,
            commands::rename_window,
            commands::send_chat,
            commands::broadcast_chat,
            commands::read_chat,
            commands::list_chat_rooms,
            commands::clear_chat_room,
            commands::delete_chat_room,
            commands::list_plans,
            commands::get_plan,
            commands::delete_plan,
            commands::set_task_assignment,
            commands::clear_task_assignment,
            commands::set_plan_owner,
            commands::approve_plan,
            commands::mark_plan_seen,
            commands::list_ticket_workspaces,
            commands::list_tickets,
            commands::get_ticket,
            commands::list_roles,
            commands::save_roles,
            commands::list_model_choices,
            commands::save_model_aliases,
            commands::set_profile_enabled,
            commands::get_profile_detail,
            commands::set_profile_command,
            commands::get_approval_settings,
            commands::set_auto_approve,
            commands::set_plan_approval_required,
            commands::list_mcp_registrations,
            commands::run_mcp_registration,
            commands::send_window_input,
            commands::next_frames,
            commands::set_window_palette,
            commands::set_default_palettes,
            commands::set_window_visible,
            commands::copy_window_selection,
            commands::clear_window_selection,
            commands::resize,
            commands::load_keymap,
            commands::keymap_file_path,
            commands::save_keymap,
            commands::load_themes,
            commands::reconnect_daemon,
            commands::get_recovery_status,
            commands::get_daemon_connection,
            commands::get_daemon_compatibility,
            commands::set_attention_summary,
            commands::show_desktop_notice,
            commands::take_pending_desktop_notice,
            commands::get_desktop_notice_availability,
            commands::get_gui_presence,
            commands::set_main_window_min_size
        ])
        .build(tauri::generate_context!())
        .context("failed to build the yagura GUI")?;

    app.run(move |app, event| match event {
        // The only event that says the event loop ends; the process exits
        // right after, so nothing here waits: not the presence, and not the
        // activator, whose clicks may be waiting for this thread.
        RunEvent::Exit => {
            #[cfg(windows)]
            {
                exit_end.end();
                if let Some(activator) = app.try_state::<Mutex<Option<NoticeActivator>>>()
                    && let Some(activator) = activator
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take()
                {
                    activator.end();
                }
            }
            if let Some(single_gui) = app.try_state::<SingleGui>() {
                single_gui.end();
            }
        }
        // Opening the app from Finder or the Dock starts no second process.
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => foreground::bring_main_forward(app, None),
        _ => {}
    });
    Ok(())
}

/// Claims the GUI presence of `namespace`: the state of the GUI that goes on,
/// or `None` when another GUI of the instance was asked to come forward and
/// this start ends.
fn claim_presence(namespace: &yagura_os::InstanceNamespace) -> Option<SingleGui> {
    match gui_presence::claim(namespace, tauri::async_runtime::handle().inner()) {
        GuiPresenceOutcome::Holder(presence) => Some(SingleGui::holder(presence)),
        GuiPresenceOutcome::Delivered => None,
        GuiPresenceOutcome::Unavailable(error) => {
            eprintln!("this GUI runs without its instance's GUI presence: {error}");
            Some(SingleGui::unavailable(&error))
        }
    }
}

/// How this process was started.
#[cfg(windows)]
enum Start {
    /// By COM, to serve the desktop notice activator.
    NoticeActivator,
    /// By a process that received a click, to show the notice's target.
    ForNotice(NoticeChild),
    /// Any other way.
    Plain,
}

/// A GUI started to show a clicked notice's target.
#[cfg(windows)]
struct NoticeChild {
    /// How it reports to the process that started it, if that passed one.
    reporter: Option<HoldReporter>,
    /// The launch it was given, until it is read.
    launch: Option<String>,
}

#[cfg(windows)]
fn read_start() -> Start {
    let mut args: Vec<OsString> = std::env::args_os().collect();
    match args.get(1).and_then(|arg| arg.to_str()) {
        Some(foreground::NOTICE_ACTIVATOR_ARG) => Start::NoticeActivator,
        Some(foreground::OPEN_DESKTOP_NOTICE_ARG) => {
            let reporter = HoldReporter::from_args(&args);
            if reporter.is_some() {
                args.pop();
            }
            let launch = match args.as_slice() {
                [_, _, launch] => launch.to_str().map(str::to_owned),
                _ => None,
            };
            Start::ForNotice(NoticeChild { reporter, launch })
        }
        _ => Start::Plain,
    }
}

/// Holds the presence of `namespace` for a GUI started for a notice, which
/// never asks a holder to come forward: the process that started it hands
/// the target to that holder itself. `None` when another GUI holds it and
/// this start ends.
#[cfg(windows)]
fn hold_for_notice(namespace: &InstanceNamespace, child: &mut NoticeChild) -> Option<SingleGui> {
    match gui_presence::try_hold(namespace) {
        TryHold::Held(presence) => Some(SingleGui::holder(presence)),
        TryHold::HeldElsewhere => {
            if let Some(reporter) = child.reporter.take() {
                reporter.report(HoldReport::HeldElsewhere);
            }
            None
        }
        TryHold::Unavailable(error) => {
            eprintln!("this GUI runs without its instance's GUI presence: {error}");
            Some(SingleGui::unavailable(&error))
        }
    }
}

/// The target of the launch a GUI was started with, when it is a notice of
/// the instance this process resolved from its environment.
#[cfg(windows)]
fn notice_target(
    launch: Option<String>,
    resolution: &InstanceResolution,
) -> Option<DesktopNoticeTarget> {
    let launch = launch.as_deref().and_then(DesktopNoticeLaunch::parse);
    match (launch, resolution) {
        (Some(launch), Ok(namespace)) if launch.instance.as_deref() == namespace.id() => {
            Some(launch.target)
        }
        _ => {
            eprintln!("this GUI was started for a desktop notice it cannot follow; it opens as is");
            None
        }
    }
}

/// Shows the main window of a GUI started for a notice in front, then tells
/// the process that started it, whose click waits for that.
#[cfg(windows)]
fn report_shown(app: &App, child: NoticeChild) {
    foreground::bring_main_forward(app.handle(), None);
    let held = app.state::<SingleGui>().status() == Some(GuiPresenceStatus::Holder);
    let in_front = foreground::main_window_in_front(app.handle());
    eprintln!(
        "this GUI started for a desktop notice is shown (held: {held}, in front: {in_front})"
    );
    if let Some(reporter) = child.reporter {
        reporter.report(HoldReport::Shown { held });
    }
}

/// The route of this GUI's notices, from the registration the installer
/// made for the Start menu shortcut named after the product.
#[cfg(windows)]
fn notice_route(app: &App) -> NoticeRoute {
    let product = app
        .config()
        .product_name
        .clone()
        .unwrap_or_else(|| app.package_info().name.clone());
    let route = match NoticeRouteFacts::read(&product) {
        Ok(facts) => NoticeRoute::decide(&facts),
        Err(error) => {
            eprintln!("failed to read how desktop notices are registered: {error}");
            NoticeRoute::PowerShellInProcess
        }
    };
    eprintln!("desktop notices take the {route:?} route");
    route
}

/// Registers the activator that receives clicks on this GUI's notices, for a
/// GUI that holds the presence of `own`.
#[cfg(windows)]
fn register_activator(
    app: &App,
    own: &InstanceNamespace,
    end: &Arc<GuiEnd>,
) -> Option<NoticeActivator> {
    if app.state::<SingleGui>().status() != Some(GuiPresenceStatus::Holder) {
        return None;
    }
    let handle = app.handle().clone();
    let own = own.clone();
    let end = Arc::clone(end);
    let handler: NoticeHandler = Arc::new(move |invoked_args: &str| {
        foreground::on_notice_activated(&handle, &own, &end, invoked_args);
    });
    match NoticeActivator::register(&NOTICE_ACTIVATOR_CLSID, handler) {
        Ok(activator) => Some(activator),
        Err(error) => {
            eprintln!("failed to register the desktop notice activator: {error}");
            None
        }
    }
}

/// Serves the activator in a process COM started for a click, handing each
/// click to its instance's GUI, until COM releases it. Never becomes a GUI.
#[cfg(windows)]
fn run_notice_activator() {
    let handler: NoticeHandler = Arc::new(|invoked_args: &str| {
        foreground::hand_notice_on(invoked_args);
    });
    if let Err(error) =
        NoticeActivator::serve_until_released(&NOTICE_ACTIVATOR_CLSID, handler, || {})
    {
        eprintln!("the desktop notice activator did not serve: {error}");
    }
}

/// The attention state with the title stem read at run time from the main
/// window rather than hardcoded. A `title()` failure falls back to the title
/// `tauri.conf.json` gives the window (degrade and continue).
fn startup_attention_state(app: &App, instance_id: Option<&str>) -> AttentionState {
    let stem = app
        .get_webview_window(MAIN_WINDOW_LABEL)
        .and_then(|window| window.title().ok())
        .or_else(|| {
            app.config()
                .app
                .windows
                .iter()
                .find(|window| window.label == MAIN_WINDOW_LABEL)
                .map(|window| window.title.clone())
        })
        .unwrap_or_else(|| app.package_info().name.clone());
    AttentionState::new(&stem, instance_id)
}

/// Where the main window's WebView keeps its data. Both halves are `None`
/// for the default instance, which leaves the location to Tauri.
#[derive(Default)]
struct WebviewStore {
    directory: Option<PathBuf>,
    identifier: Option<[u8; 16]>,
    /// Set when this process has no store of its own: falling back to
    /// Tauri's location would read and write the default instance's data.
    ephemeral: bool,
}

impl WebviewStore {
    fn ephemeral() -> Self {
        Self {
            ephemeral: true,
            ..Self::default()
        }
    }
}

/// Derives the WebView store of the resolved instance and prepares what it
/// needs on disk before any window exists.
fn prepare_webview_store(startup: &StartupContext, data_base: Option<&Path>) -> WebviewStore {
    let Ok(namespace) = startup.resolution() else {
        return WebviewStore::ephemeral();
    };

    #[cfg(target_os = "macos")]
    {
        let identifier = instance::webview_data_store_identifier(namespace);
        if let (Some(identifier), Some(base)) = (identifier, data_base) {
            // The record only lets a cleanup tool find the store, so failing
            // to write it leaves the instance working.
            let dir = yagura_os::instance_dir(base, namespace);
            if let Err(error) = yagura_os::secure_owned_dir(base, &dir)
                .map_err(std::io::Error::other)
                .and_then(|()| instance::write_webview_store_record(&dir, identifier))
            {
                eprintln!(
                    "failed to record the webview data store in {}: {error}",
                    dir.display()
                );
            }
        }
        WebviewStore {
            identifier,
            ..WebviewStore::default()
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        let Some(base) = data_base else {
            return if namespace.is_default() {
                WebviewStore::default()
            } else {
                WebviewStore::ephemeral()
            };
        };
        let directory = instance::webview_data_directory(namespace, base);
        if let Some(dir) = &directory {
            // Narrowed like the daemon narrows the instance's directory; a
            // failure is reported and startup goes on, as the daemon does.
            if let Err(reason) = yagura_os::secure_owned_dir(base, dir) {
                eprintln!("{reason}; the webview data directory may not be owner-restricted");
            }
        }
        WebviewStore {
            directory,
            ..WebviewStore::default()
        }
    }
}

/// Creates the main window from its `tauri.conf.json` entry, which is not
/// created at startup so that the WebView store can be attached first.
fn create_main_window(app: &App, store: &WebviewStore) -> anyhow::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW_LABEL)
        .context("tauri.conf.json defines no main window")?;
    let mut builder = WebviewWindowBuilder::from_config(app, config)
        .context("failed to configure the main window")?;
    if let Some(directory) = &store.directory {
        builder = builder.data_directory(directory.clone());
    }
    if let Some(identifier) = store.identifier {
        builder = builder.data_store_identifier(identifier);
    }
    if store.ephemeral {
        builder = builder.incognito(true);
    }
    builder
        .build()
        .context("failed to create the main window")?;
    Ok(())
}
