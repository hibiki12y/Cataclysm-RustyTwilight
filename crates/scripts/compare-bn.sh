#!/usr/bin/env bash
# Pass Cargo build options such as --all-features after the script name.
set -euo pipefail
cd "$(dirname "$0")/../.."
reference=$(mktemp)
trap 'rm -f -- "$reference"' EXIT
gzip -cd tests/data/bn/crt-reference.json.gz > "$reference"
cargo run --locked --release -p crt-core --example compare_bn "$@" -- "$reference"
