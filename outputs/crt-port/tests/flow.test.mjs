// Tests of .claude/workflows/crt-port-flow.js with fake agents: node --test outputs/crt-port/tests/flow.test.mjs
import assert from 'node:assert/strict'
import { execFile } from 'node:child_process'
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, renameSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join } from 'node:path'
import { test } from 'node:test'
import { promisify } from 'node:util'

const source = readFileSync(new URL('../../../.claude/workflows/crt-port-flow.js', import.meta.url), 'utf8')
const AsyncFunction = (async () => {}).constructor
const script = new AsyncFunction('agent', 'parallel', 'pipeline', 'log', 'phase', 'args', source.replace(/^export const meta/, 'const meta'))
const pause = (ms = 1) => new Promise(done => setTimeout(done, ms))
const ARGS = { version: 1, run: 'port-a.1', track: 'port', name: 'port-a', places: 16, max_agents: 900, max_dead: 5, flow: 'python3 -B flow.py', root: '/nowhere' }

// Run the script like the workflow tool does: at most 16 agents at a time, and a call that never ends is a failure.
const run = async (args, answer, seconds = 20) => {
  const seen = { labels: [], phases: [], most: 0, now: 0, logs: [] }, queue = []
  const agent = async (prompt, { label, phase, schema }) => {
    if (seen.now >= 16) await new Promise(go => queue.push(go))
    seen.now++; seen.most = Math.max(seen.most, seen.now); seen.labels.push(label); seen.phases.push(phase)
    try {
      const [, run, place] = prompt.match(/ task (\S+) (\d+)\n/)
      assert.ok(schema.required.length === 4)
      return await answer({ run, place: Number(place), label, seen })
    } finally { seen.now--; queue.shift()?.() }
  }
  const late = AbortSignal.timeout(seconds * 1000)
  const result = await Promise.race([script(agent, null, null, m => seen.logs.push(m), () => {}, args),
    new Promise((_, no) => late.addEventListener('abort', () => no(new Error('the script hangs'))))])
  assert.equal(seen.now, 0, 'no agent is left')
  return { ...result, seen }
}

// A small flow.py in memory: every task has a list of tasks that must be finished before it.
const store = tasks => {
  const s = { open: new Map(Object.entries(tasks)), done: [], leases: new Map(), doubles: 0 }
  const ready = () => [...s.open].filter(([, needs]) => needs.every(n => s.done.includes(n))).map(([id]) => id)
  s.take = who => {
    if (!s.leases.has(who)) {
      const [id] = ready()
      if (!id) return s.open.size || s.leases.size ? 'wait' : 'end'
      s.open.delete(id); s.leases.set(who, id)
    }
    return s.leases.get(who)
  }
  s.finish = who => { const id = s.leases.get(who); if (s.done.includes(id)) s.doubles++; s.done.push(id); s.leases.delete(who) }
  s.more = () => Math.min(16, ready().length)
  s.answer = (state, next = '') => ({ state, next, more: state === 'end' ? 0 : s.more(), note: '' })
  // One agent: take the task of the place, work, finish it and reserve the next one, as "flow.py finish" does.
  s.agent = work => async ({ run, place }) => {
    const who = `${run}/${place}`
    const id = s.take(who)
    if (id === 'wait') await pause(3)
    if (id === 'wait' || id === 'end') return s.answer(id)
    await work(id, who)
    s.finish(who)
    const next = s.take(who)
    return next === 'wait' || next === 'end' ? s.answer(next) : s.answer('go', next)
  }
  return s
}
const many = (n, needs = () => []) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`build:p${i}`, needs(i)]))

test('the script is a plain workflow script', () => {
  assert.ok(source.startsWith('export const meta = {'))
  assert.doesNotMatch(source, /Date\.now|Math\.random|new Date\(\)|\bmodel:/)
})

