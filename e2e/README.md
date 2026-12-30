# End-to-end tests

Drives the built yagura (the GUI, the daemon it starts and the windows they run) through its screen,
as a user does. How to run it, what it needs and what it leaves behind is in
[Running the End-to-End Tests](../docs/building.md#running-the-end-to-end-tests).

| File | Role |
|---|---|
| `run.mjs` | Builds yagura and runs the tests on a screen of their own |
| `bench.mjs`, `bench-load.mjs` | Not a test: compares what the GUI draws and uses in two builds (see [Comparing two builds](#comparing-two-builds)) |
| `screens.mjs`, `screens-take.mjs` | Not a test: takes the pictures of the documentation (see [Retaking the Pictures](../docs/building.md#retaking-the-pictures)) |
| `build.mjs`, `screen.mjs` | What those three share: the build, and the screen that is cleared up afterwards |
| `yagura.test.mjs` | The tests: what a user does and what must come of it |
| `app.mjs` | One isolated yagura, and the steps several tests share |
| `webdriver.mjs` | The WebDriver protocol, spoken directly, so the tests use no npm package |
| `platform.mjs`, `linux.mjs`, `macos.mjs`, `windows.mjs` | Everything that depends on the operating system |
| `unix.mjs` | What `linux.mjs` and `macos.mjs` share |
| `page.mjs` | Answers WebDriver commands where there is no WebDriver server, for `devtools.mjs` and `inspector.mjs` |
| `inspector.mjs`, `macos.m` | What `macos.mjs` is made of: the connection to WebKit's inspector, and the library it loads into the application |
| `devtools.mjs`, `windows-screen.mjs`, `win32.mjs` | What `windows.mjs` is made of: the connection to WebView2, the screen, and the Windows functions |
| `programs/` | What the windows run |

## How the tests stay apart from your own yagura

Each test starts the application as an instance with a random name and with an environment built from
nothing (`isolate` in the system's module), whose home, data, runtime and temporary directories are
all in a directory of that test. Its `PATH` holds the system's programs only, so none of your agent
CLIs is found, and on Linux no session bus is reachable from it. A test ends every process that runs
with its home or uses that directory, and waits for them, whether it passed or not.

On Windows yagura gives a window's command your own default environment, not its own, so there a test
program does see your profile. It must not look for anything in it.

**A test that copies takes `{ ownClipboard: true }`** as the last argument of `withApp`. On Windows its
application is then apart from your clipboard; without it, the test overwrites what you copied. Such
an application cannot be closed there, so it is for tests that do not quit it. On macOS every
application under test has a clipboard of its own.

## How macOS is different

Safari's WebDriver operates Safari only, so the tests load a small library of their own (`macos.m`,
compiled at each run) into the debug build they start. It answers through a pair of descriptors that
only the two processes hold: there is no port, and yagura itself contains nothing for tests, in a
debug build or a release. Roles, names and scripts go through WebKit's own inspector.

The library also keeps the windows invisible, reports them as in front and uncovered (a covered page
stops drawing), and gives the application its own clipboard. So these tests **cannot tell** on macOS:

- how the window behaves among others: coming to the front, losing the focus, its title bar, the Dock;
- whether the system delivers a real key or click. A key goes to the page or the menus and a click to
  the page as an event made in the application, and no input method takes part;
- whether the application shares the clipboard with others.

The library uses parts of WebKit that Apple does not document. When the tests stop working after a
macOS update, look there first.

## Adding a test

Wrap it in `withApp`, act through the screen, and check a result outside the page too where there is
one: what the window's program received, where it ran, whether it still runs. A window runs a program
of `programs/`, never a real CLI. Wait with `waitFor` on a state, not for a time. Take a screenshot
with `capture` after each step worth seeing: it shows at least what the page holds by then, but what a
window's program prints comes later, so wait for its bar with `painted` first.

- **Find a part by its role and name** with `part` or `button`. The driver answers with what assistive
  technology is told, so a change of looks, class names or layout fails no test. When a part cannot be
  found this way, a screen reader user cannot find it either: give it a name in the GUI.
- **Check what a terminal shows by colour.** It is drawn on a canvas, so its text is not in the page.
  A test program paints a bar in a random colour (`paint r;g;b`), and `painted` looks for that colour
  in a screenshot. Text is checked by selecting and copying it. The application has no entry of its
  own for tests.
- **Check that words can be read** with `contrasts`, which measures each word of a part against what the
  screenshot shows behind it. It names no colour, so a new palette that can be read fails no test.
- **Check that a mark leaves its icon or word in view** with `marks`, which answers for each mark on a button what
  it says, whether it hides a piece of the icon or of the word beside it and whether all of it fits.
- **Have a plan with windows at work on it** by `offerWorker` before the application starts: a task with the profile
  `worker` opens a window whose hooks and reports the test writes line by line, and `app.caller` makes the plan.
- **Have CLIs of the test's own in the New window form** by `offer` before the application starts, with the lines of
  each profile. `unfoldOptions` opens **More options** of that form.
- **Check a small screen** with `layOut`, which gives the page that size; `drawn` answers which words and
  icons are left of a part and where, and `sticksOut` how far the page reaches past its edge.

- **Check what moves** with `{ reducedMotion: true }` as the last argument of `withApp`, which has the
  system ask for less motion. Whatever slides without it must change places at once with it.

## Comparing two builds

`bench.mjs` puts the same load on the GUI of two builds and tells whether the second is worse. It is for
whoever changes how something is drawn; no check calls it. The daemon has a tool of its own,
[`scripts/bench`](../scripts/bench/README.md).

```bash
# ../yagura-before: a worktree of the old sources, after npm ci in its gui/
# build stops when --out is already there: remove it first to build again
node e2e/bench.mjs build --source ../yagura-before --out e2e/bench/before
node e2e/bench.mjs build --out e2e/bench/after
node e2e/bench.mjs run e2e/bench/before e2e/bench/after --out e2e/bench/result.json
node e2e/bench.mjs compare e2e/bench/result.json  # the same judgement again
```

`run` takes about 15 minutes. It exits with 0 when nothing is worse, 1 when something is, and 2 when it
could not measure, also when a process of the GUI ended meanwhile. Beside the result it leaves
`result-work/` with the logs and a screenshot of each screen. It works on the same systems as the tests,
needs what they need (on macOS also Node.js 26 or later) and keeps apart from your own yagura as they do.
Git ignores `e2e/bench/`. Leave the computer alone meanwhile.

**The load.** Four windows run `programs/painter.mjs`, no agent CLI: each redraws its whole screen 30
times a second for 2 seconds and then rests for 3, twice, so its status changes four times. It is put on
two screens, **One window**, where the terminal of that one is drawn, and **See all**, which has a card
for each window and no terminal. Before each, the application is measured at rest; a page that never comes
to rest is measured as it is after 5 seconds.

**What is measured**, everything better when smaller:

| Name | What it is |
|---|---|
| `frames`, `draws`, `draw_ms` | Calls the page had made for its next frame, the calls that put something on a canvas, and the time those frames took |
| `page_changes` | Changes to the elements of the page, which is what a status change costs |
| `gui_cpu_s`, `gui_memory_mib` | CPU time and memory of the GUI with the processes of its web view; memory that is shared with others is left out |
| `idle_frames`, `idle_page_changes`, `idle_gui_cpu_pct` | The same at rest; the CPU in percent of one core |
| `daemon_cpu_s` | CPU time of the daemon and the holders. Shown, not judged |

The counts come from functions `bench-load.mjs` wraps in the page; yagura contains nothing for this. Fewer
`frames` can also mean that some of the output was never shown; a build with clearly fewer is marked.

**The judgement.** The builds take turns, ten times each after one that is not counted, and each pair gives
a difference. Something is worse when the median of the differences is beyond both three standard errors and
a floor, which `METRICS` in `bench.mjs` has.

**How steady it is.** One build compared with itself, ten pairs on each system on 2026-12-30 (Windows 11
with 24 logical CPUs, macOS 27 on a Mac mini, Ubuntu under WSL without a graphics card), was never judged
worse. The spread of the differences within a pair in percent of the base, estimated as the judgement does it,
from the median distance to the median, so that a few odd measurements hardly count:

| Name | Windows | macOS | Linux |
|---|---|---|---|
| One window: `frames`, `draws` | 0 | 0 | 1.4 |
| One window: `draw_ms` | 5 | 17 | 3 |
| One window: `page_changes` | 3 | 3 | 3 |
| One window: `gui_cpu_s` | 13 | 14 | 4 |
| One window: `gui_memory_mib` | 6 | 6 | 0.4 |
| See all: `page_changes` | 0 | 0 | 0 |
| See all: `gui_cpu_s` | 49 | 6 | 17 |
| See all: `gui_memory_mib` | 1 | 10 | 1 |

So the counts show a change of a few percent, CPU time in **One window** one of about 15%, and CPU time in
**See all**, which is half a second, only one of 0.3 s. At rest nothing was drawn or changed on any system.
On macOS memory showed less than half of the usual in 6 of 20 measurements of **See all**, so there only a
large change of it is told. Without a graphics card Linux drew 104 of the 120 frames.

A build made worse on purpose, on Windows, that drew each line twice and changed ten more elements of a
card with each status, was told as worse in `draws`, `draw_ms`, `gui_cpu_s` and, on **See all**,
`page_changes`, and in nothing else.

Another that asked for a frame all the time and changed the page once a second (three pairs) was told as worse
in `idle_frames` and `idle_page_changes` on both screens. It also showed about 75 MiB less memory in
**One window**, and with the builds the other way round the good one was told as worse in `gui_memory_mib`:
how much the web view holds also depends on what the page does at rest. So look at the other numbers before you
take a difference in memory for a leak.

**What it cannot tell**: how it looks or feels, what a real CLI's output costs, and the speed of a
release: these are debug builds, whose web frontend is the released one but whose Rust code is slower.
Compare numbers of one result only, not those of two runs or two systems.

## Adding an operating system

A test never asks which system it runs on. Write a module that exports what `linux.mjs` does -- a
screen, an isolated environment, a connection to the application it starts that answers WebDriver
commands (`page.mjs` does most of that for a web view with developer tools), the processes of a
directory and what each of them uses, the clipboard keys -- and list it in `platform.mjs`. Where the
processes of the web view are not among those of the directory, the connection has a `webViews` that
answers with them, as in `macos.mjs`. Before the first run there, confirm that `isolate` moves everything the application and its web view write
away from your own data (see [instances.md](../docs/instances.md)).
