export const meta = {
  name: 'crt-port-wave',
  description: 'Implement one wave of the parallel CRT port in separate worktrees, review it, merge it on an integration branch and verify it',
  whenToUse: 'Only for a requested wave in a separate branch that still contains the BN engine and its tests. Pass the output of outputs/crt-port/plan.py args as args.',
  phases: [
    { title: 'Prepare', detail: 'check the base, create the integration branch and lanes, open the wave gate' },
    { title: 'Capture', detail: 'write and run BN captures before any rule is ported' },
    { title: 'Implement', detail: 'one package per lane: implement, review, fix' },
    { title: 'Integrate', detail: 'merge all accepted packages, then test them once' },
    { title: 'Verify', detail: 'tests, native saves, upgrades, client screens and a cross-package review' },
    { title: 'Document', detail: 'todo.md, README files and the release text' },
  ],
}
const a = args
if (!a || a.mode !== 'check' && !(a.packages || []).length) throw new Error('pass the JSON printed by outputs/crt-port/plan.py args')
// mode 'build' ends after the merge and mode 'check' does the rest, so that the next wave can start from the merged branch
// (args.start) in another integration checkout (args.integration) while this one is being verified and repaired.
// 'check' needs base, merged (package ids) and result, the file with the result of the 'build' run. Without a mode, do both.
const nn = String(a.wave).padStart(2, '0')
const TOOL = `python3 ${a.repo}/outputs/crt-port/plan.py`
const INT = `${a.root}/${a.integration || 'integration'}`
const BRANCH = a.target || `crt-port/wave-${nn}`
// Numbers of the lane checkouts: lane_ids leaves out those that other work still uses.
const LANES = a.lane_ids || Array.from({ length: a.lanes || 1 }, (_, i) => i)
// Everyday builds use the stable toolchain: it needs half the CPU time of 1.75. Incremental builds halve the time of a
// rebuild again. The last check of a wave builds without them and with 1.75, the oldest version that CRT supports.
const target = (dir, incremental = 1) => `${incremental ? `PATH=${a.root}/tools/stable/bin:$PATH ` : ''}CARGO_TARGET_DIR=${dir}-${incremental ? 'target' : 'verify'} CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_INCREMENTAL=${incremental} RUSTFLAGS="-C link-arg=-fuse-ld=mold -D warnings"`
const TESTS = `python3 ${a.repo}/outputs/crt-port/run-tests.py`
const JOBS = `python3 ${a.repo}/outputs/crt-port/jobs.py`