test('two tracks do every task exactly once and in the order of its needs', async () => {
  const s = store(many(200, i => i % 7 ? [] : i ? [`build:p${i - 1}`] : []))
  const agent = s.agent(() => pause())
  const [one, two] = await Promise.all([run(ARGS, agent), run({ ...ARGS, run: 'trunk.1', name: 'trunk', track: 'trunk', places: 12 }, agent)])
  assert.deepEqual([one.reason, two.reason], ['end', 'end'])
  assert.equal(s.done.length, 200)
  assert.equal(new Set(s.done).size, 200)
  for (let i = 7; i < 200; i += 7) assert.ok(s.done.indexOf(`build:p${i}`) > s.done.indexOf(`build:p${i - 1}`))
  assert.ok(one.seen.most <= 16 && two.seen.most <= 12)
  assert.ok(one.seen.most > 8, 'the places work at the same time')
})

test('after the death of an agent the same place continues the same task', async () => {
  const s = store(many(30)), died = new Set(), tries = {}
  const r = await run({ ...ARGS, places: 4 }, s.agent(async (id, who) => {
    (tries[id] ||= []).push(who)
    await pause()
    if (/[05]$/.test(id) && !died.has(id)) { died.add(id); throw new Error('cut off') }
  }))
  assert.equal(r.reason, 'end')
  assert.equal(new Set(s.done).size, 30)
  assert.equal(s.doubles, 0)
  for (const id of died) assert.equal(tries[id][0], tries[id][1])
  assert.ok(r.seen.labels.some(l => l.startsWith('again:')))
})

test('an agent that returns null counts as dead, and any answer resets the count', async () => {
  const s = store(many(40)); let calls = 0
  const work = s.agent(() => pause())
  const r = await run({ ...ARGS, places: 1 }, async x => ++calls % 5 ? null : work(x))
  assert.equal(r.reason, 'end')
  assert.equal(s.done.length, 40)
})

test('five deaths in a row end the track with "limit" and leave nothing running', async () => {
  const s = store(many(100)); let calls = 0
  const work = s.agent(() => pause())
  const r = await run(ARGS, async x => ++calls > 20 ? null : work(x))
  assert.equal(r.reason, 'limit')
  assert.ok(r.agents <= 20 + 5 + 16)
  // The state is still complete: a new run with the places of the old one does the rest.
  assert.equal((await run(ARGS, work)).reason, 'end')
  assert.equal(new Set(s.done).size, 100)
  assert.equal(s.doubles, 0)
})

test('while there is nothing to do only one place asks', async () => {
  let asked = 0, waiting = 0, most = 0
  const r = await run(ARGS, async () => {
    if (++asked > 40) return { state: 'end', next: '', more: 0, note: '' }
    if (asked > 17) most = Math.max(most, ++waiting)
    await pause()
    if (asked > 17) waiting--
    return { state: 'wait', next: '', more: 0, note: '' }
  })
  assert.equal(r.reason, 'end')
  assert.equal(most, 1)
  assert.ok(r.seen.labels.filter(l => l.startsWith('wait:')).length >= 20)
})

test('new work wakes the parked places', async () => {
  const s = store({ 'train:t1': [], ...many(60, () => ['train:t1']) })
  let now = 0, most = 0
  const r = await run(ARGS, s.agent(async id => { most = Math.max(most, ++now); await pause(id === 'train:t1' ? 60 : 5); now-- }))
  assert.equal(r.reason, 'end')
  assert.equal(s.done.length, 61)
  assert.equal(most, 16)
  assert.ok(r.seen.labels.length < 61 + 60, `${r.seen.labels.length} agents`)
})

test('work of another track is found although no agent of this run finishes anything', async () => {
  const s = store({ 'review:late': ['never'] })
  setTimeout(() => s.done.push('never'), 40)
  const r = await run(ARGS, s.agent(() => pause()))
  assert.equal(r.reason, 'end')
  assert.deepEqual(s.done, ['never', 'review:late'])
})

test('at the agent maximum the running agents finish and the track asks to be started again', async () => {
  const s = store(many(100)), agent = s.agent(() => pause())
  const r = await run({ ...ARGS, max_agents: 30 }, agent)
  assert.equal(r.reason, 'again')
  assert.equal(r.agents, 30)
  assert.equal(s.done.length, 30)
  assert.equal((await run(ARGS, agent)).reason, 'end')
  assert.equal(s.done.length, 100)
})

