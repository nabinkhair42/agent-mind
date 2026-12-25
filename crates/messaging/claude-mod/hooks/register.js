// JavaScript only because Claude Code requires it. Every decision about a message is made in Rust (crates/messaging).
let beats = 0
let isReady = false // The agentmind program was found.
let isFollowed = false // Its child says when there is something to do.
let isSending = false
let isWaiting = false // A follow-up waits for the end of this turn.
let listed = '' // The commands AgentMind knows of.
let page // The token of the child while a page of AgentMind follows this session.
let turn = [] // What the running turn told since its present answer began, for a page that opens in the middle.
let shown = '' // What Claude Code's own line says while the turn runs.
let passed = Promise.resolve() // One piece after the other.
let ended = Promise.resolve() // AgentMind knows how the last turn ended.
let isPaused = false // Claude Code refuses prompts after a Stop, until the user's next turn.

async function signal($, session, name) {
  // Git Bash can set HOME to another folder, so ask for the one agentmind uses on Windows first.
  const home = (await $.env.get('USERPROFILE')) ?? (await $.env.get('HOME'))
  const folder = (await $.env.get('AGENTMIND_HOME')) ?? `${home}/.agentmind`
  return `${folder}/claude/${session}.${name}`
}

// Tells an open page what the turn does. Nothing here waits for it, so the answer is not held up.
function tell($, told) {
  turn.push(told)
  if (page !== undefined) pass($, [told])
}

function pass($, told) {
  const token = page
  const text = told.map((one) => `${JSON.stringify(one)}\n`).join('')
  passed = passed.then(() => $.process.send({ token, text })).catch(() => {})
}

// One child says `beat` every ten seconds, `look` when the queue has something new, and `again` while something waits.
// `live` and `quiet` say whether a page follows the session, and `stop` names the turn that a person wants to end.
async function follow($, program) {
  const session = await $.session.id()
  const { token } = await $.process.open({ argv: [program, 'claude-follow', session] })
  try {
    for (let rest = ''; ; ) {
      const piece = await $.process.read({ token })
      if (piece.exit) return
      if (piece.stream !== 'stdout') continue
      const lines = (rest + piece.text).split('\n')
      rest = lines.pop()
      // After /clear this is another session, and needs another child.
      if ((await $.session.id()) !== session) {
        beats = 0
        return
      }
      for (const line of lines) {
        if (line.startsWith('stop ')) {
          // Claude Code refuses when another turn runs by now, and then there is nothing to do.
          void $.turn.abort({ turnId: line.slice(5) }).catch(() => {})
          continue
        }
        // An older agentmind prints its help instead.
        if (!['beat', 'look', 'again', 'live', 'quiet'].includes(line)) return
        isReady = isFollowed = true
        if (line === 'live' || line === 'quiet') {
          page = line === 'live' ? token : undefined
          if (page !== undefined) pass($, [{ kind: 'rested' }, ...turn])
          continue
        }
        // Not awaited: a prompt can take until the end of a turn, and the beat must go on.
        void (line === 'beat' ? beat($, session) : look($, program, session, line === 'look')).catch(() => {})
      }
    }
  } finally {
    isFollowed = false
    page = undefined
    await $.process.close({ token }).catch(() => {})
  }
}

// Starts the child, and does its work while there is none: then it looks for one small file every two seconds, and
// starts a program only when that file is there.
async function tick($, program) {
  if (isFollowed) return
  const turn = beats++
  if (turn % 30 === 0) void follow($, program).catch(() => {})
  // By then a child that works has said something.
  if (turn % 30 === 1 && !isReady) isReady = (await $.process.run([program, 'help'])).exitCode === 0
  if (!isReady) return
  const session = await $.session.id()
  if (turn % 5 === 1) await beat($, session)
  if (await $.fs.exists(await signal($, session, 'waiting'))) await look($, program, session)
}

// AgentMind offers "send" only for sessions whose file was written in the last 30 seconds.
async function beat($, session) {
  // Without it nothing could ever be sent, as in Claude Code before 2.1.333.
  if ((await $.session.info()).state === undefined) return
  await $.fs.write(await signal($, session, 'alive'), 'joins') // It can write into a running turn.
  await tellCommands($, session).catch(() => {}) // Without them only commands cannot be sent.
}

