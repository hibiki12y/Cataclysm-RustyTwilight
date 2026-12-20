#!/usr/bin/env python3
"""Check BN mission work sites against the reviewed base-game data."""

import argparse
import hashlib
import json
import sys
from collections import Counter
from pathlib import Path


SCRIPT = Path(__file__).resolve()
BASE = SCRIPT.with_name("mission-mapgen.tsv")
DATA = SCRIPT.parents[2] / "data" / "json"


def many(value):
    if value is None:
        return []
    return value if isinstance(value, list) else [value]


def clean(value):
    if isinstance(value, dict):
        return {k: clean(v) for k, v in value.items() if not k.startswith("//")}
    if isinstance(value, list):
        return [clean(v) for v in value]
    return value


def digest(value):
    raw = json.dumps(
        clean(value), sort_keys=True, separators=(",", ":"), ensure_ascii=False
    )
    return hashlib.sha256(raw.encode()).hexdigest()


def entries(node, path=""):
    if isinstance(node, dict):
        for key, value in node.items():
            here = f"{path}.{key}" if path else key
            yield here, key, value, node
            yield from entries(value, here)
    if isinstance(node, list):
        for i, value in enumerate(node):
            yield from entries(value, f"{path}[{i}]")


def load(root):
    source = []
    for file in sorted(root.rglob("*.json")):
        raw = file.read_text(encoding="utf-8-sig")
        for row in many(json.loads(raw)):
            if isinstance(row, dict) and row.get("type") in {
                "mission_definition",
                "talk_topic",
                "mapgen",
            }:
                source.append(row)
    return source


def inventory(source):
    result = {}
    counts = Counter()
    nested, named = {}, {}
    dependencies = set()
    missions = set()

    def record(key, section, value):
        if key in result:
            raise ValueError(f"duplicate map update {key}")
        result[key] = f"{section}\t{digest(value)}"
        for _, name, chunks, _ in entries(value):
            if name == "chunks":
                for chunk in chunks:
                    dependencies.add(chunk[0] if isinstance(chunk, list) else chunk)

    for row in source:
        if row["type"] == "mapgen":
            for kind, index in [
                ("update_mapgen_id", named),
                ("nested_mapgen_id", nested),
            ]:
                if kind in row:
                    index.setdefault(row[kind], []).append(row)
            continue
        owner = row.get("id")
        is_job = row["type"] == "mission_definition"
        if is_job:
            if not owner or owner in missions:
                raise ValueError(f"missing or duplicate mission id {owner}")
            missions.add(owner)
        if isinstance(owner, list):
            owner = ",".join(owner)
        has_update = False
        for path, key, value, parent in entries(row):
            if key not in ("update_mapgen", "mapgen_update"):
                continue
            has_update = True
            for i, update in enumerate(many(value)):
                label = f"{owner}.{path}[{i}]"
                if key == "mapgen_update":
                    counts["named"] += 1
                    record(label, parent.get("om_terrain", "-"), parent)
                    dependencies.add(("update", update))
                else:
                    phase = path.split(".", 1)[0]
                    counts[phase] += 1
                    fallback = parent.get("assign_mission_target", {}).get(
                        "om_terrain", "-"
                    )
                    section = update.get("om_terrain", fallback)
                    record(label, section, update)
        if has_update and is_job:
            # Reward, issuer constraints, hand-in quantity, effects, continuation
            # and failure conditions affect whether a work site can be earned.
            receipt = {
                k: v
                for k, v in row.items()
                if k not in {"dialogue", "description", "name"}
            }
            for phase in ["start", "end", "fail"]:
                if isinstance(receipt.get(phase), dict):
                    receipt[phase] = {
                        k: v for k, v in receipt[phase].items() if k != "update_mapgen"
                    }
            record(f"{owner}.conditions", "mission", receipt)
        if has_update and not is_job:
            record(f"{owner}.speaker_effect", "dialogue", row.get("speaker_effect"))
        if not is_job:
            for path, key, value, parent in entries(row):
                if (
                    key in ("assign_mission", "finish_mission")
                    or (key == "u_add_var" and value == "Dave_Permission")
                    or (key == "topic" and value == "TALK_REFUGEE_BEGGAR_2_PERMISSION")
                ):
                    record(f"{owner}.{path}", "dialogue", parent)
    seen = set()
    while dependencies:
        token = dependencies.pop()
        if token in seen:
            continue
        seen.add(token)
        key, index, label = (
            (token[1], named, "update")
            if isinstance(token, tuple)
            else (token, nested, "nested")
        )
        found = index.get(key, [])
        if not found:
            raise ValueError(f"unresolved {label} mapgen {key}")
        record(f"{label}.{key}", f"{len(found)} variant(s)", found)
    record("mission_definition", f"{len(missions)} ids", sorted(missions))
    return result, counts


def diff(expected, actual):
    for key in sorted(expected.keys() | actual.keys()):
        if key not in actual:
            yield f"removed: {key}"
        elif key not in expected:
            yield f"added: {key}"
        elif expected[key] != actual[key]:
            yield f"changed: {key} ({expected[key].split()[0]} -> {actual[key].split()[0]})"


def self_test(rows, expected):
    """Mutate in memory so a source drift test can never edit the checkout."""
    jobs = {r["id"]: r for r in rows if r["type"] == "mission_definition"}
    panels = jobs["MISSION_FREE_MERCHANTS_EVAC_4"]
    lines = panels["end"]["update_mapgen"]
    merchant = next(
        r for r in rows if r.get("id") == "TALK_FREE_MERCHANTS_MERCHANT_DavePermission3"
    )
    home = next(
        r for r in rows if r.get("nested_mapgen_id") == "cardboard_castle_1_main"
    )
    cases = [
        (home["object"]["furniture"], "-", "f_cardboard_floor"),
        (panels["end"], "update_mapgen", lines[:-1]),
        (panels["end"], "update_mapgen", lines + [lines[-1]]),
        (lines[0]["set"][0], "x", 0),
        (panels, "count", 9),
        (merchant["speaker_effect"]["effect"], "value", "no"),
    ]
    for target, key, altered in cases:
        old = target[key]
        try:
            target[key] = altered
            if not list(diff(expected, inventory(rows)[0])):
                raise ValueError(f"did not catch change to {key}")
        finally:
            target[key] = old


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--data", type=Path, default=DATA)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    source = load(args.data)
    actual, counts = inventory(source)
    expected = dict(
        line.split("\t", 1) for line in BASE.read_text(encoding="utf-8").splitlines()
    )
    errors = list(diff(expected, actual))
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    if args.self_test:
        self_test(source, expected)
        print("Six in-memory change detection tests passed.")
    print(
        f"Mission mapgen verified. Start {counts['start']}, end {counts['end']}, named {counts['named']}."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