test('"stop" ends the place that got it, not the tasks of the others', async () => {
  const s = store(many(20)), work = s.agent(() => pause(2))
  const r = await run({ ...ARGS, places: 3 }, async x => x.place === 1 ? { state: 'stop', next: '', more: 0, note: 'your task has another owner' } : work(x))
  assert.equal(r.reason, 'stop')
  assert.equal(s.done.length, 20)
})

test('agents are shown under the phase of their task', async () => {
  const s = store({ 'review:a': [], 'train:b': [], 'play:c': [], 'fix:d': [] })
  const r = await run({ ...ARGS, places: 1 }, s.agent(() => pause()))
  assert.deepEqual(r.seen.labels, ['start:0', 'train:b', 'play:c', 'fix:d'])
  assert.deepEqual(r.seen.phases, ['Port', 'Trunk', 'Release', 'Port'])
})

test('wrong arguments are refused before the first agent', async () => {
  for (const args of [undefined, '{}', { ...ARGS, version: 2 }, { ...ARGS, run: '' }, { ...ARGS, places: 17 }, { ...ARGS, places: '4' }, { ...ARGS, track: 'x' }, { ...ARGS, flow: undefined }])
    await assert.rejects(run(args, () => assert.fail('an agent was started')), /arguments/)
})

test('a place that waits while the track ends does not hang', async () => {
  // Place 0 looks for tasks, place 1 dies five times, then place 2 hears that it must wait, and only then place 0 returns.
  let asked = 0
  const result = await run({ ...ARGS, places: 3 }, async ({ place }) => {
    await pause(place === 0 ? asked++ && 200 : place === 1 ? 5 : 80)
    return place === 1 ? null : { state: 'wait', next: '', more: 0, note: '' }
  }, 2)
  assert.equal(result.reason, 'limit')
})

// --- everything together: the real script, flow.py, lane.py, jobs.py, git, cargo and bwrap. Only the agents, the game and the memory are false ---

const PACKAGES = {
  // id: [what is special about it]
  first: {}, second: { needs: ['first'] }, late: { finish_after: ['zero'] }, zero: {},
  'own-a': { exclusive_files: ['crates/crt-core/src/shared.rs'] }, 'own-b': { exclusive_files: ['crates/crt-core/src/shared.rs'] },
  'apart-a': {}, 'apart-b': {}, 'clash-a': {}, 'clash-b': {}, 'break-a': {}, 'break-b': {}, picky: {}, mortal: {}, doubted: {}, screen: {},
}
const module = id => id.replace('-', '_'), gate = id => module(id).toUpperCase()

