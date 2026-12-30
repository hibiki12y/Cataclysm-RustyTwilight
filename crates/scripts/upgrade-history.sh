#!/usr/bin/env bash
# Build the last distinct CRT release in the checked-out history. Run in
# the repository root with a trusted history and a freshly built client:
# upgrade-history.sh [--jobs N] [client] [commit]. --jobs (-j) sets how many
# examples upgrade-smoke.py checks at once. Cargo reads CARGO_BUILD_JOBS.
set -euo pipefail

jobs=()
paths=()
while (($#)); do
    case $1 in
    -j | --jobs)
        jobs=(--jobs "${2-}")
        shift "$(($# > 1 ? 2 : 1))"
        ;;
    --jobs=*)
        jobs=(--jobs "${1#*=}")
        shift
        ;;
    -*)
        echo "Unknown option $1" >&2
        exit 2
        ;;
    *)
        paths+=("$1")
        shift
        ;;
    esac
done
# Refuse a wrong number here, not after the build of the previous release.
if ((${#jobs[@]})) && [[ ! ${jobs[1]} =~ ^[1-9][0-9]*$ ]]; then
    echo "--jobs must be a number of at least 1" >&2
    exit 2
fi
if ((${#paths[@]} > 2)); then
    echo "Usage: upgrade-history.sh [--jobs N] [client] [commit]" >&2
    exit 2
fi

current=$(realpath "${paths[0]:-target/release/crt}")
tip=$(git rev-parse --verify "${paths[1]:-HEAD}^{commit}")
scripts=$(dirname "$(realpath "$0")")
version=$("$current" --version)
[[ $version =~ ^Cataclysm:\ Rusty\ Twilight\ 0\.([0-9]+)\.0$ ]] || {
    echo "Unexpected CRT client version $version" >&2
    exit 1
}
minor=${BASH_REMATCH[1]}

# The rules that wait for the next release in a commit, sorted by name.
open_rules() {
    { git show "$1:crates/crt-core/src/world/gates.rs" 2>/dev/null || true; } |
        sed -nE 's/^pub const (\w+): u16 = OPEN;.*/\1/p' | sort
}

# The most recent commit may only change tests or data. On a pull
# request use the contributor's history, even for a synthetic merge.
commits=$(git log --format=%H --first-parent --diff-filter=AM "$tip" -- Cargo.toml)
# A release includes the fixes committed after its version bump. Build the
# last commit before the bump to the current version, not the bump itself.
bump=
for commit in $commits; do
    manifest=$(git show "$commit:Cargo.toml")
    previous=$(sed -nE 's/^version = "0\.([0-9]+)\.0"$/\1/p' <<<"$manifest")
    [[ $previous =~ ^[0-9]+$ ]] || continue
    if ((previous < 81)); then break; fi
    if ((previous >= minor)); then
        bump=$commit
        continue
    fi
    # Without a bump in the history, the tip itself is the previous release.
    commit=$(git rev-parse --verify "${bump:-$tip}${bump:+^1}^{commit}")
    previous=$(git show "$commit:Cargo.toml" | sed -nE 's/^version = "0\.([0-9]+)\.0"$/\1/p')
    [[ $previous =~ ^[0-9]+$ ]] && ((previous >= 81 && previous < minor)) || {
        echo "Unexpected CRT version before the bump to 0.$minor.0" >&2
        exit 1
    }
    # The release can go on after this history left it for the next version
    # and be merged back later. Build its newest commit that the tip contains.
    # Work for the next release is no part of it, although it has the version
    # of the release until the bump: skip a commit with a rule still to open.
    released=
    for later in $(git rev-list --date-order --ancestry-path "$commit..$tip") \
        $(git rev-list --date-order "$commit"); do
        manifest=$(git show "$later:Cargo.toml")
        grep -qxF "version = \"0.$previous.0\"" <<<"$manifest" || continue
        if [[ -z $(comm -12 <(open_rules "$later") <(open_rules "$tip")) ]]; then
            released=$later
            break
        fi
    done
    [[ $released ]] || {
        echo "Every commit of 0.$previous.0 has a rule of the next release" >&2
        exit 1
    }
    commit=$released

    echo "Comparing $version with 0.$previous.0 ($commit)"
    tree=$(mktemp -d)
    trap 'rm -rf -- "$tree"' EXIT
    # The city name table is embedded at compile time. Runtime data
    # comes from the current checkout for both clients.
    git archive "$commit" Cargo.toml Cargo.lock crates data/names/en.json | tar -x -C "$tree"
    cargo build --release --locked --bin crt --manifest-path "$tree/Cargo.toml" --target-dir "$tree/target"
    python3 "$scripts/upgrade-smoke.py" "$tree/target/release/crt" "$current" --data-dir data/json \
        ${jobs[@]+"${jobs[@]}"}
    exit 0
done
echo "No previous CRT release from v0.81.0 onwards was found in the available history." >&2
echo "Fetch the checkout's earlier commits before running the upgrade checks." >&2
exit 1
