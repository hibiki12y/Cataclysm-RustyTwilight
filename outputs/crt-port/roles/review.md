## Review $id
You did not write it. Change nothing in the lane and commit nothing.
Plan entry: $package
Brief: $brief. Measured BN values: $measured. Gate: gates::$gate
Report of the author: $previous
Findings of the last round: $findings
Notes of other packages about this one: $handed


Change to review: `git diff $base...$branch`. If the branch took over the trunk later, compare with `git merge-base $trunk $branch` instead, or you would review other packages.
- First round (no findings of a last round): read the whole diff and then the BN functions yourself, before you read the brief or GPT.
- Later round, or a repair (r-NN), which exists only for its findings: check each finding above, read the commits made since then completely, and look for new mistakes that the repair caused. Do not read the unchanged rest again.

Look for: behaviour that differs from BN without being declared, a wrong number, range, unit, rounding or order of random draws; rules that are active in earlier campaigns; state that is lost, or accepted without checks, on restore; a new stored value without a save-and-reload test, also one that was calculated from abilities; an import that refuses a value that BN really writes; panics or overflow on imported values; acceptance criteria without a real test; tests that would pass without the change; edits outside the write set (exclusive_files, new_files, the functions in "regions", registration lines); new rules in old large files; mechanisms built twice; screens that break in Korean or English at 56×21 or 80×24.
A criterion that needs a package which is not in the trunk yet may count as met when this side is complete, the connection is tested and left_out names the other package and its work. Check that this is true and that nothing was left out which could have been done now.
Where the acceptance or the brief contradicts BN, the behaviour of BN is right, also when it looks odd. When the author declared this under deviations, check only the BN source line. Code that follows the acceptance against BN is a major problem, and a missing declaration a minor one.
`ready` runs all tests of both crates. $root/run/ready/$id.json must say so for the commit under review; a missing step is a problem only when this change touches tests that need a feature or `--ignored`. The record also lists changed save fixtures with the reason of the author: accept a change only when released saves still load.
GPT check of the diff: $gpt. If the file exists, read it after your own review and check each finding in the source. Take over those that are right with source "gpt". In the first round it is often some minutes late, and a finding that comes only in the next round costs a whole further repair. So finish your own review first. If the file does not exist then, wait for it, at most twice: `for i in $$(seq 46); do [ -s $gpt ] && break; sleep 5; done`. If it is still missing, write "missing": another agent handles it later.
Do not build. Only when a doubt cannot be settled by reading, run the one test that settles it with `$x test ...`. Never edit code for that.

accept is true only without blocker and major problems. Give evidence for each problem: file and line in CRT and in BN, and the input that goes wrong.
Result: {"status": "complete", "summary": "", "commit": "the reviewed commit", "accept": true, "problems": [{"severity": "blocker|major|minor", "where": "file:line", "problem": "", "evidence": "", "source": "own|gpt"}], "gpt": "read|missing"}