const world = async () => {
  const home = mkdtempSync(join(tmpdir(), 'flow-run-')), root = join(home, 'root'), repo = join(home, 'repo'), tools = join(home, 'tools/outputs/crt-port')
  const put = (path, text) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, text) }
  const show = gib => { put(join(home, 'memory.new'), `MemAvailable: ${gib * 2 ** 20} kB\n`); renameSync(join(home, 'memory.new'), join(home, 'memory')) }
  const env = { ...process.env, CRT_FLOW_ROOT: root, CRT_FLOW_REPO: repo, CRT_LANE_WAIT: '200', CRT_POOL: JSON.stringify({ room: join(root, 'jobs'), meminfo: join(home, 'memory') }),
    GIT_AUTHOR_NAME: 't', GIT_AUTHOR_EMAIL: 't@t', GIT_COMMITTER_NAME: 't', GIT_COMMITTER_EMAIL: 't@t' }
  delete env.CRT_JOBS
  const sh = (cwd, ...words) => promisify(execFile)(words[0], words.slice(1).map(String), { cwd, env, maxBuffer: 1 << 26 }).then(r => r.stdout.trim())
  const tool = (name, ...words) => sh(root, 'python3', '-B', join(tools, name), ...words)
  cpSync(new URL('..', import.meta.url).pathname, tools, { recursive: true })
  // The same code with short waits.
  const flow = readFileSync(join(tools, 'flow.py'), 'utf8'), quick = flow.replace(/^POLL, CALL, CALLS = .*?#/m, 'POLL, CALL, CALLS = .3, 2, 3  #')
  assert.notEqual(flow, quick)
  put(join(tools, 'flow.py'), quick)
  const blank = { status: 'todo', area: 'x', items: [], size: 'M', risk: 'low', value: 'high', priority: false, foundation: false, owns_integrator_files: false, needs: [], exclusive_files: [],
    seam_files: [], new_files: [], native_capture: 'none', capture_note: '', bn_sources: [], saved_state: 'none', acceptance: ['it works'], review_notes: [], regions: {} }
  const plan = { policy: { root, branch: 'main', seam_users: 300, hook_users: 3, hook_files: [], apart: [['apart-a', 'apart-b']], order: Object.keys(PACKAGES), memory_reserve_gib: 30, jobs_total: 64,
    flow: { reserve: 30, shed: 22, shed_all: 15, cpus: 64, width_min: 8, width_max: 10, train_min: 3, train_max: 20, train_wait_min: 0.05, release_min: 100, disk_new: 1, disk_evict: 1, disk_stop: 1,
      lease_min: 60, rounds: 5, tries: 3, second_review: 'none', last_cut: null, last_start: null, last_train: null } },
  merged_waves: 3, integrator_files: [], seam_files: [], packages: Object.fromEntries(Object.entries(PACKAGES).map(([id, more]) => [id, { title: id, ...blank, ...more }])) }
  const savePlan = () => put(join(tools, 'packages.json'), JSON.stringify(plan))
  savePlan()
  const ids = Object.keys(PACKAGES), core = 'crates/crt-core'
  const files = {
    'Cargo.toml': '[workspace]\nmembers = ["crates/crt-core", "crates/crt"]\nresolver = "2"\n\n[workspace.package]\nversion = "0.210.0"\nedition = "2021"\n',
    [`${core}/Cargo.toml`]: '[package]\nname = "crt-core"\nversion.workspace = true\nedition.workspace = true\n\n[features]\nlua = []\nbn-sqlite = []\n',
    [`${core}/src/lib.rs`]: [...ids.map(module), 'clash', 'shared', 'world'].sort().map(m => `pub mod ${m};\n`).join(''),
    [`${core}/src/world.rs`]: 'pub mod gates;\npub mod rules;\npub fn in_wave(_: u16) -> bool {\n    true\n}\n',
    [`${core}/src/world/gates.rs`]: `pub const OPEN: u16 = 3;\n${ids.map(id => `pub const ${gate(id)}: u16 = OPEN;\n`).join('')}`,
    [`${core}/src/world/rules.rs`]: 'pub const RELEASES: &[(&str, u16)] = &[("0.209.0", 2), ("0.210.0", 3)];\n',
    [`${core}/src/clash.rs`]: 'pub const LIST: &[&str] = &["start"];\n',
    [`${core}/src/shared.rs`]: 'pub const SHARED: u32 = 0;\n',
    [`${core}/tests/sum.rs`]: '#[test]\nfn only_one_may_be_set() {\n    let set = [crt_core::break_a::SET, crt_core::break_b::SET];\n    assert!(set.iter().sum::<u32>() < 2);\n}\n',
    'crates/crt/Cargo.toml': '[package]\nname = "cataclysm-rusty-twilight"\nversion.workspace = true\nedition.workspace = true\n\n[[bin]]\nname = "crt"\npath = "src/main.rs"\n\n[features]\ngraphics = []\nlua = ["crt-core/lua"]\n\n[dependencies]\ncrt-core = { path = "../crt-core" }\n',
    'crates/crt/src/main.rs': 'fn main() {\n    println!("{}", crt_core::shared::SHARED);\n}\n\n#[test]\nfn client() {}\n',
    ...Object.fromEntries(ids.map(id => [`${core}/src/${module(id)}.rs`, id.startsWith('break') ? 'pub const SET: u32 = 0;\n' : `//! ${id}\n`])),
    '.gitignore': '/target\n',
  }
  files['Cargo.lock'] = 'version = 3\n\n[[package]]\nname = "cataclysm-rusty-twilight"\nversion = "0.210.0"\ndependencies = [\n "crt-core",\n]\n\n[[package]]\nname = "crt-core"\nversion = "0.210.0"\n'
  for (const [name, text] of Object.entries(files)) put(join(repo, name), text)
  mkdirSync(root)
  symlinkSync('/home/deepsky/workspace/crt-port/tools', join(root, 'tools'))
  show(100)
  for (const words of [['init', '-q', '-b', 'main'], ['add', '.'], ['commit', '-qm', 'start'], ['branch', 'crt-port/trunk']]) await sh(repo, 'git', ...words)
  const state = () => JSON.parse(readFileSync(join(root, 'run/state.json')))
  return { home, root, repo, tools, core, plan, savePlan, put, show, sh, tool, state, close: () => rmSync(home, { recursive: true, force: true, maxRetries: 5 }) }
}

