#!/usr/bin/env python3
"""Inventory a pinned Test262 checkout and optionally run strict checks."""

import argparse
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from contextlib import nullcontext
import json
import os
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
# ES2026 limits RegExp symbol dispatch to objects. The pinned tests for
# this change are tagged with the existing well-known symbols.
LATER_REGEXP_PROTOCOL_CASES = frozenset(
    f"built-ins/String/prototype/{method}/cstm-{test_name}-on-{primitive}-primitive.js"
    for method, test_name in (
        ("match", "matcher"),
        ("matchAll", "matchall"),
        ("replace", "replace"),
        ("replaceAll", "replaceall"),
        ("search", "search"),
        ("split", "split"),
    )
    for primitive in ("bigint", "boolean", "number", "string")
)
ANNEX_B_FEATURES = frozenset({"IsHTMLDDA", "__getter__", "__setter__"})
DO_NOT_EVALUATE = re.compile(r"(?m)^\s*\$DONOTEVALUATE\s*\(\s*\)")
RAW_DO_NOT_EVALUATE = re.compile(
    r"""(?m)^\s*throw\s+(["'])Test262: This statement should not be evaluated\.\1\s*;"""
)
ASSERTION_PROPERTIES = re.compile(r"\bassert\s*\.\s*([A-Za-z_$][\w$]*)")
ADDITIONAL_HARNESS = re.compile(r"\$262\b|\$DONOTEVALUATE\b|\bprint\b")
SPIDERMONKEY_HOST_HOOKS = re.compile(r"\b(?:newGlobal|createNewGlobal|createIsHTMLDDA|assertDeepEq)\b")
DETACH_HOOK = re.compile(r"\$262\s*\.\s*detachArrayBuffer\b")
CREATE_REALM_HOOK = re.compile(r"\$262\s*\.\s*createRealm\s*\(")
ASYNC_DONE = re.compile(r"\$DONE\b")
ASYNC_TEST = re.compile(r"\basyncTest\s*\(")
BASIC_ASSERTIONS = {"_formatIdentityFreeValue", "_isSameValue", "_toString", "sameValue", "notSameValue", "throws"}
HARNESS_OPTIONS = {
    "compareArray.js": "compare-array",
    "propertyHelper.js": "property-helper",
    "asyncHelpers.js": "async-helpers",
    "detachArrayBuffer.js": "detach-buffer",
    "testTypedArray.js": "typed-arrays",
    "testBigIntTypedArray.js": "bigint-typed-arrays",
    "isConstructor.js": "is-constructor",
    "byteConversionValues.js": "byte-conversions",
    "nans.js": "nans",
    "decimalToHexString.js": "hex-strings",
    "promiseHelper.js": "promise-helper",
    "compareIterator.js": "compare-iterator",
    "assertRelativeDateMs.js": "relative-date",
    "dateConstants.js": "date-constants",
    "tcoHelper.js": "tail-call-limit",
    "resizableArrayBufferUtils.js": "resizable-array-buffer",
    "regExpUtils.js": "regexp-utils",
    "nativeFunctionMatcher.js": "native-function-matcher",
    "fnGlobalObject.js": "global-object-helper",
    "proxyTrapsHelper.js": "proxy-traps-helper",
    "deepEqual.js": "deep-equal",
    "wellKnownIntrinsicObjects.js": "intrinsic-objects",
    "sm/non262.js": "sm-non262",
    "sm/non262-shell.js": "sm-shell",
    "sm/non262-JSON-shell.js": "sm-json",
}
RUNTIME_ERROR_TYPES = {"RangeError", "ReferenceError", "TypeError", "Test262Error"}
RESOURCE_LIMITS = {"work-limit", "memory-exhausted"}
EXPRESSION_GROUPS = frozenset({
    "addition",
    "bitwise-and",
    "bitwise-not",
    "bitwise-or",
    "bitwise-xor",
    "division",
    "does-not-equals",
    "equals",
    "exponentiation",
    "greater-than",
    "greater-than-or-equal",
    "left-shift",
    "less-than",
    "less-than-or-equal",
    "logical-and",
    "logical-not",
    "logical-or",
    "modulus",
    "multiplication",
    "right-shift",
    "strict-does-not-equals",
    "strict-equals",
    "subtraction",
    "unary-minus",
    "unary-plus",
    "unsigned-right-shift",
})
SCRIPT_CONTEXT = re.compile(r"\b(this|globalThis|eval|Function|delete|await|import|export)\b")
LEADING_SCRIPT_TRIVIA = re.compile(
    r"(?:[\t\v\f \u00a0\u1680\u2000-\u200a\u202f\u205f\u3000\ufeff\n\r\u2028\u2029]"
    r"|//[^\n\r\u2028\u2029]*|/\*.*?\*/)*",
    re.DOTALL,
)
REFERENCE_DRIVER = Path(__file__).with_name("reference-script-profile.mjs")
REFERENCE_DYNAMIC_IMPORT = re.compile(r"\bimport\s*\(")
GLOBAL_PROPERTY_SETUP = re.compile(r"^verifyProperty\(this, ", re.MULTILINE)
DYNAMIC_IMPORT_VALID_DIR = ("language", "expressions", "dynamic-import", "syntax", "valid")
DYNAMIC_IMPORT_INVALID_DIR = ("language", "expressions", "dynamic-import", "syntax", "invalid")
DYNAMIC_IMPORT_USAGE_DIR = ("language", "expressions", "dynamic-import", "usage")
NON_STRICT_RECEIVER_CASES = frozenset(
    f"built-ins/Function/prototype/{method}/S15.3.4.{section}_A3_T{case}.js"
    for method, section in (("apply", 3), ("call", 4))
    for case in (1, 2, 3, 4, 5, 7, 9)
)
SCRIPT_ENTRY_CASES = frozenset(f"language/{name}" for name in (
    "expressions/await/await-BindingIdentifier-in-global.js",
    "expressions/await/await-in-function.js",
    "expressions/await/await-in-generator.js",
    "expressions/await/await-in-global.js",
    "expressions/await/await-in-nested-function.js",
    "expressions/await/await-in-nested-generator.js",
    "expressions/class/class-name-ident-await.js",
    "expressions/class/static-init-await-reference.js",
    "expressions/dynamic-import/eval-self-once-script.js",
    "expressions/function/static-init-await-binding.js",
    "expressions/function/static-init-await-reference.js",
    "expressions/generators/static-init-await-binding.js",
    "expressions/generators/static-init-await-reference.js",
    "expressions/object/identifier-shorthand-static-init-await-valid.js",
    "expressions/object/method-definition/static-init-await-binding-accessor.js",
    "expressions/object/method-definition/static-init-await-binding-generator.js",
    "expressions/object/method-definition/static-init-await-binding-normal.js",
    "expressions/object/method-definition/static-init-await-reference-accessor.js",
    "expressions/object/method-definition/static-init-await-reference-generator.js",
    "expressions/object/method-definition/static-init-await-reference-normal.js",
    "global-code/decl-lex-restricted-global.js",
    "global-code/script-decl-func-dups.js",
    "global-code/script-decl-lex-lex.js",
    "global-code/script-decl-lex-var.js",
    "global-code/script-decl-var-collision.js",
    "statements/class/class-name-ident-await.js",
    "statements/class/static-init-await-binding-valid.js",
    "statements/const/static-init-await-binding-valid.js",
    "statements/function/static-init-await-binding-valid.js",
    "statements/let/static-init-await-binding-valid.js",
    "statements/try/static-init-await-binding-valid.js",
    "statements/variable/dstr/ary-ptrn-elem-id-static-init-await-valid.js",
    "statements/variable/dstr/obj-ptrn-elem-id-static-init-await-valid.js",
    "statements/variable/static-init-await-binding-valid.js",
))