const COMMON = `You work on CRT, the idiomatic Rust rewrite of Cataclysm: Bright Nights (BN; C++ in src/, data in data/json; Rust in crates/). This is wave ${nn} of a parallel port. Several agents work at the same time, each in its own checkout.
Read crates/AGENTS.md of your checkout before you change Rust code, and docs/ or the root AGENTS.md rules for C++.
Rules for everyone:
- ${a.repo} is the user's own checkout. Never edit, stage, commit, stash, reset or clean anything there. You may run ${TOOL} show ID (package details) and read files.
- Work only below ${a.root}, in the checkout named in your task. Never push, never touch the branch ${a.branch}, never delete a branch or worktree you did not create.
- Keep worktrees, build output and temporary files on this disk, below ${a.root}. Do not use /hdd or ~/.cache (it links to /hdd). Never use a build directory of another lane. Stop and report when less than 40 GiB is free.
- Keep every script, log, settings file and other temporary file in <checkout>-tmp. Never use the shared scratchpad directory: agents have overwritten each other's files of the same name there.
- No git log -S or -G: this partial clone would download history.
- Prefix every cargo command with the environment given in your task. Use ${TESTS} [cargo test selection] instead of plain cargo test: it runs every selected test in parallel processes. Its --help shows how to select one file (-p crt-core --test NAME, also when the file belongs to a suite) and how to filter by a part of the test path. While you work, build and run only the tests that your change can affect; one executable rebuilds in less than a minute, the whole workspace needs many times the CPU time and slows every other lane down.
- A new file crates/crt-core/tests/NAME.rs needs one line in the suite in crates/crt-core/tests/suites/ whose theme fits (crates/AGENTS.md).
- Never build in a fresh copy of the checkout: a cold build is the most expensive thing you can do. Use the checkout and target directory of your task, which are warm. Put temporary tests there and remove them again. To compare with the code before a change, use git stash or git switch --detach in the same checkout.
- Start slow commands in the background and do other work (reading, writing the next test) until they end. Wait with one command that also ends when the job fails.
- cargo fmt and clippy live in ${a.root}/tools, not in the system: ${a.root}/tools/root/usr/bin (1.75, matches the installed rustc) and ${a.root}/tools/stable/bin (the stable toolchain that CI uses). Put one of them first in PATH for these commands only. Use CARGO_TARGET_DIR=<checkout>-clippy for clippy. The everyday builds use a newer compiler, so clippy 1.75 is what finds code that 1.75 cannot build. Final checks of a package are cargo fmt --all -- --check and cargo clippy --workspace --all-targets --locked -- -D warnings with 1.75. Do not install anything.
- Never change RUSTFLAGS or CARGO_INCREMENTAL between commands with the same target directory: that rebuilds everything.
- All lanes share this computer through one pool of jobs. ${TESTS} takes its share by itself: pass no -j. Start every other build, clippy run, cmake build and smoke script with ${JOBS} in front (env VAR=... ${JOBS} cargo clippy ...). It sets CARGO_BUILD_JOBS, CMAKE_BUILD_PARALLEL_LEVEL and CRT_JOBS to the share; give scripts with a --jobs option the value of CRT_JOBS (${JOBS} sh -c 'script --jobs $CRT_JOBS'). Never set a number of jobs yourself. It may wait up to 3 minutes for a share, so run a build of the whole workspace in the background and wait for it to end.
- Run independent slow steps (tests, clippy, a second build with other features) at the same time, each with its own target directory. Collect several edits before you build, and use cargo check -p for quick feedback.
- Code in crates/crt follows ${a.repo}/outputs/crt-port/client-boundary.md: a web front end will use the same boundary later. Read it before you change the client.
- Never weaken, skip or delete a test to make it pass. Report failures as they are, with the output.
- Commit messages: Conventional Commits in English without a body, ending with the line "Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>".
- A campaign or save from an earlier release must replay unchanged. New rules apply only from this wave's gate (see world/rules.rs once wave 0 is merged).
`
// Late rounds find real defects in large packages, and a package left out delays the next wave.
const ROUNDS = 5
const PREP = { type: 'object', required: ['ok', 'reason', 'base'], properties: { ok: { type: 'boolean' }, reason: { type: 'string' }, base: { type: 'string', description: 'commit from which lanes start' } } }
const CAP = { type: 'object', required: ['written', 'file', 'case', 'expected'], properties: { written: { type: 'boolean' }, file: { type: 'string' }, case: { type: 'string', description: 'Catch tag' }, expected: { type: 'string', description: 'what the capture measures' } } }
const CAPRUN = { type: 'object', required: ['base', 'captures', 'problems'], properties: { base: { type: 'string' }, problems: { type: 'array', items: { type: 'string' } }, captures: { type: 'array', items: { type: 'object', required: ['package', 'passed', 'path', 'measured'], properties: { package: { type: 'string' }, passed: { type: 'boolean' }, path: { type: 'string' }, measured: { type: 'string', description: 'the measured BN values' } } } } } }
const DONE = { type: 'object', required: ['status', 'branch', 'commit', 'summary', 'acceptance', 'tests', 'unplanned_files', 'deviations', 'left_out'], properties: {
  status: { type: 'string', enum: ['complete', 'partial', 'blocked'] }, branch: { type: 'string' }, commit: { type: 'string' }, summary: { type: 'string' },
  acceptance: { type: 'array', items: { type: 'object', required: ['criterion', 'met', 'evidence'], properties: { criterion: { type: 'string' }, met: { type: 'boolean' }, evidence: { type: 'string', description: 'test name or command with its result' } } } },
  tests: { type: 'string', description: 'commands and results' }, unplanned_files: { type: 'array', items: { type: 'string' } },
  deviations: { type: 'array', items: { type: 'string' }, description: 'deliberate differences from BN' }, left_out: { type: 'array', items: { type: 'string' } } } }
