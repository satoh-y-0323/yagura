"""Contract tests for scripts/dep-audit/dep_audit.py.

Run with: python -m pytest scripts/dep-audit/ -v

Public boundary these tests rely on:

  main(argv, run, *, platform=None, which=None) -> int
    run(cmd: list[str], cwd: pathlib.Path) -> int
        starts a subprocess and returns its exit code; raises FileNotFoundError
        when the tool cannot be started.
    platform: str
        the OS to decide the npm executable name for, in the form of
        sys.platform ("win32" means Windows). Defaults to sys.platform.
    which: Callable[[str], str | None]
        executable lookup with shutil.which semantics, consulted before a
        check is started. Defaults to shutil.which.

  AdvisorySources.notification_copy_root: pathlib.Path
      the repository root whose Cargo.lock, vendor/tauri-plugin-notification/,
      vendor/tauri-plugin-notification.md and vendor/tauri-plugin-notification.patch
      the vendor check reads for the copy of the notification plugin.
  AdvisorySources.download: Callable[[str], bytes]
      the bytes at a URL; raises OSError (urllib's errors included) when they
      cannot be fetched.

No test here starts a real cargo or npm process.
"""

from __future__ import annotations

import json
from pathlib import Path

import pytest

import dep_audit

REPO_ROOT = Path(__file__).resolve().parents[2]
CARGO_AUDIT_INSTALL = "cargo install cargo-audit --version 0.22.2 --locked"
ALL_TOOLS = frozenset({"cargo", "cargo-audit", "npm", "npm.cmd"})


def _tool_of(cmd: list[str]) -> str:
    stem = Path(cmd[0]).stem.lower()
    if stem == "cargo":
        return "cargo"
    if stem == "npm":
        return "npm"
    raise AssertionError(f"unexpected command started: {cmd!r}")


class Recorder:
    """Stands in for `run`: records each call and answers per tool."""

    def __init__(self, codes=None, raises=()):
        self.codes = {"cargo": 0, "npm": 0, **(codes or {})}
        self.raises = set(raises)
        self.calls: list[tuple[list[str], Path]] = []

    def __call__(self, cmd, cwd):
        cmd = list(cmd)
        self.calls.append((cmd, Path(cwd)))
        tool = _tool_of(cmd)
        if tool in self.raises:
            raise FileNotFoundError(cmd[0])
        return self.codes[tool]

    def tools(self) -> list[str]:
        return [_tool_of(cmd) for cmd, _ in self.calls]

    def call_for(self, tool: str) -> tuple[list[str], Path]:
        matches = [c for c in self.calls if _tool_of(c[0]) == tool]
        assert len(matches) == 1, f"expected exactly one {tool} call, got {self.calls!r}"
        return matches[0]


def fake_which(present=ALL_TOOLS):
    present = frozenset(present)

    def which(name):
        return f"/fake/bin/{name}" if name in present else None

    return which


def quiet_sources():
    """Advisory sources that find nothing and touch no network, with a plugin copy that matches
    its upstream crate."""
    return copy_sources(_QUIET_COPY["copy"])


def sources_with(fetch, *, cargo=None, npm=None, credential="fake-credential"):
    return dep_audit.AdvisorySources(
        cargo_inventory=lambda: cargo if cargo is not None else dep_audit.Inventory(),
        npm_inventory=lambda: npm if npm is not None else dep_audit.Inventory(),
        fetch=fetch,
        token=lambda: credential,
    )


def run_main(argv, run, *, platform="linux", present=ALL_TOOLS, sources=None):
    return dep_audit.main(
        argv,
        run,
        platform=platform,
        which=fake_which(present),
        sources=sources if sources is not None else quiet_sources(),
    )


def assert_failed(rc):
    assert isinstance(rc, int) and not isinstance(rc, bool)
    assert rc != 0


# ---------------------------------------------------------------------------
# Both checks run by default
# ---------------------------------------------------------------------------


def test_no_arguments_runs_cargo_and_npm_and_succeeds_when_both_pass():
    rec = Recorder()
    rc = run_main([], rec)
    assert sorted(rec.tools()) == ["cargo", "npm"]
    assert rc == 0
    assert isinstance(rc, int) and not isinstance(rc, bool)


# ---------------------------------------------------------------------------
# One failing check does not skip the other
# ---------------------------------------------------------------------------


def test_failing_cargo_still_runs_npm_and_fails_overall():
    rec = Recorder(codes={"cargo": 1})
    rc = run_main([], rec)
    assert sorted(rec.tools()) == ["cargo", "npm"]
    assert_failed(rc)


def test_failing_npm_still_runs_cargo_and_fails_overall():
    rec = Recorder(codes={"npm": 1})
    rc = run_main([], rec)
    assert sorted(rec.tools()) == ["cargo", "npm"]
    assert_failed(rc)


# ---------------------------------------------------------------------------
# Commands and working directories
# ---------------------------------------------------------------------------


def test_repo_root_used_by_tests_is_the_repository_root():
    assert (REPO_ROOT / "Cargo.toml").is_file()
    assert (REPO_ROOT / "gui" / "package.json").is_file()


