#!/usr/bin/env bash
# Compile the installed catalogs for offline use. Keep their original domain.
set -euo pipefail
cd "$(dirname "$0")/.."
output=${LOCALE_DIR:-lang/mo}
flags=()
if msgfmt --help | grep -q -- "--no-convert"; then flags+=(--no-convert); fi
if [[ $# == 0 || $1 == all ]]; then
    shopt -s nullglob
    catalogs=(lang/po/*.po)
else
    catalogs=()
    for name in "$@"; do
        [[ "$name" =~ ^[A-Za-z0-9_@.-]+$ && "$name" != .* ]] || { echo 'Invalid locale' >&2; exit 2; }
        catalogs+=("lang/po/$name.po")
    done
fi
for catalog in "${catalogs[@]}"; do
    locale=$(basename "$catalog" .po)
    [[ $locale != placeholder ]] || continue
    dir="$output/$locale/LC_MESSAGES"
    mkdir -p "$dir"
    msgfmt "${flags[@]}" -f -c -o "$dir/cataclysm-bn.mo" "$catalog"
done
