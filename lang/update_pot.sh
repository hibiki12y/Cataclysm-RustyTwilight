#!/usr/bin/env bash
# Extract local BN-compatible JSON and Lua data. CRT interface strings live in Rust.
set -euo pipefail
cd "$(dirname "$0")/.."
output=lang/po/cataclysm-bn.pot
tmp=$(mktemp "$output.XXXXXX")
trap 'rm -f -- "$tmp"' EXIT
lang/bn_extract_json_strings.sh "$@" --output "$tmp"
lang/dedup_pot_file.py "$tmp"
msgfmt -c -o /dev/null "$tmp"
lang/unicode_check.py "$tmp"
mv -- "$tmp" "$output"