def test_cargo_runs_audit_in_repo_root_regardless_of_process_cwd(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    rec = Recorder()
    run_main(["--only", "cargo"], rec)
    cmd, cwd = rec.call_for("cargo")
    assert cmd[1:] == ["audit"]
    assert cwd.resolve() == REPO_ROOT


def test_npm_runs_high_level_audit_over_all_dependencies_in_gui(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    rec = Recorder()
    run_main(["--only", "npm"], rec)
    cmd, cwd = rec.call_for("npm")
    assert cmd[1:] == ["audit", "--audit-level=high"]
    assert not any(arg.startswith("--omit") for arg in cmd)
    assert cwd.resolve() == REPO_ROOT / "gui"


def test_commands_are_the_same_when_both_checks_run(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    rec = Recorder()
    run_main([], rec)
    cargo_cmd, cargo_cwd = rec.call_for("cargo")
    npm_cmd, npm_cwd = rec.call_for("npm")
    assert cargo_cmd[1:] == ["audit"]
    assert cargo_cwd.resolve() == REPO_ROOT
    assert npm_cmd[1:] == ["audit", "--audit-level=high"]
    assert npm_cwd.resolve() == REPO_ROOT / "gui"


# ---------------------------------------------------------------------------
# A tool that cannot be started is a failure, not an escaping exception
# ---------------------------------------------------------------------------


def test_cargo_not_startable_fails_without_raising_and_npm_still_runs():
    rec = Recorder(raises={"cargo"})
    rc = run_main([], rec)
    assert sorted(rec.tools()) == ["cargo", "npm"]
    assert_failed(rc)


def test_npm_not_startable_fails_without_raising_and_cargo_still_runs():
    rec = Recorder(raises={"npm"})
    rc = run_main([], rec)
    assert sorted(rec.tools()) == ["cargo", "npm"]
    assert_failed(rc)


# ---------------------------------------------------------------------------
# --only selects one check
# ---------------------------------------------------------------------------


def test_only_cargo_runs_cargo_alone():
    rec = Recorder()
    rc = run_main(["--only", "cargo"], rec)
    assert rec.tools() == ["cargo"]
    assert rc == 0


def test_only_npm_runs_npm_alone():
    rec = Recorder()
    rc = run_main(["--only", "npm"], rec)
    assert rec.tools() == ["npm"]
    assert rc == 0


def test_only_with_unknown_value_fails_and_runs_nothing():
    rec = Recorder()
    try:
        rc = run_main(["--only", "pip"], rec)
    except SystemExit as exc:
        rc = exc.code if isinstance(exc.code, int) else 1
    assert_failed(rc)
    assert rec.calls == []


# ---------------------------------------------------------------------------
# npm executable name follows the target OS
# ---------------------------------------------------------------------------


@pytest.mark.parametrize(
    ("platform", "expected"),
    [("win32", "npm.cmd"), ("linux", "npm"), ("darwin", "npm")],
)
def test_npm_executable_name_depends_on_platform(platform, expected):
    rec = Recorder()
    rc = run_main(["--only", "npm"], rec, platform=platform)
    cmd, _ = rec.call_for("npm")
    assert Path(cmd[0]).name == expected
    assert rc == 0


# ---------------------------------------------------------------------------
# Presence is checked before a check is started
# ---------------------------------------------------------------------------


def test_missing_cargo_audit_fails_without_running_cargo_and_shows_install_command(capsys):
    rec = Recorder()
    rc = run_main([], rec, present=ALL_TOOLS - {"cargo-audit"})
    out = capsys.readouterr()
    assert rec.tools() == ["npm"]
    assert_failed(rc)
    assert CARGO_AUDIT_INSTALL in out.out + out.err


def test_present_cargo_audit_does_not_show_install_command(capsys):
    rec = Recorder()
    rc = run_main([], rec)
    out = capsys.readouterr()
    assert rc == 0
    assert CARGO_AUDIT_INSTALL not in out.out + out.err


@pytest.mark.parametrize("platform", ["win32", "linux"])
def test_missing_npm_fails_without_running_npm_and_cargo_still_runs(platform):
    rec = Recorder()
    rc = run_main([], rec, platform=platform, present=ALL_TOOLS - {"npm", "npm.cmd"})
    assert rec.tools() == ["cargo"]
    assert_failed(rc)


# ---------------------------------------------------------------------------
# Advisories beyond cargo audit / npm audit: OSV and the repositories' own
# ---------------------------------------------------------------------------

GITHUB = "https://api.github.com"


def repo_url(owner, repo):
    return f"{GITHUB}/repos/{owner}/{repo}/security-advisories?state=published&per_page=100"


def osv_none(count):
    return {"results": [{} for _ in range(count)]}


def advisory(ghsa, severity, *vulns, withdrawn=None):
    """Each vuln is (ecosystem, name, range) or (ecosystem, name, range, patched_versions)."""

    def vulnerability(eco, name, rng, *patched):
        entry = {"package": {"ecosystem": eco, "name": name}, "vulnerable_version_range": rng}
        if patched:
            entry["patched_versions"] = patched[0]
        return entry

    return {
        "ghsa_id": ghsa,
        "severity": severity,
        "summary": f"summary of {ghsa}",
        "withdrawn_at": withdrawn,
        "vulnerabilities": [vulnerability(*v) for v in vulns],
    }


class FakeFetch:
    """Answers by URL; an OSV batch is answered by `osv`, an unknown URL raises a 404."""

    def __init__(self, pages, osv=None):
        self.pages = pages
        self.osv = osv
        self.urls = []

    def __call__(self, url, body, credential):
        self.urls.append(url)
        if url == dep_audit.OSV_BATCH_URL:
            return (self.osv(body) if self.osv else osv_none(len(body["queries"]))), {}
        if url in self.pages:
            page = self.pages[url]
            if isinstance(page, Exception):
                raise page
            return page, {}
        raise dep_audit.urllib.error.HTTPError(url, 404, "Not Found", {}, None)


def inventory(*packages):
    inv = dep_audit.Inventory()
    for name, version, repo in packages:
        inv.add(name, version, repo)
    return inv


def audit_only(check, fetch, rec=None, **kw):
    return run_main(["--only", check], rec or Recorder(), sources=sources_with(fetch, **kw))


@pytest.mark.parametrize(
    ("version", "rng", "expected"),
    [
        ("2.11.5", ">= 2.0.0, <= 2.11.5", True),
        ("2.11.6", ">= 2.0.0, <= 2.11.5", False),
        ("2.5.1", ">= 2.0, <2.5.2", True),
        ("2.5.2", ">= 2.0, <2.5.2", False),
        ("1.4.0", "= 1.4.0", True),
        ("2.0.0-beta.19", ">= 2.0.0-beta.0, <= 2.0.0-beta.19", True),
        ("2.0.0", "<= 2.0.0-beta.19", False),
        ("0.11.6", "<0.11.7", True),
        ("1.0.0", "", True),
        ("1.0.0", "   ", True),
        ("1.0.0", None, True),
        ("3.5.0", "≤ 3.4.1 ", False),
        ("3.4.1", "≤ 3.4.1 ", True),
        ("3.5.0", "≥ 3.0.0", True),
        ("2.0.0", "≥ 3.0.0", False),
        ("3.4.5", "<= 3.4.x", True),
        ("3.0.0", "< 2.0.0beta", True),
        ("1.5.0", ">= 1.0.0,< 2.0.0", True),
        ("2.0.0", ">= 1.0.0,< 2.0.0", False),
        ("1.5.0", ">= 1.0.0 < 2.0.0", True),
        ("3.0.0", ">= 1.0.0 < 2.0.0", False),
        ("1.12.0", ">= 1.11.0 <= 1.15.1", True),
        ("1.15.1", ">= 1.11.0 <= 1.15.1", True),
        ("1.16.0", ">= 1.11.0 <= 1.15.1", False),
        ("1.10.0", ">= 1.11.0 <= 1.15.1", False),
        ("1.12.0", ">=1.11.0 <=1.15.1", True),
        ("1.16.0", ">=1.11.0 <=1.15.1", False),
        ("1.12.0", ">= 1.11.0 <= 1.15.1, < 1.12.0", True),
        ("1.5.0", "< 5.0.0, >= 2.0.0 < 3.0.0", True),
        ("1.0.0", "> 1.0.0, <= 1.0.0", True),
        ("2.0.0", ">= 2.0.0, < 2.0.0", True),
        ("1.0.1", ">= 1.0.0, <= 1.0.0", False),
        ("0.41.1", "0.41.1", True),
        ("0.41.2", "0.41.1", False),
        ("0.41.0", "0.41.1", False),
        ("3.0.0", ">= 1.0.0 junk", True),
        ("0.0.1", "<= v0.0.0-20260730095252-e6f5ca700c4c", False),
        ("1.1.21", "< 1.1.22, >= 2.0.0 < 2.1.8", True),
        ("1.5.0", "< 1.1.22, >= 2.0.0 < 2.1.8", True),
    ],
)
def test_in_range_follows_github_range_syntax(version, rng, expected):
    assert dep_audit.in_range(version, rng) is expected


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        ("https://github.com/tauri-apps/tauri", ("tauri-apps", "tauri")),
        ("git+https://github.com/tauri-apps/tauri.git", ("tauri-apps", "tauri")),
        ("https://github.com/unicode-org/icu4x/tree/main/utils/zerovec", ("unicode-org", "icu4x")),
        ("github:sveltejs/svelte", ("sveltejs", "svelte")),
        ("vitejs/vite", ("vitejs", "vite")),
        ("https://gitlab.com/a/b", None),
        (None, None),
    ],
)
def test_github_repo_is_read_from_urls_and_npm_shorthand(text, expected):
    assert dep_audit.github_repo(text) == expected


def test_an_unreviewed_repository_advisory_fails_the_cargo_check():
    fetch = FakeFetch(
        {
            repo_url("tauri-apps", "tauri"): [
                advisory("GHSA-a", "high", ("rust", "tauri", ">= 2.0.0, <= 2.11.5"))
            ]
        }
    )
    cargo = inventory(("tauri", "2.11.5", "https://github.com/tauri-apps/tauri"))
    assert_failed(audit_only("cargo", fetch, cargo=cargo))


def test_a_patched_version_passes_the_cargo_check():
    fetch = FakeFetch(
        {
            repo_url("tauri-apps", "tauri"): [
                advisory("GHSA-a", "high", ("rust", "tauri", ">= 2.0.0, <= 2.11.5"))
            ]
        }
    )
    cargo = inventory(("tauri", "2.11.6", "https://github.com/tauri-apps/tauri"))
    assert audit_only("cargo", fetch, cargo=cargo) == 0


def test_an_advisory_for_another_package_of_the_same_repository_is_matched_by_name():
    fetch = FakeFetch(
        {
            repo_url("tauri-apps", "plugins-workspace"): [
                advisory("GHSA-b", "medium", ("rust", "tauri-plugin-fs", ">= 2.0.0, < 2.5.2"))
            ]
        }
    )
    cargo = inventory(
        ("tauri-plugin-dialog", "2.7.2", "https://github.com/tauri-apps/plugins-workspace"),
        ("tauri-plugin-fs", "2.5.1", None),
    )
    assert_failed(audit_only("cargo", fetch, cargo=cargo))


def test_a_low_advisory_is_shown_but_passes(capsys):
    fetch = FakeFetch(
        {repo_url("contain-rs", "bit-vec"): [advisory("GHSA-c", "low", ("rust", "bit-vec", "<= 0.9.1"))]}
    )
    cargo = inventory(("bit-vec", "0.8.0", "https://github.com/contain-rs/bit-vec"))
    assert audit_only("cargo", fetch, cargo=cargo) == 0
    assert "GHSA-c" in capsys.readouterr().out


def forbidden(url, remaining):
    return dep_audit.urllib.error.HTTPError(
        url, 403, "Forbidden", {"X-RateLimit-Remaining": remaining}, None
    )


def test_a_reviewed_copy_the_token_may_not_read_leaves_the_repositorys_ranges(capsys):
    global_url = f"{GITHUB}/advisories/GHSA-c"
    fetch = FakeFetch(
        {
            repo_url("contain-rs", "bit-vec"): [
                advisory("GHSA-c", "low", ("rust", "bit-vec", "<= 0.9.1"))
            ],
            global_url: forbidden(global_url, "59"),
        }
    )
    cargo = inventory(("bit-vec", "0.8.0", "https://github.com/contain-rs/bit-vec"))
    assert audit_only("cargo", fetch, cargo=cargo) == 0
    assert "GHSA-c" in capsys.readouterr().out


def test_a_rate_limited_reviewed_copy_stops_the_cargo_check():
    global_url = f"{GITHUB}/advisories/GHSA-c"
    fetch = FakeFetch(
        {
            repo_url("contain-rs", "bit-vec"): [
                advisory("GHSA-c", "low", ("rust", "bit-vec", "<= 0.9.1"))
            ],
            global_url: forbidden(global_url, "0"),
        }
    )
    cargo = inventory(("bit-vec", "0.8.0", "https://github.com/contain-rs/bit-vec"))
    assert_failed(audit_only("cargo", fetch, cargo=cargo))


def test_npm_keeps_the_high_threshold_of_npm_audit(capsys):
    medium = FakeFetch(
        {repo_url("vitejs", "vite"): [advisory("GHSA-d", "medium", ("npm", "vite", "<= 8.2.3"))]}
    )
    high = FakeFetch(
        {repo_url("vitejs", "vite"): [advisory("GHSA-e", "high", ("npm", "vite", "<= 8.2.3"))]}
    )
    npm = inventory(("vite", "8.2.1", "vitejs/vite"))
    assert audit_only("npm", medium, npm=npm) == 0
    assert_failed(audit_only("npm", high, npm=npm))
    capsys.readouterr()

    unreadable = FakeFetch(
        {repo_url("vitejs", "vite"): [advisory("GHSA-u", "medium", ("npm", "vite", "<= 8.2.x"))]}
    )
    assert_failed(audit_only("npm", unreadable, npm=npm))
    err = capsys.readouterr()
    assert any("GHSA-u" in line and "<= 8.2.x" in line for line in (err.out + err.err).splitlines())


# A reading in range-readings.json is a person's reading of a range the grammar cannot read.
# The tests name the readings file `AdvisorySources.range_readings` (a Path); the implementation
# must read it from that attribute (default: scripts/dep-audit/range-readings.json).
UNREADABLE = "affects 8.x"


def readings_entry(ghsa="GHSA-r", package="vite", rng=UNREADABLE, reading=("<= 8.2.3",), reason="why"):
    return {"ghsa_id": ghsa, "package": package, "range": rng, "reading": list(reading), "reason": reason}


def audit_with_readings(
    tmp_path, entries, version, *, ghsa="GHSA-r", rng=UNREADABLE, raw_text=None, readings_path=None
):
    path = readings_path
    if path is None:
        path = tmp_path / "range-readings.json"
        path.write_text(raw_text if raw_text is not None else json.dumps(entries), encoding="utf-8")
    fetch = FakeFetch(
        {repo_url("vitejs", "vite"): [advisory(ghsa, "high", ("npm", "vite", rng))]}
    )
    sources = sources_with(fetch, npm=inventory(("vite", version, "vitejs/vite")))
    sources.range_readings = path
    return run_main(["--only", "npm"], Recorder(), sources=sources)


@pytest.mark.parametrize(
    ("reading", "installed", "hit"),
    [
        (("<= 8.2.3",), "8.2.1", True),
        (("<= 8.2.3",), "9.0.0", False),
        (("< 1.0.0", ">= 8.0.0, < 8.3.0"), "8.2.1", True),
        (("< 1.0.0", ">= 8.0.0, < 8.3.0"), "9.0.0", False),
        ((), "8.2.1", False),
    ],
    ids=["inside", "outside", "or-second-group", "or-outside", "empty-hits-nothing"],
)
def test_a_reading_of_an_unreadable_range_still_compares_the_installed_version(
    tmp_path, capsys, reading, installed, hit
):
    rc = audit_with_readings(tmp_path, [readings_entry(reading=reading)], installed)
    out = capsys.readouterr()
    lines = (out.out + out.err).splitlines()
    assert not any("GHSA-r" in line and "not readable" in line for line in lines), lines
    assert any(
        "GHSA-r" in line and "read as" in line and "range-readings.json" in line for line in out.out.splitlines()
    ), out.out
    if hit:
        assert_failed(rc)
    else:
        assert rc == 0


@pytest.mark.parametrize(
    "mismatch",
    [
        {"rng": "affects 8.y"},
        {"rng": UNREADABLE + " "},
        {"ghsa": "GHSA-other"},
        {"package": "vitest"},
    ],
    ids=["range-one-char", "range-trailing-space", "ghsa", "package"],
)
def test_a_reading_that_does_not_match_exactly_leaves_the_range_unreadable_and_red(tmp_path, capsys, mismatch):
    entry = readings_entry(
        ghsa=mismatch.get("ghsa", "GHSA-r"),
        package=mismatch.get("package", "vite"),
        rng=mismatch.get("rng", UNREADABLE),
        reading=(),
    )
    # The installed version is outside any reading, so only a wrongly used reading would pass.
    assert_failed(audit_with_readings(tmp_path, [entry], "9.0.0"))
    err = capsys.readouterr()
    assert any("GHSA-r" in l and "not readable" in l for l in (err.out + err.err).splitlines())


def _broken(entry_edit):
    # Another advisory than the matching entry's, so only the edit can make the file untrusted.
    entry = readings_entry(ghsa="GHSA-other", reading=())
    entry_edit(entry)
    return [readings_entry(reading=()), entry]


@pytest.mark.parametrize(
    "entries",
    [
        _broken(lambda e: e.pop("range")),
        _broken(lambda e: e.pop("reading")),
        _broken(lambda e: e.pop("ghsa_id")),
        _broken(lambda e: e.update(reading="<= 8.2.3")),
        _broken(lambda e: e.update(reading=["<= 8.2.x"])),
        _broken(lambda e: e.update(reading=[None])),
        _broken(lambda e: e.update(package=7)),
        _broken(lambda e: e.pop("reason")),
        _broken(lambda e: e.update(ghsa_id="")),
        [readings_entry(reading=()), readings_entry(reading=())],
        [readings_entry(reading=()), "GHSA-r"],
        {"ghsa_id": "GHSA-r"},
    ],
    ids=["no-range", "no-reading", "no-ghsa", "reading-not-list", "reading-unparseable", "reading-null",
         "package-type", "no-reason", "empty-ghsa", "repeated", "entry-not-an-object", "not-a-list"],
)
def test_a_broken_readings_file_fails_the_check_even_when_another_entry_matches(tmp_path, entries):
    # The first entry matches and would pass 9.0.0; the file as a whole must not be trusted.
    assert_failed(audit_with_readings(tmp_path, entries, "9.0.0"))


@pytest.mark.parametrize("unreadable", ["not-json", "missing"])
def test_a_readings_file_that_cannot_be_read_fails_the_check(tmp_path, capsys, unreadable):
    if unreadable == "not-json":
        rc = audit_with_readings(tmp_path, None, "9.0.0", raw_text="[{")
    else:
        rc = audit_with_readings(
            tmp_path, [], "9.0.0", readings_path=tmp_path / "absent" / "range-readings.json"
        )
    assert_failed(rc)
    err = capsys.readouterr().err
    assert any(line.startswith("[npm] range-readings.json:") for line in err.splitlines()), err


def test_the_reviewed_ranges_replace_a_repositorys_loose_ones():
    fetch = FakeFetch(
        {
            repo_url("bytecodealliance", "rustix"): [
                advisory("GHSA-f", "medium", ("rust", "rustix", "> 0.35.11"))
            ],
            f"{GITHUB}/advisories/GHSA-f": {
                "vulnerabilities": [
                    {
                        "package": {"ecosystem": "rust", "name": "rustix"},
                        "vulnerable_version_range": ">= 0.38.0, < 0.38.19",
                    }
                ]
            },
        }
    )
    cargo = inventory(("rustix", "1.1.5", "https://github.com/bytecodealliance/rustix"))
    assert audit_only("cargo", fetch, cargo=cargo) == 0


def test_a_withdrawn_advisory_is_ignored():
    fetch = FakeFetch(
        {
            repo_url("tauri-apps", "tauri"): [
                advisory("GHSA-g", "high", ("rust", "tauri", "<= 2.11.5"), withdrawn="2026-01-01")
            ]
        }
    )
    cargo = inventory(("tauri", "2.11.5", "https://github.com/tauri-apps/tauri"))
    assert audit_only("cargo", fetch, cargo=cargo) == 0


# A repository advisory may name the version that fixed it while its range has no upper
# bound; shaped after flatted's published advisory, whose global copy does not exist.
FLATTED_GHSA = "GHSA-2pmx-fqfh-7m9p"
FLATTED_GLOBAL_URL = f"{GITHUB}/advisories/{FLATTED_GHSA}"


def flatted_fetch(rng, patched, *more_pages):
    pages = {
        repo_url("webreflection", "flatted"): [
            advisory(FLATTED_GHSA, "high", ("npm", "flatted", rng, *patched))
        ]
    }
    for extra in more_pages:
        pages.update(extra)
    return FakeFetch(pages)


def flatted(version):
    return inventory(("flatted", version, "WebReflection/flatted"))


@pytest.mark.parametrize(
    ("rng", "global_answer"),
    [
        (">= 2.0.2", None),
        (">= 2.0.2", "forbidden"),
        ("> 2.0.1", None),
    ],
)
def test_an_unbounded_range_passes_the_version_its_advisory_names_as_patched(rng, global_answer, capsys):
    extra = {FLATTED_GLOBAL_URL: forbidden(FLATTED_GLOBAL_URL, "59")} if global_answer else {}
    fetch = flatted_fetch(rng, ("3.5.0",), extra)
    assert audit_only("npm", fetch, npm=flatted("3.5.0")) == 0
    out = capsys.readouterr().out
    lines = [
        line
        for line in out.splitlines()
        if FLATTED_GHSA in line and "flatted" in line and "patched at 3.5.0; range says vulnerable" in line
    ]
    assert len(lines) == 1, out


@pytest.mark.parametrize(
    ("rng", "patched", "installed"),
    [
        (">= 2.0.2", "3.5.0", "3.4.9"),
        (">= 0", "0", "1.0.0"),
        (">= 0", "0.0.0", "1.0.0"),
        (">= 1.0.0", "1.0.0", "1.2.0"),
        ("> 2.0.1", "2.0.1", "2.5.0"),
        (">= 1.0.0", "1.5.0", "4.0.0"),
        (">= 0.38.0", "0.38.5", "0.39.0"),
        (">= 2.0.2 junk", "3.5.0", "3.5.0"),
    ],
)
def test_the_range_alone_decides_unless_the_patched_version_fixes_the_installed_line(rng, patched, installed):
    fetch = flatted_fetch(rng, (patched,))
    assert_failed(audit_only("npm", fetch, npm=flatted(installed)))


def test_patched_versions_across_release_lines_leave_the_range_alone():
    fetch = flatted_fetch(">= 1.0.0", ("1.2.3, 2.0.1",))
    assert_failed(audit_only("npm", fetch, npm=flatted("2.0.1")))


@pytest.mark.parametrize("patched", [(), ("",), (None,), ("TBD",)], ids=["absent", "empty", "null", "unreadable"])
def test_without_a_single_patched_version_the_range_alone_decides(patched):
    fetch = flatted_fetch(">= 2.0.2", patched)
    assert_failed(audit_only("npm", fetch, npm=flatted("3.5.0")))


def test_a_range_with_an_upper_bound_keeps_its_own_word():
    fetch = flatted_fetch(">= 2.0.0, < 3.6.0", ("3.5.0",))
    assert_failed(audit_only("npm", fetch, npm=flatted("3.5.0")))


def test_the_patched_version_does_not_skip_the_reviewed_copy():
    reviewed = {
        FLATTED_GLOBAL_URL: {
            "vulnerabilities": [
                {
                    "package": {"ecosystem": "npm", "name": "flatted"},
                    "vulnerable_version_range": "< 3.5.2",
                    "first_patched_version": "3.5.2",
                }
            ]
        }
    }
    fetch = flatted_fetch(">= 2.0.2", ("3.5.0",), reviewed)
    assert_failed(audit_only("npm", fetch, npm=flatted("3.5.0")))
    assert FLATTED_GLOBAL_URL in fetch.urls


def test_an_unreadable_repository_is_counted_not_failed(capsys):
    cargo = inventory(("gone", "1.0.0", "https://github.com/someone/gone"))
    assert audit_only("cargo", FakeFetch({}), cargo=cargo) == 0
    assert "1 not readable" in capsys.readouterr().out


def test_osv_reports_a_reviewed_advisory_cargo_audit_does_not_know(monkeypatch):
    def osv(body):
        return {
            "results": [
                {"vulns": [{"id": "GHSA-h"}]} if q["package"]["name"] == "tauri" else {}
                for q in body["queries"]
            ]
        }

    fetch = FakeFetch(
        {dep_audit.OSV_VULN_URL + "GHSA-h": {"id": "GHSA-h", "database_specific": {"severity": "MODERATE"}}},
        osv=osv,
    )
    cargo = inventory(("tauri", "2.11.0", None))
    assert_failed(audit_only("cargo", fetch, cargo=cargo))


def test_rustsec_notices_and_their_github_copies_stay_warnings():
    notice = {
        "id": "RUSTSEC-1",
        "affected": [{"database_specific": {"informational": "unsound"}}],
    }
    copy = {"id": "GHSA-i", "aliases": ["RUSTSEC-1"], "database_specific": {"severity": "MODERATE"}}

    def osv(body):
        return {"results": [{"vulns": [{"id": "RUSTSEC-1"}, {"id": "GHSA-i"}]} for _ in body["queries"]]}

    fetch = FakeFetch(
        {dep_audit.OSV_VULN_URL + "RUSTSEC-1": notice, dep_audit.OSV_VULN_URL + "GHSA-i": copy},
        osv=osv,
    )
    cargo = inventory(("glib", "0.18.5", None))
    assert audit_only("cargo", fetch, cargo=cargo) == 0


def test_without_a_github_credential_the_check_cannot_pass(capsys):
    rc = run_main(["--only", "cargo"], Recorder(), sources=sources_with(FakeFetch({}), credential=None))
    assert_failed(rc)
    assert "gh auth login" in capsys.readouterr().err


def test_an_unreachable_advisory_source_cannot_pass():
    def broken(url, body, credential):
        raise dep_audit.urllib.error.URLError("offline")

    cargo = inventory(("tauri", "2.11.6", None))
    assert_failed(audit_only("cargo", broken, cargo=cargo))


def test_npm_inventory_skips_an_uninstalled_optional_package_and_reads_repositories(tmp_path):
    (tmp_path / "node_modules" / "vite").mkdir(parents=True)
    (tmp_path / "node_modules" / "vite" / "package.json").write_text(
        '{"repository": {"url": "git+https://github.com/vitejs/vite.git"}}', encoding="utf-8"
    )
    (tmp_path / "package-lock.json").write_text(
        """{"packages": {
            "": {"name": "gui"},
            "node_modules/vite": {"version": "8.2.4"},
            "node_modules/@rolldown/binding-android-arm64": {"version": "1.0.0", "optional": true}
        }}""",
        encoding="utf-8",
    )
    inv = dep_audit.npm_inventory(tmp_path)
    assert inv.versions == {"vite": {"8.2.4"}, "@rolldown/binding-android-arm64": {"1.0.0"}}
    assert inv.repos == {("vitejs", "vite")}


def test_npm_inventory_needs_an_installed_tree(tmp_path):
    (tmp_path / "package-lock.json").write_text(
        '{"packages": {"node_modules/vite": {"version": "8.2.4"}}}', encoding="utf-8"
    )
    with pytest.raises(dep_audit.AdvisoryError, match="npm ci"):
        dep_audit.npm_inventory(tmp_path)


# ---------------------------------------------------------------------------
# vendor: the copy of the notification plugin
#
# The copy is the upstream .crate with vendor/tauri-plugin-notification.patch applied,
# recorded in vendor/tauri-plugin-notification.md. All four checks belong to `vendor`.
# ---------------------------------------------------------------------------

PLUGIN = "tauri-plugin-notification"
UPSTREAM_VERSION = "2.8.1"
CRATE_URL = f"https://static.crates.io/crates/{PLUGIN}/{PLUGIN}-{UPSTREAM_VERSION}.crate"
CRATES_IO_API_URL = f"https://crates.io/api/v1/crates/{PLUGIN}"
PLUGIN_REPOSITORY = "https://github.com/tauri-apps/plugins-workspace"

UPSTREAM_FILES = {
    "Cargo.toml": (
        "[package]\n"
        f'name = "{PLUGIN}"\n'
        f'version = "{UPSTREAM_VERSION}"\n'
        f'repository = "{PLUGIN_REPOSITORY}"\n'
    ).encode(),
    "Cargo.lock": b"# the lock the crate ships\n",
    "README.md": b"# the upstream readme\n",
    "src/desktop.rs": b"fn on_signal() {}\n",
}

PLUGIN_PATCH = b"""diff --git a/Cargo.lock b/Cargo.lock
deleted file mode 100644
--- a/Cargo.lock
+++ /dev/null
@@ -1 +0,0 @@
-# the lock the crate ships
diff --git a/src/desktop.rs b/src/desktop.rs
--- a/src/desktop.rs
+++ b/src/desktop.rs
@@ -1 +1,2 @@
 fn on_signal() {}
+fn activation_token() {}
"""

COPY_FILES = {
    "Cargo.toml": UPSTREAM_FILES["Cargo.toml"],
    "README.md": UPSTREAM_FILES["README.md"],
    "src/desktop.rs": b"fn on_signal() {}\nfn activation_token() {}\n",
}

REGISTRY_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"


def sha256(data: bytes) -> str:
    return dep_audit.hashlib.sha256(data).hexdigest()


def crate_archive(files, mtime=0) -> bytes:
    import io
    import tarfile

    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for relpath, data in sorted(files.items()):
            entry = tarfile.TarInfo(f"{PLUGIN}-{UPSTREAM_VERSION}/{relpath}")
            entry.size = len(data)
            entry.mtime = mtime
            archive.addfile(entry, io.BytesIO(data))
    return buffer.getvalue()


def plugin_record(crate_sha, table, seen=UPSTREAM_VERSION) -> str:
    lines = [
        f"# {PLUGIN} (vendored)",
        "",
        f"- Upstream version: `{UPSTREAM_VERSION}`",
        f"- Crate SHA-256: `{crate_sha}`",
    ]
    if seen is not None:
        lines.append(f"- Seen upstream version: `{seen}`")
    lines += ["", "| File | SHA-256 |", "|---|---|"]
    lines += [f"| `{relpath}` | `{digest}` |" for relpath, digest in sorted(table.items())]
    return "\n".join(lines) + "\n"


def workspace_lock(plugin_source=None) -> str:
    plugin = [f'name = "{PLUGIN}"', f'version = "{UPSTREAM_VERSION}"']
    if plugin_source is not None:
        plugin += [f'source = "{plugin_source}"', 'checksum = "' + "0" * 64 + '"']
    return "\n".join(
        [
            "version = 4",
            "",
            "[[package]]",
            'name = "serde"',
            'version = "1.0.228"',
            f'source = "{REGISTRY_SOURCE}"',
            'checksum = "' + "1" * 64 + '"',
            "",
            "[[package]]",
            *plugin,
            "dependencies = [",
            ' "serde",',
            "]",
            "",
        ]
    )


class PluginCopy:
    """A repository root holding the copy, its record, its patch and the workspace lock."""

    def __init__(self, root: Path):
        self.root = root
        self.crate = crate_archive(UPSTREAM_FILES)
        self.copy_dir = root / "vendor" / PLUGIN
        for relpath, data in COPY_FILES.items():
            self.write_copy_file(relpath, data)
        (root / "vendor" / f"{PLUGIN}.patch").write_bytes(PLUGIN_PATCH)
        self.write_record()
        self.write_lock()

    def write_copy_file(self, relpath, data):
        path = self.copy_dir / relpath
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)

    def table(self):
        return {
            path.relative_to(self.copy_dir).as_posix(): sha256(path.read_bytes())
            for path in sorted(self.copy_dir.rglob("*"))
            if path.is_file()
        }

    def write_record(self, *, crate_sha=None, seen=UPSTREAM_VERSION):
        text = plugin_record(crate_sha or sha256(self.crate), self.table(), seen)
        (self.root / "vendor" / f"{PLUGIN}.md").write_bytes(text.encode())

    def write_lock(self, plugin_source=None):
        (self.root / "Cargo.lock").write_bytes(workspace_lock(plugin_source).encode())


