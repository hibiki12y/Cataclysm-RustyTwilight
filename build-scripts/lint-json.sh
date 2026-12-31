#!/usr/bin/env bash
# Only check repository inputs. Skip build products, local configuration and private saves.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
git ls-files --cached --others --exclude-standard -z -- '*.json' |
python3 -c '
import json
import os
import sys

failed = False
for raw_path in sys.stdin.buffer.read().split(b"\0"):
    if not raw_path:
        continue
    path = os.fsdecode(raw_path)
    if not os.path.isfile(path) or os.path.islink(path):
        continue
    try:
        with open(path, encoding="utf-8") as file:
            json.load(file)
    except Exception as error:
        print(f"FAILED: {path}: {error}", file=sys.stderr)
        failed = True
sys.exit(1 if failed else 0)
'
