## Settle the brief of $id
The package starts soon. Its brief $brief was written from the BN source by one agent, and GPT checked it: $gpt
Plan entry: $package
Do not build anything and change nothing except the brief.

1. Check each finding in the BN source and in the CRT source of the trunk. Correct the brief where the finding is right, at the place where the rule stands. Where it is wrong, add one line with the proof, so that the builder does not ask again.
2. Read the brief once more as the builder: is every acceptance line covered by a rule, a place in the code and a test with numbers? Do the named CRT functions still exist in $trunk (git show $trunk:PATH)? Correct what other packages changed.
3. If the brief only says that it was deferred, write it now: rules with file and line, random draws in their order, data fields with defaults, places in CRT, new modules and what they need of World, stored state with its checks and the values that BN really writes, screens, tests with calculated numbers, traps.
4. Write the new text beside the brief and rename it over the old one in one step, because a builder may read it at any time. End the file with the heading "GPT findings settled" and one line for each finding.

Result: {"status": "complete", "summary": "", "commit": "", "changed": ["what you corrected"], "open": ["what only the owner can decide, or what stays uncertain"]}