// What an agent of each role does, in the order of the role texts. "w.plays" lets a test change it.
const agentOf = (w, seen) => async ({ run: name, place }) => {
  const { root, core, put, sh, tool } = w
  seen.calls++
  if (seen.limit) return null
  const text = await tool('flow.py', 'task', name, place)
  if (/^\{.*\}$/.test(text)) return JSON.parse(text)
  if (text.startsWith('Nothing is ready yet')) return { state: 'wait', next: '', more: 0, note: '' }
  const token = text.match(/lane\.py (\S+)`/)[1], l = w.state().leases[token], id = l.ids[0], lane = l.lane
  assert.equal(text.match(/\$[a-z_]+/), null, 'every variable of the text is filled in')
  assert.ok(text.includes(`finish ${token} `))
  const x = (...words) => tool('lane.py', token, ...words).catch(e => { if (e.stdout) return e.stdout; throw e })
  const git = (...words) => sh(lane, 'git', ...words)
  const p = w.state().packages[id] || {}
  let result = { status: 'complete', summary: `${l.role} of ${id}`, commit: '' }
  if (l.role !== 'settle' && l.role !== 'capture') await x('open')
  if (l.role === 'build' || l.role === 'fix') {
    seen.starts.push(id)
    seen.together.push(Object.entries(w.state().packages).filter(([, q]) => ['building', 'review', 'fixing', 'accepted'].includes(q.state)).map(([k]) => k))
    if (id === 'mortal' && !seen.died) { put(join(lane, 'left.txt'), 'half of the work'); seen.died = true; return null }
    if (id === 'mortal' && l.role === 'build') { assert.equal(readFileSync(join(lane, 'left.txt'), 'utf8'), 'half of the work'); rmSync(join(lane, 'left.txt')) }
    const own = join(lane, core, `src/${module(id)}.rs`)
    if (l.role === 'fix' && JSON.stringify(p.findings).includes('did not fit into the trunk')) {
      const list = join(lane, core, 'src/clash.rs')
      await git('merge', '-q', 'crt-port/trunk').catch(async () => { await git('checkout', '--theirs', '.'); await git('add', '.'); await git('commit', '-qm', 'merge') })
      if (id.startsWith('clash') && !readFileSync(list, 'utf8').includes(id)) put(list, readFileSync(list, 'utf8').replace('"start"', `"start", "${id}"`))
      if (id.startsWith('break')) put(own, 'pub const SET: u32 = 0;\npub const REPAIRED: bool = true;\n')
    } else if (l.role === 'fix') {
const file = existsSync(own) ? own : join(lane, core, 'src/shared.rs')
      put(file, `${readFileSync(file, 'utf8')}pub const FIX_${gate(id)}_${p.round}: u32 = 1;\n`)
    } else if (id.startsWith('break')) put(own, 'pub const SET: u32 = 1;\n')
    else if (id.startsWith('clash')) put(join(lane, core, 'src/clash.rs'), `pub const LIST: &[&str] = &["start", "${id}"];\n`)
    else if (id.startsWith('own')) put(join(lane, core, 'src/shared.rs'), `pub const SHARED: u32 = 0;\npub const ${gate(id)}: u32 = 1;\n`)
    else put(own, `//! ${id}\npub fn rule() -> bool {\n    crate::world::in_wave(crate::world::gates::${gate(id)})\n}\n`)
    if (id === 'screen') put(join(lane, 'crates/crt/src/main.rs'), readFileSync(join(lane, 'crates/crt/src/main.rs'), 'utf8').replace('"{}"', '"screen {}"'))
    await git('add', '.'); await git('commit', '--allow-empty', '-qm', `${l.role} ${id}`)
    const out = await x('ready', '-p', 'crt-core', '--test', 'sum')
    assert.ok(out.endsWith('DONE code=0'), out)
    put(join(root, 'gpt/out', `diff-${id}.md`), id === 'doubted' ? 'VERDICT: 1 problems' : 'VERDICT: ok')
    result = { ...result, acceptance: [{ criterion: 'it works', met: true, evidence: 'sum' }], tests: 'sum', unplanned_files: [], deviations: [], left_out: [], brief_findings: [] }
  } else if (l.role === 'review') {
    const bad = id === 'picky' && p.round === 0
    if (id === 'doubted') rmSync(join(root, 'gpt/out/diff-doubted.md'), { force: true })
    result = { ...result, accept: !bad, gpt: 'missing', problems: bad ? [{ severity: 'major', where: 'x', problem: 'wrong number', evidence: 'x' }] : [] }
    if (id === 'doubted') setTimeout(() => put(join(root, 'gpt/out/diff-doubted.md'), 'VERDICT: 1 problems'), 500)
  } else if (l.role === 'confirm') {
    result = { ...result, confirmed: [{ severity: 'major', where: 'x', problem: 'a real one', evidence: 'x' }], refuted: [] }
  } else if (l.role === 'train') {
    if (l.cut) { const out = await x('cut'); assert.match(out, /open for 0\.211\.0/); seen.cut = l.cut }
    for (const [branch, commit] of Object.entries(l.take)) { await git('merge', '-q', '--no-ff', '-m', `merge: ${branch}`, commit); seen.taken.push(branch) }
    const start = await git('rev-parse', 'HEAD'), rejected = []
    let merged
    for (;;) {
      await git('reset', '-q', '--hard', start)
      merged = []
      for (const k of l.ids.filter(k => !rejected.some(r => r.id === k)))
        await git('merge', '-q', '--no-ff', '-m', `merge: ${k} into the port trunk`, `crt-port/p/${k}`).then(() => merged.push(k), async () => {
          await git('merge', '--abort'); rejected.push({ id: k, reason: 'conflict in clash.rs' }); seen.conflicts.push(k)
        })
      const out = await x('verify')
      if (out.endsWith('DONE code=0')) break
      assert.match(out, /only_one_may_be_set|panicked/, out)
      seen.red.push(merged)
      rejected.push({ id: merged.findLast(k => k.startsWith('break')), reason: 'sum fails' })
    }
    seen.trains.push(merged)
    result = { ...result, commit: await git('rev-parse', 'HEAD'), merged, rejected, conflicts: [] }
  } else if (l.role === 'docs') {
    put(join(lane, 'todo.md'), 'done\n')
    await git('add', '.'); await git('commit', '-qm', 'docs')
    result.text_ko = '끝'
  } else {
    seen.checks.push(id)
    result = { ...result, passed: true, not_run: [], failures: [] }
  }
  put(join(root, 'run/results', `${token}.json`), JSON.stringify(result))
  return JSON.parse((await tool('flow.py', 'finish', token, join(root, 'run/results', `${token}.json`))).split('\n').at(-1))
}

