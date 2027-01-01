#!/usr/bin/env bash
# Test the last distinct CRT release in the checked-out history. Run in
# the repository root with a trusted history and a freshly built client:
# upgrade-history.sh [--jobs N] [--previous-client FILE REV] [client] [commit].
# FILE is a trusted local build of REV. --jobs (-j) sets how many
# examples upgrade-smoke.py checks at once. Cargo reads CARGO_BUILD_JOBS.
set -euo pipefail

jobs=()
paths=()
saved=
revision=
while (($#)); do
    case $1 in
    --previous-client)
        if [[ -n $saved ]]; then
            echo "--previous-client may be given only once" >&2
            exit 2
        fi
        if [[ -z ${2-} || -z ${3-} || ${3-} == -* ]]; then
            echo "--previous-client needs a path and revision" >&2
            exit 2
        fi
        saved=$2
        revision=$3
        shift 3
        ;;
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
    echo "Usage: upgrade-history.sh [--jobs N] [--previous-client FILE REV] [client] [commit]" >&2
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
    for later in $(git rev-list --date-order --ancestry-path "$commit..$tip"); do
        manifest=$(git show "$later:Cargo.toml")
        if grep -qxF "version = \"0.$previous.0\"" <<<"$manifest"; then
            commit=$later
            break
        fi
    done

    # Work for the next release has the version of this one until the bump, so
    # no history shows where the release ended. gates.rs names that commit.
    ended=$(git show "$tip:crates/crt-core/src/world/gates.rs" 2>/dev/null |
        sed -nE "s/^\/\/ Release 0\.$previous\.0 ended at ([0-9a-f]{40})\.$/\1/p") || true
    if [[ $ended ]]; then
        git merge-base --is-ancestor "$ended" "$tip" || {
            echo "gates.rs names $ended, which is not in the history" >&2
            exit 1
        }
        commit=$ended
    fi

    # Several commits can share a version. Check the supplied build revision
    # against the release boundary before running the trusted local client.
    files=(data/names data/json data/mods)
    if [[ -n $saved ]]; then
        if [[ $(git rev-parse --verify --end-of-options "$revision^{commit}") != "$commit" ]]; then
            echo "Previous build revision $revision does not match $commit" >&2
            exit 1
        fi
        saved=$(realpath -- "$saved")
        if [[ ! -f $saved || ! -x $saved ]]; then
            echo "Previous client is not executable: $saved" >&2
            exit 1
        fi
        saved_version=$("$saved" --version)
        if [[ $saved_version != "Cataclysm: Rusty Twilight 0.$previous.0" ]]; then
            echo "Wrong previous client, expected 0.$previous.0" >&2
            exit 1
        fi
    else
        files+=(Cargo.toml Cargo.lock crates)
    fi
    echo "Comparing $version with 0.$previous.0 ($commit)"
    tree=$(mktemp -d)
    trap 'rm -rf -- "$tree"' EXIT
    # Always pair the old client with the data that shipped with it.
    git archive "$commit" "${files[@]}" | tar -x -C "$tree"
    if [[ -z $saved ]]; then
        cargo build --release --locked --bin crt --manifest-path "$tree/Cargo.toml" --target-dir "$tree/target"
        saved=$tree/target/release/crt
    else
        echo "Reusing the previous client at $saved"
    fi
    python3 "$scripts/upgrade-smoke.py" "$saved" "$current" --data-dir data/json \
        --previous-data-dir "$tree/data/json" \
        ${jobs[@]+"${jobs[@]}"}
    exit 0
done
echo "No previous CRT release from v0.81.0 onwards was found in the available history." >&2
echo "Fetch the checkout's earlier commits before running the upgrade checks." >&2
exit 1
