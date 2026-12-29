// JavaScript only because Claude Code requires it. Every decision about a message is made in Rust (crates/messaging).
let beats = 0
let isReady = false // The agentmind program was found.
let isFollowed = false // Its child says when there is something to do.
let isSending = false
let isWaiting = false // A follow-up waits for the end of this turn.
let listed = '' // The commands AgentMind knows of.
let sized = '' // The session and the size of its context window that AgentMind knows of.
let isRead = false // An answer came since AgentMind heard what is left of the subscription.
let left = '' // What it heard then.
let page // The token of the child while a page of AgentMind follows this session.
let turn = [] // What the running turn told since its present answer began, for a page that opens in the middle.
let blocked = [] // The last thing that auto mode blocked, until the next turn begins.
let shown = '' // What Claude Code's own line says while the turn runs.
let passed = Promise.resolve() // One piece after the other.
let ended = Promise.resolve() // AgentMind knows how the last turn ended.
let over
let isOver = new Promise((resolve) => { over = resolve })
let behind = [] // The commands of the turn that a stop from here did not end.
let does = '' // What AgentMind knows that the session does. Empty before anybody said it.
let isOurs // AgentMind itself runs this session, and hears and asks everything through its input and output.
const asking = new Set() // The children that each wait for an answer to a question of Claude Code.
let isPaused = false // Claude Code refuses prompts after a Stop, until the user's next turn.
// The model and the effort that the person chose in AgentMind. It lasts longer than this module, which can be loaded again.
const choice = { plugin: 'agentmind', key: 'choice' }

async function signal($, session, name) {
  // Git Bash can set HOME to another folder, so ask for the one agentmind uses on Windows first.
  const home = (await $.env.get('USERPROFILE')) ?? (await $.env.get('HOME'))
  const folder = (await $.env.get('AGENTMIND_HOME')) ?? `${home}/.agentmind`
  return `${folder}/claude/${session}.${name}`
}

async function ours($) {
  isOurs ??= (await $.env.get('AGENTMIND_LINE')) !== undefined
  return isOurs
}

// Nothing waits for it, so the answer is not held up.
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
        if (line.startsWith('stop task-')) {
          void endTask($, session, line.slice(10)).catch(() => {})
          continue
        }
        if (line.startsWith('stop ')) {
          void stop($, session, line.slice(5)).catch(() => {})
          continue
        }
        // An older agentmind prints its help instead.
        if (!['beat', 'look', 'again', 'live', 'quiet'].includes(line)) return
        isReady = isFollowed = true
        if (line === 'live' || line === 'quiet') {
          page = line === 'live' ? token : undefined
          if (page !== undefined) pass($, [{ kind: 'rested' }, ...turn, ...blocked])
          continue
        }
        // Not awaited: a prompt can take until the end of a turn, and the beat must go on.
        void (line === 'beat' ? beat($, program, session) : look($, program, session, line === 'look')).catch(() => {})
      }
    }
  } finally {
    isFollowed = false
    page = undefined
    await $.process.close({ token }).catch(() => {})
  }
}

// Without a word from here AgentMind asks Claude Code whether the turn still runs.
async function stop($, session, turnId) {
  const itsEnd = isOver
  try {
    await $.turn.abort({ turnId })
    await itsEnd
  } catch (error) {
    // Claude Code refuses when another turn runs by now, or none.
    if (turn.some((told) => told.turn === turnId)) throw error
  }
  // Claude Code only puts these into the background. After Escape there it ends them.
  for (const id of behind.splice(0)) await $.tool.call({ tool: 'TaskStop', task_id: id }).catch(() => {})
  await $.fs.write(await signal($, session, 'stopped'), turnId)
}

// Without a word from here the command goes on, and AgentMind says so.
async function endTask($, session, id) {
  await $.tool.call({ tool: 'TaskStop', task_id: id })
  await $.fs.write(await signal($, session, 'stopped'), `ended ${id}`)
}

// The list of Claude Code calls a session busy as long as a command runs in the background.
async function tellState($, session, status) {
  does = status
  await $.fs.write(await signal($, session, 'state'), status)
}

// Starts the child, and does its work while there is none: then it looks for one small file every two seconds, and
// starts a program only when that file is there.
async function tick($, program) {
  if (isFollowed) return
  const turn = beats++
  if (await ours($)) {
    // Only this can say what Claude Code tells nobody else.
    if (turn % 5 !== 1) return
    await tellSize($, program, await $.session.id()).catch(() => {})
    return tellLimits($, program).catch(() => {})
  }
  if (turn % 30 === 0) void follow($, program).catch(() => {})
  // By then a child that works has said something.
  if (turn % 30 === 1 && !isReady) isReady = (await $.process.run([program, 'help'])).exitCode === 0
  if (!isReady) return
  const session = await $.session.id()
  if (turn % 5 === 1) await beat($, program, session)
  if (await $.fs.exists(await signal($, session, 'waiting'))) await look($, program, session)
}

