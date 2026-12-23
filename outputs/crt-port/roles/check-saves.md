## Release check of $release: saves, imports and upgrades
Lane: $lane at $base. Packages of the release: $ids. Report only: change and commit nothing in the lane.
1. Build the release client once: `$x client --release` (features lua and bn-sqlite). It is $$CARGO_TARGET_DIR/release/crt inside `$x sh`.
2. The BN test program must hold the captures of this release. Use the checkout $root/integration-b: when it is clean, `git switch --detach` it to the commit of this release, then `$x bn --in integration-b build`. If it is not clean, somebody uses it: report that instead of cleaning it.
3. Native saves: `$x sh 'python3 crates/scripts/native-save-smoke.py --bn-tests $root/integration-b/out/build/linux-full/tests/cata_test-tiles --crt $$CARGO_TARGET_DIR/release/crt --jobs $$CRT_JOBS'`. Compare the number of scenarios with the captures in tests/rusty_twilight: a capture that no scenario uses is a failure.
4. Imports: `$x sh 'python3 crates/scripts/import-smoke.py $$CARGO_TARGET_DIR/release/crt data/json --jobs $$CRT_JOBS'`.
5. Upgrades: crates/scripts/upgrade-history.sh builds the release before this one and continues its saves with the new client. It must compare with the commit that was really released, with its repairs: that is the end of the previous release branch (for the first release of this run the end of crt-port/wave-02). Run `$x sh 'bash crates/scripts/upgrade-history.sh --jobs $$CRT_JOBS $$CARGO_TARGET_DIR/release/crt COMMIT'` with that COMMIT, and check in the first line of its output that it took this one.
Read each script's --help or header first. A script that stops early has not passed. Name the package that causes a failure.
passed is false only when a check failed or a problem is a blocker or major. Report minor problems too. List every step that you could not run under not_run.

Result: {"status": "complete", "summary": "numbers of scenarios, imports and upgrades", "commit": "the checked commit", "passed": true, "not_run": [""], "failures": [{"severity": "blocker|major|minor", "what": "", "evidence": "", "package": "likely id or unknown"}]}
