# Codex

What Codex does that our code cannot tell you. [Working with the agents](../agents.md) has what holds for every provider.

"Tried" means macOS, the real program, a made-up home and a stand-in model, with version 0.178.0 or 0.180.0 in December 2026.

## Three ways in

| The session | Way | Code |
|---|---|---|
| AgentMind started it, or goes on with it after it finished | The direct line: `codex app-server` in the session's folder ([decision 0030](../adr/0030-one-keeper-one-contract.md)) | `crates/messaging/src/codex/line` |
| Open in a terminal, in Codex's shared server | That server, through `codex app-server proxy` | `crates/messaging/src/codex/server.rs` |
| Open in the app, an editor or with `--no-daemon` | `codex queue`, and the transcript for what it does | `crates/messaging/src/codex.rs` |

The recordings of the real 0.180.0 are in `crates/messaging/tests/real/codex-0.180.0`. The rest of the direct line comes from the [documentation](https://learn.chatgpt.com/docs/app-server.md), the source and the types of `codex app-server generate-ts --experimental`, and was run with a stand-in only.

## Transcript

`~/.codex/sessions/<year>/<month>/<day>/rollout-<time>-<id>.jsonl`. `CODEX_HOME` moves `~/.codex`.

- After seven quiet days Codex compresses a transcript to `.jsonl.zst`. When the session goes on, it unpacks the whole file and appends. For a moment both exist, and Codex reads the plain one. Always open a transcript with `ingest::open`.
- **A fork can hold only its new rows** and point to the file with the others (`history_base`). An edit in Codex does the same in a new file of the same thread. `rollout.rs` joins them. So one session can have several transcripts, and what is read back can be in any of them.
- Codex can import history of Claude Code. The copies carry the date of the import, and made up about 80% of all messages on one computer. `external_agent_session_imports.json` lists many of them. Their turns have no length.
- `source` in the first row says nothing about where a session runs: `vscode` also stands there for a terminal and for our direct line.
- **Sub-agents** have a transcript of their own beside the others. One that was started with the conversation so far begins with a copy of it, which `rollout.rs` leaves out. In old files without ids the copy cannot be told from the rest, and shows. Codex can encrypt the task, and then the page has only a name.
- Codex's own helpers, such as `review` and `guardian`, are not listed. Their edits and tokens count for the session.
- **A thread that an agent began with `create_thread`** says so in its first turn: a `function_call_output` with that `name`, the `namespace` `codex_tui` or `codex_app`, and a text that begins with `<codex_delegation>` and `<source_thread_id>` ([source](https://github.com/openai/codex/blob/cfbdbdcc4a63/codex-rs/tui/src/dynamic_tools.rs), 28 December 2026, never tried with the real program). So it stands below that thread in the sidebar. `send_message_to_thread` writes the same text and begins nothing. A thread that was read before 0.8.9 stands alone until its transcript is read anew. The task in that text is not shown yet.

## Live state

- A lock on `thread-writer-locks/<id>.lock` says that a session is open (not documented). A file without a lock means nothing, because a crash leaves it. The shared server keeps the lock for 60 seconds after the last window left. A person can never close a session there, so only one in a program of its own gets "Continue here".
- **Nothing says that Codex waits for a permission** outside of a server that we hear.
- `thread/resume` in the shared server also opens a session that is not there. Ask `thread/read` first. Until `thread/unsubscribe` no other program can write to it.
- What is cut off by a message that joins the turn gets no `item/completed`.

## Follow-ups

- `codex queue` works for every open session. The app looks into it every 10 seconds.
- **`codex queue` exists since 0.149.0** (`Subcommand::Queue` in `codex-rs/cli/src/main.rs`, first in the tag `rust-v0.149.0`, commit 83d0153 of August 2026). An older Codex takes `queue` for a prompt and answers `error: unexpected argument '--thread' found` with exit code 2. With such a Codex AgentMind tries nothing: the message waits until the session is closed there or a newer Codex is found.
- **After a stop by the person, waiting messages stay without a word**, although `codex queue` reports success. At a used-up limit all of them are started, refused and gone within milliseconds. So hand over one at a time, and none after a stop.
- **Never queue while a `codex exec` of the person runs the session.** The message is started and cut off when that program ends.
- "Send now" is `turn/steer`. A command runs to its end first, but a thought or an answer that is being written is cut off and begun again. The words come after an open question is answered.
- **The same `clientUserMessageId` sent twice arrives twice.** So AgentMind reads the transcript first, and gives only words again that are not in it.

## The direct line

- **Do not name the folder in `thread/start`.** With `cwd` and a sandbox that may write, Codex notes in the person's `config.toml` that the project is trusted ([source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/src/request_processors/thread_processor.rs)). The program runs in the folder instead, and the mode is chosen after the start.
- **`thread/resume` forgets a sandbox without a name**, except the read-only one ([source](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/app-server/src/request_processors/persisted_resume_settings.rs)). It would take that of the person's settings, which can allow more. So AgentMind compares the answer with the last `turn_context` and says the old one again. Folders that were added to it are lost.
- What the page cannot show whole is refused: tools of MCP servers that want a yes, wider rights for a whole turn, input for a running command, and secrets. Nobody else has the session open, so it would wait for ever.
- **Without a connection Codex tries for ever.** AgentMind shows its words, "Reconnecting... 2/5", and only the person ends the turn.
- Our program holds the session's lock too. For up to thirty seconds after a turn no other program can go on with it.
- A session that `codex exec` began has the approval rule `never`, and asks nothing until the person chooses a mode.
- In a folder that is not trusted, a task without a mode can only read. That a new worktree counts as trusted with its main checkout was not tried.

## Stop and questions

- `turn/interrupt` ends a turn within milliseconds, also in a command. On the direct line AgentMind ends the program afterwards, so that nothing runs on. An empty `turnId` stops a session that starts, so never send one.
- A question comes to every client of the server, and the first answer counts. For a change of files the question only names it, so the page shows the diff of its item.
- "For this session" is `acceptForSession`, which the server [keeps in memory](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/core/src/tools/sandboxing.rs).
- Own words to a question go as `None of the above` with `user_note: <words>`, [as its terminal writes them](https://github.com/openai/codex/blob/rust-v0.180.0/codex-rs/tui/src/bottom_pane/request_user_input/mod.rs).
- Codex has no request for a plan. The turn ends with it, and the next message goes on.
- **What its review denied can only be read here** (`item/autoApprovalReview/completed`, which the schema calls unstable). [`/approve`](https://learn.chatgpt.com/docs/sandboxing/auto-review) is for its terminal, and the request for programs has no description.
- Commands in the background end one by one with `thread/backgroundTerminals/terminate` (from the types, with a stand-in only).

## Commands and pictures

- `codex queue` [accepts text only](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli). Codex names its skills (`skills/list`) but not its commands. So AgentMind offers the skills, sent as `$<skill>`, and `/compact` and `/review`, which are requests of the server. The prompts in `~/.codex/prompts` stand in no list.
- A picture goes as a path in the text. Codex opens it with `view_image`.

## Models and modes

- Model, effort and mode go through `thread/settings/update` before the message, and count for all that follows in that session. It is marked experimental. `turn/steer` takes none of them.
- `codex queue` refuses `--model`. So a session that is open in a program of its own cannot change its model from here.
- A session of another model provider can fail with `modelProviderMismatch`.

| Mode | Sandbox | Approval | Reviewer |
|---|---|---|---|
| Read only | `read-only` | `on-request` | `user` |
| Workspace | `workspace-write` | `on-request` | `user` |
| Approve for me | `workspace-write` | `on-request` | [`auto_review`](https://learn.chatgpt.com/docs/sandboxing/auto-review) |
| Full access, without checks | `danger-full-access` | `never` | |

- **A mode takes the place of the person's own [permission profile](https://learn.chatgpt.com/docs/permissions).** After Read only a session could read a path that the profile denied. So AgentMind shows no mode for such a session, and only the person chooses one.
- Plan is not offered. It is a collaboration mode that only the shared server takes, and it wants the model with it.
- A copy of a session with Full access begins in Workspace.

## Forks

`thread/fork`, with `lastTurnId` or `beforeTurnId` to cut. The second is experimental. Codex cuts only between two turns. While the server that made the copy ends, the copy counts as open, so AgentMind waits for its end. Outside a Git repository Codex refuses.

## Accounts

A second account is another folder in `CODEX_HOME`, which has to exist ([variables](https://learn.chatgpt.com/docs/config-file/environment-variables)). `CODEX_ACCESS_TOKEN`, `CODEX_API_KEY` and `OPENAI_API_KEY` beat its login, and `CODEX_SQLITE_HOME` or `sqlite_home` can move its state elsewhere (not tried). `account/read` says the address and no name, and for a key only `{"type": "apiKey"}` (tried with 0.180.0 and a made-up key).

**Another account goes on with the same session** ([decision 0040](../adr/0040-the-same-session-for-every-provider.md)): `CODEX_HOME` of the other account, `sqlite_home` of the first, and one folder of locks for all homes. Tried on 29 December 2026 with 0.180.0 and two homes without a login:

- The original file is written, and the first home has every message.
- **Without the shared locks two programs wrote into one session.** With them the second is refused, also during a turn, and after a crash the other side goes on at once. `thread-writer-locks` is not documented, so **try this again with each new version**: two homes, one session, a second writer has to hear "already has an active writer".
- Codex finds a session by its state, not by its files. An empty state is filled with the sessions of its own home, so AgentMind asks the first home before.
- A branch needs the file of its beginning in `sessions` or `archived_sessions` of its own home. A hard link is enough.
- **The server can refuse encrypted reasoning of another organization** with `invalid_encrypted_content` ([53713](https://github.com/openai/codex/issues/53713), [13724](https://github.com/openai/codex/issues/13724)). Codex has no option to leave it out. The transcript keeps the message, so nothing is lost, and AgentMind offers a new session with a quote. By one report two ChatGPT logins went on without a refusal.
- On Windows the links are junctions, which was only read.

## Tokens

- `token_usage_record` has one row for each answer since 0.153.0. Older files have only `token_count`, which repeats when nothing but the limits changed.
- `input_tokens` includes the cache, and `output_tokens` the reasoning.
- A fork and a sub-agent begin with the `token_count` rows of the other thread. So these count only until the first record.
- The window size and the limits of the subscription stand in the transcript. With several accounts `account/rateLimits/read` is asked. A free plan has one window of 30 days (seen with 0.180.0).

## Which program

Codex is often there more than once, and the first on the PATH can be an old one that a terminal of the person does not run (issue 143, seen on Windows with 0.146.1 beside a newer one). The same rule holds for the program of every agent, by the name that AgentMind runs (`kiro-cli`, never `kiro`, which opens an editor). AgentMind looks on its own PATH, on the PATH of the person's login shell (macOS and Linux), in `~/.local/bin` and npm's `%APPDATA%\npm`, in the Windows folder of the Kiro and Cursor installers, and for Codex also in `CODEX_INSTALL_DIR` and `%LOCALAPPDATA%\Programs\OpenAI\Codex\bin` (`scripts/install/install.sh` and `install.ps1`). Where several are found, the newest runs, the first of them on a tie. Each is asked for its version once, again only when its file or the folder it leads to changes, so an update is seen without a restart. A test of a stand-in therefore needs a made-up `HOME`, `USERPROFILE`, `APPDATA` and `LOCALAPPDATA`, and no `CODEX_INSTALL_DIR`. A test that makes the whole app without stand-ins calls `without_agents` first, because its background work asks every agent; in the tests of messaging itself that is on already.

An update changes the copy that AgentMind runs, by the one list of commands in `crates/messaging/src/update.rs` (npm, pnpm, bun, Homebrew or Codex's own installer, as `codex-rs/tui/src/update_action.rs` names them; [Updates](README.md#updates)). The session that waits for a newer Codex has the button "Update", which does what Settings > Providers does; "Copy the command" only stands where that list says the person must run it (WinGet). When an older copy lies in another folder, the row in Settings > Providers says so, because a terminal may start that one.

## On Windows

npm installs Codex as `codex.cmd`. cmd.exe refuses line breaks, stops at 8,191 characters, and can run a `node.exe` that lies in the project. So AgentMind reads which file the script starts, and starts that itself. Any other `.cmd` is refused. When such a Codex does not answer in time, only its Node program is ended, and the one behind it can go on.

## Updates

`codex update` exists since 0.126.0 (openai/codex#19933, in the tag `rust-v0.126.0` and not in `rust-v0.125.0`) and finds by itself how Codex was installed. AgentMind runs it only for the standalone installer's copy (`packages/standalone/`). A standalone Codex before 0.126.0 gets its installer again, as such a Codex itself proposes, without questions: `curl -fsSL --proto =https https://chatgpt.com/codex/install.sh | CODEX_NON_INTERACTIVE=1 sh`, on Windows `$env:CODEX_NON_INTERACTIVE=1; irm https://chatgpt.com/codex/install.ps1 | iex` in PowerShell. Both scripts read `CODEX_NON_INTERACTIVE` ([install.sh](https://github.com/openai/codex/blob/main/scripts/install/install.sh), [install.ps1](https://github.com/openai/codex/blob/main/scripts/install/install.ps1)), and both addresses lead to `releases.openai.com` over https. [What runs for each place](README.md#updates).
