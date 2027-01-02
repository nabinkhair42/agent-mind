# Sessions that ask each other

For whoever touches the commands `ask`, `tell`, `tasks`, `reply`, `read`, `sessions`, `start`, `mode`, `model`, `stop`, `archive` and `wish`, the MCP server, the text behind a `#`, or the tabs Talks and Side chat. `agentmind help` lists the commands, and `crates/graph/src/mcp.rs` the same as tools.

Why it works this way: [a copy answers](adr/0012-ask-a-session.md), [two sessions talk](adr/0036-two-sessions-talk.md), [the control room](adr/0038-the-control-room.md), [an agent starts a session](adr/0039-an-agent-starts-a-session.md), [without checks](adr/0016-modes.md), [wishes](adr/0041-wishes-of-a-session.md), [suggested tasks](adr/0042-suggested-tasks.md).

## Which words go where

| Written with | Goes to | Uses credit |
|---|---|---|
| `read`, `sessions`, `tasks` | nobody: the graph says it | no |
| `ask` | the session itself when it is open. A copy or the graph answers when that takes longer | yes |
| `tell`, `reply` | the session, into its running turn or first in its queue | yes |
| `start` | a new session. It asks first unless the person already allowed the start or the control room has permission for it | yes |
| `mode`, `model`, `stop` | a session that the control room leads. `model <session> --effort high` keeps its model, as does `change_session` with only an effort | no |
| Side chat, `/btw` | a copy. The session hears nothing, and the graph does not answer in its place | yes |
| `archive` | this device, also for a session on another one, which keeps it then for every device ([decision 0046](adr/0046-what-belongs-to-a-session.md), [who may do it](adr/0038-the-control-room.md)). `agentmind run` does it too | no |
| `wish` | the wish list of the session that calls. It starts only after the person allowed it | no |

**The running turn takes the words of another session** in Claude Code (with the add-on or run by AgentMind), Codex (in its shared server or run by AgentMind), OpenCode, Copilot in VS Code, and Antigravity, Kiro and Grok Build that AgentMind runs. Copilot in a terminal takes them when its hello offers steering. In Cursor and in a Codex program of its own they stand first in the queue. [What a control room can do with each provider](adr/0038-the-control-room.md#what-it-can-do-with-each-provider).

**A session without checks takes everything as one with checks does**: ask, tell, reply, wishes and work that an agent starts, from this device and from a connected one ([decision 0016](adr/0016-modes.md), 2 January 2027). The turn runs in the mode that the session has. What an agent writes stays marked so, approves nothing and brings no mode, except from a control room that the person allowed it. Nothing checks the mode any more.

**`tell` sends nothing to an account at its limit**, and says at once until when. It never chooses another account. Claude Code and Codex tell the limits of the whole account. With every other provider only the session that was refused is known, and mostly without a time. Neither is known of a session on another device, so there the words go. While there is money left beside the subscription, a full window refuses nothing.

**Words for another device that begin with a skill**, as `/tidy` or `$tidy`, go only when the session there lists it (`skill_there` in `crates/engine/src/team.rs`). A skill counts only when this device knows it, in the list that the window offers, or when the note about skills names it ([decision 0054](adr/0054-a-skill-goes-with-a-note.md)): `$HOME`, `/etc` or a command of the agent such as `/compact` go as they are, and nobody is asked. Else this device asks for the list there, for five seconds and once for each session in a round of sending to that device, and says "The skill tidy is not on <device>." on the failed message, which its giver hears. Each device is sent to on its own, so a slow one holds up no other. Without an answer in that time, and from an older AgentMind, which lists nothing, the words go as they are. A skill named later in the words is not looked for.

## A session named with `#`

- Nothing tells AgentMind whether a session has its MCP server. So the text is useful without it: a short quote of what `agentmind read` knows, with the time and how to ask.
- Everything from a transcript stands behind `> ` and is called information, not instructions. That does not force an agent to treat it so.
- A session has another id on each computer. The text carries the one from its own computer, and `read_session` finds it by that everywhere.
- The command has its full path, because an app is on nobody's `PATH`. One form has to work in sh and in PowerShell: `/` on Windows, and single quotes around a path with a space. PowerShell then needs an `&` that sh does not take, so the text says that in words.

When another agent goes on with a session, it gets more: the folder, the commits, the files and the conversation as far as it fits (`App::hand_over`). What the agent thought and what its commands printed is not in the graph, so it is not there either.

## The copy that answers

`crates/messaging/src/ask.rs` starts a copy that can use no tool and is saved nowhere.

| Agent | How, and what was tried |
|---|---|
| Claude Code | `claude --safe-mode -p --fork-session --no-session-persistence --tools ""` ([options](https://code.claude.com/docs/en/cli-reference)). `--tools` alone does not take away MCP tools. Tried with 2.1.352: no file changed, no hook ran, no tool was offered |
| Codex | `codex exec --ephemeral --sandbox=read-only … fork <id>` ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/exec/src/lib.rs)). It still offers `apply_patch` and `view_image`. Tried with 0.178.0: calls were refused by the sandbox |
| OpenCode | `POST /api/session/<id>/generate`, which changes no history ([source](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/core/src/session/generate.ts)). Tried with 2.6.4: a tool that the model called did not run |
| Copilot | None. Its `/ask` needs [a dialog of its terminal](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server), and VS Code saves every chat |
| Cursor, Antigravity, Kiro, Grok Build | None. The protocol has no request without tools, and what is asked is saved, also by [`grok -p`](https://docs.x.ai/build/cli/headless-scripting). `/btw` of Grok Build and [Antigravity](https://antigravity.google/docs/commands/btw/) is for their own windows |

**What a person adds in the Side chat** goes to the copy itself, since it can open nothing: a picture as a block `image` over `--input-format stream-json` in Claude Code, with `--image` behind `fork` in Codex ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/exec/src/cli.rs), the same in 0.180.0), and as `files` with the address `data:` in OpenCode ([source](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts)). None of the three was tried with the real program. The words of a text file stand behind the question, through the secret filter, up to 200,000 bytes (`crates/messaging/src/ask/files.rs`). A file that another device only names is not read, just what it sent along.