const REVIEW = { type: 'object', required: ['accept', 'problems'], properties: { accept: { type: 'boolean' }, problems: { type: 'array', items: { type: 'object', required: ['severity', 'where', 'problem', 'evidence'], properties: { severity: { type: 'string', enum: ['blocker', 'major', 'minor'] }, where: { type: 'string' }, problem: { type: 'string' }, evidence: { type: 'string' } } } } } }
const MERGES = { type: 'object', required: ['merged', 'rejected', 'tests'], properties: { tests: { type: 'string', description: 'commands and results on the final commit' },
  merged: { type: 'array', items: { type: 'object', required: ['id', 'commit', 'conflicts'], properties: { id: { type: 'string' }, commit: { type: 'string' }, conflicts: { type: 'array', items: { type: 'string' } } } } },
  rejected: { type: 'array', items: { type: 'object', required: ['id', 'reason'], properties: { id: { type: 'string' }, reason: { type: 'string' } } } } } }
const CHECK = { type: 'object', required: ['passed', 'not_run', 'failures'], properties: { passed: { type: 'boolean' }, not_run: { type: 'array', items: { type: 'string' } }, failures: { type: 'array', items: { type: 'object', required: ['what', 'evidence', 'package', 'severity'], properties: { severity: { type: 'string', enum: ['blocker', 'major', 'minor'] }, what: { type: 'string' }, evidence: { type: 'string' }, package: { type: 'string', description: 'likely package id or "unknown"' } } } } } }

