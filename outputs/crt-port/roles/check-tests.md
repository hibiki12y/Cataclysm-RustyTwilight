## Release check of $release: all tests
Lane: $lane at $base. Packages of the release: $ids. Report only: change and commit nothing.
Run `$x full`. It runs at the same time, each with its own build directory: all Rust tests from a build without incremental data and with the system rustc 1.75, then the doc tests; the extended tests of CI (--release -- --ignored); the client tests with graphics and lua; cargo fmt; clippy with 1.75 and default features and clippy with the stable toolchain and all features. This takes a while. Follow it with `$x more`.
Read the log of every failed step (`$x log STEP`), and run a failed test again alone to see whether it always fails. Read the test and the diff to name the package that causes it.
passed is false only when a check failed or a problem is a blocker or major. Report minor problems too. List every step that did not run under not_run.

Result: {"status": "complete", "summary": "", "commit": "the checked commit", "passed": true, "not_run": [""], "failures": [{"severity": "blocker|major|minor", "what": "", "evidence": "test and output", "package": "likely id or unknown"}]}
