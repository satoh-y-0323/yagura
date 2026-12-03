//! `yagura-mcp`: the relay a CLI starts as its MCP server.
//!
//! Owns no PTYs, child processes or MCP tools: it carries the CLI's JSON-RPC
//! lines to the daemon, which serves MCP, over the relay contract
//! ([`yagura_protocol::relay`]).

use std::ffi::OsStr;

use yagura_os::{InstanceIdError, default_endpoint, resolve_instance_from};

pub mod relay;

/// Names the daemon endpoint the relay reaches: the one of the instance
/// `instance_id` (the value of `YAGURA_INSTANCE`) names, or of the default
/// instance when it is `None`, for the user `user_id`.
///
/// The store-path override conflict is not checked: the relay never opens the
/// store.
///
/// # Errors
///
/// Returns the error [`resolve_instance_from`] gives when `instance_id` is not
/// a valid instance identifier. A rejected identifier never falls back to the
/// default instance's endpoint.
pub fn resolve_endpoint(
    instance_id: Option<&OsStr>,
    user_id: &str,
) -> Result<String, InstanceIdError> {
    let namespace = resolve_instance_from(instance_id)?;
    Ok(default_endpoint(user_id, &namespace))
}
