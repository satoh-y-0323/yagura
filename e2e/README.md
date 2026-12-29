# End-to-end tests

Drives the built yagura (the GUI, the daemon it starts and the windows they run) through its screen,
as a user does. How to run it, what it needs and what it leaves behind is in
[Running the End-to-End Tests](../docs/building.md#running-the-end-to-end-tests).

| File | Role |
|---|---|
| `run.mjs` | Builds yagura and runs the tests on a screen of their own |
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

## Adding an operating system

A test never asks which system it runs on. Write a module that exports what `linux.mjs` does -- a
screen, an isolated environment, a connection to the application it starts that answers WebDriver
commands (`page.mjs` does most of that for a web view with developer tools), the processes of a
directory, the clipboard keys -- and list it in `platform.mjs`. Before
the first run there, confirm that `isolate` moves everything the application and its web view write
away from your own data (see [instances.md](../docs/instances.md)).
