import { expect, mock, test } from 'claude-code/testing'

type Child = { say: (text: string) => void, pieces: string[], heard?: (text: string) => void }

// Stands in for Claude Code and for the agentmind program.
function fakes(on, { drop = undefined, status = 'idle' as string | undefined } = {}) {
  const world = { clock: mock.clock(on), queue: [] as object[], runs: [] as string[][], submitted: [] as object[], beats: 0, signs: [] as string[], wrote: [] as string[][], commands: undefined as string | undefined, ran: [] as object[], refusal: undefined as string | undefined, drop, status, child: undefined as Child | undefined, told: '', opened: [] as string[][], id: 's1', asked: undefined as string[] | undefined, answer: undefined as ((piece: object) => void) | undefined }
  mock.env(on, { HOME: '/home/me' })
  on('session.start', () => ({ cwd: '/work' }))
  on('session.id', () => ({ value: world.id }))
  // Without a child, as with an older agentmind or Claude Code, the mod does the work itself.
  on('process.open', ($, e) => {
    if (e.argv[1] === 'claude-answer') {
      world.asked = e.argv
      return { value: { token: 'asked' as never } }
    }
    if (world.child === undefined) throw new Error('made up')
    world.opened.push(e.argv)
    return { value: { token: 't' as never } }
  })
  on('process.read', async ($, e) => {
    if (e.subject?.argv[1] === 'claude-answer') return { value: await new Promise((said) => { world.answer = said }) as never }
    const child = world.child!
    const text = child.pieces.shift() ?? await new Promise<string>((heard) => { child.heard = heard })
    return { value: { stream: 'stdout', text } }
  })
  on('process.close', ($, e) => {
    if (e.subject?.argv[1] === 'claude-answer') world.answer?.({ exit: { code: null } })
    return { value: undefined }
  })
  on('process.send', ($, e) => {
    world.told += e.text
    return { value: undefined }
  })
  on('turn.start', ($, e) => ({ turnId: e.turnId }))
  on('session.info', () => ({ value: world.status === undefined ? {} : { state: { status: world.status } } }))
  on('fs.exists', ($, e) => ({ value: e.path.endsWith('/.agentmind/claude/s1.waiting') && world.queue.length > 0 }))
  on('fs.write', ($, e) => {
    world.wrote.push([e.path.split('.').at(-1)!, e.text])
    if (e.path.endsWith('/.agentmind/claude/s1.alive') && e.text === 'joins 2') world.beats++
    if (e.path.endsWith('.state')) world.signs.push(e.path)
    if (e.path.endsWith('/.agentmind/claude/s1.commands')) world.commands = e.text
    return { value: undefined }
  })
  on('fs.remove', ($, e) => {
    world.signs = world.signs.filter((path) => path !== e.path)
    if (e.path.endsWith('.commands')) world.commands = undefined
    return { value: undefined }
  })
  on('session.state', ($, e) => ({ status: e.status }))
  on('session.end', ($, e) => ({ sessionId: e.sessionId }))
  on('process.run', ($, e) => {
    world.runs.push(e.argv)
    const next = e.argv[1] === 'claude-next' ? JSON.stringify(world.queue[0]) : ''
    if (e.argv[2] !== undefined && e.argv[3] === 'sent') world.queue.shift()
    return { value: { exitCode: 0, stdout: e.argv[3] === 'dropped' ? 'wait' : next, stderr: '' } }
  })
  on('prompt.submit', ($, e) => {
    world.submitted.push({ text: e.text, asUser: e.origin?.asUser })
    return world.drop === undefined ? { text: e.text } : { drop: world.drop }
  })
  on('command.list', () => ({ value: [{ name: 'compact', description: 'Shorten it', source: 'builtin' }] }))
  on('command.run', ($, e) => {
    world.ran.push({ command: e.command, args: e.args })
    if (world.refusal !== undefined) throw new Error(world.refusal)
    return { text: '' }
  })
  on('turn.complete', () => ({ text: '' }))
  return world
}
// The child of the mod: what it says arrives in pieces that need not be whole lines.
function child(world: { child?: Child }) {
  const made: Child = { pieces: [], say: (text) => {
    const heard = made.heard
    made.heard = undefined
    if (heard) heard(text)
    else made.pieces.push(text)
  } }
  world.child = made
  return made
}
const start = { surface: 'terminal', isInteractive: true, cwd: '/work' }

