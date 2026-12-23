## Check the GPT findings for $id
A model of another provider read the change after the Claude review was done. Its findings: $gpt
Plan entry: $package
Brief: $brief. Change: `git diff $base...$branch`. If the package is merged already, read the same code in $trunk.

Try to refute each finding: open the named lines in CRT and in BN and follow the case that is said to go wrong. Read, do not build; only one single test is allowed where reading does not settle a doubt. Change nothing.
A finding is confirmed only with a concrete input or state and the wrong result. Give it the severity that it has for a player: blocker (lost or refused saves, changed replay, crash), major (a rule that is wrong without being declared), minor (the rest). A deliberate difference that the author declared is no finding.

Result: {"status": "complete", "summary": "", "commit": "the commit that you read", "confirmed": [{"severity": "blocker|major|minor", "where": "file:line", "problem": "", "evidence": ""}], "refuted": [{"finding": "", "evidence": "source line that disproves it"}]}
