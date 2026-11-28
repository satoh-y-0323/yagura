//! Unix branch of [`crate::gui_presence`].
//!
//! The presence is the GUI's [`SocketListener`]: its lock, which the kernel
//! lets go when the process dies, and its socket, in one value. It is bound
//! only while the claim lock is held, so a start that holds the claim lock
//! never sees another start half-way through binding.

use std::io::{self, Read as _};
use std::marker::PhantomData;
use std::os::unix::net::UnixStream as BlockingStream;
use std::path::Path;

use tokio::net::UnixStream;

use super::{
    EndpointLock, SocketListener, UnixIpc, current_uid, in_private_dir, lock_endpoint_blocking,
    lock_file_blocking, peer_credential_uid, resolve_gui_endpoint_with,
};
use crate::gui_presence::{GuiPresence, GuiPresenceOutcome, Inbox, RaiseFn, Signal};
use crate::{InstanceNamespace, IpcTransport as _, OsError, PeerAuth as _};

/// The holder brought its main window forward.
const RAISED: u8 = b'R';
/// The holder could not hand the bringing forward to its main thread; it
/// still holds the presence.
const UNDELIVERED: u8 = b'U';

/// Unix branch of [`crate::gui_presence::claim`].
pub(crate) fn claim(
    namespace: &InstanceNamespace,
    runtime: &tokio::runtime::Handle,
) -> GuiPresenceOutcome {
    decide(namespace, runtime).unwrap_or_else(GuiPresenceOutcome::Unavailable)
}

fn decide(
    namespace: &InstanceNamespace,
    runtime: &tokio::runtime::Handle,
) -> Result<GuiPresenceOutcome, OsError> {
    let ipc = UnixIpc;
    let user = ipc.current_user_id()?;
    let xdg_runtime_dir = std::env::var_os("XDG_RUNTIME_DIR");
    let endpoint = resolve_gui_endpoint_with(
        &user,
        xdg_runtime_dir.as_deref(),
        &std::env::temp_dir(),
        namespace,
    )?;
    let mut claim_lock = ClaimLock {
        path: endpoint.claim_lock(),
    };
    loop {
        let claimed = claim_lock.take()?;
        let holder = match bind_or_reach(&ipc, endpoint.socket(), runtime, &claimed)? {
            Reached::Bound(listener) => {
                let (presence, inbox) = GuiPresence::new();
                runtime.spawn(serve(listener, inbox));
                return Ok(GuiPresenceOutcome::Holder(presence));
            }
            Reached::Holder(stream) => stream,
        };
        // The answer may take as long as the holder needs; other starts must
        // not wait on this one meanwhile.
        drop(claimed);
        if await_answer(holder, endpoint.socket())? {
            return Ok(GuiPresenceOutcome::Delivered);
        }
    }
}

/// The lock held while a start decides whether it binds the GUI's socket.
/// Never removed, so it outlives every holder.
struct ClaimLock<'a> {
    path: &'a Path,
}

impl ClaimLock<'_> {
    /// Blocks until this start holds the claim lock. The guard borrows `self`,
    /// so one start cannot hold the lock twice at once.
    fn take(&mut self) -> Result<ClaimGuard<'_>, OsError> {
        let path = self.path;
        let dir = path.parent().ok_or_else(|| {
            OsError::Security(format!("{} has no parent directory", path.display()))
        })?;
        loop {
            let lock = in_private_dir(dir, current_uid(), || lock_file_blocking(path))
                .map_err(|error| error.into_os_error(dir))?;
            // `None`: the file was replaced while this start waited; lock the
            // one the path names now.
            if let Some(lock) = lock {
                return Ok(ClaimGuard {
                    _lock: lock,
                    _claim: PhantomData,
                });
            }
        }
    }
}

/// The claim lock, held until dropped.
struct ClaimGuard<'a> {
    _lock: EndpointLock,
    _claim: PhantomData<&'a mut ()>,
}

enum Reached {
    /// This start bound the socket: it holds the presence.
    Bound(SocketListener),
    /// A connection to the GUI that holds the presence.
    Holder(BlockingStream),
}

/// Binds the GUI's socket, or connects to the GUI that holds it. Called with
/// the claim lock held, which is why a held lock with nothing listening can
/// only be a holder on its way out (or, on macOS, one whose backlog is full).
fn bind_or_reach(
    ipc: &UnixIpc,
    socket: &str,
    runtime: &tokio::runtime::Handle,
    _claimed: &ClaimGuard<'_>,
) -> Result<Reached, OsError> {
    loop {
        match runtime.block_on(ipc.bind(socket, ipc.endpoint_security()?)) {
            Ok(listener) => return Ok(Reached::Bound(listener)),
            Err(OsError::EndpointHeld(_)) => {}
            Err(error) => return Err(error),
        }
        match connect(socket)? {
            Some(stream) => return Ok(Reached::Holder(stream)),
            // Waits for the holder to let its lock go, then binds again.
            None => drop(lock_endpoint_blocking(Path::new(socket))?),
        }
    }
}