test('an idle session with nothing waiting starts one program in total', async ($, on) => {
  const world = fakes(on)
  await $.session.start(start)
  await world.clock.advance(58_000)
  expect(world.runs).toEqual([['agentmind', 'help']])
  expect(world.beats).toBe(6)
})

test('only the text typed on this computer is sent as the user', async ($, on) => {
  const world = fakes(on)
  world.queue.push({ id: 1, text: 'mine', asUser: true }, { id: 2, text: 'from Sam', asUser: false })
  await $.session.start(start)
  await world.clock.advance(4000)
  expect(world.submitted).toEqual([{ text: 'mine', asUser: true }, { text: 'from Sam', asUser: undefined }])
  expect(world.runs.slice(1)).toEqual([
    ['agentmind', 'claude-next', 's1'], ['agentmind', 'claude-done', '1', 'sent'],
    ['agentmind', 'claude-next', 's1'], ['agentmind', 'claude-done', '2', 'sent'],
  ])
})

test('a busy session is left alone', async ($, on) => {
  const world = fakes(on, { status: 'busy' })
  world.queue.push({ id: 1, text: 'later', asUser: true })
  await $.session.start(start)
  await world.clock.advance(20_000)
  expect(world.runs).toHaveLength(1)
  world.status = 'idle'
  await world.clock.advance(2000)
  expect(world.submitted).toHaveLength(1)
})

test('a session that does not say what it does is not offered for sending', async ($, on) => {
  const world = fakes(on)
  world.status = undefined
  world.queue.push({ id: 1, text: 'later', asUser: true })
  await $.session.start(start)
  await world.clock.advance(20_000)
  expect(world.beats).toBe(0)
  world.status = 'idle'
  await world.clock.advance(10_000)
  expect(world.beats).toBe(1)
  expect(world.submitted).toHaveLength(1)
})

test('AgentMind gets a sign when the session does something else, and none is left behind', async ($, on) => {
  const world = fakes(on)
  await $.session.start(start)
  await world.clock.advance(2000)
  // No event says that it is idle at first.
  expect(world.wrote).toContainEqual(['state', 'idle'])
  await $.session.state({ status: 'waiting', waitingFor: 'permission prompt' })
  expect(world.wrote.at(-1)).toEqual(['state', 'waiting'])
  expect(world.signs).toContain('/home/me/.agentmind/claude/s1.state')
  await $.session.end({ sessionId: 's1', reason: 'other' })
  expect(world.signs).toEqual([])
})

test('after a Stop it asks again only when a turn has completed', async ($, on) => {
  const drop = 'the session was stopped and nobody has sent input since'
  const world = fakes(on, { drop })
  world.queue.push({ id: 1, text: 'one', asUser: true })
  await $.session.start(start)
  await world.clock.advance(20_000)
  expect(world.submitted).toHaveLength(1)
  expect(world.runs.at(-1)).toEqual(['agentmind', 'claude-done', '1', 'dropped', drop])
  world.drop = undefined
  await $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 0, isAborted: false })
  await world.clock.advance(2000)
  expect(world.submitted).toHaveLength(2)
})

test('a stop or an error is told before the next follow-up is asked for, and that of a helper is not', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(1)
  const end = { turnId: 't', answer: '', durationMs: 0, isAborted: false }
  await $.turn.complete({ ...end, reason: 'error', agentId: 'a1' })
  await $.turn.complete({ ...end, reason: 'answer' })
  expect(world.runs).toEqual([])
  await $.turn.complete({ ...end, reason: 'error' })
  world.queue.push({ id: 1, text: 'one', asUser: true })
  said.say('look\n')
  await world.clock.advance(1)
  expect(world.runs.slice(0, 2)).toEqual([['agentmind', 'claude-ended', 's1', 'error'], ['agentmind', 'claude-next', 's1']])
})

test('AgentMind learns which commands there are, and none is left behind', async ($, on) => {
  const world = fakes(on)
  await $.session.start(start)
  await world.clock.advance(2000)
  expect(JSON.parse(world.commands ?? '')).toEqual([{ name: 'compact', description: 'Shorten it', source: 'builtin' }])
  await $.session.end({ sessionId: 's1', reason: 'other' })
  expect(world.commands).toBe(undefined)
})

