#!/usr/bin/env python3
"""Audit the Rust and npm dependencies for known vulnerabilities.

The same script is run by hand before a push and by CI, so the failure
criteria live here and nowhere else. See README.md for how to call it and
how to handle a failure.

Standard library only.
"""

from __future__ import annotations

import argparse
import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Dict, List, NamedTuple, Optional, Sequence, Set, Tuple

REPO_ROOT = Path(__file__).resolve().parents[2]
GUI_DIR = REPO_ROOT / "gui"

# The bundled pseudoconsole: the files, the hashes recorded next to them, and the
# hashes the daemon pins. All three must agree.
CONPTY_DIR = REPO_ROOT / "vendor" / "conpty"
CONPTY_FILES = {"conpty.dll": "x64/conpty.dll", "OpenConsole.exe": "x64/OpenConsole.exe"}
CONPTY_PINS = REPO_ROOT / "crates" / "yagura-os" / "src" / "bundled_conpty_pins.rs"

CARGO_AUDIT_VERSION = "0.22.2"
CARGO_AUDIT_INSTALL = f"cargo install cargo-audit --version {CARGO_AUDIT_VERSION} --locked"

PASSED = "passed"
FAILED = "failed"
NOT_STARTED = "could not start"

Run = Callable[[List[str], Path], int]
Which = Callable[[str], Optional[str]]


@dataclass
class Check:
    name: str
    executable: str
    args: List[str]
    cwd: Path
    # Executables that must be found before the check is started, each with the
    # hint printed when it is missing.
    required: List[tuple]


def _npm_executable(platform: str) -> str:
    # npm is a batch file on Windows; without a shell only the full name starts it.
    return "npm.cmd" if platform == "win32" else "npm"


def _checks(platform: str) -> dict:
    npm = _npm_executable(platform)
    return {
        # cargo-audit's default exit code already leaves warnings
        # (unmaintained, unsound, yanked) green and vulnerabilities red.
        "cargo": Check(
            name="cargo",
            executable="cargo",
            args=["audit"],
            cwd=REPO_ROOT,
            required=[
                ("cargo", "install Rust (https://rustup.rs)"),
                # Without cargo-audit, `cargo audit` exits non-zero just like a
                # vulnerability would, so its absence is detected up front.
                ("cargo-audit", f"install it with: {CARGO_AUDIT_INSTALL}"),
            ],
        ),
        # All dependencies, not just production ones: the dev/prod split does
        # not say what ends up in the bundle (the svelte runtime is a devDependency).
        "npm": Check(
            name="npm",
            executable=npm,
            args=["audit", "--audit-level=high"],
            cwd=GUI_DIR,
            required=[(npm, "install Node.js (https://nodejs.org), which ships npm")],
        ),
    }


def _pinned_hash(pins: str, name: str) -> Optional[str]:
    # `name` is a string literal or an identifier bound by `const IDENT: &str = "...";`
    # in the same file; an identifier that is not defined there resolves to nothing.
    consts = dict(re.findall(r'\bconst\s+(\w+)\s*:\s*&(?:\'static\s+)?str\s*=\s*"([^"]*)"\s*;', pins))
    for field, digest in re.findall(r'name:\s*("[^"]*"|\w+),\s*sha256:\s*"([0-9a-f]{64})"', pins):
        resolved = field[1:-1] if field.startswith('"') else consts.get(field)
        if resolved == name:
            return digest
    return None


def conpty_pinned_hashes() -> Dict[str, Optional[str]]:
    """Maps each bundled file name to the SHA-256 the daemon pins; None when not found.

    Raises OSError when the pins file cannot be read."""
    pins = CONPTY_PINS.read_text(encoding="utf-8")
    return {name: _pinned_hash(pins, name) for name in CONPTY_FILES}


def conpty_problems(directory: Path) -> List[str]:
    """Checks the bundled pair sitting directly in `directory` against the pinned hashes.

    Returns one line per problem; empty when the pair matches the pins."""
    problems = []
    for name, pinned in conpty_pinned_hashes().items():
        path = directory / name
        if pinned is None:
            problems.append(f"{name}: no pinned hash found")
            continue
        try:
            actual = hashlib.sha256(path.read_bytes()).hexdigest()
        except OSError as exc:
            problems.append(f"{name}: cannot read {path}: {exc}")
            continue
        if actual != pinned:
            problems.append(f"{name}: file {actual}, pinned in code {pinned}")
    return problems


def _recorded_conpty_hashes(readme: str, pins: str) -> dict:
    """Maps each bundled file name to (README hash, pinned-in-code hash); None when absent."""
    found = {}
    for name, relpath in CONPTY_FILES.items():
        in_readme = re.search(rf"`{re.escape(relpath)}`\s*\|\s*`([0-9a-f]{{64}})`", readme)
        found[name] = (in_readme.group(1) if in_readme else None, _pinned_hash(pins, name))
    return found


def _check_vendor_conpty() -> str:
    """Checks vendor/conpty against the recorded and pinned hashes, in process."""
    try:
        readme = (CONPTY_DIR / "README.md").read_text(encoding="utf-8")
        pins = CONPTY_PINS.read_text(encoding="utf-8")
        recorded = _recorded_conpty_hashes(readme, pins)
        problems = []
        for name, relpath in CONPTY_FILES.items():
            actual = hashlib.sha256((CONPTY_DIR / relpath).read_bytes()).hexdigest()
            in_readme, in_pins = recorded[name]
            if in_readme is None or in_pins is None:
                problems.append(f"{name}: no recorded hash found (README: {in_readme}, pins: {in_pins})")
            elif not (actual == in_readme == in_pins):
                problems.append(
                    f"{name}: file {actual}, README {in_readme}, pinned in code {in_pins}"
                )
    except OSError as exc:
        print(f"[vendor] could not read the bundled ConPTY: {exc}", file=sys.stderr)
        return NOT_STARTED
    for problem in problems:
        print(f"[vendor] {problem}", file=sys.stderr)
    return FAILED if problems else PASSED


