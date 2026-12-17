#!/usr/bin/env python3
"""Recheck historical pinned Test262 Script failures with recorded harnesses."""

import argparse
import csv
import fnmatch
import importlib.util
import json
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path, PurePosixPath
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_INVENTORY = ROOT / "docs" / "test262-script-probe-failures.tsv"
REQUIRED_COLUMNS = ("file", "harness", "expected", "actual")
OUTCOMES = ("recovered", "persistent", "changed-failure", "resource")
REPORT_COLUMNS = (
    "file",
    "harness",
    "expected",
    "recorded_actual",
    "outcome",
    "actual",
    "initial_actual",
    "extended_actual",
)


def load_inventory_module():
    sys.dont_write_bytecode = True
    path = Path(__file__).with_name("inventory-test262.py")
    spec = importlib.util.spec_from_file_location("inventory_test262", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


INVENTORY = load_inventory_module()


def read_tsv(path, required=()):
    with path.open(encoding="utf-8", newline="") as handle:
        reader = csv.DictReader(handle, delimiter="\t")
        if not set(required) <= set(reader.fieldnames or ()):
            raise ValueError(f"missing required columns in {path}")
        return list(reader)


def read_failure_inventory(path):
    rows = read_tsv(path, REQUIRED_COLUMNS)
    seen = set()
    for row in rows:
        if not all(row[column] for column in REQUIRED_COLUMNS):
            raise ValueError(f"incomplete failure row in {path}")
        if row["file"] in seen:
            raise ValueError(f"duplicate failure row for {row['file']}")
        seen.add(row["file"])
    return rows


def read_unverified(inventory_path):
    path = inventory_path.with_name("test262-unverified.tsv")
    if not path.is_file():
        return set()
    return {row["file"] for row in read_tsv(path, ("file",))}


def normalize_selector(selector):
    selector = selector.replace("\\", "/")
    while selector.startswith("./"):
        selector = selector[2:]
    if selector.startswith("test/"):
        selector = selector[5:]
    return selector


def matches_path(path, selector):
    if any(character in selector for character in "*?["):
        return fnmatch.fnmatchcase(path, selector)
    base = selector.rstrip("/")
    return path == base or path.startswith(base + "/")


def select_cases(rows, selectors):
    if not selectors:
        return list(rows)
    normalized = [normalize_selector(selector) for selector in selectors]
    return [
        row for row in rows
        if any(matches_path(row["file"], selector) for selector in normalized)
    ]


def count_matching_paths(paths, selectors):
    if not selectors:
        return len(paths)
    normalized = [normalize_selector(selector) for selector in selectors]
    return sum(
        1 for path in paths
        if any(matches_path(path, selector) for selector in normalized)
    )


def validate_checkout(checkout):
    checkout = checkout.resolve(strict=True)
    if not (checkout / "test").is_dir() or not (checkout / "harness").is_dir():
        raise ValueError(f"missing Test262 test or harness directory in {checkout}")
    if (checkout / ".git").exists():
        revision = subprocess.check_output(
            ["git", "-C", str(checkout), "rev-parse", "HEAD"], text=True
        ).strip()
        if revision != INVENTORY.PIN:
            raise ValueError(f"expected Test262 {INVENTORY.PIN}, got {revision}")
        changes = subprocess.check_output(
            [
                "git", "-C", str(checkout), "status", "--porcelain",
                "--untracked-files=all", "--", "test", "harness",
            ],
            text=True,
        )
        if changes:
            raise ValueError("the Test262 corpus differs from the pinned checkout")
    return checkout


def validate_entry(checkout, relative):
    path = PurePosixPath(relative)
    if path.is_absolute() or ".." in path.parts:
        raise ValueError(f"invalid Test262 path {relative}")
    if not (checkout / "test" / path).is_file():
        raise ValueError(f"missing Test262 case {relative}")


def classify(expected, recorded_actual, actual):
    if actual == expected:
        return "recovered"
    if actual in INVENTORY.RESOURCE_LIMITS:
        return "resource"
    if actual == recorded_actual:
        return "persistent"
    return "changed-failure"


def recheck_case(checkout, engine, row, exhaustive):
    entry = checkout / "test" / row["file"]
    command = [
        str(engine),
        row["harness"],
        str(entry),
        str(checkout / "harness"),
    ]
    initial, diagnostic = INVENTORY.run_source(command)
    actual = initial
    extended = None
    if initial in INVENTORY.RESOURCE_LIMITS:
        actual, diagnostic = INVENTORY.run_source([*command, "--extended"])
        if exhaustive and actual in INVENTORY.RESOURCE_LIMITS:
            extended = actual
            actual, diagnostic = INVENTORY.run_source([*command, "--exhaustive"], timeout=120)
    result = {
        "file": row["file"],
        "harness": row["harness"],
        "expected": row["expected"],
        "recorded_actual": row["actual"],
        "outcome": classify(row["expected"], row["actual"], actual),
        "actual": actual,
        "initial_actual": initial if initial in INVENTORY.RESOURCE_LIMITS else "",
        "extended_actual": extended or "",
    }
    if diagnostic is not None:
        result["diagnostic"] = diagnostic
    return result


def recheck_cases(checkout, engine, rows, exhaustive, jobs):
    def run(row):
        return recheck_case(checkout, engine, row, exhaustive)

    if jobs == 1:
        return [run(row) for row in rows]
    with ThreadPoolExecutor(max_workers=jobs) as executor:
        return list(executor.map(run, rows))


def write_report(results, stream):
    writer = csv.DictWriter(
        stream,
        fieldnames=REPORT_COLUMNS,
        delimiter="\t",
        lineterminator="\n",
        extrasaction="ignore",
    )
    writer.writeheader()
    writer.writerows(results)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--engine", type=Path, required=True,
                        help="run checks with the test262_module example")
    parser.add_argument("--inventory", type=Path, default=DEFAULT_INVENTORY,
                        help="historical Script failure inventory TSV")
    parser.add_argument("--path", action="append", default=[],
                        help="limit to an exact path, directory prefix, or glob; repeatable")
    parser.add_argument("--exhaustive", action="store_true",
                        help="retry resource-limited cases with the exhaustive budget")
    parser.add_argument("--jobs", type=int, default=1,
                        help="maximum number of cases to recheck concurrently")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    try:
        engine = args.engine.resolve(strict=True)
        checkout = validate_checkout(args.checkout)
        inventory_path = args.inventory
        if not inventory_path.is_file():
            raise ValueError(f"missing failure inventory {inventory_path}")
        rows = read_failure_inventory(inventory_path)
        unverified = read_unverified(inventory_path)
        selected = select_cases(rows, args.path)
        if not selected:
            raise ValueError("no historical failures matched the path selection")
        overlap = [row["file"] for row in selected if row["file"] in unverified]
        if overlap:
            raise ValueError(
                f"failure and unverified inventories overlap at {overlap[0]}"
            )
        for row in selected:
            validate_entry(checkout, row["file"])
    except (OSError, ValueError) as error:
        parser.error(str(error))

    results = recheck_cases(
        checkout, engine, selected, args.exhaustive, args.jobs
    )
    write_report(results, sys.stdout)
    counts = Counter(result["outcome"] for result in results)
    summary = {
        "revision": INVENTORY.PIN,
        "inventory": str(inventory_path),
        "paths": args.path,
        "cases": len(results),
        "outcomes": {name: counts[name] for name in OUTCOMES},
        "unverified_excluded": count_matching_paths(unverified, args.path),
    }
    json.dump(summary, sys.stderr, indent=2, sort_keys=True)
    print(file=sys.stderr)
    return 0


if __name__ == "__main__":
    sys.exit(main())
