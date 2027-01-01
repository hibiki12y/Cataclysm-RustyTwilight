set shell := ["bash", "-eu", "-o", "pipefail", "-c"]
set positional-arguments

default:
    @just --list

# Build the CRT client. Pass Cargo flags such as --release or --features graphics.
build *args:
    cargo build --locked --bin crt "$@"

# Pass game arguments directly, e.g. just run --campaign --lang ko.
run *args:
    cargo run --locked --release --bin crt -- "$@"

# Open the web character creator on loopback. Pass --campaign for a fixed start.
web *args:
    cargo run --locked --release --bin crt -- --web "$@"

# Start the SDL2 tile window.
tiles *args:
    cargo run --locked --release --features graphics --bin crt -- --graphics "$@"

# Test the whole workspace or pass a test filter.
test *args:
    cargo test --locked --workspace "$@"

# Run the extended map, replay and save checks.
test-extended:
    cargo test --locked --release --workspace -- --ignored

# Format staged files, explicit paths, or the entire project with --all.
fmt *args:
    build-scripts/fmt.sh "$@"

fmt-check:
    cargo fmt --all -- --check
    dprint check

lint: lint-json lint-dialogue
    cargo clippy --locked --workspace --all-targets -- -D warnings

lint-json:
    build-scripts/lint-json.sh

lint-dialogue:
    tools/dialogue_validator.py --check-missing tests/data/bn/missing-dialogue-topics.txt data/json

check-web:
    bash crates/scripts/check-web.sh

# Test all three images locally. Pass --export-clients NEW_DIRECTORY to keep the binaries.
check-images *args:
    bash crates/scripts/check-images.sh "$@"

check: fmt-check lint check-web test

# Serve the inherited data and mod reference locally.
docs:
    mdbook serve docs --hostname 127.0.0.1

hooks-setup:
    prek install

# Render an asciinema recording for a review.
[no-cd]
term-capture *args:
    uv run {{ quote(justfile_directory() / "scripts/term_capture.py") }} "$@"

# Compare CRT with the saved output of the BN test suite.
crt-compare:
    bash crates/scripts/compare-bn.sh --features bn-sqlite

# Import real BN saves using an external runner. Pass --bn-tests /path/to/cata_test-tiles.
crt-check-saves *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --locked --release --bin crt --features bn-sqlite,lua
    python3 crates/scripts/native-save-smoke.py --crt "${CARGO_TARGET_DIR:-target}/release/crt" "$@"

# Upgrade saves created by the preceding CRT release in the current Git history.
crt-upgrade *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --locked --release --bin crt
    bash crates/scripts/upgrade-history.sh "${CARGO_TARGET_DIR:-target}/release/crt" "$@"
