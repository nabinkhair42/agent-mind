import { expect, mock, test } from 'claude-code/testing'

// Stands in for Claude Code and for the agentmind program.
function fakes(on, { drop = undefined, status = 'idle' as string | undefined } = {}) {
  const world = { clock: mock.clock(on), queue: [] as object[], runs: [] as string[][], submitted: [] as object[], beats: 0, signs: [] as string[], commands: undefined as string | undefined, ran: [] as object[], refusal: undefined as string | undefined, drop, status }
  mock.env(on, { HOME: '/home/me' })
  on('session.start', () => ({ cwd: '/work' }))
  on('session.id', () => ({ value: 's1' }))
  on('session.info', () => ({ value: world.status === undefined ? {} : { state: { status: world.status } } }))
  on('fs.exists', ($, e) => ({ value: e.path.endsWith('/.agentmind/claude/s1.waiting') && world.queue.length > 0 }))
  on('fs.write', ($, e) => {
    if (e.path.endsWith('/.agentmind/claude/s1.alive')) world.beats++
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
const start = { surface: 'terminal', isInteractive: true, cwd: '/work' }

test('an idle session with nothing waiting starts one program in total', async ($, on) => {
  const world = fakes(on)
  await $.session.start(start)
  await world.clock.advance(60_000)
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
  expect(world.signs).toEqual([])
  await $.session.state({ status: 'waiting', waitingFor: 'permission prompt' })
  expect(world.signs).toEqual(['/home/me/.agentmind/claude/s1.state'])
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

test('AgentMind learns which commands there are, and none is left behind', async ($, on) => {
  const world = fakes(on)
  await $.session.start(start)
  await world.clock.advance(2000)
  expect(JSON.parse(world.commands ?? '')).toEqual([{ name: 'compact', description: 'Shorten it', source: 'builtin' }])
  await $.session.end({ sessionId: 's1', reason: 'other' })
  expect(world.commands).toBe(undefined)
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
