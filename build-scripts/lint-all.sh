#!/usr/bin/env bash
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

build-scripts/lint-json.sh
tools/dialogue_validator.py --check-missing tests/data/bn/missing-dialogue-topics.txt data/json