def disposition(path, metadata, source):
    features = set(metadata.get("features", []))
    flags = set(metadata.get("flags", []))
    group = path.parts[0]
    if (group == "annexB" or features & ANNEX_B_FEATURES
            or path.parts[:4] == ("built-ins", "Object", "prototype", "__proto__")):
        return "excluded:annex-b"
    if group == "intl402" or any(
        feature.startswith(("Intl.", "Intl-", "intl-")) for feature in features
    ):
        return "excluded:ecma-402"
    if ("SharedArrayBuffer" in features
            or any(feature == "Atomics" or feature.startswith("Atomics.") for feature in features)
            or tuple(path.parts[:2]) in {("built-ins", "SharedArrayBuffer"), ("built-ins", "Atomics")}):
        return "excluded:shared-memory"
    if features & LATER_FEATURES or path.as_posix() in LATER_REGEXP_PROTOCOL_CASES:
        return "excluded:beyond-es2025"
    if "noStrict" in flags or path.as_posix() in NON_STRICT_RECEIVER_CASES:
        return "excluded:requires-non-strict"
    script_import = (
        path.parts[:5] == DYNAMIC_IMPORT_VALID_DIR
        and path.name.endswith("-script-code-valid.js")
        or path.parts[:4] == DYNAMIC_IMPORT_USAGE_DIR
        and path.name.endswith("-eval-script-code-host-resolves-module-code.js")
        and "generated" in flags
        and "var smoosh; function smoosh()" in source
    )
    script_label = (path.parts[:3] == ("language", "statements", "labeled")
                    and path.name in {"value-await-non-module.js", "value-await-non-module-escaped.js"})
    if "module" not in flags and (script_import or script_label or path.as_posix() in SCRIPT_ENTRY_CASES):
        return "excluded:requires-script-entry"
    if group == "harness":
        return "excluded:harness-self-test"
    if "realm" in path.name.lower() and CREATE_REALM_HOOK.search(source):
        return "excluded:requires-multiple-realms"
    if "module" in flags:
        return "candidate:module"
    return "candidate:script-profile-review"