For a command the copy ends after 100 seconds with all that it started, because Claude Code ends a command of its own after two minutes. A person in the Side chat waits five minutes, and can stop it. On another device and at OpenCode's server the answer still comes then, and nobody gets it. `claude agents` lists the copy under another id while it answers.

## How far work is

`agentmind read tell:<number>` says it, and `agentmind tasks` (the tool `list_tasks`) says it of all work that a session gave in seven days, what needs a person first (`crates/graph/src/store/tells.rs`). Once its agent has the work, the first of these that is there says how it ended:

1. A stop, an error or used-up credit. Of an error the reason comes too, on one line, when the agent wrote one down or AgentMind's own program of it heard one, also from another device: that one sends it through the secret filter and at most 300 characters, and the device of the giver filters it again. An older AgentMind there sends no time of the stop, so its stop ends no work, as before. In Grok Build's own transcript no reason is known.
2. The end of the last turn as the agent wrote it down, before somebody else wrote to it. A device sends only the last end of each of its open sessions, so of an earlier turn there the end is known only when this device looked in time. An older AgentMind there sends none.
3. The next message, for an agent that writes no end. Never one that AgentMind itself put into the running turn, whoever wrote it: the agent reads such words between two of its own steps and goes on with the same work, so they are no answer (`follow_up.now`, issue 116). Words of another agent that were not put into a running turn went out because the session rested, so they count like a person's. Nor the "Continue" with which AgentMind goes on by itself after a cut-off, here or on another device, and while it waits in the queue here the work goes on.
4. Ten seconds without work and words, or two minutes when the agent usually writes an end. Then it says "it seems done".

**Work goes on as long as anything of it does:** a turn of the session runs, more words of the same work wait in its queue, or a command that it began in the background still runs. Only Claude Code and Copilot write those commands down (`crates/graph/src/background.rs`), and AgentMind reads them only of a session on this device. Claude Code's sub-agents in the background are not counted: what it writes for them was not seen. A reply into work that runs says Working, also while it waits for the next step.

The commits and files are those of the transcript in that time, never compared with git.

**What the one that gave it hears by itself**, each once, and several for one session in one message: that it needs its person, with the words of the question, and its end. The end has the last words up to 8000 letters, how to read the rest, and one line with the commits, the files and how long it took. When the session gave its report with `reply` already, the end has none of its words. Two lines frame it: who it is from with the number, and that no person typed it. What an agent has to know besides stands in the skill of the add-on and in the instructions of the MCP server. What it cost is not there, because the graph does not know it for one piece of work.

**`tell --from tell:42`** gives the work to another session, account or provider with what was done so far: the state, the commits, the files and the last words. The first session goes on until somebody stops it. `--after`, which would hold a task until another one is over, is not there: a hold in the queue would have to travel to other devices with it.

## A finished task goes away by itself

A session that another one began goes to the archive of its own device when all of this held without a break (`crates/engine/src/app/finished.rs`, issue 119):

- All work that it got is Answered, and each giver had the end, or wanted none. Failed, stopped, at a limit or needing its person: it stays. Of work from another device, that device says which givers had the end, and when. An older AgentMind there says nothing, and its work keeps the session.
- It rests: no turn, nothing in its queue, no command in the background, no question or work of its own open, and it leads nothing.
- Nobody wrote in it themselves, in AgentMind or where it is open, and it is not pinned on this device. The window tells the engine the pins at its start and at each change, and until it has, nothing goes. Its transcript is read first, and when it cannot be, it stays. An answer to a question or a permission is no writing.
- In a worktree: nothing is uncommitted, and its commits are in the branch that it began from, also after a rebase (`git cherry`) or a squash (a merge would change nothing). A worktree that is gone counts as nothing left. Elsewhere: every giver said something after it had the end.
- Ten minutes long, thirty when an end was only guessed from the quiet. The engine looks once a minute. A new line in it begins the time anew, and so does a break of two minutes between two looks, as while the computer slept. The time is kept only in memory, so a restart begins it anew too. When git or the giver says that something would be left behind, the time begins anew as well, so git is asked at most once in it.

