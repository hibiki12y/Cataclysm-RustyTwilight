## Document $release
Lane: $lane on $branch. You alone edit todo.md, README.md, README.ko.md, crates/README.md and crates/AGENTS.md.
Reports of the merged packages ($ids): $previous
Results of the checks: $findings
- todo.md: add a section for this release in the style of the latest ones. Remove an open item only when all of its packages are merged (`python3 -B $repo/outputs/crt-port/plan.py show ID` lists the items of a package; an item can belong to several). For a partly finished item rewrite its CRT line to say what remains. Put deliberate differences under "의도적으로 다르게 두는 규칙". Keep the **ID** marks of the remaining items and never reuse an ID.
- crates/AGENTS.md: only lessons that the next developer needs, in the style of the file.
- State only what the reports and checks show. Name every check that was not run or failed, the packages that GPT did not check, those that are merged but not release-checked, and the packages that nobody played. Add the minor findings of the checks as open items.
- Commit the change. It needs no build.
text_ko is a short Korean summary for the owner: what a player can do now, what was checked, what is open.

Result: {"status": "complete", "summary": "", "commit": "HEAD", "text_ko": ""}