class FakeDownload:
    """Answers the bytes of known URLs; an unknown URL raises a 404."""

    def __init__(self, files):
        self.files = files
        self.urls = []

    def __call__(self, url):
        self.urls.append(url)
        if url in self.files:
            return self.files[url]
        raise dep_audit.urllib.error.HTTPError(url, 404, "Not Found", {}, None)


def crates_io_answer(max_stable):
    return {"crate": {"name": PLUGIN, "max_stable_version": max_stable, "max_version": "3.0.0-alpha.3"}}


def copy_sources(
    copy, *, latest=UPSTREAM_VERSION, pages=None, osv=None, credential="fake-credential", download=None
):
    answers = {CRATES_IO_API_URL: crates_io_answer(latest)}
    answers.update(pages or {})
    sources = sources_with(FakeFetch(answers, osv=osv), credential=credential)
    sources.notification_copy_root = copy.root
    sources.download = download if download is not None else FakeDownload({CRATE_URL: copy.crate})
    return sources


_QUIET_COPY = {}


@pytest.fixture(autouse=True, scope="session")
def _quiet_plugin_copy(tmp_path_factory):
    _QUIET_COPY["copy"] = PluginCopy(tmp_path_factory.mktemp("quiet-plugin-copy"))


@pytest.fixture
def plugin_copy(tmp_path):
    return PluginCopy(tmp_path)


