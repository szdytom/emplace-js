#!/usr/bin/env python3
"""Generate ECMA-262 Unicode property escapes from the Unicode 16.0.0 UCD.zip."""

import argparse
from collections import defaultdict
import hashlib
import io
from pathlib import Path
import zipfile

# https://www.unicode.org/Public/zipped/16.0.0/UCD.zip
CHECKSUM = "c86dd81f2b14a43b0cc064aa5f89aa7241386801e35c59c7984e579832634eb2"
MAX_POINT = 0x10FFFF

# ECMA-262 Table 70.
BINARY_PROPERTIES = """
ASCII ASCII_Hex_Digit Alphabetic Any Assigned Bidi_Control Bidi_Mirrored
Case_Ignorable Cased Changes_When_Casefolded Changes_When_Casemapped
Changes_When_Lowercased Changes_When_NFKC_Casefolded Changes_When_Titlecased
Changes_When_Uppercased Dash Default_Ignorable_Code_Point Deprecated Diacritic
Emoji Emoji_Component Emoji_Modifier Emoji_Modifier_Base Emoji_Presentation
Extended_Pictographic Extender Grapheme_Base Grapheme_Extend Hex_Digit
IDS_Binary_Operator IDS_Trinary_Operator ID_Continue ID_Start Ideographic
Join_Control Logical_Order_Exception Lowercase Math Noncharacter_Code_Point
Pattern_Syntax Pattern_White_Space Quotation_Mark Radical Regional_Indicator
Sentence_Terminal Soft_Dotted Terminal_Punctuation Unified_Ideograph Uppercase
Variation_Selector White_Space XID_Continue XID_Start
""".split()


def fields(ucd, path):
    for line in ucd.read(path).decode("utf-8").splitlines():
        data = line.partition("#")[0].strip()
        if data:
            yield [part.strip() for part in data.split(";")]


def spans(ucd, path):
    for span, key, *_ in fields(ucd, path):
        bounds = span.split("..")
        yield key, (int(bounds[0], 16), int(bounds[-1], 16))


def merge(ranges):
    merged = []
    for lo, hi in sorted(ranges):
        if merged and merged[-1][1] + 1 >= lo:
            merged[-1] = (merged[-1][0], max(merged[-1][1], hi))
        else:
            merged.append((lo, hi))
    return tuple(merged)


def without(ranges, excluded):
    result = []
    index = 0
    for lo, hi in ranges:
        while index < len(excluded):
            start, end = excluded[index]
            if start > hi:
                break
            if end < lo:
                index += 1
                continue
            if lo < start:
                result.append((lo, start - 1))
            lo = end + 1
            if lo > hi:
                break
            index += 1
        if lo <= hi:
            result.append((lo, hi))
    return tuple(result)


def collect(ucd, path):
    result = defaultdict(list)
    for key, span in spans(ucd, path):
        result[key].append(span)
    return {key: merge(intervals) for key, intervals in result.items()}


def general_categories(ucd, aliases):
    categories = collect(ucd, "extracted/DerivedGeneralCategory.txt")
    for short, *_ in aliases:
        if len(short) == 1:
            categories[short] = merge(
                span for key, values in categories.items()
                if len(key) == 2 and key.startswith(short) and key != "LC"
                for span in values
            )
    categories["LC"] = merge(
        span for key in ("Lu", "Ll", "Lt") for span in categories[key]
    )
    return categories


def scripts(ucd, aliases):
    values = collect(ucd, "Scripts.txt")
    values["Unknown"] = without(
        ((0, MAX_POINT),),
        merge(span for ranges in values.values() for span in ranges),
    )
    additions = defaultdict(list)
    overrides = []
    for members, span in spans(ucd, "ScriptExtensions.txt"):
        overrides.append(span)
        for member in members.split():
            additions[member].append(span)
    overrides = merge(overrides)
    for short, canonical, *_ in aliases:
        ordinary = values.get(canonical, ())
        extended = merge((*without(ordinary, overrides), *additions[short]))
        yield short, (ordinary, extended)


