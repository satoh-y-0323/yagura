// windows-screen.mjs desktop|station <program> <args>...: runs that command where no monitor shows
// its windows, and exits with its exit code.
//
// On a `desktop` of its own an application behaves as it does in front of the user, whose clipboard
// it shares. On a `station` of its own it has a clipboard of its own too, but there Windows counts no
// window as visible and an application with a web view does not get to its end when it is closed.
import { NULL, address, check, kernel32, user32, wide } from "./win32.mjs";

const [kind, ...program] = process.argv.slice(2);
const DESKTOP = `yagura-e2e-${process.pid}`;
const ALL_ACCESS = 0x10000000;
const STATION_ALL_ACCESS = 0x37f;
const UOI_NAME = 2;
const STARTF_USESTDHANDLES = 0x100;
const HANDLE_FLAG_INHERIT = 1;
const CREATE_SUSPENDED = 0x4;
const CREATE_NO_WINDOW = 0x08000000;
const EXTENDED_LIMIT_INFORMATION = 9;
const BREAKAWAY_OK = 0x800;
const KILL_ON_JOB_CLOSE = 0x2000;
const INFINITE = 0xffffffff;

/** Makes the screen, and returns the name that starts a process on it. */
function ownScreen() {
  const station = kind === "station" ? ownStation() : NULL;
  check(
    "CreateDesktop",
    user32.CreateDesktopW(
      address(wide(DESKTOP)),
      NULL,
      NULL,
      0,
      ALL_ACCESS,
      NULL,
    ),
  );
  return station === NULL ? DESKTOP : `${nameOf(station)}\\${DESKTOP}`;
}

function ownStation() {
  // Only an administrator may name a station; Windows names this one.
  const station = check(
    "CreateWindowStation",
    user32.CreateWindowStationW(NULL, 0, STATION_ALL_ACCESS, NULL),
  );
  check("SetProcessWindowStation", user32.SetProcessWindowStation(station));
  return station;
}

function nameOf(station) {
  const name = Buffer.alloc(512);
  const size = Buffer.alloc(4);
  check(
    "GetUserObjectInformation",
    user32.GetUserObjectInformationW(
      station,
      UOI_NAME,
      address(name),
      name.length,
      address(size),
    ),
  );
  return name.toString("utf16le", 0, size.readUInt32LE() - 2);
}

/**
 * A job that ends its processes with this one. The daemon still leaves it, as it leaves the job of
 * whatever starts yagura.
 */
function ownJob() {
  const job = check("CreateJobObject", kernel32.CreateJobObjectW(NULL, NULL));
  const limits = Buffer.alloc(144);
  limits.writeUInt32LE(BREAKAWAY_OK | KILL_ON_JOB_CLOSE, 16);
  check(
    "SetInformationJobObject",
    kernel32.SetInformationJobObject(
      job,
      EXTENDED_LIMIT_INFORMATION,
      address(limits),
      limits.length,
    ),
  );
  return job;
}

/** `arg` quoted the way a program splits its command line again. */
function quoted(arg) {
  return `"${arg.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\+)$/, "$1$1")}"`;
}

const desktop = wide(ownScreen());
const startup = Buffer.alloc(104);
startup.writeUInt32LE(startup.length, 0);
startup.writeBigUInt64LE(address(desktop), 16);
startup.writeUInt32LE(STARTF_USESTDHANDLES, 60);
for (const [index, which] of [-10, -11, -12].entries()) {
  const handle = kernel32.GetStdHandle(which);
  // Node keeps its own from being inherited.
  kernel32.SetHandleInformation(
    handle,
    HANDLE_FLAG_INHERIT,
    HANDLE_FLAG_INHERIT,
  );
  startup.writeBigUInt64LE(BigInt.asUintN(64, handle), 80 + 8 * index);
}

process.env.E2E_OWN_SCREEN = "1";
const command = wide(program.map(quoted).join(" "));
const started = Buffer.alloc(24);
check(
  "CreateProcess",
  kernel32.CreateProcessW(
    NULL,
    address(command),
    NULL,
    NULL,
    1,
    CREATE_SUSPENDED | CREATE_NO_WINDOW,
    NULL,
    NULL,
    address(startup),
    address(started),
  ),
);
const child = started.readBigUInt64LE(0);
check(
  "AssignProcessToJobObject",
  kernel32.AssignProcessToJobObject(ownJob(), child),
);
kernel32.ResumeThread(started.readBigUInt64LE(8));
kernel32.WaitForSingleObject(child, INFINITE);
const code = Buffer.alloc(4);
check("GetExitCodeProcess", kernel32.GetExitCodeProcess(child, address(code)));
process.exit(code.readUInt32LE());