test('AgentMind learns how large the context window is, once for each size', async ($, on) => {
  const world = fakes(on)
  let window = 200000
  on('session.usage', () => ({ value: { startedAt: 0, context: { window }, rateLimits: [] } }))
  await $.session.start(start)
  await world.clock.advance(30000)
  window = 1000000
  await world.clock.advance(30000)
  expect(world.runs.filter(([, name]) => name === 'claude-window')).toEqual([['agentmind', 'claude-window', 's1', '200000'], ['agentmind', 'claude-window', 's1', '1000000']])
})

test('AgentMind learns what is left of the subscription after an answer, and only when it changed', async ($, on) => {
  const world = fakes(on)
  let percentUsed = 61.2
  on('session.usage', () => ({ value: { startedAt: 0, context: { window: 200000 }, rateLimits: [{ kind: 'five_hour', percentUsed, resetsAt: '2026-01-02T14:05:00.000Z' }, { kind: 'seven_day', percentUsed: 31 }] } }))
  const told = () => world.runs.filter(([, name]) => name === 'claude-limits').map((argv) => argv.slice(2).join(' '))
  const turn = async () => {
    await $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 0, isAborted: false })
    await world.clock.advance(20000)
  }
  await $.session.start(start)
  await world.clock.advance(20000)
  expect(told()).toEqual([]) // What a session knows before its first answer can be old.
  await turn()
  percentUsed = 61.9
  await turn()
  percentUsed = 62
  await turn()
  const rest = '2026-01-02T14:05:00.000Z seven_day 31 -'
  expect(told()).toEqual([`five_hour 61 ${rest}`, `five_hour 62 ${rest}`])
})

test('a command is run as one, and a refused one says why', async ($, on) => {
  const world = fakes(on)
  world.queue.push({ id: 1, text: '/compact keep names', asUser: true, command: 'compact', args: 'keep names' })
  await $.session.start(start)
  await world.clock.advance(2000)
  expect(world.ran).toEqual([{ command: 'compact', args: 'keep names' }])
  expect(world.submitted).toEqual([])
  expect(world.runs.at(-1)).toEqual(['agentmind', 'claude-done', '1', 'sent'])
  world.refusal = 'no such command'
  world.queue.push({ id: 2, text: '/gone', asUser: true, command: 'gone', args: '' })
  await world.clock.advance(2000)
  expect(world.runs.at(-1)?.slice(0, 4)).toEqual(['agentmind', 'claude-done', '2', 'dropped'])
})

test('the child says when to look, and nothing else is started', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  await $.session.start(start)
  said.say('be')
  said.say('at\n')
  await world.clock.advance(20_000)
  expect(world.opened).toEqual([['agentmind', 'claude-follow', 's1']])
  expect([world.beats, world.runs]).toEqual([1, []])
  world.queue.push({ id: 1, text: 'one', asUser: true })
  said.say('look\n')
  await world.clock.advance(1)
  expect(world.submitted).toEqual([{ text: 'one', asUser: true }])
  expect(world.runs[0]).toEqual(['agentmind', 'claude-next', 's1'])
})

test('a running turn gets only what is meant for it, and the next one goes when it ends', async ($, on) => {
  const world = fakes(on, { status: 'busy' })
  const said = child(world)
  await $.session.start(start)
  world.queue.push({ id: 1, text: 'now', asUser: true, now: true })
  said.say('beat\nlook\n')
  await world.clock.advance(1)
  expect(world.runs[0]).toEqual(['agentmind', 'claude-next', 's1', 'busy'])
  expect(world.submitted).toEqual([{ text: 'now', asUser: true }]) // Claude Code does not tell a test of `wait: false`.
  world.queue.push({ id: 2, text: 'later', asUser: true })
  said.say('again\n')
  await world.clock.advance(1)
  expect(world.submitted).toHaveLength(1)
  world.status = 'idle'
  await $.session.state({ status: 'idle' })
  await world.clock.advance(1)
  expect(world.submitted[1]).toEqual({ text: 'later', asUser: true })
})

test('after /clear the new session gets a child of its own', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(2000)
  world.id = 's2'
  said.say('beat\n')
  await world.clock.advance(4000)
  expect(world.opened.map((argv) => argv[2])).toEqual(['s1', 's2'])
})