// Without the name of its turn a session cannot be stopped, and one that was loaded in the middle of a turn missed it. This
// may be a turn that waits for an answer, with no step to come. Claude Code names it when it refuses to stop another one.
async function missed($) {
  if ((await $.session.info()).state?.status === 'idle') return
  const why = await $.turn.abort({ turnId: 'none' }).then(() => '', (error) => String(error?.message ?? error))
  const id = /[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}/.exec(why)?.[0]
  if (id !== undefined && !turn.some(({ kind }) => kind === 'began')) tell($, { kind: 'began', at: await $.clock.now(), turn: id })
}

// Claude Code asks in its own window at the same time, and the first answer counts. Undefined when that came from there.
async function ask($, program, { tool_name: name, tool_input: input, permission_suggestions: suggestions = [] }) {
  // Only a page that hears of the question knows this.
  const id = [1, 2].map(() => Math.random().toString(36).slice(2)).join('')
  // The desktop app ignores a mode that comes with an answer.
  const desktop = ((await $.env.get('CLAUDE_CODE_ENTRYPOINT')) ?? '').startsWith('claude-desktop')
  const asked = { name, input, suggestions: suggestions ?? [], desktop }
  // `whole` says that the question follows, and that the answer may be all that Claude Code takes.
  const { token } = await $.process.open({ argv: [program, 'claude-answer', await $.session.id(), id, 'whole'] })
  asking.add(token)
  tell($, { kind: 'asks', id, ...asked })
  try {
    await $.process.send({ token, text: `${JSON.stringify(asked)}\n` })
    for (let said = ''; !said.endsWith('\n'); ) {
      const piece = await $.process.read({ token })
      if (piece.exit) return undefined
      if (piece.stream === 'stdout') said += piece.text
      if (said.endsWith('\n')) return JSON.parse(said)
    }
  } catch {
    return undefined
  } finally {
    turn = turn.filter((told) => told.id !== id)
    if (page !== undefined) pass($, [{ kind: 'answered', id }])
    if (asking.delete(token)) await $.process.close({ token }).catch(() => {})
  }
}