def run_source(command, timeout=10):
    try:
        completed = subprocess.run(command, check=False, capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return "runner-timeout", None
    if completed.returncode != 0:
        return "runner-error", completed.stderr.strip()
    return completed.stdout.strip(), None


def check_source(engine, file, content, metadata, harness_directory, exhaustive=False,
                 global_property=False):
    flags = metadata.get("flags", ())
    negative = metadata.get("negative", {})
    includes = set(metadata.get("includes", ()))
    assertion_methods = BASIC_ASSERTIONS | ({"compareArray"} if "compareArray.js" in includes else set())
    if "compareIterator.js" in includes:
        assertion_methods.add("compareIterator")
    if "asyncHelpers.js" in includes:
        assertion_methods.add("throwsAsync")
    if "deepEqual.js" in includes:
        assertion_methods.add("deepEqual")
    phase = negative.get("phase")
    runtime_negative = (phase == "runtime" and "async" not in flags
                        and negative.get("type") in RUNTIME_ERROR_TYPES)
    source = FRONTMATTER.sub("", content, count=1)
    unsupported_host = ADDITIONAL_HARNESS.search(DETACH_HOOK.sub("", source)) or (
        "sm/non262.js" in includes
        and (SPIDERMONKEY_HOST_HOOKS.search(source) or "async" in flags)
    )
    detach = "detachArrayBuffer.js" in includes or bool(DETACH_HOOK.search(source))
    async_completion = bool(ASYNC_DONE.search(source) or
                            "asyncHelpers.js" in includes and ASYNC_TEST.search(source))
    sentinel = DO_NOT_EVALUATE.search(source) or "raw" in flags and RAW_DO_NOT_EVALUATE.search(source)
    if phase in {"parse", "resolution"} and sentinel:
        expected = f"{phase}:{negative['type']}"
        harness = "early-error"
    elif "raw" in flags and "async" not in flags and not negative and not includes:
        expected = "complete"
        harness = "bare"
    elif phase in {"parse", "resolution"}:
        return {"result": "unrun", "reason": "missing-early-error-sentinel"}
    elif ("raw" not in flags and (not negative or runtime_negative) and includes <= HARNESS_OPTIONS.keys()
          and not unsupported_host
          and ("async" in flags) == async_completion
          and set(ASSERTION_PROPERTIES.findall(source)) <= assertion_methods):
        expected = f"runtime:{negative['type']}" if runtime_negative else "complete"
        if runtime_negative and negative["type"] == "Test262Error":
            harness = "assertions-test262-error"
        else:
            harness = "assertions-async" if "async" in flags else "assertions"
        if detach:
            includes.add("detachArrayBuffer.js")
        for filename, option in HARNESS_OPTIONS.items():
            if filename in includes:
                harness += f"+{option}"
        if global_property:
            harness += "+global-property"
    else:
        return {"result": "unrun", "reason": "requires-runtime-harness"}

    command = [engine, harness, file, harness_directory]
    initial, diagnostic = run_source(command)
    actual = initial
    extended = None
    if initial in RESOURCE_LIMITS:
        actual, diagnostic = run_source([*command, "--extended"])
        if exhaustive and actual in RESOURCE_LIMITS:
            extended = actual
            actual, diagnostic = run_source([*command, "--exhaustive"], timeout=120)
    check = {"result": "pass" if actual == expected else "fail", "expected": expected, "actual": actual, "harness": harness}
    if initial in RESOURCE_LIMITS:
        check["initial_actual"] = initial
    if extended is not None:
        check["extended_actual"] = extended
    if diagnostic is not None:
        check["diagnostic"] = diagnostic
    return check


def check_script_reference(node, file, source, metadata, harness_directory, global_property):
    flags = set(metadata.get("flags", ()))
    includes = metadata.get("includes", ())
    negative = metadata.get("negative", {})
    parse_negative = (negative.get("phase") == "parse" and negative.get("type") == "SyntaxError"
                      and DO_NOT_EVALUATE.search(source))
    parse_positive = (file.parts[-6:-1] == DYNAMIC_IMPORT_VALID_DIR
                      and flags == {"generated"} and not includes and not negative)
    if "raw" in flags:
        return None
    if parse_negative:
        options = ["--parse-negative"]
        features = set(metadata.get("features", ()))
        if (file.parts[-6:-1] == DYNAMIC_IMPORT_INVALID_DIR
                and file.name.endswith("-typeof-import.js")
                and flags == {"generated"} and "dynamic-import" in features
                and features <= {"dynamic-import", "async-iteration"}):
            options.append("--missing-import-arguments")
    elif parse_positive:
        options = ["--parse-positive"]
    elif (negative
            or not set(includes) <= HARNESS_OPTIONS.keys()
            or "detachArrayBuffer.js" in includes
            or "sm/non262.js" in includes and SPIDERMONKEY_HOST_HOOKS.search(source)
            or ADDITIONAL_HARNESS.search(source)):
        return None
    else:
        options = ["--async"] if "async" in flags else []
        if global_property:
            options.append("--global-property")
        if "dynamic-import" in metadata.get("features", ()) or REFERENCE_DYNAMIC_IMPORT.search(source):
            options.append("--fixtures")
        options.extend(includes)
    try:
        reference = subprocess.run(
            [node, "--experimental-vm-modules", REFERENCE_DRIVER, file,
             harness_directory, *options],
            check=False, capture_output=True, text=True, timeout=3,
            env={**os.environ, "TZ": "UTC"},
        )
    except subprocess.TimeoutExpired:
        return {"result": "timeout"}
    if reference.returncode != 0:
        return {"result": "runner-error"}
    try:
        return json.loads(reference.stdout)
    except json.JSONDecodeError:
        return {"result": "runner-error"}


def check_script_probe(engine, file, content, metadata, harness_directory, reference_node,
                       exhaustive=False):
    source = FRONTMATTER.sub("", content, count=1)
    if SCRIPT_CONTEXT.search(source, LEADING_SCRIPT_TRIVIA.match(source).end()):
        global_property = (
            "built-ins" in file.parts[:-1]
            and (file.name == "prop-desc.js" or file.parts[-2:] == ("Proxy", "proxy.js"))
            and "propertyHelper.js" in metadata.get("includes", ())
            and len(GLOBAL_PROPERTY_SETUP.findall(source)) == 1
        )
        reference = (check_script_reference(reference_node, file, source, metadata,
                                            harness_directory, global_property)
                     if reference_node else None)
        if reference and (reference.get("assertions") == "match"
                          or reference.get("guard_coverage") == "match"
                          or reference.get("syntax") == "match"
                          or reference.get("syntax_positive") == "match"):
            check = check_source(engine, file, content, metadata, harness_directory,
                                 exhaustive, global_property)
        else:
            check = {"result": "unrun", "reason": "requires-script-context-review"}
        if reference is not None:
            check["script_reference"] = reference
        return check
    return check_source(engine, file, content, metadata, harness_directory, exhaustive)


def inspect_file(file, root, args, harness_directory):
    path = file.relative_to(root)
    entry = {"file": path.as_posix(), "disposition": "fixture", "flags": [], "features": []}
    if "_FIXTURE" in path.name:
        return entry
    content = file.read_text(encoding="utf-8")
    match = FRONTMATTER.search(content)
    if match is None:
        raise ValueError(f"missing frontmatter in {path}")
    metadata = yaml.safe_load(match[1])
    status = disposition(path, metadata, content[match.end():])
    entry.update(disposition=status, flags=metadata.get("flags", []),
                 features=metadata.get("features", []))
    if args.engine and status == "candidate:module":
        entry["module_check"] = check_source(args.engine, file, content, metadata,
                                             harness_directory, args.exhaustive)
    expression = (
        args.expression_probes
        and len(path.parts) >= 4
        and path.parts[:2] == ("language", "expressions")
        and path.parts[2] in EXPRESSION_GROUPS
    )
    if status == "candidate:script-profile-review" and (expression or args.script_probes):
        check = check_script_probe(args.engine, file, content, metadata, harness_directory,
                                   args.script_reference_node, args.exhaustive)
        if expression:
            entry["expression_probe"] = check
        if args.script_probes:
            entry["script_probe"] = check
    return entry


def inspect_files(root, args, harness_directory):
    files = sorted(root.rglob("*.js"))

    def inspect(file):
        return inspect_file(file, root, args, harness_directory)

    if args.jobs == 1:
        yield from map(inspect, files)
        return
    with ThreadPoolExecutor(max_workers=args.jobs) as executor:
        batch_size = args.jobs * 32
        for start in range(0, len(files), batch_size):
            yield from executor.map(inspect, files[start:start + batch_size])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--manifest", type=Path, help="write JSON Lines with every file and its disposition")
    parser.add_argument("--engine", type=Path, help="run module checks using the test262_module example")
    parser.add_argument("--expression-probes", action="store_true",
                        help="also run selected strict Script expression tests as modules")
    parser.add_argument("--script-probes", action="store_true",
                        help="probe Script candidates using the strict Module entry point")
    parser.add_argument("--script-reference-node", type=Path,
                        help="use a Node.js executable to compare strict Script and Module assertions")
    parser.add_argument("--jobs", type=int, default=1,
                        help="maximum number of cases to inspect concurrently")
    parser.add_argument("--exhaustive", action="store_true",
                        help="retry resource-limited cases with the exhaustive budget")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    if (args.expression_probes or args.script_probes or args.exhaustive) and not args.engine:
        parser.error("Script probes and exhaustive retries require --engine")
    reference_version = None
    if args.script_reference_node:
        if not (args.expression_probes or args.script_probes):
            parser.error("--script-reference-node requires Script probes")
        args.script_reference_node = args.script_reference_node.resolve(strict=True)
        reference_version = subprocess.check_output([args.script_reference_node, "--version"], text=True).strip()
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
        ["git", "-C", args.checkout, "status", "--porcelain", "--untracked-files=all", "--", "test", "harness"],
        text=True,
    )
    if changes:
        parser.error("the Test262 corpus differs from the pinned checkout")
    root = args.checkout / "test"
    if not root.is_dir():
        parser.error(f"missing corpus directory {root}")
    harness_directory = args.checkout.resolve() / "harness"
    counts = Counter()
    module_checks = Counter()
    expression_checks = Counter()
    script_checks = Counter()
    reference_checks = Counter()
    checks = {"module_check": module_checks, "expression_probe": expression_checks,
              "script_probe": script_checks}
    destination = args.manifest.open("w", encoding="utf-8") if args.manifest else nullcontext()
    try:
        with destination as manifest:
            for entry in inspect_files(root, args, harness_directory):
                counts[entry["disposition"]] += 1
                for field, counter in checks.items():
                    if field in entry:
                        counter[entry[field]["result"]] += 1
                probe = entry.get("script_probe", entry.get("expression_probe", {}))
                if (reference := probe.get("script_reference")) is not None:
                    syntax = reference.get("syntax")
                    positive_syntax = reference.get("syntax_positive")
                    guard_coverage = reference.get("guard_coverage")
                    reference_checks[(f"guard-coverage:{guard_coverage}" if guard_coverage else None)
                                     or reference.get("assertions") or (f"syntax:{syntax}" if syntax else None)
                                     or (f"syntax-positive:{positive_syntax}" if positive_syntax else None)
                                     or reference.get("result")
                                     or "reference-did-not-complete"] += 1
                if manifest:
                    print(json.dumps(entry), file=manifest)
    except ValueError as error:
        parser.error(str(error))
    summary = {"revision": revision, "files": sum(counts.values()), "counts": counts}
    if args.exhaustive:
        summary["exhaustive_resource_retry"] = True
    if args.engine:
        summary["module_checks"] = module_checks
    if args.expression_probes:
        summary["expression_probes"] = expression_checks
    if args.script_probes:
        summary["script_probes"] = script_checks
    if reference_version is not None:
        summary["script_reference"] = {"node": reference_version, "outcomes": reference_checks}
    print(json.dumps(summary, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
