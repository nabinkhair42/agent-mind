// JavaScript only because Claude Code requires it. Every decision about a message is made in Rust (crates/messaging).
let beats = 0
let isReady = false // The agentmind program was found.
let isSending = false
let listed = '' // The commands AgentMind knows of.
let isPaused = false // Claude Code refuses prompts after a Stop, until the user's next turn.

async function signal($, session, name) {
  // Git Bash can set HOME to another folder, so ask for the one agentmind uses on Windows first.
  const home = (await $.env.get('USERPROFILE')) ?? (await $.env.get('HOME'))
  const folder = (await $.env.get('AGENTMIND_HOME')) ?? `${home}/.agentmind`
  return `${folder}/claude/${session}.${name}`
}

// Every two seconds this looks for one small file, and it starts a program only when that file is there.
async function tick($, program) {
  const session = await $.session.id()
  const beat = beats++
  if (!isReady && beat % 30 === 0) isReady = (await $.process.run([program, 'help'])).exitCode === 0
  if (!isReady) return
  // Without it nothing could ever be sent, as in Claude Code before 2.1.333.
  if ((await $.session.info()).state === undefined) return
  // AgentMind offers "send" only for sessions whose file was written in the last 30 seconds.
  if (beat % 5 === 0) {
    await $.fs.write(await signal($, session, 'alive'), '')
    await tellCommands($, session).catch(() => {}) // Without them only commands cannot be sent.
  }
  if (isSending || isPaused) return
  isSending = true
  try {
    if (!(await $.fs.exists(await signal($, session, 'waiting')))) return
    if ((await $.session.info()).state?.status !== 'idle') return
    const { stdout } = await $.process.run([program, 'claude-next', session])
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

async function submit($, program, { id, text, asUser, command, args }) {
  let outcome
  try {
    if (command) {
      await $.command.run({ command, args })
      outcome = ['sent']
    } else {
      const { drop } = await $.prompt.submit(asUser ? { text, asUser: true } : { text })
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
    return next(e)
  })
  on('turn.complete', async ($, e, next) => {
    isPaused = false
    return next(e)
  })
  // Only a sign that AgentMind should look now. What the session does, it asks `claude agents --json`.
  on('session.state', async ($, e, next) => {
    if (isReady) await $.fs.write(await signal($, await $.session.id(), 'state'), '').catch(() => {})
    return next(e)
  })
  on('session.end', async ($, e, next) => {
    for (const name of ['alive', 'state', 'commands']) await $.fs.remove(await signal($, e.sessionId, name)).catch(() => {})
    return next(e)
  })
}
