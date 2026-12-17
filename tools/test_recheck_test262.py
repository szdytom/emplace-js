#!/usr/bin/env python3
"""Tests for the targeted Test262 Script failure recheck tool."""

import csv
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
import unittest

TOOL = Path(__file__).with_name("recheck-test262-script-failures.py")


def load_tool():
    sys.dont_write_bytecode = True
    spec = importlib.util.spec_from_file_location("recheck_test262", TOOL)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


RECHECK = load_tool()


class RecheckTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = Path(self.temporary.name)
        self.checkout = self.root / "test262"
        (self.checkout / "harness").mkdir(parents=True)
        self.inventory = self.root / "docs" / "failures.tsv"
        self.inventory.parent.mkdir()
        self.engine = self.root / "engine.py"
        self.log = self.root / "engine.log"
        self.write_engine()

    def tearDown(self):
        self.temporary.cleanup()

    def write_engine(self):
        self.engine.write_text(textwrap.dedent(f"""\
            #!/usr/bin/env python3
            import json
            import os
            from pathlib import Path
            import sys

            harness, entry, directory, *mode = sys.argv[1:]
            config = json.loads(os.environ["RECHECK_TEST_ENGINE"])
            key = Path(entry).name
            index = {{"": 0, "--extended": 1, "--exhaustive": 2}}[mode[0] if mode else ""]
            with open(os.environ["RECHECK_TEST_LOG"], "a", encoding="utf-8") as log:
                log.write(json.dumps([key, harness, mode]) + "\\n")
            print(config[key][index])
        """), encoding="utf-8")
        self.engine.chmod(0o755)

    def add_case(self, relative):
        path = self.checkout / "test" / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("// case\n", encoding="utf-8")

    def write_inventory(self, rows, unverified=()):
        with self.inventory.open("w", encoding="utf-8", newline="") as handle:
            writer = csv.writer(handle, delimiter="\t", lineterminator="\n")
            writer.writerow(["file", "harness", "expected", "actual"])
            writer.writerows(rows)
        if unverified:
            with self.inventory.with_name("test262-unverified.tsv").open(
                "w", encoding="utf-8", newline=""
            ) as handle:
                writer = csv.writer(handle, delimiter="\t", lineterminator="\n")
                writer.writerow(["file", "reason", "script_reference"])
                for relative in unverified:
                    writer.writerow([relative, "requires-script-context-review", "{}"])

    def run_tool(self, config, *arguments):
        environment = {
            **os.environ,
            "RECHECK_TEST_ENGINE": json.dumps(config),
            "RECHECK_TEST_LOG": str(self.log),
        }
        return subprocess.run(
            [
                sys.executable, str(TOOL), str(self.checkout),
                "--engine", str(self.engine), "--inventory", str(self.inventory),
                *arguments,
            ],
            check=False,
            capture_output=True,
            text=True,
            env=environment,
        )

    def read_report(self, stdout):
        return list(csv.DictReader(stdout.splitlines(), delimiter="\t"))

    def test_subset_preserves_recorded_fields_and_separates_unverified(self):
        rows = [
            ("built-ins/Function/length/a.js", "bare", "complete", "runtime:throw"),
            ("built-ins/Function/length/b.js", "assertions", "complete", "runtime:TypeError"),
            ("built-ins/Function/length/c.js", "assertions", "complete", "runtime:throw"),
            ("built-ins/Function/length/d.js", "assertions", "complete", "work-limit"),
            ("built-ins/Function/length/e.js", "assertions", "complete", "work-limit"),
            ("built-ins/Array/other.js", "assertions", "complete", "runtime:throw"),
        ]
        for relative, *_ in rows:
            self.add_case(relative)
        self.write_inventory(rows, unverified=("built-ins/Function/length/u.js",))
        original = hashlib.sha256(self.inventory.read_bytes()).hexdigest()
        config = {
            "a.js": ["complete", "", ""],
            "b.js": ["runtime:TypeError", "", ""],
            "c.js": ["runtime:ReferenceError", "", ""],
            "d.js": ["work-limit", "work-limit", ""],
            "e.js": ["work-limit", "complete", ""],
            "other.js": ["complete", "", ""],
        }
        completed = self.run_tool(config, "--path", "built-ins/Function")
        self.assertEqual(completed.returncode, 0, completed.stderr)
        report = self.read_report(completed.stdout)
        self.assertEqual([row["file"] for row in report], [row[0] for row in rows[:5]])
        self.assertEqual(
            [(row["harness"], row["expected"], row["recorded_actual"])
             for row in report],
            [(row[1], row[2], row[3]) for row in rows[:5]],
        )
        self.assertEqual(
            [row["outcome"] for row in report],
            ["recovered", "persistent", "changed-failure", "resource", "recovered"],
        )
        self.assertEqual(report[4]["actual"], "complete")
        self.assertEqual(report[4]["initial_actual"], "work-limit")
        self.assertEqual(report[0]["actual"], "complete")
        self.assertEqual(hashlib.sha256(self.inventory.read_bytes()).hexdigest(), original)
        summary = json.loads(completed.stderr)
        self.assertEqual(summary["cases"], 5)
        self.assertEqual(summary["outcomes"], {
            "recovered": 2,
            "persistent": 1,
            "changed-failure": 1,
            "resource": 1,
        })
        self.assertEqual(summary["unverified_excluded"], 1)
        calls = [json.loads(line) for line in self.log.read_text().splitlines()]
        self.assertNotIn("other.js", {call[0] for call in calls})
        self.assertEqual(calls[0], ["a.js", "bare", []])
        self.assertIn(["e.js", "assertions", ["--extended"]], calls)

    def test_exhaustive_retry_reports_resource_outcomes(self):
        rows = [
            ("built-ins/Array/a.js", "assertions", "complete", "work-limit"),
            ("built-ins/Array/b.js", "assertions", "complete", "work-limit"),
            ("built-ins/Array/c.js", "assertions", "complete", "runtime:throw"),
        ]
        for relative, *_ in rows:
            self.add_case(relative)
        self.write_inventory(rows)
        config = {
            "a.js": ["work-limit", "work-limit", "complete"],
            "b.js": ["work-limit", "work-limit", "work-limit"],
            "c.js": ["memory-exhausted", "memory-exhausted", "memory-exhausted"],
        }
        completed = self.run_tool(
            config, "--path", "built-ins/Array", "--exhaustive", "--jobs", "2"
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        report = self.read_report(completed.stdout)
        self.assertEqual([row["outcome"] for row in report], [
            "recovered", "resource", "resource",
        ])
        self.assertEqual(report[0]["initial_actual"], "work-limit")
        self.assertEqual(report[0]["extended_actual"], "work-limit")
        self.assertEqual(report[0]["actual"], "complete")
        self.assertEqual(report[1]["actual"], "work-limit")
        self.assertEqual(report[1]["extended_actual"], "work-limit")
        self.assertEqual(report[2]["initial_actual"], "memory-exhausted")
        self.assertEqual(report[2]["extended_actual"], "memory-exhausted")
        summary = json.loads(completed.stderr)
        self.assertEqual(summary["outcomes"], {
            "recovered": 1,
            "persistent": 0,
            "changed-failure": 0,
            "resource": 2,
        })

    def test_path_selection_supports_files_directories_and_globs(self):
        rows = [
            {"file": "built-ins/Array/a.js"},
            {"file": "built-ins/Array/nested/b.js"},
            {"file": "built-ins/Function/c.js"},
        ]
        self.assertEqual(
            [row["file"] for row in RECHECK.select_cases(
                rows, ["built-ins/Array/a.js"]
            )],
            ["built-ins/Array/a.js"],
        )
        self.assertEqual(
            [row["file"] for row in RECHECK.select_cases(
                rows, ["built-ins/Array"]
            )],
            ["built-ins/Array/a.js", "built-ins/Array/nested/b.js"],
        )
        self.assertEqual(
            [row["file"] for row in RECHECK.select_cases(
                rows, ["built-ins/*/nested/*.js"]
            )],
            ["built-ins/Array/nested/b.js"],
        )

    def test_unmatched_selection_fails_without_running_engine(self):
        self.add_case("built-ins/Array/a.js")
        self.write_inventory([
            ("built-ins/Array/a.js", "assertions", "complete", "runtime:throw"),
        ])
        completed = self.run_tool({}, "--path", "built-ins/Missing")
        self.assertNotEqual(completed.returncode, 0)
        self.assertIn("no historical failures matched", completed.stderr)
        self.assertFalse(self.log.exists())


if __name__ == "__main__":
    unittest.main()