# ---------------------------------------------------------------------------
# Advisory databases beyond cargo audit / npm audit
#
# cargo audit reads RustSec alone and npm audit reads GitHub's reviewed
# advisories alone. An advisory a project publishes in its own repository is
# missing from both until GitHub reviews it, which can take weeks, and a
# reviewed GitHub advisory for a crate may never reach RustSec. So each check
# also reads OSV (RustSec and reviewed GitHub advisories together, for crates)
# and the published advisories of every GitHub repository a locked package
# comes from.
# ---------------------------------------------------------------------------

USER_AGENT = "yagura-dep-audit"
OSV_BATCH_URL = "https://api.osv.dev/v1/querybatch"
OSV_VULN_URL = "https://api.osv.dev/v1/vulns/"
GITHUB_API = "https://api.github.com"
OSV_BATCH_MAX = 1000
REPO_FETCH_WORKERS = 8

# Severities that are printed but do not fail each check. npm keeps the threshold its
# own `npm audit --audit-level=high` uses; a severity that is missing fails. A vendored
# crate is held to the bar of the crates cargo resolves from the registry.
PASSING_SEVERITIES = {"cargo": {"low"}, "npm": {"low", "medium"}, "vendor": {"low"}}

Fetch = Callable[[str, Optional[dict], Optional[str]], Tuple[object, Dict[str, str]]]


class AdvisoryError(Exception):
    """An advisory source could not be read; the check cannot pass."""


@dataclass
class Inventory:
    """The locked packages of one ecosystem and the GitHub repositories they come from."""

    versions: Dict[str, Set[str]] = field(default_factory=dict)
    repos: Set[Tuple[str, str]] = field(default_factory=set)

    def add(self, name: str, version: str, repository: Optional[str]) -> None:
        self.versions.setdefault(name, set()).add(version)
        repo = github_repo(repository)
        if repo is not None:
            self.repos.add(repo)


@dataclass
class Finding:
    package: str
    version: str
    advisory: str
    severity: str
    summary: str

    def fails(self, check_name: str) -> bool:
        return self.severity not in PASSING_SEVERITIES[check_name]


_GITHUB_REPO = re.compile(r"github\.com[/:]([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+?)(?:\.git)?(?:[/#?]|$)")


def github_repo(repository: Optional[str]) -> Optional[Tuple[str, str]]:
    """(owner, repo) of a repository URL or npm shorthand, lowercased; None when not on GitHub."""
    if not repository:
        return None
    text = repository.strip()
    shorthand = re.fullmatch(r"(?:github:)?([A-Za-z0-9_.-]+)/([A-Za-z0-9_.-]+)", text)
    match = shorthand or _GITHUB_REPO.search(text)
    if match is None:
        return None
    return match.group(1).lower(), match.group(2).lower()


def _version_key(version: str) -> Tuple:
    """Orders semver-like versions: numeric parts, then a release after its pre-releases."""
    core, _, pre = version.strip().lstrip("v").partition("-")
    core = core.split("+", 1)[0]
    numbers = tuple(int(part) if part.isdigit() else 0 for part in core.split("."))
    numbers = numbers + (0,) * (3 - len(numbers))
    if not pre:
        return numbers + ((1,),)
    pre_parts = tuple((0, int(p), "") if p.isdigit() else (1, 0, p) for p in pre.split("."))
    return numbers + ((0,) + pre_parts,)


_PATCHED_VERSION = re.compile(r"v?[0-9]+(?:\.[0-9]+){0,2}(?:-[0-9A-Za-z.-]+)?")
_RANGE_PART = re.compile(r"(>=|<=|>|<|=)\s*(" + _PATCHED_VERSION.pattern + r")")
_RANGE_GROUP = re.compile(_RANGE_PART.pattern + r"(?:\s+" + _RANGE_PART.pattern + r")*")


def _admits_a_version(constraints: List[Tuple[str, str]]) -> bool:
    """Whether some version satisfies every constraint at once."""
    lower: Optional[Tuple[Tuple, bool]] = None
    upper: Optional[Tuple[Tuple, bool]] = None
    for op, bound in constraints:
        key = _version_key(bound)
        if op in (">=", ">", "="):
            strict = op == ">"
            if lower is None or key > lower[0] or (key == lower[0] and strict):
                lower = (key, strict)
        if op in ("<=", "<", "="):
            strict = op == "<"
            if upper is None or key < upper[0] or (key == upper[0] and strict):
                upper = (key, strict)
    if lower is None or upper is None:
        return True
    return lower[0] < upper[0] or (lower[0] == upper[0] and not lower[1] and not upper[1])


def parse_range(text: object) -> Optional[List[Tuple[str, str]]]:
    """The `(operator, version)` constraints of a GitHub `vulnerable_version_range`.

    U+2264 and U+2265 are read as `<=` and `>=`. The constraints are separated by commas or,
    when the range is a single comma-separated group, by spaces, and all of them must hold; a
    group that is a bare version is read as `=` it. Returns None when the text is not a string,
    is blank, any group is not of that form on versions of the form a patched version takes,
    the range has two or more groups and one of them holds two or more constraints, or no
    version satisfies all the constraints; nothing is left unread."""
    if not isinstance(text, str):
        return None
    text = text.replace("≤", "<=").replace("≥", ">=").strip()
    if not text:
        return None
    constraints = []
    groups = text.split(",")
    for part in groups:
        group = part.strip()
        if _PATCHED_VERSION.fullmatch(group):
            constraints.append(("=", group))
            continue
        if _RANGE_GROUP.fullmatch(group) is None:
            return None
        found = [(m.group(1), m.group(2)) for m in _RANGE_PART.finditer(group)]
        # Beside other groups, a space-joined group may be one range of several joined by "or"
        # (`< 5.0.0, >= 2.0.0 < 3.0.0`); reading it as "and" would narrow the range and miss
        # versions, so only a range that is a single group reads spaces as "and".
        if len(groups) > 1 and len(found) > 1:
            return None
        constraints.extend(found)
    # A maintainer never writes a range that holds no version, so reading one that way means
    # the text says something else; it is left unread rather than passing every version.
    if not _admits_a_version(constraints):
        return None
    return constraints


