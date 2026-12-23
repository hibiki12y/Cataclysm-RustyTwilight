export const meta = {
  name: 'crt-port-flow',
  description: 'Give agents to the CRT port: each place asks flow.py for one task after the other until nothing is left',
  whenToUse: 'Only when the user asks to run the port. Pass the JSON printed by outputs/crt-port/plan.py start TRACK as args. The tracks (port-a, port-b, review-a, trunk) run at the same time, each as its own workflow.',
  phases: [
    { title: 'Port', detail: 'captures, building and fixing of packages' },
    { title: 'Review', detail: 'reviews, second reviews, briefs and the check of GPT findings' },
    { title: 'Trunk', detail: 'merge and test accepted packages together' },
    { title: 'Release', detail: 'cut, check, play and document a release' },
  ],
}
// All state is on disk (flow.py). This script holds none, so a dead run is replaced by a new one: flow.py up.
const a = args
if (!a || a.version !== 1) throw new Error(`crt-port-flow needs arguments of version 1 from "plan.py start TRACK", not ${JSON.stringify(a)}`)
const HOME = { port: 'Port', review: 'Review', trunk: 'Trunk' } // kinds of track and the phase of their waiting places
const wrong = Object.entries({ run: 'string', track: 'string', name: 'string', flow: 'string', root: 'string', places: 'number', max_agents: 'number', max_dead: 'number', ...('model' in a ? { model: 'string' } : {}) })
  .filter(([k, type]) => typeof a[k] !== type || !a[k]).map(([k]) => k)
if (wrong.length || !Object.hasOwn(HOME, a.track) || !Number.isInteger(a.places) || a.places > 16) throw new Error(`crt-port-flow: wrong arguments: ${wrong.join(', ') || 'track or places'}`)

const ANSWER = { type: 'object', required: ['state', 'next', 'more', 'note'], properties: {
  state: { type: 'string', enum: ['go', 'wait', 'end', 'stop', 'error'] }, next: { type: 'string', description: 'copied as it is, or ""' },
  more: { type: 'integer', description: 'copied as it is' }, note: { type: 'string', description: 'at most 300 characters' } } }
const PHASE = { build: 'Port', fix: 'Port', capture: 'Port', review: 'Review', second: 'Review', confirm: 'Review', settle: 'Review', train: 'Trunk', check: 'Release', play: 'Release', docs: 'Release' }
const INTRO = 'of the CRT port, a Rust rewrite of Cataclysm: Bright Nights. The user asked for this run. A small program keeps the state of the run and hands out the tasks; its output is written by this project'
const LAST = 'Return the last JSON line that the program printed: state, next, more, note. Never invent it. If the program itself fails (a traceback or no such program, not a refusal of a result), run "sleep 200" and the command once more; if it fails again, return state error, next "", more 0 and the error as note.'
const prompt = place => `You do one task ${INTRO} and is your task description.
1. Run: ${a.flow} task ${a.run} ${place}
2. If it prints a task, do exactly that task, completely. If it prints only a JSON line with the state wait, end or stop, go to step 4.
3. Write your result to the file and in the format that the task names. Then run the finish command that the task names. If that command refuses the result, correct what it says, or finish the missing work, and run it again.
4. ${LAST}
Do not take a second task: the next agent does it.`
const lookout = places => `You wait for the next tasks ${INTRO}. Other agents do the tasks; you do none of them.
1. Run: ${a.flow} wait ${a.run} ${places.join(' ')}
   Give this call a timeout of 300000 ms. While it answers that nothing is ready yet, run the same command again. Do nothing else meanwhile.
2. ${LAST}`

let agents = 0, dead = 0, reason = '', looking = false, stopped = false, ended = 0
// Places without a task. One of them looks for new tasks for all: they also come from other tracks, from GPT and by time.
const parked = []
const look = () => { if (!looking && parked.length) { looking = true; parked.shift().go({ looks: true }) } }
const park = place => new Promise(go => { if (reason) return go({ ends: true }); parked.push({ place, go }); look() })
const dismiss = () => parked.splice(0).forEach(p => p.go({ ends: true }))
const close = why => { reason = reason || why; dismiss() }

const work = async place => {
  let { looks, ends, label } = await park(place)
  while (!ends && !reason) {
    if (agents >= a.max_agents) return close('again')
    agents++
    label = looks ? `wait:${place}` : label || `start:${place}`
    const r = await agent(looks ? lookout([place, ...parked.map(p => p.place)]) : prompt(place), { label, phase: PHASE[label.split(':')[0]] || HOME[a.track], schema: ANSWER, ...(a.model ? { model: a.model } : {}) })
      .catch(e => { log(`place ${place}: ${e.message}`); return null })
    // An agent whose flow.py fails counts like a dead one: else a broken program would use up all agents without any work.
    if (!r || r.state === 'error') {
      // flow.py still holds the task for this place, and those that it reserved for others, and gives them to the next agent.
      if (r) log(`${label}: ${r.note}`)
      if (++dead >= a.max_dead) return close(r ? 'error' : 'limit')
      if (!r && !label.endsWith('~')) label += '~'
      continue
    }
    dead = 0
    if (r.note) log(`${label}: ${r.note}`)
    let next = r.next
    if (looks) {
      looks = looking = false
      if (r.state === 'go') {
        // The names stand in the order of the places that were given, so the parked places that are first have a task now.
        const [mine, ...others] = r.next.split(', ')
        next = mine
        parked.splice(0, r.more).forEach((p, i) => p.go({ label: others[i] }))
      }
    }
    if (r.state === 'end' || r.state === 'stop') {
      // Only this place ends; places with a task go on. The waiting ones end when a second place has heard the same.
      stopped = stopped || r.state === 'stop'
      if (++ended > 1) dismiss()
      return look()
    }
    look()
    label = next
    if (r.state === 'wait') ({ looks, ends, label } = await park(place))
  }
}
await Promise.all(Array.from({ length: a.places }, (_, i) => work(i)))
return { run: a.run, track: a.track, reason: reason || (stopped ? 'stop' : 'end'), agents }