test('a page hears the turn from the beginning of the present answer, and nothing after it is closed', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  const told = () => world.told.split('\n').filter(Boolean).map((line) => JSON.parse(line))
  let go = () => {}
  on('turn.step', async function* ($, e) {
    yield { kind: 'thinking', index: 0, text: 'made ' }
    await new Promise<void>((resolve) => { go = resolve })
    yield { kind: 'thinking', index: 0, text: 'up' }
    yield { kind: 'stop', stopReason: 'end_turn', usage: null }
    return { turnId: e.turnId, index: e.index, answer: '', toolUses: [], stopReason: 'end_turn', usage: null } as never
  })
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(1)
  await $.turn.start({ turnId: 't', text: 'x' })
  const step = { turnId: 't', index: 0, model: 'm', messageCount: 1 }
  const answer = (async () => { const pieces = []; for await (const piece of $.turn.step(step)) pieces.push(piece); return pieces })()
  await world.clock.advance(1)
  expect(told()).toEqual([])
  said.say('live\n')
  await world.clock.advance(1)
  expect(told().map(({ kind, text }) => text ?? kind)).toEqual(['rested', 'began', 'step', 'made '])
  go()
  expect((await answer).length).toBe(3)
  await world.clock.advance(1)
  expect(told().slice(4).map(({ kind, text }) => text ?? kind)).toEqual(['up', 'stop'])
  said.say('quiet\n')
  await world.clock.advance(1)
  await $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 0, isAborted: false })
  await world.clock.advance(1)
  expect(told()).toHaveLength(6)
})

test('what auto mode blocked is told to a page, also to one that opens after the turn, and nothing is changed', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  on('classic.PermissionDenied', () => ({}))
  const told = () => world.told.split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter(({ kind }) => kind === 'blocked')
  const denied = { tool_name: 'Bash', tool_input: { command: 'make' }, tool_use_id: 'b1', reason: 'It looks risky' }
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(1)
  await $.turn.start({ turnId: 't', text: 'x' })
  expect(await $.classic.PermissionDenied(denied)).toEqual({})
  await $.turn.complete({ turnId: 't', reason: 'answer', answer: '', durationMs: 0, isAborted: false })
  expect(told()).toEqual([])
  said.say('live\n')
  await world.clock.advance(1)
  expect(told()).toEqual([{ kind: 'blocked', id: 'b1', name: 'Bash', input: { command: 'make' }, reason: 'It looks risky' }])
  await $.classic.PermissionDenied(denied)
  await world.clock.advance(1)
  expect(told()).toHaveLength(2)
  await $.turn.start({ turnId: 'u', text: 'y' })
  said.say('quiet\nlive\n')
  await world.clock.advance(1)
  expect(told()).toHaveLength(2)
  expect(world.submitted).toEqual([])
})

test('a model that is chosen in AgentMind goes with each step, until the person changes it in Claude Code', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  const kept = new Map<string, unknown>()
  on('state.get', ($, e) => ({ value: { value: e.key === 'mode' ? (world.ran.length > 0 ? 'plan' : 'default') : kept.get(e.key), version: 1 } }) as never)
  on('state.set', ($, e) => { kept.set(e.key, e.value); return { value: undefined } as never })
  const sent: object[] = []
  on('turn.step', async function* ($, e) {
    sent.push({ model: e.model, effort: e.effort })
    yield { kind: 'stop', stopReason: 'end_turn', usage: null }
    return { turnId: e.turnId, index: e.index, answer: '', toolUses: [], stopReason: 'end_turn', usage: null } as never
  })
  const step = async (more: object) => {
    for await (const _ of $.turn.step({ turnId: 't', index: 0, model: 'own', messageCount: 1, ...more } as never));
    return sent.at(-1)
  }
  const give = async (words: object) => {
    world.queue.push({ id: 1, text: 'x', asUser: true, now: false, ...words })
    said.say('look\n')
    await world.clock.advance(2)
  }
  await $.session.start(start)
  said.say('live\n')
  await world.clock.advance(1)
  expect(await step({})).toEqual({ model: 'own', effort: undefined })
  expect(world.told).toContain('"turn":"t"')
  await give({ model: 'opus', effort: 'high', mode: null })
  expect(await step({})).toEqual({ model: 'opus', effort: 'high' })
  expect(await step({ agentId: 'a1' })).toEqual({ model: 'own', effort: undefined })
  await give({ effort: 'low', model: null })
  expect(await step({})).toEqual({ model: 'opus', effort: 'low' })
  expect(await step({ model: 'other' })).toEqual({ model: 'other', effort: 'low' })
  await give({ mode: 'plan' })
  expect(world.ran).toEqual([{ command: 'plan', args: '' }])
  expect(world.submitted).toHaveLength(3)
})