def in_range(version: str, vulnerable_range: Optional[str]) -> bool:
    """Whether `version` satisfies every constraint of a GitHub `vulnerable_version_range`.

    A range parse_range cannot read is taken as matching, so an unreadable advisory fails
    closed instead of passing."""
    constraints = parse_range(vulnerable_range)
    if constraints is None:
        return True
    key = _version_key(version)
    for op, bound in constraints:
        other = _version_key(bound)
        if not {
            ">=": key >= other,
            "<=": key <= other,
            ">": key > other,
            "<": key < other,
            "=": key == other,
        }[op]:
            return False
    return True


def _release_line(version: str) -> Tuple[int, ...]:
    """The semver caret line of `version`: its major, or 0.minor, or 0.0.patch."""
    major, minor, patch = _version_key(version)[:3]
    if major:
        return (major,)
    if minor:
        return (0, minor)
    return (0, 0, patch)


def patched_clears(version: str, vulnerability: dict) -> Optional[str]:
    """The patched version that clears `version` of a vulnerable range with no upper bound.

    A range written without an upper bound (only `>=` and `>`) can stay open after the
    advisory's own fix, so the version the advisory names as patched is read as well. Returns
    None, leaving the range alone, unless the range is readable and has no upper bound, the
    advisory names exactly one readable patched version above every lower bound of the range,
    and `version` is on that version's release line and has reached it."""
    constraints = parse_range(vulnerability.get("vulnerable_version_range"))
    if constraints is None or any(op not in (">=", ">") for op, _ in constraints):
        return None
    patched = vulnerability.get("patched_versions")
    # A list of versions spans several release lines; a form _version_key cannot order is
    # read as 0.0.0, which would clear everything.
    if not isinstance(patched, str) or _PATCHED_VERSION.fullmatch(patched.strip()) is None:
        return None
    patched = patched.strip()
    patched_key = _version_key(patched)
    # A fix at or below a lower bound contradicts the range, so it clears nothing.
    if any(patched_key <= _version_key(bound) for _, bound in constraints):
        return None
    # A fix on one release line says nothing about the lines after it.
    if _release_line(version) != _release_line(patched):
        return None
    return patched if _version_key(version) >= patched_key else None


def _default_fetch(url: str, body: Optional[dict], token: Optional[str]):
    headers = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    data = None
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    if token is not None:
        headers["Authorization"] = f"Bearer {token}"
        headers["X-GitHub-Api-Version"] = "2022-11-28"
    request = urllib.request.Request(url, data=data, headers=headers)
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.loads(response.read().decode("utf-8")), dict(response.headers)


def _github_token(capture: Callable[[List[str], Path], str]) -> Optional[str]:
    for name in ("GITHUB_TOKEN", "GH_TOKEN"):
        value = os.environ.get(name, "").strip()
        if value:
            return value
    try:
        value = capture(["gh", "auth", "token"], REPO_ROOT).strip()
    except (OSError, subprocess.CalledProcessError):
        return None
    return value or None


def _default_capture(cmd: List[str], cwd: Path) -> str:
    return subprocess.run(cmd, cwd=cwd, check=True, capture_output=True, text=True, encoding="utf-8").stdout


def cargo_inventory(capture: Callable[[List[str], Path], str]) -> Inventory:
    """Every registry package `cargo metadata` resolves from Cargo.lock."""
    try:
        metadata = json.loads(capture(["cargo", "metadata", "--format-version", "1", "--locked"], REPO_ROOT))
    except (OSError, subprocess.CalledProcessError, ValueError) as exc:
        raise AdvisoryError(f"cargo metadata failed: {exc}") from exc
    inventory = Inventory()
    for package in metadata.get("packages", []):
        if package.get("source") is None:
            continue
        inventory.add(package["name"], package["version"], package.get("repository"))
    return inventory


