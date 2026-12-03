#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The trees swept here are real processes this binary starts as its own
// fixtures, so they are spawned directly.
#![allow(clippy::disallowed_methods)]

//! The sweep that ends a Windows window's descendants outside its job,
//! called only through the entries the holder calls: `kill_leader`,
//! `read_first` and `run`. The leader is started outside any job, so each
//! member is reached by the sweep's reading of creators alone. Processes
//! are told by id and creation time, and every wait is on a process handle.

use std::io::{BufRead as _, BufReader, Write as _};
use std::os::windows::process::CommandExt as _;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Barrier, mpsc};
use std::time::Duration;

use yagura_os::platform_windows::{ChildProcess, JobObject, TreeSweep};
use yagura_os::{Liveness, ProcessHandle, ReapGate, TreeEndRest, process_start};
use yagura_test_support::HANG_GUARD;
use yagura_test_support::process::libtest_name;

const FIXTURE: &str = "tree_sweep_fixture";
const ROLE_ENV: &str = "YAGURA_OS_TREE_SWEEP_ROLE";
/// A command a node obeys before it reads its input.
const FIRST_ENV: &str = "YAGURA_OS_TREE_SWEEP_FIRST";
/// Set for a node that outlives the end of its input.
const STAY_ENV: &str = "YAGURA_OS_TREE_SWEEP_STAY";
/// Prefix of the lines the fixtures report on, apart from libtest's own.
const TAG: &str = "@sweep ";
/// Starts a process with no console, apart from the window's.
const DETACHED_PROCESS: u32 = 0x0000_0008;
/// How long a fixture lives at most, so a failed test leaves nothing for good.
const LIFETIME: Duration = Duration::from_secs(600);

/// The roles this binary is started in by the tests below.
#[test]
#[ignore = "the processes of the tree-sweep tests"]
fn tree_sweep_fixture() {
    match std::env::var(ROLE_ENV).as_deref() {
        Ok("node") => node(),
        Ok("sleeper") => std::thread::sleep(LIFETIME),
        _ => {}
    }
}

/// This binary, started again in `role`.
fn fixture(role: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            libtest_name(module_path!(), FIXTURE).as_str(),
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ROLE_ENV, role)
        .env_remove(FIRST_ENV)
        .env_remove(STAY_ENV)
        .stderr(Stdio::null());
    command
}

/// Reports that this process made the process `made`, in one write so the
/// line is not split by another process writing to the same pipe.
fn report(made: u32) {
    let line = format!("{TAG}{} made {made}\n", std::process::id());
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes()).unwrap();
    out.flush().unwrap();
}

/// A process of a window's tree: obeys one command a line from its input
/// and reports each process it makes.
///
/// - `sleeper`: makes a process with no console that only lives.
/// - `node` / `node-stay`: makes a node whose input this node holds, so it
///   sees its input end once this node ends; `node-stay` then lives on.
/// - `shared` / `shared <command>`: makes a node that reads this node's own
///   input, obeying `<command>` first.
/// - `to <command>`: passes `<command>` to the last node whose input this
///   node holds.
/// - `exit`: ends this node.
fn node() {
    let mut held: Option<ChildStdin> = None;
    if let Ok(first) = std::env::var(FIRST_ENV) {
        obey(&first, &mut held);
    }
    let mut line = String::new();
    loop {
        line.clear();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => obey(line.trim_end(), &mut held),
        }
    }
    if std::env::var(STAY_ENV).is_ok() {
        std::thread::sleep(LIFETIME);
    }
    std::process::exit(0);
}

// Each process made here is left to outlive this node or to be ended by the
// test, so none is waited for.
#[allow(clippy::zombie_processes)]
fn obey(command: &str, held: &mut Option<ChildStdin>) {
    match command.split_once(' ').unwrap_or((command, "")) {
        ("sleeper", _) => {
            let sleeper = sleeper().spawn().unwrap();
            report(sleeper.id());
        }
        (kind @ ("node" | "node-stay"), _) => {
            let mut node = fixture("node");
            node.stdin(Stdio::piped());
            if kind == "node-stay" {
                node.env(STAY_ENV, "1");
            }
            let mut node = node.spawn().unwrap();
            *held = node.stdin.take();
            report(node.id());
        }
        ("shared", first) => {
            let mut node = fixture("node");
            if !first.is_empty() {
                node.env(FIRST_ENV, first);
            }
            report(node.spawn().unwrap().id());
        }
        ("to", rest) => {
            let input = held.as_mut().expect("no node's input is held");
            writeln!(input, "{rest}").unwrap();
            input.flush().unwrap();
        }
        ("exit", _) => std::process::exit(0),
        (other, _) => panic!("no command {other}"),
    }
}

fn sleeper() -> Command {
    let mut command = fixture("sleeper");
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .creation_flags(DETACHED_PROCESS);
    command
}