/// Connects to the holder at `socket`, which must belong to this user. `None`
/// when nothing accepts there.
fn connect(socket: &str) -> Result<Option<BlockingStream>, OsError> {
    loop {
        // A fresh socket each try: a connect cut short by a signal goes on
        // without this process on the old one.
        match BlockingStream::connect(socket) {
            Ok(stream) => {
                let server = peer_credential_uid(&stream).map(|uid| uid.to_string());
                crate::require_own_server(socket, server.as_deref(), &current_uid().to_string())?;
                return Ok(Some(stream));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(OsError::Io(error)),
        }
    }
}

/// Waits for the holder's answer: `true` once delivered, `false` when the
/// holder ended or died first, so the claim starts again.
fn await_answer(mut holder: BlockingStream, socket: &str) -> Result<bool, OsError> {
    let mut answer = [0u8; 1];
    loop {
        match holder.read(&mut answer) {
            Ok(0) => return Ok(false),
            Ok(_) => break,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::ConnectionReset => return Ok(false),
            Err(error) => return Err(OsError::Io(error)),
        }
    }
    match answer[0] {
        RAISED => Ok(true),
        UNDELIVERED => {
            tracing::info!(socket, "the running GUI could not be brought forward");
            Ok(true)
        }
        unknown => Err(OsError::Io(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the GUI at {socket} answered with the unknown code {unknown:#04x}"),
        ))),
    }
}

/// The holder's side: accepts other starts and answers them once the main
/// window has been brought forward, until the GUI ends or accepting fails.
async fn serve(listener: SocketListener, mut inbox: Inbox) {
    let ended = inbox.end_guard();
    // Declared after `ended`, so the presence's resource goes before the end
    // is reported, on every way out of this task.
    let mut listener = listener;
    let ipc = UnixIpc;
    let own_uid = current_uid();
    let mut requests = Requests::default();
    loop {
        tokio::select! {
            accepted = ipc.accept(&mut listener) => match accepted {
                Ok(connection) => {
                    if peer_credential_uid(&connection) == Some(own_uid) {
                        requests.waiting.push(connection);
                        requests.raise_if_due(&inbox);
                    }
                }
                Err(error) if ends_accepting(&error) => {
                    tracing::warn!(%error, "the GUI stopped accepting other starts");
                    break;
                }
                Err(error) => tracing::debug!(%error, "a start's connection failed"),
            },
            signal = inbox.recv() => match signal {
                Some(Signal::Attach(raise)) => {
                    requests.raise = Some(raise);
                    requests.raise_if_due(&inbox);
                }
                Some(Signal::RaiseDone(request)) => {
                    requests.finish(request);
                    requests.raise_if_due(&inbox);
                }
                Some(Signal::Exit) | None => break,
            },
        }
    }
    // A start waiting on a closed connection comes back to bind the socket
    // this frees.
    drop(listener);
    drop(requests);
    drop(ended);
}

/// The starts the holder has accepted and not answered yet.
#[derive(Default)]
struct Requests {
    /// Set once the main window exists.
    raise: Option<RaiseFn>,
    /// Accepted since the last bringing forward was handed on.
    waiting: Vec<UnixStream>,
    /// The request handed on and not finished yet, with the starts it answers.
    in_flight: Option<(u64, Vec<UnixStream>)>,
    last_request: u64,
}

impl Requests {
    /// Hands one bringing forward on for every start waiting, unless one is
    /// under way or there is no window yet.
    fn raise_if_due(&mut self, inbox: &Inbox) {
        let Some(raise) = &self.raise else {
            return;
        };
        if self.in_flight.is_some() || self.waiting.is_empty() {
            return;
        }
        self.last_request += 1;
        let starts = std::mem::take(&mut self.waiting);
        if raise(inbox.raise_done(self.last_request), None) {
            self.in_flight = Some((self.last_request, starts));
        } else {
            // Only these starts are told; one accepted later is answered by
            // the next request.
            tracing::warn!("the GUI could not hand bringing its window forward to the main thread");
            answer(starts, UNDELIVERED);
        }
    }

    /// Answers the starts of `request`; a mark of an earlier request is stale.
    fn finish(&mut self, request: u64) {
        match self.in_flight.take() {
            Some((in_flight, starts)) if in_flight == request => answer(starts, RAISED),
            other => self.in_flight = other,
        }
    }
}

/// Writes `code` to each start and closes its connection. A fresh connection
/// has room for one byte, so the write does not wait; a start that went away
/// meanwhile needs no answer.
fn answer(starts: Vec<UnixStream>, code: u8) {
    for start in starts {
        let _ = start.try_write(&[code]);
    }
}

/// Whether an accept that failed with `error` ends accepting.
///
/// The errors `accept(2)` reports for one connection alone (Linux reports
/// pending network errors of the new socket this way) let accepting go on.
/// Running out of descriptors or memory (`EMFILE`, `ENFILE`, `ENOMEM`,
/// `ENOBUFS`), a broken listener and an unknown error end it: accepting again
/// would meet the same error at once, with the connection still queued.
fn ends_accepting(error: &OsError) -> bool {
    let OsError::Io(error) = error else {
        return true;
    };
    !error.raw_os_error().is_some_and(fails_one_connection)
}

fn fails_one_connection(errno: i32) -> bool {
    #[cfg(target_os = "linux")]
    if errno == libc::ENONET {
        return true;
    }
    // `EWOULDBLOCK` is `EAGAIN` on Linux and macOS.
    matches!(
        errno,
        libc::ECONNABORTED
            | libc::EINTR
            | libc::EAGAIN
            | libc::EPERM
            | libc::EPROTO
            | libc::ENETDOWN
            | libc::ENOPROTOOPT
            | libc::EHOSTDOWN
            | libc::EHOSTUNREACH
            | libc::EOPNOTSUPP
            | libc::ENETUNREACH
    )
}