def binary_properties(ucd, categories):
    aliases = {
        canonical: sorted(set([short, canonical, *extra]))
        for short, canonical, *extra in fields(ucd, "PropertyAliases.txt")
    }
    properties = {
        "ASCII": ((0, 0x7F),),
        "Any": ((0, MAX_POINT),),
        "Assigned": without(((0, MAX_POINT),), categories["Cn"]),
    }
    for path in (
        "PropList.txt",
        "DerivedCoreProperties.txt",
        "DerivedNormalizationProps.txt",
        "extracted/DerivedBinaryProperties.txt",
        "emoji/emoji-data.txt",
    ):
        for name, ranges in collect(ucd, path).items():
            if name in BINARY_PROPERTIES:
                properties[name] = merge((*properties.get(name, ()), *ranges))
    for name in BINARY_PROPERTIES:
        for alias in aliases.get(name, [name]):
            yield alias, properties[name]


def print_table(name, ty, entries):
    print("\n#[rustfmt::skip]")
    print(f"pub(super) static {name}: &[{ty}] = &[")
    for entry in entries:
        print(f"\t{entry},")
    print("];")


def generate(ucd):
    category_aliases = []
    script_aliases = []
    for prop, *aliases in fields(ucd, "PropertyValueAliases.txt"):
        if prop == "gc":
            category_aliases.append(aliases)
        elif prop == "sc":
            script_aliases.append(aliases)

    categories = general_categories(ucd, category_aliases)
    script_ranges = dict(scripts(ucd, script_aliases))
    properties = []
    ranges = []
    ids = {}

    def property_id(intervals):
        if intervals not in ids:
            ids[intervals] = len(properties)
            start = len(ranges)
            ranges.extend(intervals)
            properties.append((start, len(ranges)))
        return ids[intervals]

    binary = sorted(
        (alias, property_id(intervals))
        for alias, intervals in binary_properties(ucd, categories)
    )
    category = sorted(
        (alias, property_id(categories[names[0]]))
        for names in category_aliases
        for alias in set(names)
    )
    script = sorted(
        (alias, *(property_id(intervals) for intervals in script_ranges[names[0]]))
        for names in script_aliases
        for alias in set(names)
    )
    if len(ranges) > 65535:
        raise ValueError("RegExp property ranges exceed u16 offsets")

    folds = defaultdict(list)
    for source, status, target, *_ in fields(ucd, "CaseFolding.txt"):
        if status in {"C", "S"}:
            folds[int(target, 16)].append(int(source, 16))
    fold_lookup = []
    fold_groups = []
    fold_members = []
    for target, sources in sorted(folds.items()):
        start = len(fold_members)
        for point in (target, *sorted(sources)):
            fold_lookup.append((point, len(fold_groups)))
            fold_members.append(point)
        fold_groups.append((start, len(fold_members)))
    if len(set(point for point, _ in fold_lookup)) != len(fold_lookup):
        raise ValueError("Simple Unicode case folds overlap")

    print("// Generated from Unicode 16.0.0 by tools/generate-regexp-unicode.py.")
    print("// The Unicode data license is in docs/unicode-license.txt.")
    print_table("BINARY_ALIASES", "(&str, u16)", (
        f'("{alias}", {index})' for alias, index in binary
    ))
    print_table("CATEGORY_ALIASES", "(&str, u16)", (
        f'("{alias}", {index})' for alias, index in category
    ))
    print_table("SCRIPT_ALIASES", "(&str, u16, u16)", (
        f'("{alias}", {index}, {extended})' for alias, index, extended in script
    ))
    print_table("PROPERTIES", "(u16, u16)", map(str, properties))
    print_table("RANGES", "(u32, u32)", (
        f"(0x{start:x}, 0x{end:x})" for start, end in ranges
    ))
    print_table("FOLD_LOOKUP", "(u32, u16)", (
        f"(0x{point:x}, {index})" for point, index in sorted(fold_lookup)
    ))
    print_table("FOLD_GROUPS", "(u16, u16)", map(str, fold_groups))
    print_table("FOLD_MEMBERS", "u32", (f"0x{point:x}" for point in fold_members))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="Unicode 16.0.0 UCD.zip")
    data = parser.parse_args().archive.read_bytes()
    if hashlib.sha256(data).hexdigest() != CHECKSUM:
        raise ValueError("UCD.zip differs from Unicode 16.0.0")
    with zipfile.ZipFile(io.BytesIO(data)) as ucd:
        generate(ucd)


if __name__ == "__main__":
    main()
