## Play $ids
Lane: $lane at $base. Report only: change and commit nothing. Other agents play the other packages.
Plan entries: $package
Reports of the authors: $previous
1. Build the client with `$x client`. It is $$CARGO_TARGET_DIR/debug/crt inside `$x sh`. Copy it to $lane.tmp, so that a later build does not change it under you. Give it --data-dir data/json of the lane.
2. Use every new screen, command and message of these packages in the real terminal client, in Korean and English at 56×21 and 80×24, save in the middle and resume in a new process. Run the four combinations of language and size at the same time, each with its own save directory. Drive the client with a script in a pseudo terminal (crates/scripts/terminal-smoke.py shows how) that you run with `$x sh`, and look at the screens yourself: cut or overlapping text, missing key hints, wrong Korean, text in the wrong language, a message that does not say what happened, a list that cannot be left.
3. Try what a player would do wrong: a missing tool, a full inventory, a refused choice, leaving in the middle, a repeated key.
passed is false only for a blocker or major problem. Report minor problems too. List every screen, command or combination that you did not see under not_run.

Result: {"status": "complete", "summary": "what you played", "commit": "the played commit", "passed": true, "not_run": [""], "failures": [{"severity": "blocker|major|minor", "what": "", "evidence": "keys, screen text, language and size", "package": "id"}]}
