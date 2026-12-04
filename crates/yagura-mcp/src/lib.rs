//! `yagura-mcp`: the relay a CLI starts as its MCP server.
//!
//! Owns no PTYs, child processes or MCP tools: it carries the CLI's JSON-RPC
//! lines to the daemon, which serves MCP, over the relay contract
//! ([`yagura_protocol::relay`]).

use std::ffi::OsStr;

use yagura_os::program::Platform;
use yagura_os::{
    InstanceIdError, InstanceNamespace, WindowSide, bridge_server_instance, bridge_server_name,
    is_bridge_server, resolve_instance_from, side_mark, window_side,
};
use yagura_protocol::ForInstanceArg;

pub mod relay;

/// What the relay is started with that decides whether it serves, and as
/// which instance. Each value is the variable or argument as given; an empty
/// value reads as absent wherever [`decide_service`] says so.
#[derive(Debug, Clone, Copy)]
pub struct RelayContext<'a> {
    /// Its `--for-instance` argument: the registration it was written for.
    pub for_instance: ForInstanceArg<'a>,
    /// `YAGURA_WINDOW_SERVER`: the window's mark.
    pub window_server: Option<&'a OsStr>,
    /// `YAGURA_INSTANCE`.
    pub instance: Option<&'a OsStr>,
    /// `YAGURA_MCP_BRIDGE`.
    pub bridge: Option<&'a OsStr>,
    /// Whether it holds window credentials
    /// ([`yagura_protocol::process_window_credentials`] gave some).
    pub window_credentials: bool,
    /// `YAGURA_WINDOW_HOST`: the side of the window's daemon.
    pub window_host: Option<&'a OsStr>,
}

/// Whether the relay serves, and as which instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Service {
    /// Serve as this instance: its daemon is the one to reach.
    Serve(InstanceNamespace),
    /// Stop without reaching any daemon.
    StepDown(StepDown),
}

/// Why the relay steps down. Every name carried is one
/// [`yagura_os::is_bridge_server`] accepts, so no rejected value is echoed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepDown {
    /// `--for-instance` is repeated, lacks its value, or names no
    /// registration.
    InvalidForInstance,
    /// The relay runs in a window whose instance cannot be read: an invalid
    /// `YAGURA_INSTANCE` or `YAGURA_WINDOW_SERVER`.
    InvalidWindow,
    /// The window belongs to a daemon of the other side, which this relay
    /// cannot reach, or its side mark names neither side.
    OtherSide {
        /// The window's side, when its mark names one.
        window: Option<Platform>,
    },
    /// The relay is another instance's registration than the window's.
    OtherInstance {
        /// The relay's own registration name.
        own: String,
        /// The registration name of the window's instance.
        window: String,
    },
}

impl std::fmt::Display for StepDown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidForInstance => f.write_str(
                "--for-instance must be given once with a registration name (yagura or yagura-<id>)",
            ),
            Self::InvalidWindow => {
                f.write_str("the instance of the window this relay runs in cannot be read")
            }
            Self::OtherSide {
                window: Some(window),
            } => write!(
                f,
                "this relay runs on the {} side, but the window belongs to a daemon of the {} side",
                side_mark(Platform::host()),
                side_mark(*window)
            ),
            Self::OtherSide { window: None } => f.write_str(
                "the side mark of the window this relay runs in names neither side, so its \
                 daemon cannot be reached",
            ),
            Self::OtherInstance { own, window } => write!(
                f,
                "this relay is the registration {own}, but the window belongs to {window}"
            ),
        }
    }
}

/// Decides whether the relay serves and as which instance, before it reaches
/// any daemon. In order:
///
/// 1. A malformed `--for-instance`, or one naming no registration, steps down.
/// 2. A side mark naming the other side, or neither side, steps down: the
///    window's daemon is not one this relay can reach. The own instance comes
///    from `--for-instance`, or else from `YAGURA_INSTANCE`.
/// 3. With `--for-instance` and none of the mark, the bridge variable and
///    window credentials, the relay is outside a window and serves.
/// 4. With `--for-instance` inside a window, the window's registration name is
///    built from `YAGURA_INSTANCE` (absent means the default instance, an
///    invalid one steps down); the mark's value is not read, since a daemon
///    that predates it leaves an outer window's value in place.
/// 5. Without `--for-instance`, a mark that is no registration name steps
///    down; otherwise the mark is the window's registration name.
/// 6. Without both, the relay serves `YAGURA_INSTANCE` as it always has.
///
/// In 4 and 5 the relay serves when the window's registration name is its own
/// and steps down otherwise. An empty value reads as absent, except
/// `YAGURA_INSTANCE` in 2, which is rejected like any invalid identifier.
///
/// # Errors
///
/// Returns the error [`resolve_instance_from`] gives for `YAGURA_INSTANCE`
/// when there is no `--for-instance` and it is not a valid identifier. A
/// rejected identifier never falls back to the default instance.
pub fn decide_service(context: &RelayContext<'_>) -> Result<Service, InstanceIdError> {
    let has_for_instance = !matches!(context.for_instance, ForInstanceArg::Absent);
    let registered = match context.for_instance {
        ForInstanceArg::Named(name) => match bridge_server_instance(name) {
            Some(own) => Some(own),
            None => return Ok(Service::StepDown(StepDown::InvalidForInstance)),
        },
        ForInstanceArg::Malformed => return Ok(Service::StepDown(StepDown::InvalidForInstance)),
        ForInstanceArg::Absent => None,
    };
    match window_side(context.window_host, Platform::host()) {
        WindowSide::Other(window) => {
            return Ok(Service::StepDown(StepDown::OtherSide {
                window: Some(window),
            }));
        }
        WindowSide::Unreadable => {
            return Ok(Service::StepDown(StepDown::OtherSide { window: None }));
        }
        WindowSide::Absent | WindowSide::Own => {}
    }
    let own = match registered {
        Some(own) => own,
        None => resolve_instance_from(context.instance)?,
    };
    let window_server = present(context.window_server);
    let window = if has_for_instance {
        let in_window = window_server.is_some()
            || present(context.bridge).is_some()
            || context.window_credentials;
        if !in_window {
            return Ok(Service::Serve(own));
        }
        match resolve_instance_from(present(context.instance)) {
            Ok(window) => bridge_server_name(window.id()),
            Err(_) => return Ok(Service::StepDown(StepDown::InvalidWindow)),
        }
    } else {
        let Some(mark) = window_server else {
            return Ok(Service::Serve(own));
        };
        match mark.to_str().filter(|mark| is_bridge_server(mark)) {
            Some(mark) => mark.to_owned(),
            None => return Ok(Service::StepDown(StepDown::InvalidWindow)),
        }
    };
    let own_name = bridge_server_name(own.id());
    if window == own_name {
        Ok(Service::Serve(own))
    } else {
        Ok(Service::StepDown(StepDown::OtherInstance {
            own: own_name,
            window,
        }))
    }
}

/// `value` unless it is empty: a CLI can only spell "unset" as empty.
fn present(value: Option<&OsStr>) -> Option<&OsStr> {
    value.filter(|value| !value.is_empty())
}