/// Runs `body` on a thread of its own and returns what it returns, failing
/// as `what` if it has not returned within the hang guard.
fn guarded<T: Send + 'static>(what: &str, body: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(body());
    });
    finished
        .recv_timeout(HANG_GUARD)
        .unwrap_or_else(|_| panic!("{what} did not return"))
}

/// Opens the running process `pid` by its id and creation time.
fn open(pid: u32) -> ProcessHandle {
    let start = process_start(pid)
        .unwrap()
        .unwrap_or_else(|| panic!("{pid} is not running"));
    ProcessHandle::open(pid, &start)
        .unwrap()
        .unwrap_or_else(|| panic!("{pid} has ended"))
}

fn wait_ended(process: &ProcessHandle, what: &str) {
    let watch = process.watch_exit().unwrap();
    guarded(what, move || watch.wait()).unwrap();
}

/// A process this test started or learned of, ended when the test ends.
struct Known {
    pid: u32,
    handle: ProcessHandle,
}

impl Known {
    fn of(pid: u32) -> Self {
        Self {
            pid,
            handle: open(pid),
        }
    }

    fn liveness(&self) -> Liveness {
        self.handle.liveness()
    }
}

impl Drop for Known {
    fn drop(&mut self) {
        let _ = self.handle.kill();
    }
}

/// A process the test starts itself, outside every window: never a member.
struct Bystander {
    child: Child,
    known: Known,
}

impl Bystander {
    fn start() -> Self {
        let child = sleeper().spawn().unwrap();
        let known = Known::of(child.id());
        Self { child, known }
    }

    fn assert_alive(&self) {
        assert_eq!(
            self.known.liveness(),
            Liveness::Alive,
            "the sweep ended {}, which is no member",
            self.known.pid
        );
    }
}

impl Drop for Bystander {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The lines the fixtures report, as `(maker, made)`, read on a thread of
/// their own so a fixture that never reports fails the test.
struct Reports(mpsc::Receiver<(u32, u32)>);

impl Reports {
    fn read(out: std::process::ChildStdout) -> Self {
        let (report, reports) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                // libtest may print a test's name on the same line first.
                let Some(at) = line.find(TAG) else { continue };
                let (maker, made) = line[at + TAG.len()..]
                    .split_once(" made ")
                    .expect("a report names its maker and what it made");
                if report
                    .send((maker.parse().unwrap(), made.trim().parse().unwrap()))
                    .is_err()
                {
                    break;
                }
            }
        });
        Self(reports)
    }

    /// The next `count` reports, in the order they come.
    fn next(&self, count: usize) -> Vec<(u32, u32)> {
        (0..count)
            .map(|_| {
                self.0
                    .recv_timeout(HANG_GUARD)
                    .expect("a fixture did not report what it made")
            })
            .collect()
    }
}

/// A window's leader started outside any job, and its sweep.
struct Window {
    sweep: Arc<TreeSweep>,
    gate: ReapGate,
    input: ChildStdin,
    reports: Reports,
    leader: Known,
    /// Every member started so far, the leader apart.
    members: Vec<Known>,
}

impl Window {
    fn start() -> Self {
        let mut leader = fixture("node")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = leader.stdin.take().unwrap();
        let reports = Reports::read(leader.stdout.take().unwrap());
        let known = Known::of(leader.id());
        let sweep = TreeSweep::new(
            ChildProcess::from(leader),
            JobObject::new().expect("a job object can be made"),
        );
        Self {
            sweep: Arc::new(sweep),
            gate: ReapGate::new(),
            input,
            reports,
            leader: known,
            members: Vec::new(),
        }
    }

    /// Writes `command` to the leader's input and keeps the `reports`
    /// processes it makes as members, returning their pids by maker.
    fn obey(&mut self, command: &str, reports: usize) -> Vec<(u32, u32)> {
        writeln!(self.input, "{command}").unwrap();
        self.input.flush().unwrap();
        let made = self.reports.next(reports);
        for &(_, pid) in &made {
            self.members.push(Known::of(pid));
        }
        made
    }

    fn kill_leader(&self) {
        self.sweep
            .kill_leader(&self.gate)
            .expect("the leader is killed");
    }

    /// Runs the sweep within the hang guard and returns the processes of
    /// the tree still running when it returned.
    fn run(&self) -> Vec<u32> {
        let sweep = Arc::clone(&self.sweep);
        let rest = guarded("the sweep", move || sweep.run());
        assert_finished(&rest);
        left_running(self.tree())
    }

    /// The leader and every member.
    fn tree(&self) -> impl Iterator<Item = &Known> {
        std::iter::once(&self.leader).chain(&self.members)
    }
}

/// The processes of `tree` still running.
fn left_running<'a>(tree: impl Iterator<Item = &'a Known>) -> Vec<u32> {
    tree.filter(|known| known.liveness() != Liveness::Dead)
        .map(|known| known.pid)
        .collect()
}

