# End-to-end tests

Drives the built yagura (the GUI, the daemon it starts and the windows they run) through its screen,
as a user does.

```bash
cd gui && npm ci && cd ..   # once
node e2e/run.mjs
```

The command builds the web frontend, the daemon, the holder, the MCP bridge and the GUI from the
current sources before it starts anything, and exits non-zero when a test fails. It leaves
`junit.xml`, a screenshot of each step and the daemon's logs in `e2e/results/`, which git ignores.

## What it needs

Linux with Node 24 or later, `xvfb-run` and `WebKitWebDriver` (on Debian and Ubuntu the packages `xvfb`
and `webkit2gtk-driver`, called `webkitgtk-webdriver` on newer releases), and what
[building yagura](../docs/building.md) needs. The tests use no npm package: `webdriver.mjs` speaks the WebDriver protocol itself.

## How the tests stay apart from your own yagura

Each test starts the application with an environment built from nothing (`app.mjs`), whose home, XDG,
runtime and temporary directories are all in a directory of that test. No session bus is reachable
from it, and its `PATH` holds the system's programs only, so none of your agent CLIs is found. A test
ends every process that runs with its home or holds a file in it, and waits for them, whether it
passed or not.

## Adding a test

Wrap it in `withApp`, act through the screen, and check a result outside the page too where there is
one: what the window's program received, where it ran, whether it still runs. A window runs a small
script the test writes, never a real CLI. Wait with `waitFor` on a state, not for a time.
