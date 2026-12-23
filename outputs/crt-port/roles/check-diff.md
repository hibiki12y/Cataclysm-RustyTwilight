## Release check of $release: read the whole change
Do not build or edit. Your part: $title. Other agents read the other parts. Packages of the release: $ids
Read the diff `git diff $base...$branch` of your part as one change, and follow the calls that leave your part.
Look for interactions between packages that no single review could see: the order of effects within a turn, two owners of one state, double damage or double time cost, mechanisms built twice, rules outside their wave gate, a gate that belongs to another package, fields that the restore check does not cover, two packages that store the same thing, random draws that moved for earlier campaigns, screens and keys that two packages claim, and lines that a merge dropped or doubled (attributes in snapshot.rs above all).
A finding needs a concrete input or state and the wrong result. passed is false only when a problem is a blocker or major. Report minor problems too.

Result: {"status": "complete", "summary": "what you read and followed", "commit": "the commit that you read", "passed": true, "not_run": ["files of your part that you did not read"], "failures": [{"severity": "blocker|major|minor", "what": "", "evidence": "file:line and the case", "package": "likely id or unknown"}]}