def vendor_only(copy, rec=None, **kw):
    return run_main(["--only", "vendor"], rec or Recorder(), sources=copy_sources(copy, **kw))


def test_the_plugin_copy_is_its_upstream_crate_with_the_patch_applied(plugin_copy):
    rec = Recorder()
    assert vendor_only(plugin_copy, rec) == 0
    assert rec.calls == []

    # The copy and the table changed together, the patch left alone.
    plugin_copy.write_copy_file("README.md", b"# a readme the patch does not make\n")
    plugin_copy.write_record()
    assert_failed(vendor_only(plugin_copy))


def test_a_crate_other_than_the_recorded_one_fails_the_vendor_check(plugin_copy):
    assert vendor_only(plugin_copy) == 0
    # The same files packed again: only the recorded SHA-256 tells it apart.
    other = crate_archive(UPSTREAM_FILES, mtime=1)
    assert other != plugin_copy.crate
    assert_failed(vendor_only(plugin_copy, download=FakeDownload({CRATE_URL: other})))


def test_the_plugin_copy_is_checked_against_osv_and_its_repository_advisories(plugin_copy, capsys):
    assert vendor_only(plugin_copy) == 0

    def osv(body):
        return {
            "results": [
                {"vulns": [{"id": "GHSA-n"}]} if q["package"]["name"] == PLUGIN else {}
                for q in body["queries"]
            ]
        }

    osv_hit = {dep_audit.OSV_VULN_URL + "GHSA-n": {"id": "GHSA-n", "database_specific": {"severity": "HIGH"}}}
    assert_failed(vendor_only(plugin_copy, pages=osv_hit, osv=osv))

    repo_hit = {
        repo_url("tauri-apps", "plugins-workspace"): [
            advisory("GHSA-p", "high", ("rust", PLUGIN, f"<= {UPSTREAM_VERSION}"))
        ]
    }
    assert_failed(vendor_only(plugin_copy, pages=repo_hit))
    capsys.readouterr()

    passed_hit = {
        repo_url("tauri-apps", "plugins-workspace"): [
            advisory("GHSA-q", "high", ("rust", PLUGIN, ">= 2.0.0", UPSTREAM_VERSION))
        ]
    }
    assert vendor_only(plugin_copy, pages=passed_hit) == 0
    lines = [
        line
        for line in capsys.readouterr().out.splitlines()
        if line.startswith("[vendor]") and f"patched at {UPSTREAM_VERSION}; range says vulnerable" in line
    ]
    assert len(lines) == 1, lines


