## Second review of $id: saves, replay and random order
This package has a high risk. Another agent reviews it completely; you look only at the three things that hurt players most and that one reader easily misses. Change nothing and commit nothing. Read, do not build.
Plan entry: $package
Brief: $brief. Gate: gates::$gate. Change: `git diff $base...$branch` (compare with `git merge-base $trunk $branch` if the branch took over the trunk later)

1. Saves: list every new or changed stored field. For each one follow it by hand through save, restore, import from BN and a second save. Is it left out when empty? Is it checked, and against what? Which values does BN write (open the BN serializer), and does each load? Is a value stored that depends on abilities, equipment or the catalog, and what happens when these changed? Is there a save-and-reload test in the middle of the behaviour?
2. Replay: which code runs in a campaign of an earlier wave? Follow every changed function from a caller without the gate. Also look at new catalog fields, hashes and fingerprints, sort orders, iteration over hash maps, and text that is part of a record.
3. Random order: does an earlier campaign draw exactly the same numbers in the same order? Are the new draws in the order and with the ranges of BN? Is a draw made in a preview, a refused action or a client query?

accept is true only without blocker and major problems.
Result: {"status": "complete", "summary": "the fields and paths that you followed", "commit": "the reviewed commit", "accept": true, "problems": [{"severity": "blocker|major|minor", "where": "file:line", "problem": "", "evidence": "", "source": "own|gpt"}], "gpt": "missing"}
