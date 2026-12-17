#!/usr/bin/env python3
"""Compare pinned npm scenarios between Node.js and the release Emplace JS shell."""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys

HERE = Path(__file__).resolve().parent
SCENARIOS = HERE / "scenarios"
MANIFEST = HERE / "baseline.json"
DEFAULT_ENGINE = HERE.parent.parent / "target" / "release" / "ejs"
DEFAULT_TIMEOUT = 15.0


@dataclass
class Result:
    program: str
    command: list[str]
    returncode: int | None
    stdout: str
    stderr: str
    timed_out: bool


def run(program: str, scenario: Path, timeout: float) -> Result:
    command = [program, str(scenario)]
    try:
        process = subprocess.run(
            command,
            cwd=HERE,
            env=dict(os.environ, TZ="UTC"),
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except subprocess.TimeoutExpired as exc:
        def decode(value: str | bytes | None) -> str:
            if value is None:
                return ""
            if isinstance(value, bytes):
                return value.decode("utf-8", errors="replace")
            return value

        return Result(program, command, None, decode(exc.stdout), decode(exc.stderr), True)
    except OSError as exc:
        raise SystemExit(f"error: cannot run {program}: {exc}") from exc
    return Result(program, command, process.returncode, process.stdout, process.stderr, False)


def normalize_stderr(text: str) -> str:
    normalized = text.replace(f"{HERE}/", "")
    for line in normalized.splitlines():
        if line.strip():
            return line.strip()
    return ""


def reproduce(result: Result) -> str:
    parts = ["TZ=UTC"]
    for item in result.command:
        path = Path(item)
        if path.is_absolute():
            try:
                item = os.path.relpath(path, HERE)
            except ValueError:
                pass
        parts.append(shlex.quote(item))
    return f"cd {shlex.quote(str(HERE))} && {' '.join(parts)}"


def report_result(result: Result) -> None:
    status = "timeout" if result.timed_out else f"exit {result.returncode}"
    print(f"  {result.program}: {status}")
    if result.stdout.strip():
        print(f"    stdout: {result.stdout.strip()}")
    if result.stderr.strip():
        print(f"    stderr: {result.stderr.strip()}")


def report_reproduction(node: Result, ejs: Result) -> None:
    print(f"  reproduce node: {reproduce(node)}")
    print(f"  reproduce ejs:  {reproduce(ejs)}")


def load_manifest() -> dict[str, dict]:
    data = json.loads(MANIFEST.read_text(encoding="utf-8"))
    cases = data.get("cases")
    if not isinstance(cases, list):
        raise SystemExit(f"error: {MANIFEST} must contain a `cases` list")
    entries: dict[str, dict] = {}
    for entry in cases:
        name = entry.get("scenario")
        if not isinstance(name, str) or Path(name).name != name or not name.endswith(".mjs"):
            raise SystemExit(f"error: invalid scenario name in {MANIFEST}: {name!r}")
        if name in entries:
            raise SystemExit(f"error: duplicate scenario in {MANIFEST}: {name}")
        expect = entry.get("expect")
        if expect != "match":
            if not isinstance(expect, dict) or not {"difference", "reason", "ejs"} <= expect.keys():
                raise SystemExit(f"error: invalid expectation for {name} in {MANIFEST}")
            expected_ejs = expect["ejs"]
            if not isinstance(expected_ejs, dict) or not {
                "exit",
                "stdout",
                "stderrFirstLine",
            } <= expected_ejs.keys():
                raise SystemExit(f"error: invalid EJS baseline for {name} in {MANIFEST}")
        entries[name] = entry
    return entries


def resolve_engine(value: str) -> str:
    candidate = Path(value).expanduser()
    if candidate.is_file():
        return str(candidate.resolve())
    found = shutil.which(value)
    if found:
        return str(Path(found).resolve())
    raise SystemExit(
        f"error: Emplace JS engine not found: {value}\n"
        "Build it with `cargo build --release --bin ejs` or pass its path as the first argument."
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "engine",
        nargs="?",
        default=str(DEFAULT_ENGINE),
        help="release ejs binary (default: ../../target/release/ejs)",
    )
    parser.add_argument("scenarios", nargs="*", help="optional scenario filenames to run")
    parser.add_argument("--timeout", type=float, default=DEFAULT_TIMEOUT, help="per-run timeout in seconds")
    args = parser.parse_args()
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    if shutil.which("node") is None:
        raise SystemExit("error: Node.js not found on PATH")

    engine = resolve_engine(args.engine)
    entries = load_manifest()
    available = sorted(path.name for path in SCENARIOS.glob("*.mjs"))
    missing = sorted(set(entries) - set(available))
    unlisted = sorted(set(available) - set(entries))
    if missing or unlisted:
        details = []
        if missing:
            details.append(f"missing files: {', '.join(missing)}")
        if unlisted:
            details.append(f"unlisted files: {', '.join(unlisted)}")
        raise SystemExit(f"error: baseline manifest mismatch ({'; '.join(details)})")

    if args.scenarios:
        selected: list[str] = []
        for raw in args.scenarios:
            name = Path(raw).name
            if name not in entries:
                raise SystemExit(f"error: unknown scenario: {raw}")
            if name not in selected:
                selected.append(name)
    else:
        selected = available

    passed = 0
    known = 0
    failures = 0
    known_by_category: dict[str, int] = {}
    for name in selected:
        entry = entries[name]
        scenario = SCENARIOS / name
        node = run("node", scenario, args.timeout)
        ejs = run(engine, scenario, args.timeout)
        expect = entry["expect"]

        if expect == "match":
            matched = (
                not node.timed_out
                and not ejs.timed_out
                and node.returncode == 0
                and ejs.returncode == 0
                and node.stdout == ejs.stdout
            )
            if matched:
                passed += 1
                print(f"PASS {name}")
            else:
                failures += 1
                print(f"REGRESSION {name} [expected match]")
                report_result(node)
                report_result(ejs)
                report_reproduction(node, ejs)
            continue

        category = expect["difference"]
        expected = expect["ejs"]
        if node.timed_out or node.returncode != 0:
            failures += 1
            print(f"REGRESSION {name} [{category}] reference Node.js run failed")
            report_result(node)
            report_result(ejs)
            report_reproduction(node, ejs)
            continue

        matches_baseline = (
            not ejs.timed_out
            and ejs.returncode == expected["exit"]
            and ejs.stdout == expected["stdout"]
            and normalize_stderr(ejs.stderr) == expected["stderrFirstLine"]
        )
        if matches_baseline:
            known += 1
            known_by_category[category] = known_by_category.get(category, 0) + 1
            print(f"KNOWN DIFF {name} [{category}]")
            print(f"  expected failure: exit {expected['exit']}: {expected['stderrFirstLine']}")
            print(f"  reason: {expect['reason']}")
            report_reproduction(node, ejs)
            continue

        failures += 1
        if not ejs.timed_out and ejs.returncode == 0 and ejs.stdout == node.stdout:
            print(f"BASELINE CHANGED {name} [{category}] now matches Node.js; update baseline.json")
        else:
            print(f"REGRESSION {name} [{category}] known difference changed")
            print(
                f"  expected: exit {expected['exit']}, stdout {expected['stdout']!r}, "
                f"stderr {expected['stderrFirstLine']!r}"
            )
        report_result(node)
        report_result(ejs)
        report_reproduction(node, ejs)

    print()
    if known_by_category:
        print("Known difference categories:")
        for category, count in sorted(known_by_category.items()):
            print(f"  {category}: {count}")
    print(
        f"{passed}/{len(selected)} matched; {known} known differences; "
        f"{failures} regressions or unexpected results"
    )
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