let base, merged = [], rejected = [], built = []
if (a.mode === 'check') {
  base = a.base
  merged = a.merged.map(id => ({ id }))
} else {
phase('Prepare')
const prep = await agent(`${COMMON}
Prepare the wave. Change nothing if a check fails. Return ok=false with the reason.
0. Check the starting revision for src/catalua_hooks.cpp and tests/rusty_twilight/. This workflow requires an existing BN integration branch. Keep the C++ source and capture producers out of the Rust-only main branch.
1. In ${a.repo} (read only): the branch is ${a.branch}, and git status shows no modified or untracked files under crates/, tests/, Cargo.toml or Cargo.lock. Uncommitted work there would be missing from every lane, so stop if there is any.
2. ${TOOL} check prints ok. If the branch ${BRANCH} already exists, stop and report it.
3. The commit to start from is ${a.start ? `${a.start}, not the HEAD of ${a.branch}` : `the HEAD of ${a.branch}`}. Create ${a.root} if needed. ${INT} is a worktree on the new branch ${BRANCH}. Reuse the existing worktree directory (git switch) when it is clean, otherwise create it with git worktree add. Create or reuse detached worktrees ${LANES.map(i => `${a.root}/lane-${i}`).join(', ')}. Stop if a worktree to reuse has uncommitted changes.
4. ${a.wave === 0 ? 'Wave 0 builds the gate itself, so open none.' : `In ${INT}, open the gate of this wave as described in world/rules.rs, raise the workspace version by one minor release in Cargo.toml and Cargo.lock, and commit.`}
5. Run in ${INT}: ${target(INT)} ${TESTS}. It must pass.
Return the resulting commit of ${BRANCH} as base.`, { label: `prepare:${nn}`, phase: 'Prepare', schema: PREP })
if (!prep || !prep.ok) return { wave: a.wave, stopped: 'prepare', reason: prep ? prep.reason : 'the prepare agent failed' }

// A fixed number of lanes keeps disk and CPU use bounded and reuses each lane's build output.
const inLanes = async (jobs, work) => {
  const queue = jobs.slice(), out = []
  await parallel(LANES.slice(0, jobs.length).map(lane => async () => {
    while (queue.length) {
      const job = queue.shift()
      try { out.push(await work(job, lane)) } catch (e) { log(`${job.id}: ${e.message}`); out.push({ id: job.id, error: e.message }) }
    }
  }))
  return out
}

// Only the packages that need new BN measurements wait for them. The others start at once.
base = prep.base
const fresh = a.packages.filter(p => p.native_capture === 'new')
const capture = async () => {
  if (!fresh.length) return { base, captures: [] }
  const written = await inLanes(fresh, async p => ({ id: p.id, ...(await agent(`${COMMON}
Write the BN capture for package ${p.id} (${p.title}). Read ${TOOL} show ${p.id}, the BN sources it names, and an existing capture such as tests/rusty_twilight/detonation_test.cpp with native_saves.h.
Add exactly one new file in ${INT}/tests/rusty_twilight/ named after the package. It sets up the situation, runs the real BN code, asserts what BN does and saves the world before and after so that CRT can import it. Measure outcomes that do not depend on the order of random draws, or pin the seed. Give the test a short /// comment. Do not build and do not commit: one agent builds all captures next.`, { label: `capture:${p.id}`, phase: 'Capture', schema: CAP })) }))
  const run = await agent(`${COMMON}
In ${INT}, build and run the new BN captures (${a.root}/BUILD-NATIVE.md has the exact commands; another wave may use another integration checkout at the same time, so use only the one named here): ${JSON.stringify(written.filter(w => w.written))}.
Build there, in its own build directory, as the justfile recipe "build tiles --tests" does (just itself is not installed; run the same cmake steps, never in ${a.repo}). Format the new files as the root AGENTS.md asks. Run each capture by its tag with a separate --user-dir below ${a.root}/captures/${nn}, several at once. Fix captures that do not compile or whose setup is wrong. When BN behaves differently from what a capture assumed, BN is right: correct the capture. Commit the passing captures as one test commit. Report the measured values precisely, because the Rust work is written against them.`, { label: `capture:run`, phase: 'Capture', schema: CAPRUN })
  if (run) { run.problems.forEach(x => log(`capture: ${x}`)); return run }
  log('The capture run failed. Packages with a new capture continue without measured values and must say so.')
  return { base, captures: [] }
}
const measuring = capture().catch(e => { log(`capture: ${e.message}`); return { base, captures: [] } })

phase('Implement')
const order = [...a.packages.filter(p => p.native_capture !== 'new'), ...fresh]
let left = order.length
built = await inLanes(order, async (p, lane) => {
  const { base, captures } = p.native_capture === 'new' ? await measuring : { base: prep.base, captures: [] }
  const dir = `${a.root}/lane-${lane}`, branch = `${BRANCH}-${p.id}`
  const measured = captures.find(c => c.package === p.id && c.passed)
  const task = `Checkout: ${dir}. Branch: ${branch}. Start commit: ${base}. Cargo environment: ${target(dir)}
Package ${p.id} (${p.title}): run ${TOOL} show ${p.id}. Its review_notes correct the original plan and take precedence. Items refer to the **ID** marks in todo.md.
${measured ? `BN measurements to match: ${JSON.stringify(measured)}` : p.native_capture === 'new' ? 'The BN capture for this package is missing. Work from the BN source and list this under left_out.' : ''}`
  try {
  let res = await agent(p.carry ? `${COMMON}
Finish a package that an earlier wave started. ${task}
- In ${dir}: make sure the tree is clean, git switch -c ${branch} ${p.carry.branch}, then git merge --no-ff ${base}. Resolve conflicts as the author of the package. Its rules move to the gate of this wave.
- Fix these open problems of the last review, and look for the same mistakes elsewhere in the package: ${JSON.stringify(p.carry.problems)}
- Finish with cargo fmt --all, clippy, the affected tests and atomic commits.` : `${COMMON}
Implement one package completely. ${task}
- In ${dir}: make sure the tree is clean, then git switch -c ${branch} ${base}.
- Read the BN code first and port the behaviour, not the text. Put new rules in new modules. Other packages of this wave edit other files at the same time, so stay in your exclusive_files and new_files. In seam files add registration lines only.${p.owns_integrator_files ? ' This package may also edit the integrator files it needs.' : ' Never edit integrator files. Put text for the README and todo.md into your summary instead.'}
- Cover rule parsing, world behaviour, save and restore, import where the package asks for it, and the client in Korean and English at 56×21 and 80×24.
- Add tests that fail without the change, including a save and resume in the middle of the new behaviour and an earlier campaign that must not change. Each new test has a short /// comment.
- Finish with cargo fmt --all, clippy, the affected tests, atomic commits, and ${TOOL} diff ${p.id} ${base} HEAD (run it inside ${dir}). Explain every UNPLANNED or INTEGRATOR line.
If the package cannot be finished, commit what is sound, return partial or blocked and say exactly what is missing.`, { label: `build:${p.id}`, phase: 'Implement', schema: DONE })
  if (!res) return { id: p.id, error: 'the implementing agent failed' }
  let review = null
  for (let round = 0; round < ROUNDS && res.status !== 'blocked'; round++) {
    review = await agent(`${COMMON}
Review the branch ${branch} (git diff ${base}...${branch}) for package ${p.id}. You did not write it. ${task}
Do not edit files. You may run tests in ${dir} with its cargo environment; nobody else uses it now. Read the BN source yourself and look for: behaviour that differs from BN without being declared, rules active in earlier campaigns, state lost or accepted without checks on restore, panics or overflow on imported values, acceptance criteria without a real test, tests that would pass without the change, edits outside the write set, duplicated mechanisms.
The author reports: ${JSON.stringify(res)}
Accept only without blocker or major problems. Give evidence for each problem.`, { label: `review:${p.id}${round ? `#${round + 1}` : ''}`, phase: 'Implement', schema: REVIEW })
    if (!review || review.accept || round === ROUNDS - 1) break
    // Do not let the whole wave wait for its last packages: they continue as "carry" of the next wave.
    if (round && left <= Math.ceil(a.packages.length / 10)) { log(`${p.id}: left for the next wave`); break }
    const fixed = await agent(`${COMMON}
Fix the review findings on branch ${branch}. ${task}
Check each finding against the code and BN first. Fix the ones that are right, and explain the ones that are wrong with evidence. Then repeat the final checks (fmt, clippy, affected tests) and commit.
Findings: ${JSON.stringify(review.problems)}
Previous report: ${JSON.stringify(res)}`, { label: `fix:${p.id}`, phase: 'Implement', schema: DONE })
    if (!fixed) { review = null; break }
    res = fixed
  }
  return { id: p.id, ...res, branch, accepted: Boolean(review && review.accept) && res.status === 'complete', open_problems: review ? review.problems : ['no completed review'] }
  } finally { left-- }
})
await measuring
const accepted = built.filter(b => b.accepted)
log(`${accepted.length}/${a.packages.length} packages accepted; not accepted: ${built.filter(b => !b.accepted).map(b => b.id).join(', ') || 'none'}`)
if (!accepted.length) return { wave: a.wave, stopped: 'implement', base, built }

phase('Integrate')
// A long wave must not end on an old base: take over what reached the main line meanwhile.
await agent(`${COMMON}
In ${INT} on ${BRANCH}: if ${a.branch} has commits that ${BRANCH} lacks (git log ${BRANCH}..${a.branch}), merge ${a.branch} into ${BRANCH} with git merge --no-ff, keep both sides of a conflict, and run cargo check --workspace --all-targets --all-features. Otherwise change nothing. Cargo environment: ${target(INT)}
If the merge cannot be completed soundly, abort it and say why.`, { label: `sync:${nn}`, phase: 'Integrate' })
// One agent merges everything: a quick check after each merge, the slow tests once for all of them.
const ready = a.packages.map(p => accepted.find(x => x.id === p.id)).filter(Boolean)
const m = await agent(`${COMMON}
Merge the accepted branches below into ${BRANCH} in ${INT}, one after the other in this order, each with git merge --no-ff. Cargo environment: ${target(INT)}
After each merge run only cargo check --workspace --all-targets --all-features, plus the new tests of that package when the merge had a conflict. Do not run the full test suite or clippy between merges: that takes hours for a whole wave.
Conflicts should occur only where packages added registration lines: keep both sides. For a real conflict of behaviour that a small adjustment does not solve, abort or undo that merge, so that ${BRANCH} is exactly as before it, record the package under rejected with the reason and go on with the next one.
After the last merge run once, at the same time and each in its own target directory: ${TESTS} for the whole workspace, ${TESTS} -p cataclysm-rusty-twilight --features graphics,lua, clippy with 1.75, and clippy with the stable toolchain and --all-features. Assign each failure to its merge by reading the test and the diffs, or with git bisect over the merge commits. Fix it with a small commit. If that is not possible, git revert -m 1 the merge that causes it and move the package from merged to rejected. Repeat the failed checks until they pass.
Report as conflicts the files where you resolved something by hand.
Branches: ${JSON.stringify(ready.map(b => ({ id: b.id, branch: b.branch, summary: b.summary, tests: b.tests, unplanned_files: b.unplanned_files })))}`, { label: `merge:${nn}`, phase: 'Integrate', schema: MERGES })
if (!m) return { wave: a.wave, stopped: 'integrate', reason: 'the merging agent failed; check the state of the integration branch', base, built }
merged.push(...m.merged); rejected.push(...m.rejected)
if (!merged.length) return { wave: a.wave, stopped: 'integrate', base, built, rejected }
if (a.mode === 'build') return { wave: a.wave, branch: BRANCH, base, merged, rejected, tests: m.tests, reports: built.filter(b => b.accepted), not_accepted: built.filter(b => !b.accepted) }
}

phase('Verify')
const ids = merged.map(m => m.id).join(', ')
// Playing every new screen by hand is the slowest check by far, so several agents share it.
const groups = []
merged.forEach((x, i) => { const n = Math.ceil(merged.length / 3); (groups[i % n] = groups[i % n] || []).push(x.id) })
const checks = [
  ['tests', `Run all Rust tests from a build without incremental data and with the system rustc 1.75: ${target(INT, 0)} ${TESTS}, then the doc tests. Run ${TESTS} --release -- --ignored (the extended tests of CI) with CARGO_TARGET_DIR=${INT}-ignored. At the same time run ${TESTS} -p cataclysm-rusty-twilight --features graphics,lua with CARGO_TARGET_DIR=${INT}-features, cargo fmt --all -- --check and cargo clippy --workspace --all-targets --locked -- -D warnings, once with 1.75 and default features and once with the stable toolchain and --all-features, each in its own target directory.`],
  ['saves', `Use a release build in ${INT} with CARGO_TARGET_DIR=${INT}-release, once for all of your steps. Run crates/scripts/native-save-smoke.py (it needs the BN test executable: ${a.root}/BUILD-NATIVE.md describes the build; use the build directory of ${INT} and build what is missing there), crates/scripts/import-smoke.py and crates/scripts/upgrade-history.sh. Read each script's --help or header first and use its --jobs option.`],
  ...groups.map((g, i) => [`client-${i + 1}`, `Build the client with ${JOBS} and CARGO_TARGET_DIR=${INT}-client (other agents use the same directory with the same settings, so only the first one builds; copy the finished executable to your temporary directory). Use every new screen, command and message of ${g.join(', ')} in the real terminal client, in Korean and English at 56×21 and 80×24, save in the middle and resume in a new process. Other agents check the other packages. Run the four combinations of language and size at the same time, each with its own save directory.`]),
  ['review', `Do not build or edit. Read the whole diff ${base}...${BRANCH} as one change. Look for interactions between packages that no single review could see: order of effects within a turn, two owners of one state, double damage or double time cost, mechanisms built twice, rules outside the wave gate, and fields that the restore check does not cover.`],
]
const verify = (k, t, round) => agent(`${COMMON}
Verify the integrated wave in ${INT} on ${BRANCH}. Merged packages: ${ids}. Report only; do not fix or commit anything. Temporary files: ${INT}-tmp/${k}. Report minor problems too, with their severity. passed is false only when a check failed or a problem is a blocker or major. List every step that you could not run under not_run.
${t}`, { label: `verify:${k}${round ? `#${round + 1}` : ''}`, phase: 'Verify', schema: CHECK }).then(r => ({ check: k, ...(r || { passed: false, not_run: ['the agent failed'], failures: [] }) }))
// Each check hands its findings to a repair in its own lane at once, without waiting for the slower checks.
const LAST = 2
// Every repair needs a complete new check. After the first round only a failed check is worth that; minor findings go to todo.md.
const due = (r, round) => round ? (r.passed ? [] : r.failures) : r.failures
const verifyAndRepair = async round => {
  const fixes = []
  const results = (await parallel(checks.map(([k, t], i) => async () => {
    const r = await verify(k, t, round)
    if (due(r, round).length && round < LAST) {
      const dir = `${a.root}/repair-${i}`, branch = `${BRANCH}-repair-${round + 1}-${k}`
      const f = await agent(`${COMMON}
Fix the failures that the check "${k}" found in the integrated wave ${BRANCH}. Checkout: ${dir}. Cargo environment: ${target(dir)}
${dir} is a worktree for repairs: create it with git worktree add --detach when it is missing, make sure the tree is clean, then git switch -c ${branch} ${BRANCH}. Never change ${INT}: other checks still use it.
Reproduce each failure first. Fix the cause, look for the same mistake elsewhere, add a test where one was missing, and commit atomically. Leave a failure that you cannot reproduce or solve, and say so. Run the affected tests, clippy 1.75 and fmt. Failures: ${JSON.stringify(r.failures)}`, { label: `repair:${k}#${round + 1}`, phase: 'Verify' })
      if (f) fixes.push({ branch, report: f })
    }
    return r
  }))).filter(Boolean)
  if (fixes.length) await agent(`${COMMON}
Merge these repairs into ${BRANCH} in ${INT}, one after the other with git merge --no-ff. Cargo environment: ${target(INT)}
Two checks may have found the same problem: then keep one solution. A branch without commits needs no merge. Afterwards run cargo check --workspace --all-targets --all-features and the tests that the repairs touch, and fix what does not fit together. All checks of the wave run again after you.
Repairs: ${JSON.stringify(fixes)}`, { label: `merge-repairs#${round + 1}`, phase: 'Verify' })
  return results
}
let results = await verifyAndRepair(0)
for (let round = 1; round <= LAST && results.some(r => due(r, round - 1).length); round++) results = await verifyAndRepair(round)
const green = results.length === checks.length && results.every(r => r.passed)

phase('Document')
const reports = built.filter(b => merged.some(m => m.id === b.id)).map(b => ({ id: b.id, summary: b.summary, deviations: b.deviations, left_out: b.left_out }))
const docs = await agent(`${COMMON}
Write the documentation of this wave in ${INT} on ${BRANCH} and commit it. You alone edit todo.md, README.md, README.ko.md, crates/README.md and crates/AGENTS.md.
- todo.md: add a section for this release in the style of the latest ones. Remove an open item only when all of its packages are merged (see ${TOOL} show); for a partly finished item, rewrite its CRT line to say what remains. Put deliberate differences under "의도적으로 다르게 두는 규칙". Keep the **ID** marks of the remaining items and never reuse an ID.
- State only what the reports and checks below show. Name checks that were not run or failed. Add the minor findings of the checks as open items.
Reports: ${a.mode === 'check' ? `read "reports" and "not_accepted" in ${a.result} (summary, deviations and left_out of each package)` : JSON.stringify(reports)}
Checks: ${JSON.stringify(results)}
Return a short Korean summary for the user.`, { label: `document:${nn}`, phase: 'Document' })
return { wave: a.wave, branch: BRANCH, base, green, merged, rejected, not_accepted: built.filter(b => !b.accepted), checks: results, docs }
