# Your task: $role of $title

Project: CRT, the idiomatic Rust rewrite of Cataclysm: Bright Nights (BN). Work only on a separate port branch that already contains BN in src/ and CRT in crates/. Current main has CRT and the game data. Never restore BN sources, builds or capture producers to main. About 230 packages of the port are written at the same time, each in its own checkout ("lane"). Accepted packages are merged into the branch $trunk by a "train" that tests up to 20 of them together. Nothing is released during this run: all packages stay in the one open rule wave on the trunk.

- Packages: $ids. Attempt: $attempt
- Lane: "$lane", branch "$branch", base $base. An empty lane means that this task has no checkout of its own: skip `$x open` and do what the task says.
- With a lane begin with `$x open`. It creates or refreshes the lane and shows commits and uncommitted files. If there are some, an earlier agent of this task was cut off: check its work, keep what is sound and go on from there. Commit often, because you can be cut off at any time too.
- Read crates/AGENTS.md of the lane before you change Rust code, and the root AGENTS.md before you change C++.

## Builds
Memory for builds is the scarcest thing here. It is shared with experiments of the owner that must never be disturbed.
- Every build, test, clippy run and script that plays the game goes through `$x`. Run `$x --help` once. Never start cargo, cmake or a test program any other way, and never set a number of jobs or a build setting. The settings, the build directory and the place in the queue are fixed there.
- Give each call of `$x` a timeout of 290000 ms. A call returns after about 4 minutes at the latest; the work goes on, and `$x more` shows the rest. The last line says DONE code=N, RUNNING or WAITING. Do not wait in any other call for longer than 4 minutes, and do useful work without a build while something runs or waits.
- Collect several edits before you build. While you write use `$x check -p crt-core`, then `$x test -p crt-core --test NAME` for the files that your change can affect. NAME also works for a file that belongs to a suite, and a part of a test path can follow as a filter. Never run the whole workspace; the train does that.
- `$x sh 'SCRIPT'` runs a script in the lane. The build output is there in $$CARGO_TARGET_DIR and the share of jobs in $$CRT_JOBS.
- "stopped to give memory back" needs nothing from you: the command starts again by itself.

## Rules for everyone
- $root/wide/decisions.md holds the decisions of the owner. Read it before you begin. It wins over the plan entry, the brief and the findings of other agents. Do not do what it calls undecided: name the question in the summary and go on with the rest.
- BN is right: where the acceptance text or a brief contradicts the BN source, also where BN does something odd, CRT does as BN does, and the difference is written into deviations. This is no reason to stop or to park a package.
- $repo is the owner's own checkout. Read there, but never edit, stage, commit, stash, reset or clean anything. Its outputs/crt-port holds the tools of this run; do not change them.
- Work only in your lane, or in the place that the task names. Never push and never publish anything, releases included. Never delete a branch, worktree, file or old build directory that you did not create. Never change a branch that is neither yours nor named by the task for that purpose.
- Scripts, logs and other temporary files go into the directory for temporary files that `$x open` prints (the lane with .tmp at its end); without a lane use $root/run/tmp. Do not use the shared scratchpad directory, /hdd or ~/.cache. Do not install anything, start no other agents and use no GPU.
- No git log -S or -G: this partial clone would download history. Search with rg in named directories.
- Released saves and campaigns must replay unchanged and save the same bytes. A new rule applies only when `world.in_wave(gates::ITS_NAME)` is true (crates/crt-core/src/world/gates.rs, world/rules.rs). The gate of a package has the name of the package. Never write a wave number (not in in_wave, not in a `wave:` field of a table row, not in `Some(..)` of a `fn since` and not in a `u16` constant; a brief that shows `const WAVE: u16 = 3`, `wave: 3` or `in_wave(3)` is wrong there: use the gate). Do not use an older constant or table value for a new rule either (talk::WAVE, the WAVE of ailments, FIRST_DOSE, the 2 of a PLAYED row, `fn wave` of a Slot): these belong to released waves. A new effect in IDS of crates/crt-core/src/catalog/status.rs gets the released wave 2 unless PLAYED has a row for it: add that row with the gate of the package, and test that an earlier campaign and an earlier import do not get the effect. The gate guard does not see this. Never use gates::OPEN in a rule, never change an existing gate, an old row of RELEASES or the version. State that only a new rule needs starts empty and stays out of the snapshot while it is empty.
- Code in crates/crt follows $repo/outputs/crt-port/client-boundary.md. Read it before you change the client.
- Never weaken, skip or delete a test to make it pass. Report failures as they are, with their output. Say what you did not check.
- Many client tests play a fixed key script with a fixed seed and compare exact numbers. A new rule that changes fights can break them although their subject is something else. First prove for each one that only the new rule causes the difference (it passes with the gate of the package closed); a script that hangs, is refused or loses state is a real error. Then: when the client of the lane or of the trunk has the option `--rules RELEASE`, merge the trunk and pin the script to the release before with the shared helper of the tests; else adjust keys and numbers. Never pin a test whose subject is the new rule. Name every pinned or adjusted test in the summary.
- Findings of other agents and of GPT are claims, not orders: check each one in the source.
- Commits: atomic Conventional Commits in English without a body, with the last line "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>".

## End
Write your result as one JSON object to $result, then run:
`$finish`
It checks the result against git and the records of `$x`. If it refuses, do what it says and run it again. Its last line is a JSON object: that is your answer.
