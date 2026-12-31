#!/usr/bin/env python3
"""Count the names of the game data that stay English on a Korean screen.

The Korean of Bright Nights is not in this repository. Give the path of its MO file, which every
release of Bright Nights (not of CRT) has as lang/mo/ko/LC_MESSAGES/cataclysm-bn.mo. A test asks the
same lookups as the screens, once with that file and once with the built-in tables. This script
prints what the tables lack and ends with 1 if that is not nothing. `--write` adds the official
translations to catalog_ko.tsv, and those of conversations, dreams and written texts to dialogue_ko.tsv.
"""

import argparse
import os
import subprocess
import sys
import tempfile
from pathlib import Path

CRATES = Path(__file__).resolve().parents[1]
TABLES = CRATES / "crt/src/view/names"
# The table of a group. Whole sentences stand apart from the names.
TEXTS = {"dialogue", "dream", "snippet"}
TEST = "view::names::gaps::no_name_with_a_korean_translation_stays_english"


def gaps(mo):
    """The rows that the test found: group, context, English and Korean."""
    with tempfile.TemporaryDirectory() as folder:
        found = Path(folder) / "gaps.tsv"
        env = {**os.environ, "CRT_KO_MO": str(mo), "CRT_KO_GAPS": str(found)}
        command = ["cargo", "test", "--profile", "fast-test", "--locked"]
        command += ["-p", "cataclysm-rusty-twilight", "--bin", "crt", "--", "--exact", TEST]
        done = subprocess.run([*command, "--nocapture"], cwd=CRATES, env=env, stdout=subprocess.PIPE, text=True)
        if not found.exists():
            sys.exit(done.stdout + "The test did not write its result.")
        for line in done.stdout.splitlines():
            if line.startswith(("group: ", "no translation of ")) or line.endswith("]") and ": [" in line:
                print(line)
        return [line.split("\t") for line in found.read_text(encoding="utf-8").split("\n") if line]


def merged(table, rows):
    """The table with new rows in its order, and the rows that need a decision.

    A row keeps an older translation. Two meanings of one text need a group for each context, so
    they are left to a person."""
    lines = [line for line in table.split("\n") if line]
    notes = [line for line in lines if line.startswith("#")]
    known = {tuple(line.split("\t")[:2]): line for line in lines if not line.startswith("#")}
    meanings = {}
    for group, _, english, korean in rows:
        meanings.setdefault((group, english), set()).add(korean)
    unclear = []
    for key, korean in sorted(meanings.items()):
        if len(korean) > 1 or key in known:
            unclear.append((*key, *sorted(korean)))
        else:
            known[key] = "\t".join((*key, *korean))
    return "\n".join(notes + sorted(known.values())) + "\n", unclear


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("mo", type=Path, help="cataclysm-bn.mo of the Korean translation")
    parser.add_argument("--write", action="store_true", help="add the missing rows to the table")
    options = parser.parse_args()
    rows = gaps(options.mo.resolve(strict=True))
    for row in rows:
        print("\t".join(row)[:160])
    print(f"{len(rows)} names stay English although Bright Nights translates them.")
    if options.write and rows:
        for name, texts in [("catalog_ko.tsv", False), ("dialogue_ko.tsv", True)]:
            path = TABLES / name
            table, unclear = merged(path.read_text(encoding="utf-8"), [r for r in rows if (r[0] in TEXTS) == texts])
            path.write_text(table, encoding="utf-8")
            for row in unclear:
                print("Decide yourself: " + " | ".join(row))
    return bool(rows) and not options.write


if __name__ == "__main__":
    sys.exit(main())