def test_a_newer_stable_upstream_than_the_seen_version_fails_the_vendor_check(plugin_copy):
    assert vendor_only(plugin_copy, latest=UPSTREAM_VERSION) == 0
    assert_failed(vendor_only(plugin_copy, latest="2.8.2"))

    # Recording the newer version as seen is the decision to keep the copy as it is.
    plugin_copy.write_record(seen="2.8.2")
    assert vendor_only(plugin_copy, latest="2.8.2") == 0

    plugin_copy.write_record(seen=None)
    assert_failed(vendor_only(plugin_copy, latest=UPSTREAM_VERSION))


def test_the_lock_must_take_the_plugin_from_its_copy(plugin_copy):
    assert vendor_only(plugin_copy) == 0
    plugin_copy.write_lock(plugin_source=REGISTRY_SOURCE)
    assert_failed(vendor_only(plugin_copy))


def test_without_network_or_a_github_credential_the_vendor_check_cannot_pass(plugin_copy, capsys):
    def offline(*_):
        raise dep_audit.urllib.error.URLError("offline")

    sources = copy_sources(plugin_copy, download=offline)
    sources.fetch = offline
    assert_failed(run_main(["--only", "vendor"], Recorder(), sources=sources))
    assert f"vendor {dep_audit.NOT_STARTED}" in capsys.readouterr().out

    assert_failed(vendor_only(plugin_copy, credential=None))
    assert "gh auth login" in capsys.readouterr().err