test('a stop names the running turn, and Claude Code is asked for that one only', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  const stopped: string[] = []
  on('turn.abort', ($, e) => {
    stopped.push(e.turnId)
    if (e.turnId !== 't2') throw new Error('another turn runs')
    return { value: undefined }
  })
  await $.session.start(start)
  said.say('live\n')
  await world.clock.advance(1)
  await $.turn.start({ turnId: 'helper', text: 'x', agentId: 'a1' })
  await $.turn.start({ turnId: 't2', text: 'x' })
  await world.clock.advance(1)
  expect(world.told).toContain('"turn":"t2"')
  expect(world.told).not.toContain('helper')
  said.say('stop t1\nstop t2\n')
  await world.clock.advance(1)
  expect(stopped).toEqual(['t1', 't2'])
  // The child is still heard after a refusal.
  said.say('quiet\nlive\n')
  await world.clock.advance(1)
  expect(world.told.match(/rested/g)).toHaveLength(2)
})

test('a stop is confirmed when the turn is over, and what it left in the background ends too', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  const ended: unknown[] = []
  // As Claude Code 2.1.358 answers for a command that a stop of a mod cut off.
  on('tool.call', ($, e) => {
    if (e.tool === 'TaskStop') ended.push((e as { task_id?: string }).task_id)
    return { result: e.tool === 'Bash' ? { stdout: '', stderr: '', interrupted: false, backgroundTaskId: 'b1', backgroundedByTurnAbort: true } : {} } as never
  })
  on('turn.abort', ($, e) => {
    if (e.turnId !== 't2') throw new Error('another turn runs')
    return { value: undefined }
  })
  const stopped = () => world.wrote.filter(([name]) => name === 'stopped').map(([, text]) => text)
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(1)
  expect(world.wrote).toContainEqual(['state', 'idle'])
  await $.session.state({ status: 'busy' })
  expect(world.wrote).toContainEqual(['state', 'busy'])
  await $.turn.start({ turnId: 't2', text: 'x' })
  said.say('stop t1\nstop t2\n')
  await world.clock.advance(1)
  expect(stopped()).toEqual(['t1']) // It was over before.
  await $.tool.call({ tool: 'Bash', command: 'made up' } as never)
  expect(ended).toEqual([])
  await $.turn.complete({ turnId: 't2', reason: 'aborted', answer: '', durationMs: 0, isAborted: true })
  await world.clock.advance(1)
  expect(ended).toEqual(['b1'])
  expect(stopped()).toEqual(['t1', 't2'])
})

test('the word of Claude Code itself is told when it changes, and its line stays as it is', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  const told = () => world.told.split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter(({ kind }) => kind === 'word').map(({ text }) => text)
  const drawn: object[] = []
  on('ui.render', ($, e) => {
    drawn.push(e.props)
    const { Text } = $.ui.resolve(e)
    return Text({ children: 'engine' })
  })
  const line = async (props: object, requestId = 'main') => {
    const ui = await $.ui.mount({ plugin: 'agentmind', surface: 'terminal', component: 'Spinner', requestId, props: { word: 'Calculating', message: null, suffix: '…', mode: 'thinking', ...props } } as never)
    await ui.unmount()
  }
  await $.session.start(start)
  said.say('beat\n')
  await world.clock.advance(1)
  await $.turn.start({ turnId: 't', text: 'x' })
  await line({})
  await line({ word: 'Baking' }, 'a1')
  await world.clock.advance(1)
  expect(told()).toEqual([])
  said.say('live\n')
  await world.clock.advance(1)
  expect(told()).toEqual(['Calculating…'])
  await line({ mode: 'responding' })
  await line({ message: 'Compacting…' })
  await world.clock.advance(1)
  expect(told()).toEqual(['Calculating…', 'Compacting…'])
  expect(drawn).toContainEqual({ word: 'Calculating', message: null, suffix: '…', mode: 'thinking' })
  // The next turn has a word of its own, also when it is the same one.
  await $.turn.start({ turnId: 't2', text: 'x' })
  await line({ message: 'Compacting…' })
  await world.clock.advance(1)
  expect(told()).toHaveLength(3)
})

