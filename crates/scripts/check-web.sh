#!/usr/bin/env bash
# Check each file as an ES module. Automatic detection can accept an invalid module.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../crt/web"
for file in *.js tests/*.test.mjs; do
    node --check --input-type=module <"$file" || {
        status=$?
        printf 'Syntax check failed for %s\n' "$file" >&2
        exit "$status"
    }
done
node --test tests/*.test.mjs
