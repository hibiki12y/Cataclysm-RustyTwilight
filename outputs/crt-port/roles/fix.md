## Repair $id
Plan entry: $package
Brief: $brief. Measured BN values: $measured. Gate: gates::$gate
Findings to settle: $findings
Report of the author before you: $previous

GPT check of the first version: $gpt. If the file exists and no finding above has the source "gpt", the reviewer did not know it: treat its blocker and major findings, and the minor ones that are cheap to repair, like the findings above.

1. Check each finding against the code and BN first. Reproduce a failure before you repair it. Repair those that are right at their cause, and answer those that are wrong with evidence (as a deviation, or in the summary). A finding that asks for something else than BN does is wrong, also when the acceptance or the brief asks for it: name the BN source line. A criterion that BN contradicts counts as met when a test shows the behaviour of BN.
2. Look for the same mistake in the rest of the package.
3. Every repaired finding gets a test that fails without the repair, if none exists. For stored values this is a save-and-reload test; before a value is refused on import, check in the BN source which values BN really writes.
4. Stay in the write set: exclusive_files, new_files and the functions named in "regions". For a failure of a train or of a check of the trunk, change only what the failure needs. A rule that is already released gets a new gate instead of a change.
5. If a train rejected the package because of a conflict or a failure together with other packages, first run `git merge $trunk`, and resolve as the author of this package: keep both sides of registration lines, and compare each conflicted file with both parents afterwards.
6. Commit atomically. Then run `$x ready`, as for a first submission. It runs all tests of both crates, so no selection is needed; add one only for tests that need a feature or `--ignored`.
If a finding cannot be reproduced or solved, say so and return partial.

Result: {"status": "complete|partial|blocked", "summary": "the whole package after the repair, and the answer to each finding", "commit": "HEAD", "acceptance": [{"criterion": "", "met": true, "evidence": ""}], "tests": "selections and results", "unplanned_files": [""], "deviations": [""], "left_out": [""], "brief_findings": [{"finding": "each finding above", "right": true, "why": ""}]}
