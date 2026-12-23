## Merge and test $ids
You are the only one who changes the trunk. The lane is $lane on the branch $branch, which starts at $trunk. Packages: $ids
To do before the packages: $findings
$previous

0. After `$x open` compare `git log --first-parent --oneline $trunk..HEAD` with the list: an agent before you may have merged a part. Merges of packages that are not in your list do not belong here; then `git reset --hard $trunk` and begin again.
1. If "first cut this release" stands above, run `$x cut` before the first merge. It is safe to repeat.
2. Merge each branch named under "first merge these" at the commit given there, with git merge --no-ff. They are the end of wave 2 and the repairs of releases. If one cannot be merged soundly, name the branch under rejected like a package.
3. Merge each package in the order of the list, at the commit given for it under "merge these commits": `git -c rerere.enabled=true merge --no-ff COMMIT`. That is the reviewed commit; never merge the branch crt-port/p/ID, which may hold later commits that nobody has read. The message of the merge is "merge: ID into the port trunk", with the usual last line. After a merge without a conflict go on at once.
4. A conflict in registration lines: keep both sides, one entry per line, together with the attributes (#[serde], #[cfg]) that belong to each entry. After each conflict compare the file with both parents: git may have dropped or doubled a line beside the conflict. Then run `$x check`. A real conflict of behaviour that a small adjustment does not solve: `git merge --abort`, put the package into rejected with the reason and go on with the next one.
5. After the last merge run `$x verify` once. It runs fmt, the gate guard, all tests, the client tests with graphics and lua, clippy with all features and clippy 1.75. Do not run these between the merges.
6. Red: assign each failure to a package by reading the test and the diffs. A small mistake between two packages: repair it with a small commit, with a test when a rule was wrong. Otherwise leave the guilty package out: `git reset --hard` to the commit before its merge, merge the packages after it again (rerere remembers your solutions), and put it into rejected with the test, its output and what you think is wrong. Never use git revert on a merge: the branch could not be merged again later. First repeat the failed tests alone with `$x test ...`, then `$x verify` again.
7. A test that fails only sometimes is a finding too: run it several times alone, name it in the summary, and do not hide it by repeating verify.
Finish only with a green verify for HEAD. If no package survives, finish with merged empty and all of them rejected.

Result: {"status": "complete|partial|blocked", "summary": "", "commit": "HEAD with the green verify", "merged": ["id"], "rejected": [{"id": "", "reason": "test or conflict, output, your judgement"}], "conflicts": ["files that you resolved by hand"]}