test('a question of Claude Code is answered from AgentMind, or there, whichever comes first', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  on('classic.PermissionRequest', () => ({}))
  await $.session.start(start)
  said.say('beat\nlive\n')
  await world.clock.advance(1)
  const suggestions = [{ type: 'addRules', rules: [{ toolName: 'Bash', ruleContent: 'ls *' }], behavior: 'allow', destination: 'localSettings' }]
  const ask = () => $.classic.PermissionRequest({ tool_name: 'Bash', tool_input: { command: 'ls' }, permission_suggestions: suggestions })
  const told = () => world.told.split('\n').filter(Boolean).map((line) => JSON.parse(line)).filter(({ kind }) => kind === 'asks' || kind === 'answered')
  // AgentMind makes the whole decision, and the mod only passes it on.
  const all = { behavior: 'allow', updatedPermissions: [{ ...suggestions[0], destination: 'session' }] }
  for (const [answer, decision] of [[JSON.stringify(all), all], ['help', undefined]] as const) {
    world.told = ''
    const result = ask()
    await world.clock.advance(1)
    const [{ kind, id, ...asked }] = told()
    expect(world.asked).toEqual(['agentmind', 'claude-answer', 's1', id, 'whole'])
    expect(asked).toEqual({ name: 'Bash', input: { command: 'ls' }, suggestions, desktop: false })
    expect(world.told).toContain(`${JSON.stringify(asked)}\n`)
    // A long one comes in pieces.
    world.answer!({ stream: 'stdout', text: answer.slice(0, 3) })
    await world.clock.advance(1)
    world.answer!({ stream: 'stdout', text: `${answer.slice(3)}\n` })
    expect((await result).decision).toEqual(decision)
    expect(told()[1]).toEqual({ kind: 'answered', id })
  }
  const result = ask()
  await world.clock.advance(1)
  await $.session.state({ status: 'waiting', waitingFor: 'permission prompt' })
  await $.session.state({ status: 'busy' })
  expect((await result).decision).toBe(undefined)
})

test('a turn that ran before the mod was there gets its name, also while it waits for an answer', async ($, on) => {
  const world = fakes(on, { status: 'waiting' })
  const said = child(world)
  on('turn.abort', () => ({ deny: 'the running turn is 07e48581-4e27-4215-a950-d59b41b012c9 (asked for none)' }) as never)
  await $.session.start(start)
  await world.clock.advance(1)
  said.say('beat\nlive\n')
  await world.clock.advance(1)
  expect(world.told).toContain('"turn":"07e48581-4e27-4215-a950-d59b41b012c9"')
})

test('one command in the background ends by its name, and a failure is not confirmed', async ($, on) => {
  const world = fakes(on)
  const said = child(world)
  on('tool.call', (_$, e) => {
    if ((e as { task_id?: string }).task_id !== 'b1') throw new Error('No task found')
    return { result: {} } as never
  })
  await $.session.start(start)
  said.say('beat\nstop task-b1\nstop task-b2\n')
  await world.clock.advance(1)
  expect(world.wrote.filter(([name]) => name === 'stopped').map(([, text]) => text)).toEqual(['ended b1'])
})

test('what goes on in the background after a turn is told, and nothing once the session is over', async ($, on) => {
  const world = fakes(on)
  on('classic.Stop', () => ({}))
  await $.session.start(start)
  await world.clock.advance(2000)
  const tasks = [{ id: 'b1', type: 'shell', status: 'running', description: 'Run all tests', command: 'cargo test' }]
  const told = () => world.wrote.filter(([name]) => name === 'tasks').map(([, text]) => JSON.parse(text))
  await $.classic.Stop({ stop_hook_active: false, background_tasks: tasks })
  await $.classic.Stop({ stop_hook_active: false, background_tasks: [] })
  expect(told()).toEqual([tasks, []])
})
