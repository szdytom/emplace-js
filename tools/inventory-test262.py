#!/usr/bin/env python3
"""Inventory a pinned Test262 checkout before per-test profile review."""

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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--manifest", type=Path, help="write JSON Lines with every file and its disposition")
    args = parser.parse_args()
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
                print(json.dumps({
                    "file": path.as_posix(), "disposition": status,
                    "flags": flags, "features": features,
                }), file=manifest)
    finally:
        if manifest:
            manifest.close()
    print(json.dumps({"revision": revision, "files": sum(counts.values()), "counts": counts}, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
