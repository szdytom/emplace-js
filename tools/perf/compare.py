"""Compare two release shells on complete module runs, checking stdout against Node."""

import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import time


def run(binary, module):
    start = time.perf_counter_ns()
    result = subprocess.run([binary, module], capture_output=True, timeout=90, check=True)
    elapsed = time.perf_counter_ns() - start
    if result.stderr:
        raise RuntimeError(result.stderr)
    return result.stdout, elapsed / 1e6


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument(
        "--npm", action="store_true",
        help="time all npm scenarios marked as matches in the existing manifest",
    )
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("expected at least one round")
    os.environ["TZ"] = "UTC"
    root = Path(__file__).resolve().parent
    packages = root.parent / "npm-smoke" / "scenarios"
    if args.npm:
        manifest = json.loads((packages.parent / "baseline.json").read_text())
        modules = [
            packages / case["scenario"]
            for case in manifest["cases"]
            if case["expect"] == "match"
        ]
    else:
        modules = sorted(root.glob("*.mjs"))
        modules.extend(
            packages / f"{name}.mjs" for name in ("markedGfm", "decimalExtra", "immer")
        )
    engines = [args.base.resolve(), args.candidate.resolve()]
    ratios = []
    print("module\tbase_ms\tcandidate_ms\tspeedup\tbase_samples_ms\tcandidate_samples_ms")
    for module in modules:
        expected, _ = run("node", module)
        samples = [[], []]
        for trial in range(args.rounds + 1):
            for i in (trial % 2, 1 - trial % 2):
                output, elapsed = run(engines[i], module)
                if output != expected:
                    raise RuntimeError(f"{engines[i]} {module}: {output!r} != {expected!r}")
                if trial:
                    samples[i].append(elapsed)
        a, b = map(statistics.median, samples)
        ratios.append(a / b)
        print(module.stem, f"{a:.3f}", f"{b:.3f}", f"{a/b:.3f}",
              *(",".join(f"{t:.3f}" for t in values) for values in samples),
              sep="\t", flush=True)
    print(f"Geometric mean {statistics.geometric_mean(ratios):.3f}x")


if __name__ == "__main__":
    main()
