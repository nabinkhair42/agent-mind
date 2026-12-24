# Working with Claude Code and Codex

AgentMind depends on how other companies' programs behave, and those can change with any update. This page holds what we found, checked in December 2026 with Claude Code 2.1.352 and Codex 0.178.0. When something stops working after an update, start here.

## Transcripts

| Agent | Files | Session id |
|---|---|---|
| Claude Code | `~/.claude/projects/<project>/<id>.jsonl` | the file name |
| Claude Code subagents | deeper folders, below the parent session's folder | the parent folder's name |
| Codex | `~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl` | the last 36 characters of the name |

`CLAUDE_CONFIG_DIR` and `CODEX_HOME` move these folders. The row formats are not something to rely on: read them defensively and skip what is unknown.

Things that surprised us in real history:

- Codex compresses a transcript to `rollout-….jsonl.zst` once it has not changed for seven days, and removes the plain file. When the session goes on, Codex unpacks the whole file again and appends to it. For a moment both files exist, and Codex reads the plain one. The text is the same in both, so the graph knows a transcript by its plain name. Open transcripts with `ingest::open`, which reads either.
- Codex can import Claude Code history. Those copies carry the import date and made up about 80% of all messages. `~/.codex/external_agent_session_imports.json` lists many of them.
- Not every "user" row was typed by a person: summaries, interruptions and tool output use the same row type.
- Prompts written while an agent is busy are stored as another row type (`queued_command`).
- Agents often commit in git's quiet mode, which prints nothing, so the output alone misses commits.

## Live states

| Agent | Source | Tells us |
|---|---|---|
| Claude Code | `claude agents --json` | open sessions, whether each is busy, and what it waits for (`waitingFor`) |
| Codex | a lock on `~/.codex/thread-writer-locks/<id>.lock` | only that the session is open |

The Codex lock folder is not documented. A lock file without a lock means nothing, because a crash leaves the file behind.

## Sending a follow-up

**Codex:** `codex queue --thread <id> --message=<text>`. Codex starts the message when the current turn ends. Only sessions started in a terminal are known to do this, so others are refused with a reason.

**Claude Code:** a mod in `crates/messaging/claude-mod/` runs inside each session. It is JavaScript because Claude Code requires that, and it only passes messages along; the Rust code decides everything.

1. AgentMind writes the follow-up to its queue and creates an empty file, `claude/<id>.waiting`, in its data folder.
2. The mod looks for that file every two seconds. When the session is idle, it runs `agentmind claude-next <id>`.
3. The mod calls `$.prompt.submit` with the text, then reports the result with `agentmind claude-done`.

- The mod also writes `claude/<id>.alive` every ten seconds. AgentMind offers sending only when that file is less than 30 seconds old.
- After a person stops a session, Claude Code refuses prompts until that person writes again. The follow-up goes back to waiting.
- `asUser: true` is only for text the person at this computer wrote.
- Claude Code refuses submitted text that starts with `/`. AgentMind refuses a leading `/` or `!` for both agents, so a message that starts with a file path is refused too.
- If sending is cut off midway, the follow-up is marked failed and never sent again.
- `claude plugin list --json` shows whether the mod is installed. When it is installed but silent, the session has to load it with `/reload-plugins` or restart.
- A session that was killed can look ready for up to 30 seconds. Its follow-up stays in the queue.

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

## Rules for testing

Use stand-in programs, as `crates/messaging/tests/` does. A test must never reach a real session: it would spend someone's agent credit and could change their code.