test('the real tools finish a small plan through a limit, low memory, conflicts, a red train and a release', { timeout: 280000 }, async t => {
  const w = await world()
  t.after(w.close)
  await w.tool('lane.py', 'main:trunk', 'open')
  assert.match(await w.tool('lane.py', 'main:trunk', 'verify'), /DONE code=0$/)
  await w.tool('lane.py', 'main:trunk', 'seed')
  await w.tool('flow.py', 'init', '--trunk', 'crt-port/trunk', '--wave', '3')
  const seen = { calls: 0, starts: [], together: [], conflicts: [], red: [], trains: [], taken: [], checks: [] }, errors = []
  const work = agentOf(w, seen)
  const agent = x => work(x).catch(e => { errors.push(`${e.message}\n${e.stdout || ''}`); seen.limit = true; return null })
  const both = async (...force) => {
    const rows = []
    for (const [name, places] of [['port-a', 8], ['trunk', 3]]) rows.push(JSON.parse(await w.tool('flow.py', 'start', name, '--places', places, ...force)))
    return Promise.all(rows.map(row => run(row, agent, 240)))
  }

  // Without memory no build may run, but nothing is lost either. Then the limit of the agents is reached.
  w.show(20)
  setTimeout(() => { seen.poor = existsSync(join(w.root, 'run/ready')); w.show(100) }, 6000)
  const watch = setInterval(() => { if (!errors.length && Object.values(w.state().packages).filter(p => p.state === 'accepted' || p.state === 'merged').length >= 3) { seen.limit = true; clearInterval(watch) } }, 100)
  t.after(() => clearInterval(watch))
  const before = await both()
  assert.deepEqual(errors, [])
  assert.deepEqual(before.map(r => r.reason), ['limit', 'limit'])
  assert.equal(seen.poor, false, 'no build ended while the memory was short')

  // One command brings it back. The time for the last release has come meanwhile.
  seen.limit = false
  w.plan.policy.flow.last_cut = '2020-01-01T00:00+09:00'
  w.savePlan()
  const after = await both('--force')
  assert.deepEqual(errors, [])
  assert.deepEqual(after.map(r => r.reason), ['end', 'end'])

  const s = w.state(), all = Object.keys(PACKAGES), trains = seen.trains.flat()
  assert.deepEqual(all.filter(k => !['merged', 'released'].includes(s.packages[k].state)), [])
  assert.deepEqual([...trains].sort(), [...new Set(trains)].sort(), 'each package merges once')
  assert.ok(seen.starts.indexOf('second') > seen.starts.indexOf('first'))
  const train = id => seen.trains.findIndex(x => x.includes(id))
  assert.ok(train('late') >= train('zero'), 'finish_after')
  for (const [one, two] of [['own-a', 'own-b'], ['apart-a', 'apart-b']]) assert.ok(!seen.together.some(x => x.includes(one) && x.includes(two)), `${one} and ${two}`)
  assert.ok(seen.together.some(x => x.length >= 6), 'packages are written at the same time')
  assert.ok(s.packages.picky.round === 2, 'a rejected package came back')
  assert.ok(seen.conflicts.some(k => k.startsWith('clash')))
  assert.ok(seen.red.length >= 1)
  // The late GPT answer comes before or after the merge of its package: then it is a fix or a repair of its own.
  assert.ok(s.packages.doubted.round === 2 || Object.keys(s.packages).some(k => k.startsWith('r-')))
  assert.ok(seen.died, 'the work of the dead agent was found by the next one')
  // The release holds what was merged when it was cut; its gates are fixed and the others stay open.
  const release = s.releases[0], text = await w.sh(w.repo, 'git', 'show', `crt-port/trunk:${w.core}/src/world/gates.rs`)
  assert.equal(s.releases.length, 1)
  assert.deepEqual(seen.checks.filter(c => c.startsWith('release-3')).sort(), ['diff-1', 'diff-2', 'diff-3', 'diff-4', 'saves', 'tests'].map(c => `release-3-${c}`))
  assert.match(text, /OPEN: u16 = 4;/)
  for (const id of all) assert.match(text, new RegExp(`${gate(id)}: u16 = ${release.ids.includes(id) ? 3 : 'OPEN'};`))
  assert.ok(seen.taken.includes('crt-port/release-3'), 'the trunk takes over the documents of the release')
  const list = await w.sh(w.repo, 'git', 'show', `crt-port/trunk:${w.core}/src/clash.rs`)
  assert.ok(list.includes('clash-a') && list.includes('clash-b'))
})
