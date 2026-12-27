# dep-audit

A single-file developer command (`dep_audit.py`) that checks the Rust and npm dependencies for
known vulnerabilities: `cargo audit` at the repository root and `npm audit` in `gui/`, each
followed by a look at the advisory databases those tools do not read (see §3). A third check,
`vendor`, confirms that the bundled ConPTY under `vendor/conpty/` is the build the daemon pins,
and that the vendored crate under `vendor/tauri-plugin-notification/` is still its upstream
crate with the recorded patch applied, with no advisory against it and no newer stable upstream.

Run it before every push. `.github/workflows/dep-audit.yml` runs the `cargo` and
`npm` checks with the same script, so they fail on the same criteria there: on a pull request that
changes a dependency or this check, on every push to `main`, once a day, and before a release builds
its installers. Other pull requests do not run it, so a newly published advisory does not fail a change
that has nothing to do with it. No workflow runs `vendor`.

This file is the single source for how to call the command and how to handle a failure; the
`docs/building.md` only points here. **The failure criteria themselves are defined
by the arguments the script passes to each tool**; the table in §3 describes them.

## 1. Prerequisites

- `python` on `PATH` (developed with 3.11.9). **Standard library only** - nothing to install.
- `cargo` and `cargo-audit` 0.22.2 (the version CI uses):
  `cargo install cargo-audit --version 0.22.2 --locked`
- `npm` (ships with Node.js). The versions checked are the ones pinned in
  `gui/package-lock.json`.
