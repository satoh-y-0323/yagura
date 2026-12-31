//! The start of a pseudoconsole's host (`OpenConsole.exe`), followed to its end.
//!
//! `CreatePseudoConsole` returns while the host still starts. The host already
//! takes clients then, before it knows that it serves a pseudoconsole
//! (microsoft/terminal#20970). A client it takes too early is given a console
//! that never reads its input, and nothing puts that right later. So no child
//! may be started on the console before the host is ready.
//!
//! The host says so in one way: its first thread, which sets it up, ends when
//! that has succeeded, and ends the process when it has failed. This is how the
//! bundled version works and not something its interface promises. The tests
//! below hold the bundled version to it.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::Wdk::System::Threading::{
    NtQueryInformationProcess, NtQueryInformationThread, ProcessImageInformation,
    ThreadQuerySetWin32StartAddress,
};
use windows::Win32::Foundation::{
    HANDLE, NTSTATUS, RtlNtStatusToDosError, STATUS_NO_MORE_ENTRIES, WAIT_FAILED, WAIT_OBJECT_0,
};
use windows::Win32::System::Console::HPCON;
use windows::Win32::System::Threading::{
    GetExitCodeThread, INFINITE, THREAD_QUERY_INFORMATION, THREAD_SYNCHRONIZE,
    WaitForMultipleObjects, WaitForSingleObject,
};

use super::command_line::win32_error_to_io;

/// What an `HPCON` of `conpty.dll` points at. `winconpty.h` calls the layout
/// part of an ABI shared with the rest of the operating system.
#[repr(C)]
struct PseudoConsole {
    signal: HANDLE,
    reference: HANDLE,
    host: HANDLE,
}

/// `SECTION_IMAGE_INFORMATION`, of which only the entry point is read.
#[repr(C)]
#[derive(Default)]
struct SectionImageInformation {
    entry_point: usize,
    rest: [usize; 7],
}

const _: () = assert!(size_of::<SectionImageInformation>() == 64);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtGetNextThread(
        process: HANDLE,
        thread: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> NTSTATUS;
}

/// Blocks until the host of `console` is ready for its first client.
///
/// There is no time limit here. A host that neither gets ready nor ends is
/// ended with the holder, once the daemon gives up on the window.
///
/// # Errors
///
/// Returns an error when the host ended instead, or when its threads cannot be
/// read. No child may be started on the console then.
///
/// # Safety
///
/// `console` must come from the bundled `conpty.dll` and stay open for the call.
pub(super) unsafe fn wait_until_ready(console: HPCON) -> io::Result<()> {
    // SAFETY: this function's contract is the callee's.
    let host = unsafe { host(console) };
    if let Some(thread) = first_thread(host)? {
        // SAFETY: both handles are valid for the call: `thread` is owned here,
        // `host` by the open console.
        let ended = unsafe { WaitForMultipleObjects(&[raw(&thread), host], false, INFINITE) };
        if ended == WAIT_FAILED {
            return Err(io::Error::last_os_error());
        }
        // A host that is ready ends this thread with 0. The thread of a host
        // that fails or is ended has another code, which can be seen a moment
        // before the end of the process.
        let mut code = 0_u32;
        // SAFETY: `thread` is valid and the out-parameter is live.
        unsafe { GetExitCodeThread(raw(&thread), &mut code) }
            .map_err(|error| win32_error_to_io(&error))?;
        if code != 0 {
            return Err(host_ended());
        }
    }
    // SAFETY: `host` is valid while the console is open.
    if unsafe { WaitForSingleObject(host, 0) } == WAIT_OBJECT_0 {
        return Err(host_ended());
    }
    Ok(())
}

/// The process that hosts `console`, valid for as long as `console` is open.
///
/// # Safety
///
/// `console` must come from the bundled `conpty.dll` and be open.
unsafe fn host(console: HPCON) -> HANDLE {
    // SAFETY: per this function's contract `console` points at the library's
    // open console.
    unsafe { (*(console.0 as *const PseudoConsole)).host }
}

fn host_ended() -> io::Error {
    io::Error::other("the console host ended while it started")
}

/// The thread `process` started with, or `None` when it has ended and nothing
/// holds a handle to it. Told by its start address, the program's entry point:
/// the loader and the program start their own threads elsewhere.
fn first_thread(process: HANDLE) -> io::Result<Option<OwnedHandle>> {
    let mut image = SectionImageInformation::default();
    // SAFETY: the buffer is live, writable and of the size passed.
    nt(unsafe {
        NtQueryInformationProcess(
            process,
            ProcessImageInformation,
            std::ptr::from_mut(&mut image).cast::<c_void>(),
            size_of::<SectionImageInformation>() as u32,
            std::ptr::null_mut(),
        )
    })?;

    let mut previous: Option<OwnedHandle> = None;
    loop {
        let mut next = HANDLE::default();
        // SAFETY: `process` and `previous` are valid handles (or null for the
        // first call) and the out-parameter is live.
        let status = unsafe {
            NtGetNextThread(
                process,
                previous.as_ref().map_or(HANDLE::default(), raw),
                (THREAD_SYNCHRONIZE | THREAD_QUERY_INFORMATION).0,
                0,
                0,
                &mut next,
            )
        };
        if status == STATUS_NO_MORE_ENTRIES {
            return Ok(None);
        }
        nt(status)?;
        // SAFETY: the call succeeded, so `next` is a fresh handle owned here alone.
        let thread = unsafe { OwnedHandle::from_raw_handle(next.0 as *mut c_void) };
        let mut start = 0_usize;
        // SAFETY: `thread` is valid; the buffer is live and of the size passed.
        nt(unsafe {
            NtQueryInformationThread(
                raw(&thread),
                ThreadQuerySetWin32StartAddress,
                std::ptr::from_mut(&mut start).cast::<c_void>(),
                size_of::<usize>() as u32,
                std::ptr::null_mut(),
            )
        })?;
        if start == image.entry_point {
            return Ok(Some(thread));
        }
        previous = Some(thread);
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle() as isize)
}