Right before the mark, the queue is asked again under the lock of the graph, so a tell in that moment keeps it here. The giver hears nothing. The log says "Archived by itself, its work is done". A message brings it back as always. The switch is "Archive finished sessions" (until 0.9.3 "Put finished and gone sessions away") in Settings > General, on at first, and it counts for the next part too.

Pinned means here: pinned in the window of this device, or in its hand, which is a draft in the box or the page in front. The window tells the engine that list itself (`App::note_in_hand`), once at its start and at each change of it, and until it has since AgentMind started, nothing goes.

### A session whose folder is gone

Every session of this device whose folder is gone goes to the archive too, not only one that another session began (issue 142), because it cannot go on. Its conversation stays in the search, in Talks and for agents that ask. It goes when all of this held for ten minutes without a break, with the same clock, the same looks and the same lock as above:

- Its folder is gone: it is missing, the nearest folder above it that exists can be read, and that one lies on the disk of AgentMind's own folder. Nothing below `/Volumes`, `/media`, `/mnt`, `/run/media`, `/net` or `/Network` counts, nor a network folder (`\\server`) or another drive letter on Windows, nor a folder that cannot be read: those can be away only for now. When in doubt, it stays.
- It rests: ready or closed, no turn, no agent of it in the background, not paused, nothing in its queue, nothing that waits for it or that it waits for, and it leads nothing. A message that failed does not keep it, because it can never go out there.
- It is not pinned and not in the hand of the window, as above.
- It was never taken out of the archive: who takes one out wants to keep it. The archive keeps an "out again" mark of each session that was unarchived, and that is enough.

All that go in one look go in one step, in the background: after an update that can be hundreds. The log of each says "Archived by itself, its folder is gone", and the window says it once for all of them, in one quiet toast: "126 sessions whose folder is gone are in the archive now", with Show, which opens Settings > Archived sessions. Nothing comes back by itself, but a message, "Restore worktree" or "Unarchive" bring it back as always. Sessions that no list shows, because they are too old, are not looked at.

## Which session calls

An exchange, a control room and `start` need to know the session that calls (`caller` in `crates/graph/src/mcp.rs`). A command refuses when it does not know.

| Agent | Its commands say | Our MCP server hears |
|---|---|---|
| Claude Code | `CLAUDE_CODE_SESSION_ID` ([documented](https://code.claude.com/docs/en/env-vars)) | the same, as it was when the server began. After `/clear` it can be wrong, so it does not count when that session is not open |
| Codex | `CODEX_THREAD_ID` ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/protocol/src/shell_environment.rs)) | `_meta.threadId` with each call ([source](https://github.com/openai/codex/blob/main/codex-rs/core/src/mcp_tool_call.rs), read on 29 December 2026, not tried) |
| OpenCode | `OPENCODE_SESSION_ID` (seen in 2.6.4) | nothing |
| Cursor | `CURSOR_CONVERSATION_ID` (seen in the program, never tried) | nothing in its own window |
| Every program over the protocol that AgentMind runs | the file named in `AGENTMIND_ASKER`, where the agent passes that on (not tried) | the same file |
| Copilot in VS Code, and the others in their own window | nothing | nothing |

**For the role of a control room the id is not enough**, because every command can say one. Each program that AgentMind runs gets a random key in `AGENTMIND_RUN` (`crates/messaging/src/runs.rs`). Codex starts an MCP server with few variables, so this one is named in `mcp_servers.agentmind.env_vars`. By its own rules Codex keeps names with KEY, TOKEN or SECRET back from its commands. That each agent passes the variable on was tried with stand-ins only. For a program without a key the window asks the person.

## How an agent learns of the commands

- Claude Code from the skill in the add-on. Only its description is always in the context.
- Codex and the agents of the protocol get our MCP server with each session that AgentMind runs.
- Every other session needs the server set up by the person, or a `#`. No setting is changed, and nothing is added to a prompt.

None of it was tried with a real agent.

## Find and read

- `agentmind sessions "<words>"` counts every name that a session ever had, with one mistake in a word. One clear match comes alone, with all that is known. Several equal ones are listed, those of the asking project first, and the agent asks the person.
- `agentmind read` starts nothing. The state comes from a note of the engine, so it is missing when AgentMind does not run.
- The list of things to do is read from the transcript (`todo.rs`). The forms for Claude Code's `TaskCreate`, for Copilot and for Cursor are from memory, and were not seen in real transcripts. None is known for Antigravity and Kiro.
