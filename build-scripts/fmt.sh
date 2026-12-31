#!/usr/bin/env bash
# Format exactly the selected files. Never stage unrelated edits.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

usage() {
    echo 'usage: build-scripts/fmt.sh [--all | --stdin path | files...]' >&2
    exit 2
}

case "${1:-}" in
    --all)
        [[ $# == 1 ]] || usage
        cargo fmt --all
        gofmt -w docker/gateway/*.go
        exec dprint fmt
        ;;
    --stdin)
        [[ $# == 2 ]] || usage
        case "$2" in
            *.rs) exec rustfmt --edition 2021 --config skip_children=true --emit stdout ;;
            *.go) exec gofmt ;;
            *) exec dprint fmt --stdin "$(realpath -m -- "$2")" ;;
        esac
        ;;
    -*) usage ;;
esac

# During a merge, skip files that already match one parent.
staged_files() {
    if git rev-parse -q --verify MERGE_HEAD >/dev/null; then
        comm -z -12 \
            <(git diff --cached --name-only --diff-filter=ACMR -z | sort -z) \
            <(git diff --cached --name-only --diff-filter=ACMR -z MERGE_HEAD | sort -z)
    else
        git diff --cached --name-only --diff-filter=ACMR -z
    fi
}

staged=false
if (( $# == 0 )); then
    staged=true
    while IFS= read -r -d '' file; do
        if ! git diff --quiet -- "$file"; then
            printf 'Partially staged file. Format it explicitly and select the changes to stage: %s\n' "$file" >&2
            exit 1
        fi
    done < <(staged_files)
    if ! git rev-parse -q --verify MERGE_HEAD >/dev/null; then
        build-scripts/rename-new-json.sh --cached
    fi
    mapfile -d '' -t files < <(staged_files)
    set -- "${files[@]}"
fi

rust=() go=() other=()
for file in "$@"; do
    [[ -f "$file" && ! -L "$file" ]] || continue
    case "$file" in
        *.rs) rust+=("$file") ;;
        *.go) go+=("$file") ;;
        *.css|*.js|*.json|*.jsonc|*.lua|*.md|*.ts|*.yaml|*.yml) other+=("$file") ;;
    esac
done
if (( ${#rust[@]} )); then rustfmt --edition 2021 --config skip_children=true -- "${rust[@]}"; fi
if (( ${#go[@]} )); then gofmt -w "${go[@]}"; fi
if (( ${#other[@]} )); then dprint fmt --allow-no-files "${other[@]}"; fi
if $staged && (( ${#rust[@]} + ${#go[@]} + ${#other[@]} )); then
    git add -- "${rust[@]}" "${go[@]}" "${other[@]}"
fi
