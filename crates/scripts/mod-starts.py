#!/usr/bin/env python3
"""Start a new game with each bundled mod: mod-starts.py CRT [DATA_JSON]

CRT is a release build. Each mod is loaded with the core and with the mods that
it depends on. Hidden (obsolete) mods are left out, as in the lobby. The exit
status is 1 when a game does not start. It takes about 20 s.
"""

import json
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path


def main():
    binary = sys.argv[1]
    root = Path(__file__).resolve().parents[2]
    data = Path(sys.argv[2]) if len(sys.argv) > 2 else root / "data/json"
    mods = {}
    for path in data.parent.glob("mods/*/modinfo.json"):
        rows = json.loads(path.read_text(encoding="utf-8"))
        for row in rows if isinstance(rows, list) else [rows]:
            if row.get("type") == "MOD_INFO" and not row.get("obsolete"):
                mods[row["id"]] = row.get("dependencies", [])

    def order(mod, seen):
        if mod not in seen:
            for needed in mods.get(mod, []):
                order(needed, seen)
            seen.append(mod)
        return seen

    with tempfile.TemporaryDirectory() as folder:

        def start(mod):
            command = [binary, "--data-dir", data, "--campaign", "--freeform"]
            command += ["--mods", ",".join(order(mod, order("bn", [])))]
            command += ["--replay", ".", "--save", Path(folder, f"{mod}.json")]
            done = subprocess.run(command, capture_output=True, text=True, timeout=300)
            lines = done.stderr.strip().splitlines() or ["no message"]
            return mod, lines[-1] if done.returncode else None

        with ThreadPoolExecutor(8) as pool:
            failed = [(mod, why) for mod, why in pool.map(start, sorted(mods)) if why]
    for mod, why in failed:
        print(f"{mod}: {why}")
    print(f"{len(mods) - len(failed)} of {len(mods)} mods start a new game")
    return bool(failed or not mods)


if __name__ == "__main__":
    sys.exit(main())