// While a turn runs, only something new can be meant for it.
async function look($, program, session, isNew = false) {
  if (isSending || isPaused) return
  isSending = true
  try {
    const status = (await $.session.info()).state?.status
    isWaiting = status !== 'idle'
    if (isWaiting && !(isNew && status === 'busy')) return
    await ended
    const { stdout } = await $.process.run([program, 'claude-next', session, ...(isWaiting ? ['busy'] : [])])
    if (stdout.trim() !== '') isPaused = await submit($, program, JSON.parse(stdout))
  } finally {
    isSending = false
  }
}

async function tellCommands($, session) {
  const now = JSON.stringify((await $.command.list()).map(({ name, description, source }) => ({ name, description, source })))
  if (now === listed) return
  await $.fs.write(await signal($, session, 'commands'), now)
  listed = now
}

async function submit($, program, { id, text, asUser, now, command, args }) {
  let outcome
  try {
    if (command) {
      await $.command.run({ command, args })
      outcome = ['sent']
    } else {
      // With `wait: false` the agent reads it after its present step. Nothing is cut off.
      const { drop } = await $.prompt.submit({ text, ...(asUser ? { asUser } : {}), ...(now ? { wait: false } : {}) })
      outcome = drop === undefined ? ['sent'] : ['dropped', drop]
    }
  } catch (error) {
    // A command that Claude Code does not run is refused with an error.
    outcome = [command ? 'dropped' : 'unknown', String(error?.message ?? error)]
  }
  const { stdout } = await $.process.run([program, 'claude-done', String(id), ...outcome])
  return stdout.trim() === 'wait'
}

export function register(on, options) {
  on('session.start', async ($, e, next) => {
    $.clock.every(2000, () => tick($, options.program))
    void tick($, options.program).catch(() => {})
    return next(e)
  })
  on('turn.start', async ($, e, next) => {
    if (e.agentId === undefined) {
      turn = []
      shown = ''
      // AgentMind offers a stop only for a turn whose name it knows.
      tell($, { kind: 'began', at: await $.clock.now(), turn: e.turnId })
    }
    return next(e)
  })
  on('turn.step', async function* ($, e, next) {
    if (e.agentId !== undefined) return yield* next(e)
    turn = turn.filter(({ kind }) => kind === 'began' || kind === 'word')
    tell($, { kind: 'step', step: e.index })
    const answer = next(e)
    for await (const piece of answer) {
      const { kind, index, text, id, name, json } = piece
      if (['thinking', 'text', 'tool', 'input', 'stop'].includes(kind)) tell($, { kind, index, text, id, name, json })
      yield piece
    }
    // Its words are in the transcript now.
    turn = turn.filter(({ kind }) => kind !== 'thinking' && kind !== 'text')
    return await answer.result
  })
  // The line that Claude Code draws while it works. A sub-agent has one of its own, and nothing here changes any.
  on('ui.render', { component: 'Spinner' }, ($, e, next) => {
    const { word, message, suffix } = e.props
    const text = message ?? word
    const line = /(…|\.\.\.)$/.test(text) ? text : `${text}${suffix ?? ''}`
    if (e.requestId === 'main' && line !== shown) {
      shown = line
      turn = turn.filter(({ kind }) => kind !== 'word')
      tell($, { kind: 'word', text: line })
    }
    return next(e)
  })
  on('turn.complete', async ($, e, next) => {
    if (e.agentId === undefined) {
      tell($, { kind: 'over' })
      turn = []
      isPaused = false
      // After a stop or an error the follow-ups wait for the person, so AgentMind hears of it before the next one.
      if (isReady && e.reason !== 'answer') {
        ended = $.session.id().then((session) => $.process.run([options.program, 'claude-ended', session, e.reason])).catch(() => {})
      }
    }
    return next(e)
  })
  // Only a sign that AgentMind should look now. What the session does, it asks `claude agents --json`.
  on('session.state', async ($, e, next) => {
    const session = await $.session.id()
    if (isReady) await $.fs.write(await signal($, session, 'state'), '').catch(() => {})
    const result = await next(e)
    if (isWaiting && e.status === 'idle') void look($, options.program, session).catch(() => {})
    return result
  })
  on('session.end', async ($, e, next) => {
    listed = ''
    turn = []
    for (const name of ['alive', 'state', 'commands']) await $.fs.remove(await signal($, e.sessionId, name)).catch(() => {})
    return next(e)
  })
}