fn nt(status: NTSTATUS) -> io::Result<()> {
    if status.is_ok() {
        return Ok(());
    }
    // SAFETY: a pure conversion of the code.
    let code = unsafe { RtlNtStatusToDosError(status) };
    Err(io::Error::from_raw_os_error(code as i32))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::sync::mpsc;
    use std::time::Duration;

    use windows::Win32::System::Threading::{
        GetThreadId, OpenThread, ResumeThread, SuspendThread, THREAD_SUSPEND_RESUME,
        TerminateProcess,
    };

    use super::super::conpty::testing::{OpenConsole, open_console};
    use super::*;

    const HANG_GUARD: Duration = Duration::from_secs(60);

    /// A console of the bundled pair whose host's first thread is held before
    /// the host is ready.
    struct HeldHost {
        console: OpenConsole,
        first: OwnedHandle,
        hold: OwnedHandle,
    }

    impl HeldHost {
        fn open() -> Self {
            (0..50)
                .find_map(|_| Self::hold(open_console()))
                .expect("every host was ready before it was held")
        }

        /// `None` when the host was ready first, as on a busy machine.
        fn hold(console: OpenConsole) -> Option<Self> {
            // SAFETY: `console` is open.
            let host = unsafe { host(console.handle()) };
            let first = first_thread(host).unwrap()?;
            // SAFETY: `first` is valid, so its id names it; the fresh handle is
            // owned here alone.
            let hold = unsafe {
                let id = GetThreadId(raw(&first));
                let handle = OpenThread(THREAD_SUSPEND_RESUME, false, id).ok()?;
                OwnedHandle::from_raw_handle(handle.0 as *mut c_void)
            };
            // SAFETY: `hold` may suspend its thread.
            let held = unsafe { SuspendThread(raw(&hold)) } != u32::MAX && !has_ended(&first);
            held.then_some(Self {
                console,
                first,
                hold,
            })
        }
    }

    fn has_ended(thread: &OwnedHandle) -> bool {
        // SAFETY: `thread` is a valid handle.
        unsafe { WaitForSingleObject(raw(thread), 0) == WAIT_OBJECT_0 }
    }

    #[test]
    fn the_wait_lasts_until_the_first_thread_ended_and_the_child_then_has_its_input_read() {
        let HeldHost {
            console,
            first,
            hold,
        } = HeldHost::open();
        let (waiting, about_to_wait) = mpsc::channel();
        let resumer = std::thread::spawn(move || {
            about_to_wait.recv().unwrap();
            // SAFETY: `hold` may resume its thread.
            assert_ne!(unsafe { ResumeThread(raw(&hold)) }, u32::MAX);
        });
        waiting.send(()).unwrap();
        // SAFETY: `console` is open past the call.
        unsafe { wait_until_ready(console.handle()) }.unwrap();
        assert!(
            has_ended(&first),
            "the wait ended before the host was ready"
        );
        resumer.join().unwrap();

        // The host asks for its input's format as it starts to read it, before
        // anything the first child writes.
        let output = console.output_of_child(&["cmd.exe", "/c", "echo child-output"], HANG_GUARD);
        let at = |needle: &str| output.find(needle);
        let asked = at("\x1b[?9001h");
        assert!(
            asked.is_some() && asked < at("child-output"),
            "the host does not read its input: {output:?}"
        );
    }

    #[test]
    fn a_host_that_was_ready_already_is_not_waited_for() {
        let HeldHost { console, hold, .. } = HeldHost::open();
        // SAFETY: `hold` may resume its thread.
        assert_ne!(unsafe { ResumeThread(raw(&hold)) }, u32::MAX);
        // SAFETY: `console` is open past both calls.
        unsafe {
            wait_until_ready(console.handle()).unwrap();
            // An ended thread is listed for as long as a handle to it is open.
            drop(hold);
            wait_until_ready(console.handle()).unwrap();
        }
    }

    #[test]
    fn a_host_that_ends_while_it_starts_is_an_error() {
        let HeldHost { console, .. } = HeldHost::open();
        // SAFETY: `console` is open past both calls.
        unsafe {
            TerminateProcess(host(console.handle()), 1).unwrap();
            assert!(wait_until_ready(console.handle()).is_err());
        }
    }
}
