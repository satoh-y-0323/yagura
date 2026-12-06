//! `yagura-mcp`: the relay binary a CLI starts as its stdio MCP server.
//!
//! It resolves which daemon to reach and which window it runs in, then hands
//! its stdin and stdout to [`yagura_mcp::relay::run`]. The daemon is reached
//! through the operating-system boundary ([`yagura_os`]), so this binary has a
//! single `main` and no per-platform build of its own.

use std::process::ExitCode;

use yagura_mcp::relay::{self, RelayEnd};
use yagura_mcp::{RelayContext, Service, decide_service};
use yagura_os::{PeerAuth, PlatformIpc, default_endpoint};
use yagura_protocol::{
    INSTANCE_ENV, MCP_BRIDGE_ENV, WINDOW_HOST_ENV, WINDOW_SERVER_ENV, declaration_arg,
    for_instance_arg, process_window_credentials,
};

fn main() -> ExitCode {
    // The same decision the hook doors make: a partial or empty environment
    // pair is no claim, and `--credentials <path>` names the window otherwise.
    // `--profile <id>` names the profile whose registration or launch started
    // this relay, which the daemon matches against the window's.
    let args = yagura_protocol::process_args();
    let window = process_window_credentials(&args, yagura_os::open_regular_file);
    let declaration = declaration_arg(&args);

    let window_server = std::env::var_os(WINDOW_SERVER_ENV);
    let instance = std::env::var_os(INSTANCE_ENV);
    let bridge = std::env::var_os(MCP_BRIDGE_ENV);
    let window_host = std::env::var_os(WINDOW_HOST_ENV);
    let context = RelayContext {
        for_instance: for_instance_arg(&args),
        window_server: window_server.as_deref(),
        instance: instance.as_deref(),
        bridge: bridge.as_deref(),
        window_credentials: window.is_some(),
        window_host: window_host.as_deref(),
    };
    // A rejected identifier stops the relay here rather than letting it fall
    // back to the default instance's daemon. Stepping down happens before the
    // runtime exists, so the relay neither reads stdin nor dials a daemon.
    let namespace = match decide_service(&context) {
        Ok(Service::Serve(namespace)) => namespace,
        Ok(Service::StepDown(reason)) => {
            eprintln!("yagura-mcp: stepping down: {reason}");
            return ExitCode::FAILURE;
        }
        Err(err) => {
            eprintln!("yagura-mcp: failed to resolve {INSTANCE_ENV}: {err}");
            return ExitCode::FAILURE;
        }
    };
    // Fail-closed: without the user identifier there is no endpoint name to
    // reach the daemon on, so the relay stops rather than guessing one. The
    // relay is a client, so it never creates the Unix runtime directory; only
    // the daemon does.
    let user_id = match PlatformIpc::default().current_user_id() {
        Ok(user_id) => user_id,
        Err(err) => {
            eprintln!("yagura-mcp: failed to resolve the current user identifier: {err}");
            return ExitCode::FAILURE;
        }
    };
    // The instance that decided the service is the one reached.
    let endpoint = default_endpoint(&user_id, &namespace);

    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            eprintln!("yagura-mcp: failed to start the async runtime: {err}");
            return ExitCode::FAILURE;
        }
    };
    let end = runtime.block_on(relay::run(
        endpoint,
        window,
        declaration,
        tokio::io::stdin(),
        tokio::io::stdout(),
    ));
    // The stdin read may still be blocked in its thread; waiting for it would
    // keep a relay whose session ended alive until the CLI writes again.
    runtime.shutdown_background();
    match end {
        RelayEnd::InputClosed => ExitCode::SUCCESS,
        RelayEnd::OutputClosed | RelayEnd::SessionMismatch => ExitCode::FAILURE,
    }
}
