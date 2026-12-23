// Tests of .claude/workflows/crt-port-flow.js with fake agents: node --test outputs/crt-port/tests/flow.test.mjs
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

const source = readFileSync(new URL('../../../.claude/workflows/crt-port-flow.js', import.meta.url), 'utf8')
const AsyncFunction = (async () => {}).constructor
const script = new AsyncFunction('agent', 'parallel', 'pipeline', 'log', 'phase', 'args', source.replace(/^export const meta/, 'const meta'))
const pause = (ms = 1) => new Promise(done => setTimeout(done, ms))
export const ARGS = { version: 1, run: 'port-a.1', track: 'port', name: 'port-a', places: 16, max_agents: 900, max_dead: 5, flow: 'python3 -B flow.py', root: '/nowhere' }

// Run the script like the workflow tool does: at most 16 agents at a time, and a call that never ends is a failure.
export const run = async (args, answer) => {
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
  const late = AbortSignal.timeout(20000)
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