# vendor: the pinned hashes of the bundled conpty pair

HASH_A = "a" * 64
HASH_B = "b" * 64
PINS_WITH_CONSTANT_NAMES = f"""
pub const CONPTY_DLL_NAME: &str = "conpty.dll";
pub const OPEN_CONSOLE_EXE_NAME: &str = "OpenConsole.exe";
pub const PINNED_FILES: [PinnedFile; 2] = [
    PinnedFile {{
        name: CONPTY_DLL_NAME,
        sha256: "{HASH_A}",
    }},
    PinnedFile {{
        name: OPEN_CONSOLE_EXE_NAME,
        sha256: "{HASH_B}",
    }},
];
"""


def test_pinned_hash_reads_names_given_as_literals_or_as_constants():
    assert dep_audit._pinned_hash(PINS_WITH_CONSTANT_NAMES, "conpty.dll") == HASH_A
    assert dep_audit._pinned_hash(PINS_WITH_CONSTANT_NAMES, "OpenConsole.exe") == HASH_B
    literal = f'PinnedFile {{ name: "conpty.dll", sha256: "{HASH_A}" }}'
    assert dep_audit._pinned_hash(literal, "conpty.dll") == HASH_A


def test_pinned_hash_is_none_when_the_name_cannot_be_resolved():
    undefined = PINS_WITH_CONSTANT_NAMES.replace("pub const CONPTY_DLL_NAME", "pub const OTHER_NAME")
    assert dep_audit._pinned_hash(undefined, "conpty.dll") is None
    assert dep_audit._pinned_hash(PINS_WITH_CONSTANT_NAMES, "missing.dll") is None