/// A fixture's tree has nothing that outlives its kill, so a sweep that
/// reports a process it could not end or wait for has not waited for the end.
fn assert_finished(rest: &TreeEndRest) {
    assert!(
        rest.unsent.is_empty() && rest.unended.is_empty() && rest.unwaited == 0,
        "the sweep returned before it ended and waited for every member: {rest:?}"
    );
}

#[test]
fn kill_leader_then_run_ends_the_descendants_outside_the_job() {
    let bystander = Bystander::start();
    let mut window = Window::start();
    window.obey("sleeper", 1);
    window.obey("node-stay", 1);
    window.obey("to sleeper", 1);

    window.kill_leader();
    let left = window.run();

    assert!(left.is_empty(), "the sweep returned with {left:?} running");
    bystander.assert_alive();
}

#[test]
fn a_child_a_member_makes_after_kill_leader_is_ended_by_run() {
    let bystander = Bystander::start();
    let mut window = Window::start();
    // The member reads the leader's input, so it takes commands once the
    // leader has ended.
    let member = window.obey("shared", 1)[0].1;

    window.kill_leader();
    wait_ended(&window.leader.handle, "the killed leader");
    let made = window.obey("sleeper", 1);
    assert_eq!(made[0].0, member, "the late child is not the member's");
    let left = window.run();

    assert!(
        left.is_empty(),
        "the sweep returned with {left:?} running, the member's child made \
         after kill_leader among them: {made:?}"
    );
    bystander.assert_alive();
}

/// The middle process ends because its input, held by the leader, closes
/// as the leader is killed: as a console's processes end as a window closes.
/// Only a reading made before the kill finds the middle process's child.
#[test]
fn kill_leader_reads_the_tree_before_the_kill_ends_a_middle_process() {
    let bystander = Bystander::start();
    let mut window = Window::start();
    let middle = window.obey("node", 1)[0].1;
    let grandchild = window.obey("to sleeper", 1);
    assert_eq!(
        grandchild[0].0, middle,
        "the grandchild is not the middle's"
    );
    let grandchild = grandchild[0].1;
    // Once the middle process has ended, nothing here holds it open.
    let at = window
        .members
        .iter()
        .position(|known| known.pid == middle)
        .unwrap();
    let middle = window.members.remove(at);

    window.kill_leader();
    wait_ended(&middle.handle, "the middle process, at its input's end");
    drop(middle);
    let left = window.run();

    assert!(
        left.is_empty(),
        "the sweep returned with {left:?} running; the middle process's child \
         is {grandchild}"
    );
    bystander.assert_alive();
}

#[test]
fn a_leader_that_ended_by_itself_has_its_tree_ended_by_read_first_then_run() {
    let bystander = Bystander::start();
    let mut window = Window::start();
    window.obey("sleeper", 1);
    let node = window.obey("node-stay", 1)[0].1;
    let below = window.obey("to sleeper", 1);
    assert_eq!(below[0].0, node, "the grandchild is not the node's");

    writeln!(window.input, "exit").unwrap();
    window.input.flush().unwrap();
    wait_ended(&window.leader.handle, "the leader, at its exit");
    window.sweep.read_first();
    let left = window.run();

    assert!(left.is_empty(), "the sweep returned with {left:?} running");
    bystander.assert_alive();
}

#[test]
fn run_from_two_threads_returns_in_each_only_once_the_members_have_ended() {
    let bystander = Bystander::start();
    let mut window = Window::start();
    window.obey("sleeper", 1);
    window.obey("node-stay", 1);
    window.obey("to sleeper", 1);
    window.obey("sleeper", 1);
    window.kill_leader();

    let tree: Arc<Vec<Known>> = Arc::new(std::mem::take(&mut window.members));
    let both = Arc::new(Barrier::new(2));
    let runs: Vec<_> = (0..2)
        .map(|_| {
            let sweep = Arc::clone(&window.sweep);
            let tree = Arc::clone(&tree);
            let both = Arc::clone(&both);
            let (done, returned) = mpsc::channel();
            std::thread::spawn(move || {
                both.wait();
                let rest = sweep.run();
                let left = left_running(tree.iter());
                let _ = done.send((rest, left));
            });
            returned
        })
        .collect();
    let returned: Vec<_> = runs
        .iter()
        .map(|run| run.recv_timeout(HANG_GUARD).expect("a run did not return"))
        .collect();

    for (rest, left) in &returned {
        assert_finished(rest);
        assert!(
            left.is_empty(),
            "a run returned with {left:?} running: {rest:?}"
        );
    }
    assert_eq!(
        window.leader.liveness(),
        Liveness::Dead,
        "the killed leader runs"
    );
    let sweep = Arc::clone(&window.sweep);
    guarded("a run after the sweep ended", move || sweep.run());
    bystander.assert_alive();
}
