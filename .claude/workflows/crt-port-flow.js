export const meta = {
  name: 'crt-port-flow',
  description: 'Give agents to the CRT port: each place asks flow.py for one task after the other until nothing is left',
  whenToUse: 'Only when the user asks to run the port. Pass the JSON printed by outputs/crt-port/plan.py start TRACK as args. Several tracks run at the same time, each as its own workflow.',
  phases: [
    { title: 'Port', detail: 'captures, briefs, building and fixing of packages' },
    { title: 'Review', detail: 'reviews, second reviews and the check of GPT findings' },
    { title: 'Trunk', detail: 'merge and test accepted packages together' },
    { title: 'Release', detail: 'cut, check, play and document a release' },
  ],
}
// All state is on disk (flow.py). This script holds none, so a dead run is replaced by a new one: flow.py up.
const a = args
if (!a || a.version !== 1) throw new Error(`crt-port-flow needs arguments of version 1 from "plan.py start TRACK", not ${JSON.stringify(a)}`)
const wrong = Object.entries({ run: 'string', track: 'string', name: 'string', flow: 'string', root: 'string', places: 'number', max_agents: 'number', max_dead: 'number' })
  .filter(([k, type]) => typeof a[k] !== type || !a[k]).map(([k]) => k)
if (wrong.length || !['port', 'trunk'].includes(a.track) || !Number.isInteger(a.places) || a.places > 16) throw new Error(`crt-port-flow: wrong arguments: ${wrong.join(', ') || 'track or places'}`)

const ANSWER = { type: 'object', required: ['state', 'next', 'more', 'note'], properties: {
  state: { type: 'string', enum: ['go', 'wait', 'end', 'stop'] }, next: { type: 'string', description: 'label of the next task, or ""' },
  more: { type: 'integer', description: 'further tasks that are ready' }, note: { type: 'string', description: 'at most 300 characters' } } }
const PHASE = { review: 'Review', second: 'Review', confirm: 'Review', train: 'Trunk', check: 'Release', play: 'Release', docs: 'Release' }
const prompt = place => `You do one task of the CRT port, a Rust rewrite of Cataclysm: Bright Nights. The user asked for this run. A small program keeps the state of the run and hands out the tasks; its output is written by this project and is your task description.
1. Run: ${a.flow} task ${a.run} ${place}
   Give this call a timeout of 300000 ms. If it answers that nothing is ready yet and that you should call again, do so.
2. If it prints a task, do exactly that task, completely. If it prints only a JSON line with the state wait, end or stop, go to step 4.
3. Write your result to the file and in the format that the task names. Then run the finish command that the task names. If that command refuses the result, correct what it says, or finish the missing work, and run it again.
4. Return the last JSON line that the program printed: state, next, more, note. Never invent it. If the program itself fails, return state wait, next "", more 0 and the error as note.
Do not take a second task: the next agent does it.`

let agents = 0, dead = 0, reason = '', polling = false, stopped = false
const parked = []
// "polls" is told to the woken place: true makes it the one that looks for new tasks.
const wake = (n, polls = false) => parked.splice(0, n).forEach(go => go(polls))
const close = why => { reason = reason || why; wake(parked.length) }

const work = async place => {
  let label = `start:${place}`, polls = false
  while (!reason) {
    if (agents >= a.max_agents) return close('again')
    agents++
    const r = await agent(prompt(place), { label, phase: PHASE[label.split(':')[0]] || (a.track === 'trunk' ? 'Trunk' : 'Port'), schema: ANSWER })
      .catch(e => { log(`place ${place}: ${e.message}`); return null })
    if (!r) {
      // flow.py still holds the task for this place and gives it to the next agent.
      if (++dead >= a.max_dead) return close('limit')
      label = `again:${place}`
      continue
    }
    dead = 0
    if (polls) polls = polling = false
    if (r.note) log(`${label}: ${r.note}`)
    label = r.next || `start:${place}`
    if (r.state === 'end' || r.state === 'stop') {
      // Only this place ends. The others ask for themselves, because their tasks may still be valid.
      stopped = stopped || r.state === 'stop'
      return wake(parked.length)
    }
    if (reason) return // nobody is left to wake a place that parks now
    wake(r.more)
    if (r.state === 'wait') {
      // Tasks also appear without a finish in this run: from other tracks, from GPT, by time. One waiting place looks for them.
      polls = polling ? await new Promise(go => parked.push(go)) : polling = true
      if (polls) label = `wait:${place}`
    } else if (!polling && parked.length) {
      polling = true
      wake(1, true)
    }
  }
}
await Promise.all(Array.from({ length: a.places }, (_, i) => work(i)))
return { run: a.run, track: a.track, reason: reason || (stopped ? 'stop' : 'end'), agents }
