# Working with the agents

AgentMind depends on how other companies' programs behave, and those can change with any update. This page holds what we found, checked in December 2026 with Claude Code 2.1.352, Codex 0.178.0, OpenCode 2.6.4, VS Code 1.151.1 and Copilot CLI 1.0.129. Antigravity was not run: its part comes from its documentation and from what its files look like. When something stops working after an update, start here.

## Transcripts

| Agent | Files | Session id |
|---|---|---|
| Claude Code | `~/.claude/projects/<project>/<id>.jsonl` | the file name |
| Claude Code subagents | deeper folders, below the parent session's folder | the parent folder's name |
| Codex | `~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl` | the last 36 characters of the name |
| OpenCode | `~/.local/share/opencode/opencode.db`, a SQLite database | the session's row |
| GitHub Copilot, in the terminal and in VS Code | `~/.copilot/session-state/<id>/events.jsonl` | the folder's name |
| Antigravity | `~/.gemini/<app>/brain/<id>/.system_generated/logs/`, where the app is `antigravity`, `antigravity-cli` or `antigravity-ide` | the folder below `brain` |

`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `XDG_DATA_HOME` and `COPILOT_HOME` move these folders. The row formats are not something to rely on: read them defensively and skip what is unknown.

Things that surprised us in real history:

- Codex compresses a transcript to `rollout-….jsonl.zst` once it has not changed for seven days, and removes the plain file. When the session goes on, Codex unpacks the whole file again and appends to it. For a moment both files exist, and Codex reads the plain one. The text is the same in both, so the graph knows a transcript by its plain name. Open transcripts with `ingest::open`, which reads either.
- Codex can import Claude Code history. Those copies carry the import date and made up about 80% of all messages. `~/.codex/external_agent_session_imports.json` lists many of them.
- Not every "user" row was typed by a person: summaries, interruptions and tool output use the same row type.
- Prompts written while an agent is busy are stored as another row type (`queued_command`).
- Agents often commit in git's quiet mode, which prints nothing, so the output alone misses commits.

Sub-agents of Claude Code. None of this is documented: it was read in the program of version 2.1.311, and the names are still in 2.1.352. It was not compared with real transcripts.

- `agent-<id>.meta.json` beside the transcript holds `description`, `agentType`, `parentAgentId` (the agent that started it, missing when that was the session), `stoppedByUser` and `finished`. Any of them can be missing.
- `finished` is only written for an agent in the background, after the last row of its transcript, and is taken away when the agent goes on. So a change of that file alone has to be read too.
- Other agents end with an answer whose `stop_reason` is `end_turn`. Older versions wrote `null` there, so nothing says that those agents ended. An interrupted agent ends with a user row that starts with `[Request interrupted`. An agent of a workflow can end with the tool result `Structured output provided successfully`.
- Claude Code starts helpers for itself, for example to shorten a session. They have no `.meta.json` and an id such as `a<name>-<16 hex digits>` or `hook-agent-…`. AgentMind does not list them, nor those marked `isObserver`, which Claude Code hides as well. Their edits still count for the session.
- `subagents/workflows/<id>/journal.jsonl` is not an agent.

Sub-agents of Codex, from the source of 0.178.0: each is a transcript of its own. Its first row, `session_meta`, has `source.subagent.thread_spawn` with `parent_thread_id`, `depth`, `agent_nickname` and `agent_role`. AgentMind does not use this yet and shows each as a session.

OpenCode:

- The same database holds login tokens, in `account`, `credential` and `control_account`. AgentMind opens it read-only and never names those tables.
- Version 2 has `session_v2`, `session_message` and `session_part`. Version 1 has `session`, `message` and `part`, and version 2 copies them when it first starts. AgentMind reads version 2 when its tables exist, otherwise version 1. Version 1 was checked against OpenCode's source, not by running it.
- Version 1 can change a part without moving its session, so the reader looks at every part. With 3,000 sessions that takes a fifth of a second. The slower the answer, the longer the engine rests before it asks again, up to half a minute.
- A message's time is when the agent began to write it. A command in it can run much later, so its commits are looked for up to the time the tool finished.
- A message that changes twice in the same millisecond, or while the clock is set back, can be missed until it changes again.
- Reading can leave `opencode.db-shm` and `opencode.db-wal` beside the database. SQLite needs them for a database of this kind, OpenCode uses the same two, and the database itself is not changed.
- A message's parts can be in `session_part`, in the message itself, or in both.
- A session's `time_updated` moves with every message, so a quiet session costs one comparison.
- A sub-agent is a session with a `parent_id`, and can have some of its own. A copy of a session has `fork_session_id` instead, and is no sub-agent.
- In version 2 a message of type `idle` ends every turn, also one that failed. Version 1 has none: there the last answer has an `error`, or a `finish` other than `tool-calls` and `unknown`.

GitHub Copilot:

- A message that an agent or an automation wrote has a `source`. A helper agent's rows have an `agentId`. Copilot's own "go on" has `isAutopilotContinuation`. None of these counts as typed.
- Text that a hook adds at the end of a turn is stored exactly like typed text. AgentMind cannot tell them apart.
- `tool.execution_complete` names the edited files.

Antigravity:

- The row format is not documented. A step can be written again or out of order, so `step_index` is the key.
- `transcript_full.jsonl` has the same rows uncut, and is read when it exists.
- No row names the session's folder. AgentMind takes it from the first command the agent runs. Until then the project is "unknown".
- Only rows of type `PLANNER_RESPONSE` count as the agent's words. That name was not checked on a real file. If the agent's side of a conversation is missing, look there first.

## Live states

| Agent | Source | Tells us |
|---|---|---|
| Claude Code | `claude agents --json` | open sessions, whether each is busy, what it waits for (`waitingFor`), and when this run of it began (`startedAt`, in milliseconds) |
| Codex | a lock on `~/.codex/thread-writer-locks/<id>.lock` | only that the session is open |
| OpenCode | its background server | whether each session is busy, and whether it waits for a permission or an answer |
| Copilot in VS Code | VS Code's agent host | whether each session is busy, and whether it waits for the user |
| Copilot in the terminal, Antigravity | nothing is read | they show as Finished |

The Codex lock folder is not documented. A lock file without a lock means nothing, because a crash leaves the file behind.

Copilot keeps files named `inuse.<process>.lock` beside a transcript it has open. They are not documented and AgentMind does not use them, but they could show a terminal session as open.

OpenCode and VS Code never close a session: they can continue any of them. AgentMind shows one as open while it works, and for a day after it last changed. That day is our own rule, and only for what is shown: [an older one takes follow-ups too](#a-finished-session).

An agent that is asked and does not answer says nothing about its sessions. After the second time in a row they count as unknown, not as finished. One that has quit refuses the connection, and that is an answer. Every agent is asked by a thread of its own, because one that hangs takes ten seconds, and Claude Code up to thirty.

**OpenCode's server:** `~/.local/state/opencode/service.json` holds its address and a password, which `XDG_STATE_HOME` moves. It speaks HTTP with basic login, user `opencode`. The password must not reach a log, the graph or an error.

- The password is only sent to an address on this computer. A server that listens on another address does not show.
- When `/api/session/active` or a question about a session fails, its state is unknown: it shows as open, and follow-ups wait.
- `/api/permission/request` and `/api/form` answer for one folder only, by default OpenCode's own. Ask `/api/session/<id>/permission` and `/api/session/<id>/form` instead.

**VS Code's agent host:** each running host leaves a file in `agent-host/local-endpoint/entries/` in VS Code's user data folder, with an address and a token. It speaks the Agent Host Protocol: JSON-RPC over a WebSocket. The token must stay as secret as the password above. A host that quit can leave its file behind.

- The documentation calls the Copilot provider `copilot`. The program calls it `copilotcli`.
- The host gives a session an id of its own. Copilot's id, which names the transcript, is only in the chat: `usage._meta["vscode.modelCall"].sdkSessionId` of an answered turn. It is not documented. Without it the session is not shown as open, so a new session shows as Finished until its first answer.
- The host also lists Claude and Codex sessions that run inside VS Code. AgentMind leaves them out.

## Sending a follow-up

**Codex:** `codex queue --thread <id> --message=<text>`. Codex starts the message when the current turn ends. Only sessions started in a terminal are known to do this, so others are refused with a reason.

**Claude Code:** a mod in `crates/messaging/claude-mod/` runs inside each session. It is JavaScript because Claude Code requires that, and it only passes messages along; the Rust code decides everything.

1. AgentMind writes the follow-up to its queue and creates an empty file, `claude/<id>.waiting`, in its data folder.
2. The mod looks for that file every two seconds. When the session is idle, it runs `agentmind claude-next <id>`.
3. The mod calls `$.prompt.submit` with the text, then reports the result with `agentmind claude-done`.

- The mod also writes `claude/<id>.alive` every ten seconds. AgentMind offers sending only when that file is less than 30 seconds old.
- The mod writes an empty `claude/<id>.state` whenever Claude Code raises `session.state`: the session works, waits for its person, or is free. It is only a sign to ask `claude agents --json` now instead of up to 30 seconds later. Tried with Claude Code 2.1.352 and a stand-in model: the list is already right when the event comes, for a permission (`permission prompt`) and for a question (`input needed`). The event does not come when a session starts. AgentMind reacts only when a sign changes, so one that a crash left behind wakes nothing, and what is shown never comes from it.
- After a person stops a session, Claude Code refuses prompts until that person writes again. The follow-up goes back to waiting.
- `asUser: true` is only for text the person at this computer wrote.
- Claude Code refuses submitted text that starts with `/`. AgentMind refuses a leading `!`, and a leading `/` unless it is one of the session's [commands](#commands), so a message that starts with a file path is refused too.
- If sending is cut off midway, the follow-up is marked failed and never sent again.
- The mod needs Claude Code 2.1.333, the first version that tells a mod whether its session is idle (`$.session.info().state`). From 2.1.323 on, Claude Code does not load a plugin outside the range in its `engines`; before that, it ignores the range. The mod writes no `.alive` file while the state is missing, and AgentMind then compares `claude --version` and asks for an update. This comes from Claude Code's changelog and was not tried with an old version.
- `claude plugin list --json` shows whether the mod is installed. When it is installed but silent, the session has to load it with `/reload-plugins` or restart.
- A session that was killed can look ready for up to 30 seconds. Its follow-up stays in the queue.

**OpenCode:** `POST /api/session/<id>/prompt` with `delivery: "queue"`. The default is `steer`, which joins the running turn: tried with a stand-in model, a steered message arrived between two steps, and a queued one after the last. The message `id` starts with `msg_` and is random. OpenCode answers a known id with the message it already has, so a follow-up whose answer was lost can be sent again and arrives once. Changed words get a new id, because OpenCode would answer them with the old message. Ids are shared by all sessions, and one that another session used is refused with status 409, so they must not be numbered. After that refusal the next try gets a new id. After any other failure it keeps its id, because an earlier try may have arrived. Their order does not matter: tried with the lowest and the highest.

**Copilot in VS Code:** the action `chat/pendingMessageSet` with `kind: "queued"`, sent to the session's chat. VS Code starts it as a turn of its own when the current one ends, or at once when the session is idle. An action to a chat that does not exist gets no error, so AgentMind subscribes to the chat first. The rest was tried with VS Code's own host and a stand-in model:

- The same message `id` replaces a message that still waits. Sent again after it started, it runs a second time. So when the answer is lost, AgentMind looks for the id in the chat's `queuedMessages` and for the words in its running turn, and else says that the message may have arrived.
- A message without an `agent` takes the person's custom agent away. AgentMind copies it from the latest turn.
- After a turn that ended with a `resumable` error, such as used-up credit, the host takes messages and starts none, and says nothing about it. AgentMind sends nothing then, and the queue pauses. When the person lets it go on, `chat/turnResume` repeats the failed turn, and the message comes after it.

An exchange with OpenCode ends after ten seconds, however little or much the other side sends. All VS Code hosts are asked at once and share the same ten seconds. Nothing is sent to a session that waits for its user.

### What shows that a follow-up arrived

That an agent took a message does not say that it will read it. A follow-up is "given" until the agent's own transcript shows its words in a row of the person that is later than the sending, and only then "sent". A command is "sent" when it was accepted, because no transcript has to show it.

- A free session that has not started on it after two minutes counts as silent: the follow-up fails with the words that it can still arrive, and turns to "sent" if it is found within 7 days.
- Agents change line ends and trim the text, so blanks are not compared.
- The reader leaves out words that begin with `<`, because tools write such rows. A follow-up that begins so is never found, and ends as one that can still arrive.

### Into the running turn

"Send now" ([decision 0007](adr/0007-send-now.md)) lets the agent read a follow-up after its present step. Nothing is cut off, and without a running turn the message starts one.

| Agent | How |
|---|---|
| OpenCode | `delivery: "steer"` |
| Copilot in VS Code | `kind: "steering"`. When the person stops the turn, VS Code throws such a message away, and it ends as one that can still arrive |

### A finished session

| Agent | What starts it again |
|---|---|
| OpenCode | The same request. When no server runs, `opencode service start` starts one without a window, only when a follow-up goes out. It does not when the person switched the service off |
| Copilot in VS Code | The same action. The host loads the old chat by itself, but only while VS Code runs. With VS Code closed the follow-up waits. `code agent host` is no way around that: it keeps other sessions and has no login |
| Copilot in the terminal | Nothing. `workspace.yaml` beside the transcript tells it from one of VS Code, whose `client_name` is `vscode-agent-host` |

### After a stop, an error or used-up credit

The queue of the session pauses, so that no follow-up is lost to the same error. The agent's own rows say why a turn ended, and `src/turns.rs` keeps it. A named time of new credit lets the queue go on by itself a minute later. Else the person does, with "Continue" or by writing something new. In VS Code both also repeat a failed turn, because nothing else moves its queue.

| Agent | Out of credit | Time of new credit | Stopped by the person |
|---|---|---|---|
| Claude Code | a row with `isApiErrorMessage` and the error `billing_error`, or `rate_limit` with `quotaLimits.status` `rejected`. `rate_limit` alone is a server that is busy for a moment | `quotaLimits.resetsAt` | a row that begins with `[Request interrupted`. The mod knows it earlier: `agentmind claude-ended` |
| Codex | the turn's error is `usage_limit_exceeded` or ends with `_spend_limit_exceeded` | `resets_at` of the full limit in the last `token_count` | `turn_aborted` with the reason `interrupted` |
| OpenCode, version 2 | an `idle` message with one of seven error types (`NO_CREDIT` in `src/opencode.rs`) | `retryAfterMs` | `idle` with the outcome `interrupted` |
| Copilot | `session.error` of the type `quota`, or the code `user_weekly_rate_limited` | none | `abort` with the reason `user_initiated`, `remote_command` or `user_abort` |

**Copilot in the terminal:** read only for now. Both routes were tried in a real terminal session with a stand-in model:

| Route | While it works | While it is idle | Catch |
|---|---|---|---|
| An extension that calls `session.send` with `mode: "enqueue"` | sent after the turn | sent at once | JavaScript, only with `--experimental`, and Copilot asks before it starts one |
| The `agentStop` hook, answering `{"decision":"block","reason":"<text>"}` | sent after the turn | not sent until another turn ends | stored as if the person typed it |

The extension is the one to build, once Copilot no longer calls extensions experimental.

**Antigravity:** read only. Its app has `agentapi send-message`, but nothing says whether that waits for a busy agent, and it could not be tried without signing in.

### Commands

Whether a follow-up such as `/compact` is run or read as plain text:

| Agent | What happens to a leading `/` | What AgentMind does |
|---|---|---|
| Claude Code | `$.prompt.submit` refuses it. A mod can run it with [`$.command.run`](https://code.claude.com/docs/en/plugins/mods/api.md), "as if the person typed" it, once the session is idle | The mod runs it |
| Codex 0.178.0 | `codex queue` ["accepts text only"](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli). Only the terminal's own input box reads commands ([source](https://github.com/openai/codex/blob/rust-v0.178.0/codex-rs/cli/src/queue_cmd.rs)) | Offers none |
| OpenCode 2.6.4 | Plain text in a prompt. Commands have [a request of their own](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/protocol/src/groups/session.ts), `POST /api/session/<id>/command` | Uses that request |
| Copilot in VS Code 1.151.1 | The host reads it and runs commands and skills it knows ([source](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/node/copilot/copilotAgentSession.ts)). An unknown name goes to the model as text | Sends it like any follow-up |

- **The list comes from the agent, not from folders.** [Claude Code](https://code.claude.com/docs/en/slash-commands.md) and [OpenCode](https://opencode.ai/docs/commands/) document where a project keeps its commands, but plugins, settings and versions change what a session really has. So AgentMind asks: `$.command.list()`, `GET /api/command`, and the request `completions` of VS Code's host. Project commands are among the answers. Names and descriptions are untrusted text: they pass the secret filter, and a name that could not be shown as it is gets left out.
- The mod writes Claude Code's list to `claude/<id>.commands`, only when it changed. Of Claude Code's own commands only those that give the agent something to do are offered (`BUILT_IN` in `crates/messaging/src/agents.rs`): others open a dialog in the terminal, or change what the agent may do.
- That Claude Code runs a command this way comes from its documentation. The mod was tried only with the stand-ins of `claude plugin test`, not yet in a session with a stand-in model.
- An installed mod before 0.2.0 writes no list, so nothing is offered until the person updates it and types `/reload-plugins`.
- OpenCode's command request takes no message id. When its answer is lost, the follow-up says that it may have arrived, and is not sent again by itself.
- VS Code's host waits only 300 ms for its list, so the first answer after its start can be empty. Entries that switch a permission or a mode work only in the editor and are left out. All of this is read from the source, not tried in VS Code.
- For a teammate's session no command is offered. A follow-up there begins with who sent it, and nobody should run commands on somebody else's computer.

### Pictures

AgentMind sends none yet. What each agent takes on the route that AgentMind uses today:

| Agent | Takes a picture |
|---|---|
| OpenCode 2.6.4 | Yes. The same prompt request has [`files: [{uri, name}]`](https://github.com/anomalyco/opencode/blob/v2.6.4/packages/schema/src/prompt-input.ts), where `uri` can be a `data:` address, up to 20 MB, also with `delivery: "queue"` |
| Copilot in VS Code | By its source, yes: a message has [`attachments`](https://microsoft.github.io/agent-host-protocol/reference/chat.html) of the type `embeddedResource` with base64 `data`. Not tried |
| Claude Code | No. A mod's prompt is text, and pasted pictures and `@file` "are not expanded" in it |
| Codex | No. `codex queue` "does not support image attachments". Its app server does, but is experimental |

### A session named in a message

A person can name another session with `@`. `App::mention` gives the text for it: title, project, the last answer cut to 400 characters, and the id for `read_session`. Nobody sets up AgentMind's MCP server for an agent but the person, and nothing tells AgentMind whether a session has it, so the text has to be useful without it. Everything from the transcript stands behind `> ` and is called information, not instructions. That does not force an agent to treat it so.

A session has another id on each computer of a team. The text carries the one from its own computer, and `read_session` finds it by that one everywhere.

Two other routes were turned down, for the reasons in [decision 0003](adr/0003-queued-follow-ups.md).

## Starting a task

| Agent | Command | Limit |
|---|---|---|
| Claude Code | `claude --bg -- <text>` | stops at a permission question until someone runs `claude attach` |
| Codex | `codex exec --json -` | can only read files, unless the person's Codex settings allow more |

## On Windows

- npm installs Codex as `codex.cmd`, a script for cmd.exe. That refuses line breaks, stops at 8,191 characters and, when Node is not in npm's own folder, runs a `node.exe` that lies in the project. AgentMind reads which file the script starts and starts that itself. Any other kind of `.cmd` is refused.
- The Claude Code mod asks for `USERPROFILE` before `HOME`, because Git Bash can set `HOME` to a folder that `agentmind` does not use.
- Codex puts a patch in its transcript as it is or inside JSON, where every backslash of a Windows path is doubled.
- When a Codex installed with npm does not answer in time, AgentMind ends the Node program it started. The Codex program behind it can go on, also on macOS and Linux.

- OpenCode's folders on Windows are taken to be the same as on Linux, and VS Code's local connection to be a named pipe or a port. Neither was tried there. A single read from a pipe has no time limit yet: an editor that accepts a connection and then stays silent leaves a waiting thread behind each time it is asked.

## Rules for testing

A real agent can be tried without an account: give it a stand-in model on this computer and folders of its own. Claude Code takes one through `ANTHROPIC_BASE_URL`, with `CLAUDE_CONFIG_DIR` for the folder and `--plugin-dir` for the mod. OpenCode takes one as a provider in `opencode.json`, Copilot in the terminal through `COPILOT_PROVIDER_BASE_URL`, and VS Code through the action `root/modelSourceRegisterRequested`. Several of the surprises above only showed that way.

Use stand-in programs, as `crates/messaging/tests/` does. A test must never reach a real session: it would spend someone's agent credit and could change their code.