// AgentMind offers "send" only for sessions whose file was written in the last 30 seconds.
async function beat($, program, session) {
  const { state } = await $.session.info()
  // Without it nothing could ever be sent, as in Claude Code before 2.1.333.
  if (state === undefined) return
  // It can write into a running turn, and `2` says that it names each turn and takes a model. AgentMind lets a session load
  // the mod again that says less.
  await $.fs.write(await signal($, session, 'alive'), 'joins 2')
  if (does === '') await tellState($, session, state.status).catch(() => {}) // No event says what it did before.
  await tellCommands($, session).catch(() => {}) // Without them only commands cannot be sent.
  await tellSize($, program, session).catch(() => {})
  await tellLimits($, program).catch(() => {})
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

// It stands in no transcript, and is another one when the model changes.
async function tellSize($, program, session) {
  const { window } = (await $.session.usage()).context
  const now = `${session} ${window}`
  if (now === sized) return
  sized = now
  await $.process.run([program, 'claude-window', session, String(window)])
}

// Each session knows only what its own last answer said, which can be hours old. So it tells that only after an answer.
async function tellLimits($, program) {
  if (!isRead) return
  isRead = false
  const { rateLimits } = await $.session.usage()
  const now = rateLimits.flatMap(({ kind, percentUsed, resetsAt }) => [kind, String(Math.floor(percentUsed)), resetsAt ?? '-'])
  if (now.length === 0 || now.join(' ') === left) return
  await $.process.run([program, 'claude-limits', ...now])
  left = now.join(' ')
}

// Claude Code lets a mod turn on this mode and no other one.
async function plan($) {
  await $.command.run({ command: 'plan', args: '' })
  return (await $.state.get({ plugin: 'engine', key: 'mode' })).value === 'plan'
}

// What a step of the session itself goes with, changed to what the person chose in AgentMind. When somebody changes the
// model or the effort in Claude Code after that, theirs counts.
async function chosen($, e) {
  const { value } = await $.state.get(choice)
  const picked = Object.entries(value ?? {}).filter(([name, { was }]) => was === undefined || was === (e[name] ?? null))
  if (picked.some(([, { was }]) => was === undefined)) {
    await $.state.set(choice, Object.fromEntries(picked.map(([name, pick]) => [name, { ...pick, was: e[name] ?? null }])))
  }
  return { ...e, ...Object.fromEntries(picked.map(([name, { id }]) => [name, id])) }
}

// A strength without a model is for the model that was chosen before. Claude Code itself leaves it out for a model that has none.
async function choose($, model, effort) {
  const { value } = await $.state.get(choice)
  await $.state.set(choice, { ...(model ? { model: { id: model } } : value), ...(effort ? { effort: { id: effort } } : {}) })
}

async function submit($, program, { id, text, asUser, now, command, args, model, effort, mode }) {
  let outcome
  try {
    if (model || effort) await choose($, model, effort)
    if (mode === 'plan' && !(await plan($))) {
      outcome = ['dropped', 'it did not go into plan mode']
    } else if (command) {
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
    void missed($).catch(() => {})
    return next(e)
  })
  on('turn.start', async ($, e, next) => {
    if (e.agentId === undefined) {
      turn = []
      behind = []
      blocked = []
      isOver = new Promise((resolve) => { over = resolve })
      shown = ''
      // AgentMind offers a stop only for a turn whose name it knows.
      tell($, { kind: 'began', at: await $.clock.now(), turn: e.turnId })
    }
    return next(e)
  })
  on('turn.step', async function* ($, e, next) {
    if (e.agentId !== undefined) return yield* next(e)
    turn = turn.filter(({ kind }) => kind === 'began' || kind === 'word')
    // This mod was loaded in the middle of the turn.
    if (!turn.some(({ kind }) => kind === 'began')) tell($, { kind: 'began', at: await $.clock.now(), turn: e.turnId })
    tell($, { kind: 'step', step: e.index })
    const answer = next(await chosen($, e).catch(() => e))
    for await (const piece of answer) {
      const { kind, index, text, id, name, json } = piece
      if (['thinking', 'text', 'tool', 'input', 'stop'].includes(kind)) tell($, { kind, index, text, id, name, json })
      yield piece
    }
    isRead = true
    // Its words are in the transcript now.
    turn = turn.filter(({ kind }) => kind !== 'thinking' && kind !== 'text')
    return await answer.result
  })
  on('tool.call', async ($, e, next) => {
    const answer = await next(e)
    if (answer.result?.backgroundedByTurnAbort) behind.push(answer.result.backgroundTaskId)
    return answer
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
      isRead = true
      tell($, { kind: 'over' })
      turn = []
      over()
      isPaused = false
      // After a stop or an error the follow-ups wait for the person, so AgentMind hears of it before the next one.
      if (isReady && e.reason !== 'answer') {
        ended = $.session.id().then((session) => $.process.run([options.program, 'claude-ended', session, e.reason])).catch(() => {})
      }
    }
    return next(e)
  })
  // What goes on in the background when the session rests. When such a command ends, Claude Code begins another turn.
  // shortcut: one that somebody ends by hand is listed until the next turn, until Claude Code tells of that.
  on('classic.Stop', async ($, e, next) => {
    if (isReady && !(await ours($))) {
      await $.fs.write(await signal($, await $.session.id(), 'tasks'), JSON.stringify(e.background_tasks ?? [])).catch(() => {})
    }
    return next(e)
  })
  on('classic.PermissionRequest', async ($, e, next) => {
    const result = await next(e)
    if (result?.decision || (await ours($))) return result
    const decision = await ask($, options.program, e).catch(() => undefined)
    return decision === undefined ? result : { ...result, decision }
  })
  // Claude Code tells its own window only. Nothing is changed or allowed here.
  on('classic.PermissionDenied', ($, e, next) => {
    blocked = [{ kind: 'blocked', id: e.tool_use_id, name: e.tool_name, input: e.tool_input, reason: e.reason }]
    if (page !== undefined) pass($, blocked)
    return next(e)
  })
  on('session.state', async ($, e, next) => {
    const session = await $.session.id()
    if (isReady) await tellState($, session, e.status).catch(() => {})
    // Somebody answered in Claude Code.
    if (e.status !== 'waiting') {
      for (const token of asking) void $.process.close({ token }).catch(() => {})
      asking.clear()
    }
    const result = await next(e)
    if (isWaiting && e.status === 'idle') void look($, options.program, session).catch(() => {})
    return result
  })
  on('session.end', async ($, e, next) => {
    listed = does = ''
    turn = []
    for (const name of ['alive', 'state', 'commands', 'stopped', 'tasks', 'ended']) await $.fs.remove(await signal($, e.sessionId, name)).catch(() => {})
    return next(e)
  })
}
