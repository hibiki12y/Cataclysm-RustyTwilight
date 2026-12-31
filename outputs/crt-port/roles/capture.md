## Measure BN for $ids
These packages need values of the real game before their rules are written. Plan entries: $package
Briefs: $root/briefs/ID.md. What to measure: $findings
This task has no lane of its own (do not run open). Work in the checkout with the BN build, $root/integration, which only one agent uses at a time; $root/BUILD-NATIVE.md describes the build.

0. Confirm the integration branch already has src/ and tests/rusty_twilight/. If it lacks the BN producer, report blocked. Keep C++ captures on the separate BN branch. In $root/integration, if `git status` shows changes to tracked files that are not captures of a cut-off agent of this task, stop and return blocked. Otherwise `git switch crt-port/captures`; if that branch does not exist, create it there with `git switch -c crt-port/captures $trunk`.
1. For each package read the plan entry (capture_note), the brief and the BN sources that it names, and an existing capture such as tests/rusty_twilight/detonation_test.cpp with native_saves.h.
2. Write exactly one new file for each package in tests/rusty_twilight/, named after the package. It sets up the situation, runs the real BN code, asserts what BN does and saves the world before and after so that CRT can import it. Measure results that do not depend on the order of random draws, or pin the seed. In mapgen captures call use_real_mapgen(). Give each test a short /// comment. The Catch tag is [crt_native_CASE].
3. Write all files first, then build once: `$x bn build`. Then run all cases: `$x bn capture NAME CASE CASE ...`, with a NAME of your own such as the first package id; results are in $root/captures/NAME. `$root/read-capture.py` prints a saved stage.
4. Repair captures that do not compile or whose setup is wrong. When BN behaves differently from what a capture assumed, BN is right: correct the capture.
5. Format the new files as the root AGENTS.md asks for tests/ (clang-format). Commit the capture of each package as its own test commit on crt-port/captures, because the builder of the package takes over exactly that commit.
Report the measured values precisely, with units: the Rust work is written against them. A capture that does not work is reported with passed false and the reason.

Result: {"status": "complete|partial|blocked", "summary": "", "commit": "HEAD", "captures": [{"package": "id", "passed": true, "path": "directory of the saves", "commit": "commit with the test", "measured": "case, input and the measured BN values"}]}