def npm_inventory(gui_dir: Path = GUI_DIR) -> Inventory:
    """Every package in package-lock.json, with the repository its installed package.json names."""
    try:
        lock = json.loads((gui_dir / "package-lock.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise AdvisoryError(f"could not read package-lock.json: {exc}") from exc
    inventory = Inventory()
    for path, entry in lock.get("packages", {}).items():
        if not path or entry.get("link"):
            continue
        name = path.rsplit("node_modules/", 1)[-1]
        version = entry.get("version")
        if not version:
            continue
        manifest = gui_dir / path / "package.json"
        try:
            repository = json.loads(manifest.read_text(encoding="utf-8")).get("repository")
        except OSError as exc:
            # An optional package for another platform is never installed here.
            if entry.get("optional"):
                inventory.add(name, version, None)
                continue
            raise AdvisoryError(f"{manifest} is missing; run `npm ci` in gui/ first") from exc
        except ValueError:
            repository = None
        if isinstance(repository, dict):
            repository = repository.get("url")
        inventory.add(name, version, repository if isinstance(repository, str) else None)
    return inventory


def _osv_severity(vuln: dict) -> str:
    severity = (vuln.get("database_specific") or {}).get("severity")
    if isinstance(severity, str) and severity:
        return {"moderate": "medium"}.get(severity.lower(), severity.lower())
    return "unknown"


def _informational(vuln: dict) -> bool:
    """A RustSec notice (unmaintained, unsound), which cargo audit reports as a warning only."""
    return any(
        (affected.get("database_specific") or {}).get("informational")
        for affected in vuln.get("affected") or []
    )


def osv_findings(ecosystem: str, inventory: Inventory, fetch: Fetch) -> List[Finding]:
    queries = [
        {"package": {"ecosystem": ecosystem, "name": name}, "version": version}
        for name, versions in sorted(inventory.versions.items())
        for version in sorted(versions)
    ]
    hits: List[Tuple[dict, str]] = []
    for start in range(0, len(queries), OSV_BATCH_MAX):
        batch = queries[start : start + OSV_BATCH_MAX]
        try:
            answer, _ = fetch(OSV_BATCH_URL, {"queries": batch}, None)
        except (OSError, urllib.error.URLError, ValueError) as exc:
            raise AdvisoryError(f"OSV query failed: {exc}") from exc
        for query, result in zip(batch, answer.get("results", [])):
            for vuln in result.get("vulns", []) or []:
                hits.append((query, vuln["id"]))
    details = []
    for query, vuln_id in hits:
        try:
            vuln, _ = fetch(OSV_VULN_URL + urllib.parse.quote(vuln_id), None, None)
        except (OSError, urllib.error.URLError, ValueError) as exc:
            raise AdvisoryError(f"OSV lookup of {vuln_id} failed: {exc}") from exc
        details.append((query, vuln_id, vuln))
    # A GitHub copy of a RustSec notice carries the notice's id as an alias.
    notices = {vuln_id for _, vuln_id, vuln in details if _informational(vuln)}
    findings = []
    for query, vuln_id, vuln in details:
        if vuln.get("withdrawn") or vuln_id in notices:
            continue
        if notices.intersection(vuln.get("aliases") or ()):
            continue
        findings.append(
            Finding(
                query["package"]["name"],
                query["version"],
                vuln_id,
                _osv_severity(vuln),
                vuln.get("summary") or "",
            )
        )
    return findings


def _repo_advisories(repo: Tuple[str, str], fetch: Fetch, token: str) -> Optional[List[dict]]:
    """Published advisories of one repository; None when the repository cannot be read."""
    url: Optional[str] = (
        f"{GITHUB_API}/repos/{repo[0]}/{repo[1]}/security-advisories?state=published&per_page=100"
    )
    advisories: List[dict] = []
    while url:
        try:
            page, headers = fetch(url, None, token)
        except urllib.error.HTTPError as exc:
            remaining = (exc.headers or {}).get("X-RateLimit-Remaining") if exc.headers else None
            if exc.code == 404 or (exc.code == 403 and remaining not in ("0",)):
                return None
            raise AdvisoryError(f"GitHub advisories of {repo[0]}/{repo[1]}: {exc}") from exc
        except (OSError, urllib.error.URLError, ValueError) as exc:
            raise AdvisoryError(f"GitHub advisories of {repo[0]}/{repo[1]}: {exc}") from exc
        advisories.extend(page if isinstance(page, list) else [])
        link = {k.lower(): v for k, v in headers.items()}.get("link", "")
        found = re.search(r'<([^>]+)>;\s*rel="next"', link)
        url = found.group(1) if found else None
    return advisories


RANGE_READINGS = Path(__file__).resolve().parent / "range-readings.json"

_READING_FIELDS = ("ghsa_id", "package", "range", "reading", "reason")


@dataclass
class RangeReadings:
    """People's readings of advisory ranges the grammar cannot read, from one file.

    Each reading is keyed by the advisory, the package and the range's exact text, and is a
    list of ranges the grammar reads, any of which matching means vulnerable."""

    source: str
    readings: Dict[Tuple[str, str, str], List[str]]


def _reading_problem(entry: object) -> Optional[str]:
    if not isinstance(entry, dict):
        return "not an object"
    for name in _READING_FIELDS:
        if name not in entry:
            return f"no {name!r}"
    for name in ("ghsa_id", "package", "range", "reason"):
        if not isinstance(entry[name], str) or not entry[name]:
            return f"{name!r} is not a non-empty string"
    reading = entry["reading"]
    if not isinstance(reading, list):
        return "'reading' is not a list"
    for item in reading:
        if parse_range(item) is None:
            return f"'reading' holds {item!r}, which is not a readable range"
    return None


def load_range_readings(path: Path) -> RangeReadings:
    """Reads and checks every entry of a readings file.

    Raises AdvisoryError when the file cannot be read, is not JSON, or any entry is malformed
    or repeats another's advisory, package and range; then no entry of it is trusted."""
    try:
        entries = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        raise AdvisoryError(f"{path.name}: cannot be read: {exc}") from exc
    if not isinstance(entries, list):
        raise AdvisoryError(f"{path.name}: not a list of readings")
    readings: Dict[Tuple[str, str, str], List[str]] = {}
    for index, entry in enumerate(entries):
        problem = _reading_problem(entry)
        if problem is None:
            key = (entry["ghsa_id"], entry["package"], entry["range"])
            if key in readings:
                problem = "repeats an earlier entry's ghsa_id, package and range"
            else:
                readings[key] = list(entry["reading"])
        if problem is not None:
            raise AdvisoryError(f"{path.name}: entry {index}: {problem}")
    return RangeReadings(path.name, readings)


def _describe_reading(reading: List[str]) -> str:
    return " or ".join(repr(item) for item in reading) if reading else "no version"


def _hits(vulnerability: dict, github_ecosystem: str, inventory: Inventory) -> bool:
    package = vulnerability.get("package") or {}
    if package.get("ecosystem") != github_ecosystem:
        return False
    return any(
        in_range(version, vulnerability.get("vulnerable_version_range"))
        for version in inventory.versions.get(package.get("name"), ())
    )


def _reviewed_vulnerabilities(advisory: dict, fetch: Fetch, token: str) -> Optional[List[dict]]:
    """The ranges GitHub settled on when it reviewed the advisory; None while it is unreviewed.

    A repository's own advisory is written by the project and its ranges can be loose; the
    reviewed copy in the global database corrects them.
    """
    ghsa = advisory.get("ghsa_id")
    if not ghsa:
        return None
    try:
        reviewed, _ = fetch(f"{GITHUB_API}/advisories/{urllib.parse.quote(ghsa)}", None, token)
    except urllib.error.HTTPError as exc:
        # A workflow token is refused (403) a global advisory it may not read, where a
        # user's token gets 404; either way there is no reviewed copy to read. A spent
        # rate limit is not that, and stops the check.
        remaining = (exc.headers or {}).get("X-RateLimit-Remaining") if exc.headers else None
        if exc.code == 404 or (exc.code == 403 and remaining not in ("0",)):
            return None
        raise AdvisoryError(f"GitHub advisory {ghsa}: {exc}") from exc
    except (OSError, urllib.error.URLError, ValueError) as exc:
        raise AdvisoryError(f"GitHub advisory {ghsa}: {exc}") from exc
    vulnerabilities = reviewed.get("vulnerabilities") if isinstance(reviewed, dict) else None
    return vulnerabilities or None


class RepoAdvisories(NamedTuple):
    """What the repositories' own advisories say about one inventory."""

    # Affected versions, each failing or not by its advisory's severity.
    findings: List[Finding]
    # Repositories whose advisories could not be read; counted, not failed.
    unreadable_repos: List[str]
    # One line per affected version passed because its advisory names it as patched.
    passed: List[str]
    # One line per installed version whose advisory's range cannot be read; always fails.
    unreadable_ranges: List[str]
    # One line per installed version compared against a person's reading of its range.
    read_as: List[str]


def repo_findings(
    github_ecosystem: str, inventory: Inventory, fetch: Fetch, token: str, readings: RangeReadings
) -> RepoAdvisories:
    """Matches the published advisories of every repository in `inventory` against its versions.

    A range the grammar cannot read is compared through the reading `readings` holds for its
    exact text, and is unreadable without one.
    Raises AdvisoryError when an advisory source cannot be read for a reason other than the
    repository or the reviewed copy being absent."""
    repos = sorted(inventory.repos)
    with ThreadPoolExecutor(max_workers=REPO_FETCH_WORKERS) as pool:
        pages = list(pool.map(lambda repo: _repo_advisories(repo, fetch, token), repos))
    findings: List[Finding] = []
    unreadable_repos = []
    passed: Dict[Tuple[str, str, str], str] = {}
    unreadable_ranges: Dict[Tuple[str, str, str], str] = {}
    read_as: Dict[Tuple[str, str, str], str] = {}
    for repo, advisories in zip(repos, pages):
        if advisories is None:
            unreadable_repos.append(f"{repo[0]}/{repo[1]}")
            continue
        for advisory in advisories:
            if advisory.get("withdrawn_at"):
                continue
            vulnerabilities = advisory.get("vulnerabilities") or []
            if any(_hits(v, github_ecosystem, inventory) for v in vulnerabilities):
                vulnerabilities = _reviewed_vulnerabilities(advisory, fetch, token) or vulnerabilities
            for vulnerability in vulnerabilities:
                package = vulnerability.get("package") or {}
                if package.get("ecosystem") != github_ecosystem:
                    continue
                name = package.get("name")
                raw = vulnerability.get("vulnerable_version_range")
                readable = parse_range(raw) is not None
                ghsa = advisory.get("ghsa_id", "?")
                reading = (
                    readings.readings.get((ghsa, name, raw))
                    if not readable and isinstance(raw, str)
                    else None
                )
                for version in sorted(inventory.versions.get(name, ())):
                    if not readable and reading is None:
                        unreadable_ranges[(ghsa, name, version)] = (
                            f"{ghsa} {name} {version}: vulnerable range {raw!r} is not readable"
                        )
                        continue
                    if reading is not None:
                        read_as[(ghsa, name, version)] = (
                            f"{ghsa} {name} {version}: vulnerable range {raw!r} read as "
                            f"{_describe_reading(reading)} ({readings.source})"
                        )
                        hit = any(in_range(version, item) for item in reading)
                    else:
                        hit = in_range(version, raw)
                    if hit:
                        patched = patched_clears(version, vulnerability)
                        if patched is not None:
                            passed[(ghsa, name, version)] = (
                                f"{ghsa} {name} {version}: patched at {patched}; range says vulnerable"
                            )
                            continue
                        findings.append(
                            Finding(
                                name,
                                version,
                                ghsa,
                                (advisory.get("severity") or "unknown").lower(),
                                advisory.get("summary") or "",
                            )
                        )
    return RepoAdvisories(
        findings,
        unreadable_repos,
        list(passed.values()),
        list(unreadable_ranges.values()),
        list(read_as.values()),
    )


def _default_download(url: str) -> bytes:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(request, timeout=60) as response:
        return response.read()


@dataclass
class AdvisorySources:
    """What the advisory part of a check reads; replaced in tests."""

    cargo_inventory: Callable[[], Inventory]
    npm_inventory: Callable[[], Inventory]
    fetch: Fetch
    token: Callable[[], Optional[str]]
    # The repository root whose vendored crates and Cargo.lock the vendor check reads.
    notification_copy_root: Path = REPO_ROOT
    # The bytes at a URL; raises OSError (urllib's errors included) when they cannot be fetched.
    download: Callable[[str], bytes] = _default_download
    # The file of people's readings of advisory ranges the grammar cannot read.
    range_readings: Path = RANGE_READINGS


def _default_sources() -> AdvisorySources:
    return AdvisorySources(
        cargo_inventory=lambda: cargo_inventory(_default_capture),
        npm_inventory=npm_inventory,
        fetch=_default_fetch,
        token=lambda: _github_token(_default_capture),
    )


def _check_advisories(check_name: str, sources: AdvisorySources) -> str:
    """OSV (crates only) and repository advisories for one check's ecosystem."""
    token = sources.token()
    if token is None:
        print(
            f"[{check_name}] no GitHub token: set GITHUB_TOKEN, or sign in with `gh auth login`",
            file=sys.stderr,
        )
        return NOT_STARTED
    try:
        readings = load_range_readings(sources.range_readings)
        if check_name == "cargo":
            inventory = sources.cargo_inventory()
            findings = osv_findings("crates.io", inventory, sources.fetch)
            repo = repo_findings("rust", inventory, sources.fetch, token, readings)
        else:
            inventory = sources.npm_inventory()
            findings = []
            repo = repo_findings("npm", inventory, sources.fetch, token, readings)
    except AdvisoryError as exc:
        print(f"[{check_name}] {exc}", file=sys.stderr)
        return NOT_STARTED
    failing = _report_advisories(check_name, findings, repo, inventory, "packages")
    for line in failing:
        print(f"[{check_name}] {line}", file=sys.stderr)
    return FAILED if failing else PASSED


def _report_advisories(
    check_name: str, findings: List[Finding], repo: RepoAdvisories, inventory: Inventory, packages: str
) -> List[str]:
    """Prints what one check's advisories leave standing and returns the lines that fail it.

    Every check reports through here so the de-duplication, the line shapes and what fails stay
    the same for all of them. An unreadable range fails whatever the severity or the check."""
    failing = []
    seen = set()
    for finding in findings + repo.findings:
        key = (finding.package, finding.version, finding.advisory)
        if key in seen:
            continue
        seen.add(key)
        line = (
            f"{finding.advisory} ({finding.severity}) {finding.package} {finding.version}: "
            f"{finding.summary}"
        )
        if finding.fails(check_name):
            failing.append(line)
        else:
            print(f"[{check_name}] {line}")
    for line in repo.passed + repo.read_as:
        print(f"[{check_name}] {line}")
    print(
        f"[{check_name}] advisories: {len(inventory.versions)} {packages}, "
        f"{len(inventory.repos)} GitHub repositories ({len(repo.unreadable_repos)} not readable)"
    )
    return failing + repo.unreadable_ranges


# ---------------------------------------------------------------------------
# The vendored copy of the notification plugin
#
# The copy is the upstream .crate with an intended patch applied, recorded next to it.
# While it is held, the registry checks above do not see it: cargo resolves it from a
# path, and no upstream fix reaches it on its own. So the vendor check confirms that
# the copy is still the upstream crate with the patch applied, reads the advisories
# for it, fails once a newer stable upstream exists, and confirms the lock takes it
# from the copy.
# ---------------------------------------------------------------------------

NOTIFICATION_COPY = "tauri-plugin-notification"
CRATE_DOWNLOAD_URL = "https://static.crates.io/crates/{name}/{name}-{version}.crate"
CRATES_IO_API = "https://crates.io/api/v1/crates/"

_RECORD_FIELD = r"^- {label}: `([^`]+)`\s*$"
_RECORD_ROW = re.compile(r"^\| `([^`]+)` \| `([0-9a-f]{64})` \|\s*$", re.MULTILINE)
_HUNK = re.compile(rb"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@")


class PatchError(Exception):
    """A patch does not apply to the files it names."""


def _record_field(record: str, label: str) -> Optional[str]:
    found = re.search(_RECORD_FIELD.format(label=re.escape(label)), record, re.MULTILINE)
    return found.group(1) if found else None


def _lines(data: bytes) -> List[bytes]:
    """Splits at LF only, keeping each line's ending, so a CR stays part of its line."""
    parts = data.split(b"\n")
    lines = [part + b"\n" for part in parts[:-1]]
    if parts[-1]:
        lines.append(parts[-1])
    return lines


def _patch_path(header: bytes) -> Optional[str]:
    path = header.rstrip(b"\r\n").split(b"\t", 1)[0]
    if path == b"/dev/null":
        return None
    if path[:2] in (b"a/", b"b/"):
        path = path[2:]
    return path.decode("utf-8")


def apply_patch(files: Dict[str, bytes], patch: bytes) -> Dict[str, bytes]:
    """Applies a unified diff with paths relative to the root of `files`, exactly as written.

    Context must match byte for byte; a file the patch adds starts from `--- /dev/null` and
    a file it deletes ends in `+++ /dev/null`. Raises PatchError otherwise."""
    result = dict(files)
    lines = _lines(patch)
    i = 0
    while i < len(lines):
        if not lines[i].startswith(b"--- "):
            i += 1
            continue
        if i + 1 >= len(lines) or not lines[i + 1].startswith(b"+++ "):
            raise PatchError(f"a '---' line without its '+++' line: {lines[i]!r}")
        old, new = _patch_path(lines[i][4:]), _patch_path(lines[i + 1][4:])
        i += 2
        if old is not None and old not in result:
            raise PatchError(f"{old}: not in the upstream crate")
        source = _lines(result[old]) if old is not None else []
        out: List[bytes] = []
        pos = 0
        while i < len(lines) and lines[i].startswith(b"@@"):
            hunk = _HUNK.match(lines[i])
            if hunk is None:
                raise PatchError(f"{old or new}: malformed hunk header {lines[i]!r}")
            old_start = int(hunk.group(1))
            old_count = int(hunk.group(2) or 1)
            new_count = int(hunk.group(4) or 1)
            # A hunk that removes nothing names the line it follows.
            start = old_start - 1 if old_count else old_start
            if start < pos or start > len(source):
                raise PatchError(f"{old or new}: hunk out of order at {lines[i]!r}")
            out.extend(source[pos:start])
            pos = start
            i += 1
            removed = added = 0
            while removed < old_count or added < new_count:
                if i >= len(lines):
                    raise PatchError(f"{old or new}: the patch ends inside a hunk")
                line = lines[i]
                tag, body = line[:1], line[1:]
                if line == b"\n":
                    tag, body = b" ", b"\n"
                i += 1
                if i < len(lines) and lines[i].startswith(b"\\"):
                    body = body[:-1] if body.endswith(b"\n") else body
                    i += 1
                if tag in (b" ", b"-"):
                    if pos >= len(source) or source[pos] != body:
                        raise PatchError(f"{old}: the patch does not match its line {pos + 1}")
                    pos += 1
                    removed += 1
                    if tag == b" ":
                        out.append(body)
                        added += 1
                elif tag == b"+":
                    out.append(body)
                    added += 1
                else:
                    raise PatchError(f"{old or new}: unexpected line in a hunk: {line!r}")
        out.extend(source[pos:])
        if old is not None and old != new:
            del result[old]
        if new is None:
            if out:
                raise PatchError(f"{old}: a deleted file keeps lines the patch does not remove")
        else:
            result[new] = b"".join(out)
    return result


def crate_files(crate: bytes, name: str, version: str) -> Dict[str, bytes]:
    """The files of a .crate archive, by path relative to the crate root.

    Raises PatchError when the archive cannot be read or holds a path outside the root."""
    prefix = f"{name}-{version}/"
    files = {}
    try:
        with tarfile.open(fileobj=io.BytesIO(crate), mode="r:gz") as archive:
            for member in archive.getmembers():
                if not member.isfile():
                    continue
                if not member.name.startswith(prefix):
                    raise PatchError(f"{member.name}: outside {prefix} in the crate")
                extracted = archive.extractfile(member)
                if extracted is None:
                    raise PatchError(f"{member.name}: cannot be read from the crate")
                files[member.name[len(prefix) :]] = extracted.read()
    except (tarfile.TarError, OSError, EOFError) as exc:
        raise PatchError(f"the crate cannot be read: {exc}") from exc
    return files


def _copy_files(copy_dir: Path) -> Dict[str, bytes]:
    return {
        path.relative_to(copy_dir).as_posix(): path.read_bytes()
        for path in sorted(copy_dir.rglob("*"))
        if path.is_file()
    }


def _differences(label_a: str, a: Dict[str, str], label_b: str, b: Dict[str, str]) -> List[str]:
    """One line per path where two maps of path to SHA-256 disagree."""
    problems = []
    for path in sorted(set(a) | set(b)):
        if path not in b:
            problems.append(f"{path}: in {label_a}, not in {label_b}")
        elif path not in a:
            problems.append(f"{path}: in {label_b}, not in {label_a}")
        elif a[path] != b[path]:
            problems.append(f"{path}: {label_a} {a[path]}, {label_b} {b[path]}")
    return problems


def _sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _copy_matches_upstream(
    record: str, copy: Dict[str, bytes], patch: bytes, version: str, download: Callable[[str], bytes]
) -> Tuple[str, List[str]]:
    """The upstream .crate with the patch applied, the copy and the record's table agree."""
    recorded_crate = _record_field(record, "Crate SHA-256")
    if recorded_crate is None:
        return FAILED, ["the record has no 'Crate SHA-256'"]
    url = CRATE_DOWNLOAD_URL.format(name=NOTIFICATION_COPY, version=version)
    try:
        crate = download(url)
    except OSError as exc:
        return NOT_STARTED, [f"could not download {url}: {exc}"]
    if _sha256(crate) != recorded_crate:
        return FAILED, [f"{url}: SHA-256 {_sha256(crate)}, recorded {recorded_crate}"]
    try:
        patched = apply_patch(crate_files(crate, NOTIFICATION_COPY, version), patch)
    except PatchError as exc:
        return FAILED, [f"the patch does not apply to the upstream crate: {exc}"]
    table = dict(_RECORD_ROW.findall(record))
    copy_hashes = {path: _sha256(data) for path, data in copy.items()}
    problems = _differences(
        "upstream with the patch", {path: _sha256(data) for path, data in patched.items()},
        "the copy", copy_hashes,
    ) + _differences("the copy", copy_hashes, "the record", table)
    return (FAILED if problems else PASSED), problems


def _seen_upstream_is_latest(record: str, fetch: Fetch) -> Tuple[str, List[str]]:
    """No stable upstream version is newer than the one the record says was seen."""
    seen = _record_field(record, "Seen upstream version")
    if seen is None:
        return FAILED, ["the record has no 'Seen upstream version'"]
    url = CRATES_IO_API + NOTIFICATION_COPY
    try:
        answer, _ = fetch(url, None, None)
        latest = answer["crate"]["max_stable_version"]
    except (OSError, urllib.error.URLError, ValueError, KeyError, TypeError) as exc:
        return NOT_STARTED, [f"could not read the latest stable version from {url}: {exc}"]
    if not isinstance(latest, str) or not latest:
        return NOT_STARTED, [f"{url} names no stable version"]
    if _version_key(latest) > _version_key(seen):
        return FAILED, [
            f"{NOTIFICATION_COPY} {latest} is out, newer than the seen {seen}: decide whether to "
            f"reapply the patch on it or drop the copy, then record {latest} as seen"
        ]
    return PASSED, []


def _lock_takes_the_copy(lock: dict) -> Tuple[str, List[str]]:
    """Cargo.lock resolves the plugin from its path, not from a registry."""
    entries = [p for p in lock.get("package", []) if p.get("name") == NOTIFICATION_COPY]
    if not entries:
        return FAILED, [f"Cargo.lock has no {NOTIFICATION_COPY}"]
    from_source = [p for p in entries if p.get("source") is not None]
    if from_source:
        return FAILED, [
            f"Cargo.lock takes {NOTIFICATION_COPY} {p.get('version')} from {p['source']}, "
            "not from vendor/"
            for p in from_source
        ]
    return PASSED, []


def vendored_inventory(root: Path) -> Inventory:
    """Every crate vendored under `root`/vendor, with the repository its Cargo.toml names."""
    inventory = Inventory()
    for manifest in sorted((root / "vendor").glob("*/Cargo.toml")):
        try:
            package = tomllib.loads(manifest.read_text(encoding="utf-8")).get("package") or {}
        except (OSError, ValueError) as exc:
            raise AdvisoryError(f"could not read {manifest}: {exc}") from exc
        name, version = package.get("name"), package.get("version")
        if isinstance(name, str) and isinstance(version, str):
            repository = package.get("repository")
            inventory.add(name, version, repository if isinstance(repository, str) else None)
    return inventory


def _vendored_advisories(root: Path, sources: AdvisorySources) -> Tuple[str, List[str]]:
    """OSV and repository advisories for the vendored crates, as for the registry crates."""
    token = sources.token()
    if token is None:
        return NOT_STARTED, ["no GitHub token: set GITHUB_TOKEN, or sign in with `gh auth login`"]
    try:
        readings = load_range_readings(sources.range_readings)
        inventory = vendored_inventory(root)
        findings = osv_findings("crates.io", inventory, sources.fetch)
        repo = repo_findings("rust", inventory, sources.fetch, token, readings)
    except AdvisoryError as exc:
        return NOT_STARTED, [str(exc)]
    problems = _report_advisories("vendor", findings, repo, inventory, "vendored crates")
    return (FAILED if problems else PASSED), problems


def _check_notification_copy(sources: AdvisorySources) -> str:
    """Checks the vendored notification plugin against its upstream crate, patch and record."""
    root = sources.notification_copy_root
    vendor = root / "vendor"
    try:
        record = (vendor / f"{NOTIFICATION_COPY}.md").read_text(encoding="utf-8")
        patch = (vendor / f"{NOTIFICATION_COPY}.patch").read_bytes()
        copy = _copy_files(vendor / NOTIFICATION_COPY)
        lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        print(f"[vendor] could not read the copy of {NOTIFICATION_COPY}: {exc}", file=sys.stderr)
        return NOT_STARTED
    version = _record_field(record, "Upstream version")
    if version is None:
        print("[vendor] the record has no 'Upstream version'", file=sys.stderr)
        return FAILED
    results = [
        _lock_takes_the_copy(lock),
        _copy_matches_upstream(record, copy, patch, version, sources.download),
        _seen_upstream_is_latest(record, sources.fetch),
        _vendored_advisories(root, sources),
    ]
    for _, problems in results:
        for problem in problems:
            print(f"[vendor] {problem}", file=sys.stderr)
    return _worst([result for result, _ in results])


def _worst(results: Sequence[str]) -> str:
    """could not start > failed > passed."""
    for worse in (NOT_STARTED, FAILED):
        if worse in results:
            return worse
    return PASSED


def _check_vendor(sources: AdvisorySources) -> str:
    return _worst([_check_vendor_conpty(), _check_notification_copy(sources)])


def _default_run(cmd: List[str], cwd: Path) -> int:
    return subprocess.run(cmd, cwd=cwd, check=False).returncode


def _run_check(check: Check, run: Run, which: Which) -> str:
    resolved = {}
    for executable, hint in check.required:
        path = which(executable)
        if path is None:
            print(f"[{check.name}] {executable} not found on PATH; {hint}", file=sys.stderr)
            return NOT_STARTED
        resolved[executable] = path

    cmd = [resolved.get(check.executable, check.executable), *check.args]
    print(f"[{check.name}] running `{check.executable} {' '.join(check.args)}` in {check.cwd}")
    sys.stdout.flush()
    try:
        code = run(cmd, check.cwd)
    except OSError as exc:
        print(f"[{check.name}] could not start {check.executable}: {exc}", file=sys.stderr)
        return NOT_STARTED
    return PASSED if code == 0 else FAILED


def _parse_args(argv: Sequence[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        prog="dep_audit.py",
        description="Audit the Rust and npm dependencies for known vulnerabilities.",
    )
    parser.add_argument(
        "--only",
        choices=("cargo", "npm", "vendor"),
        help="run only this check (default: both)",
    )
    return parser.parse_args(list(argv))


def main(
    argv: Sequence[str],
    run: Run = _default_run,
    *,
    platform: Optional[str] = None,
    which: Optional[Which] = None,
    sources: Optional[AdvisorySources] = None,
) -> int:
    args = _parse_args(argv)
    checks = _checks(platform if platform is not None else sys.platform)
    lookup = which if which is not None else shutil.which
    advisory_sources = sources if sources is not None else _default_sources()
    selected = [args.only] if args.only else ["cargo", "npm", "vendor"]

    # Every selected check runs even after a failure, so one run reports all of them.
    results = []
    for key in selected:
        if key == "vendor":
            result = _check_vendor(advisory_sources)
            print(f"[vendor] {result}")
            results.append(("vendor", result))
            continue
        check = checks[key]
        result = _worst([_run_check(check, run, lookup), _check_advisories(check.name, advisory_sources)])
        print(f"[{check.name}] {result}")
        results.append((check.name, result))

    print("summary: " + ", ".join(f"{name} {result}" for name, result in results))
    return 0 if all(result == PASSED for _, result in results) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