- Network access: both tools fetch their advisory databases, and the script queries
  [OSV](https://osv.dev) and the GitHub REST API. `vendor` also downloads the upstream `.crate`
  from `static.crates.io` and reads the crate's latest stable version from the crates.io API.
- A GitHub credential for the API: `GITHUB_TOKEN` (or `GH_TOKEN`) in the environment, or a signed-in
  [`gh`](https://cli.github.com) (`gh auth login`), whose `gh auth token` is used. Read access to
  public repositories is all it needs. CI passes the workflow's own token.
- For `npm`: an installed `gui/node_modules` (`npm ci`), where each package's `repository` is read.

A missing tool, a missing credential or an advisory source that cannot be reached is reported with
its cause (and, for `cargo-audit`, the install command above) and counts as a failure, never as a
pass.

## 2. Calling it (verbatim examples)

All examples are run from anywhere - the repository root is derived from the script's own
location, not from the current directory.

```bash
# (1) every check; this is what to run before a push
python scripts/dep-audit/dep_audit.py

# (2) one check only (CI runs each one in its own job)
python scripts/dep-audit/dep_audit.py --only cargo
python scripts/dep-audit/dep_audit.py --only npm
python scripts/dep-audit/dep_audit.py --only vendor
```

| Argument | Meaning |
|---|---|
| `--only cargo` / `--only npm` / `--only vendor` | Run just that check. Without it all three run. Any other value is an argument error (exit code `2`). |

Both checks always run, even when the first one fails, so a single run reports everything. Each
check prints what it runs before it starts and `passed` / `failed` / `could not start` after it
ends; a `summary:` line closes the run.

Exit codes: `0` every selected check passed, `1` at least one failed or could not start, `2`
invalid arguments.

## 3. What fails

| Check | Fails on | Shown but does not fail |
|---|---|---|
| `cargo audit` (repository root) | a vulnerability | unmaintained / unsound / yanked warnings |
| `cargo`: OSV and repository advisories (in process) | an advisory for a locked crate version that is Medium or above, or has no severity | Low; RustSec notices (unmaintained / unsound) and GitHub's copies of them |
| `npm audit --audit-level=high` (`gui/`) | High or Critical in **any** dependency | moderate and below |
| `npm`: repository advisories (in process) | an advisory for a locked package version that is High or above, or has no severity | Medium and below |
| `vendor`: ConPTY (in process) | a file under `vendor/conpty/x64` whose SHA-256 differs from the table in `vendor/conpty/README.md` or from the hash pinned in `crates/yagura-os/src/bundled_conpty_pins.rs`, or a hash missing from either | - |
| `vendor`: the vendored notification plugin (in process) | the upstream `.crate` (downloaded from `static.crates.io`, not the cargo cache) whose SHA-256 differs from `vendor/tauri-plugin-notification.md`; the crate with `vendor/tauri-plugin-notification.patch` applied, the files under `vendor/tauri-plugin-notification/` and the table in the record not agreeing file for file; a stable version on crates.io newer than the record's seen upstream version, or no seen version; `Cargo.lock` taking the plugin from a registry | - |
| `vendor`: OSV and repository advisories (in process) | an advisory for a crate vendored under `vendor/*/Cargo.toml` (with the `repository` its manifest names) that is Medium or above, or has no severity | Low |

`cargo audit` is used with its default exit code, which already leaves warnings green.

A newer stable upstream fails `vendor` until it is decided whether to reapply the patch on it or
keep the copy; recording that version as seen in `vendor/tauri-plugin-notification.md` is the
record of that decision. The steps are in that file.

Why the extra look: `cargo audit` reads RustSec alone and `npm audit` reads GitHub's reviewed
advisories alone. A project's own advisory, published in its repository, reaches neither until
GitHub reviews it, which has taken more than two weeks; and a reviewed GitHub advisory for a crate
may never reach RustSec. So the script also

- queries OSV once for every crate version `cargo metadata --locked` resolves (OSV carries RustSec
  and reviewed GitHub advisories together), and
- reads the published advisories of every GitHub repository a locked package comes from (the
  crate's `repository` from `cargo metadata`, the npm package's `repository` from its installed
  `package.json`), matching each advisory's affected range against the locked versions. When
  GitHub has reviewed an advisory, the reviewed ranges are used instead of the repository's own,
  which can be looser.

A range is read as comma-separated groups, all of which must hold. A group is either one
constraint, an operator (`>=`, `<=`, `>`, `<`, `=`; `≥` and `≤` are read as `>=` and `<=`) and a
version such as `1.2.3` or `0.0.0-pre.1`, or a bare version, read as `=` it (`0.41.1`); surrounding
whitespace is ignored. A range that is a single group may also hold constraints separated by
spaces, all of which must hold (`>= 1.11.0 <= 1.15.1`). A range that is missing, blank, not
readable that way in full (`<= 3.4.x`, `2.0.0-beta.4+`, a trailing word), that has two or more
groups one of which holds two or more constraints (`< 1.1.22, >= 2.0.0 < 2.1.8` may list ranges
meant as "or", and reading the spaces as "and" there would miss versions), or that no version
satisfies when read that way (`< 1.0.0, >= 2.0.0`) is never taken as not matching: for a locked
version of its package it fails the check whatever its severity, with one line naming the
advisory and the range as written.

Such a range is read instead through `range-readings.json` next to the script, which records a
person's reading of it. Each entry is

```json
{"ghsa_id": "GHSA-…", "package": "…", "range": "<the range exactly as the advisory writes it>",
 "reading": ["<range>", "…"], "reason": "<why it reads that way>"}
```

An entry is used only when its `ghsa_id`, `package` and `range` all equal the advisory's, byte for
byte; when the advisory's text changes, the range is unreadable again until someone reads it anew.
Each `reading` item must be a range the grammar above reads; the locked version is vulnerable when
it is in any of them, and an empty list means no version is. The locked version is still compared,
and each comparison prints one line (`read as <reading> (range-readings.json)`). A file that cannot
be read, is not JSON, or holds an entry with a missing or wrongly typed key, a `reading` item the
grammar cannot read, or the same `ghsa_id`, `package` and `range` twice is not trusted at all: the
`cargo`, `npm` and `vendor` advisory checks do not start.

A repository's own range can stay open after its fix. When the range has no upper bound (only `>=`
or `>`) and the advisory names exactly one patched version that is above every lower bound of the
range, a locked version at or above it on the same release line (the semver caret line: the same
major, or the same `0.minor` below 1.0.0, or the same `0.0.patch` below 0.1.0) is not counted as vulnerable, and one line says so
(`patched at <version>; range says vulnerable`). A patched version that spans several release
lines, is missing, empty or unreadable, or is not above the range's lower bounds, a locked version
on another release line, and a range with an upper bound, are decided by the range alone. Whether to replace the repository's ranges with the
reviewed copy's is also decided by the range alone, so a reviewed copy that says the fix is incomplete
still applies. This is how the check reads an advisory, not a list of accepted ones (see section 4).

A repository that answers 404 (moved or private) is counted in the `advisories:` line and does not
fail the check.

npm covers development dependencies as well: the dev / production split in `package.json` does not
say what ends up in the bundle (the `svelte` runtime is a devDependency), so the check does not
rely on it.

## 4. When it fails

1. Fix it first: `npm audit fix` in `gui/` (never `--force` without deciding on the major
   upgrade), or a version bump of the affected crate. Run the GUI gates afterwards.
2. If the failure is a range that is not readable, read the advisory and record the reading in
   `range-readings.json` (§3), copying the range exactly as the advisory writes it and saying why
   in `reason`. Write only what the advisory's text supports. This file records how a range reads;
   it is not an accept list: a locked version inside the reading still fails.
3. If it cannot be fixed, **push only when every remaining failure has been accepted by the user
   and the reason is written in the unit's record.** Nothing in the repository records accepted
   advisories yet; that mechanism is to be decided when the first one is needed.

## 5. Warnings

`cargo audit` warnings (unmaintained, unsound) and Low advisories do not fail the check. Record the ones that are new
since the previous run in the unit's record, one line each, and file a task only for one that
reaches users.

## 6. Tests

```bash
python -m pytest scripts/dep-audit/ -v
```

`test_dep_audit.py` checks the commands, working directories, `--only`, the failure handling and
the advisory matching with the subprocess runner, the executable lookup and the advisory sources
injected; it never starts a real `cargo` or `npm` and never reaches the network.
