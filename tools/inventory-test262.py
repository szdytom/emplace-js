#!/usr/bin/env python3
"""Inventory a pinned Test262 checkout and optionally run module checks."""

import argparse
from collections import Counter
import json
from pathlib import Path
import re
import subprocess
import sys

import yaml

PIN = Path(__file__).with_name("test262.rev").read_text().strip()
FRONTMATTER = re.compile(r"/\*---(.*?)---\*/", re.DOTALL)
LATER_FEATURES = frozenset({
    "Array.fromAsync",
    "Error.isError",
    "Math.sumPrecise",
    "ShadowRealm",
    "Temporal",
    "decorators",
    "explicit-resource-management",
    "import-defer",
    "iterator-sequencing",
    "json-parse-with-source",
    "source-phase-imports",
    "source-phase-imports-module-source",
    "uint8array-base64",
    "upsert",
})
ANNEX_B_FEATURES = frozenset({"IsHTMLDDA", "__getter__", "__setter__", "__proto__"})
DO_NOT_EVALUATE = re.compile(r"(?m)^\s*\$DONOTEVALUATE\s*\(\s*\)")
ASSERTION_PROPERTIES = re.compile(r"\bassert\s*\.\s*([A-Za-z_$][\w$]*)")
ADDITIONAL_HARNESS = re.compile(r"\$262\b|\$DONOTEVALUATE\b|\bTest262Error\b|\bprint\b")
ASYNC_DONE = re.compile(r"\$DONE\b")
BASIC_ASSERTIONS = {"_isSameValue", "sameValue", "notSameValue", "throws"}


def disposition(path, metadata):
    features = set(metadata.get("features", []))
    flags = set(metadata.get("flags", []))
    group = path.parts[0]
    if group == "annexB" or features & ANNEX_B_FEATURES:
        return "excluded:annex-b"
    if group == "intl402" or any(
        feature.startswith(("Intl.", "Intl-", "intl-")) for feature in features
    ):
        return "excluded:ecma-402"
    if ("SharedArrayBuffer" in features
            or any(feature == "Atomics" or feature.startswith("Atomics.") for feature in features)
            or tuple(path.parts[:2]) in {("built-ins", "SharedArrayBuffer"), ("built-ins", "Atomics")}):
        return "excluded:shared-memory"
    if features & LATER_FEATURES:
        return "excluded:beyond-es2025"
    if "noStrict" in flags:
        return "excluded:requires-non-strict"
    if group == "harness":
        return "excluded:harness-self-test"
    if "module" in flags:
        return "candidate:module"
    return "candidate:script-profile-review"


def check_module(engine, file, content, metadata):
    flags = metadata.get("flags", ())
    negative = metadata.get("negative", {})
    phase = negative.get("phase")
    if phase in {"parse", "resolution"} and DO_NOT_EVALUATE.search(content):
        expected = f"{phase}:{negative['type']}"
        harness = "early-error"
    elif "raw" in flags and "async" not in flags and not negative and not metadata.get("includes"):
        expected = "complete"
        harness = "bare"
    elif phase in {"parse", "resolution"}:
        return {"result": "unrun", "reason": "missing-early-error-sentinel"}
    elif ("raw" not in flags and not negative and not metadata.get("includes")
          and not ADDITIONAL_HARNESS.search(content)
          and ("async" in flags) == bool(ASYNC_DONE.search(content))
          and set(ASSERTION_PROPERTIES.findall(content)) <= BASIC_ASSERTIONS):
        expected = "complete"
        harness = "assertions-async" if "async" in flags else "assertions"
    else:
        return {"result": "unrun", "reason": "requires-runtime-harness"}

    try:
        completed = subprocess.run([engine, harness, file], check=False, capture_output=True, text=True, timeout=10)
    except subprocess.TimeoutExpired:
        actual = "runner-timeout"
    else:
        if completed.returncode == 0:
            actual = completed.stdout.strip()
        else:
            actual = "runner-error"
    check = {"result": "pass" if actual == expected else "fail", "expected": expected, "actual": actual, "harness": harness}
    if actual == "runner-error":
        check["diagnostic"] = completed.stderr.strip()
    return check


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--manifest", type=Path, help="write JSON Lines with every file and its disposition")
    parser.add_argument("--engine", type=Path, help="run module checks using the test262_module example")
    args = parser.parse_args()
    if args.engine:
        args.engine = args.engine.resolve(strict=True)
        if args.manifest is None:
            parser.error("--engine requires --manifest to record individual results")
    revision = subprocess.check_output(
        ["git", "-C", args.checkout, "rev-parse", "HEAD"], text=True
    ).strip()
    if revision != PIN:
        parser.error(f"expected Test262 {PIN}, got {revision}")
    changes = subprocess.check_output(
        ["git", "-C", args.checkout, "status", "--porcelain", "--untracked-files=all", "--", "test"],
        text=True,
    )
    if changes:
        parser.error("the Test262 corpus differs from the pinned checkout")
    root = args.checkout / "test"
    if not root.is_dir():
        parser.error(f"missing corpus directory {root}")
    counts = Counter()
    module_checks = Counter()
    manifest = args.manifest.open("w", encoding="utf-8") if args.manifest else None
    try:
        for file in sorted(root.rglob("*.js")):
            path = file.relative_to(root)
            features, flags = [], []
            if "_FIXTURE" in path.name:
                status = "fixture"
            else:
                content = file.read_text(encoding="utf-8")
                match = FRONTMATTER.search(content)
                if match is None:
                    parser.error(f"missing frontmatter in {path}")
                metadata = yaml.safe_load(match[1])
                status = disposition(path, metadata)
                features = metadata.get("features", [])
                flags = metadata.get("flags", [])
            counts[status] += 1
            if manifest:
                entry = {
                    "file": path.as_posix(), "disposition": status,
                    "flags": flags, "features": features,
                }
                if args.engine and status == "candidate:module":
                    check = check_module(args.engine, file, content, metadata)
                    entry["module_check"] = check
                    module_checks[check["result"]] += 1
                print(json.dumps(entry), file=manifest)
    finally:
        if manifest:
            manifest.close()
    summary = {"revision": revision, "files": sum(counts.values()), "counts": counts}
    if args.engine:
        summary["module_checks"] = module_checks
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
