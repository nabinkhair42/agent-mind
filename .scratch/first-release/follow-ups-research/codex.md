# Codex: follow-ups that feel smooth (25 December 2026)

Marks: **T** tried here, **D** documented, **S** read in source, **U** reported by users, **G** guess.
Tried with codex-cli 0.178.0 on macOS, a made-up `HOME` and `CODEX_HOME`, a stand-in model on localhost, and all other network blocked. "App version" means the Codex program inside the installed ChatGPT app (0.180.0-alpha.5.1), started as `codex app-server` in the same made-up home. The app itself was never driven. Windows, Linux and the editor extension were not tried.
Source paths are below [codex-rs at rust-v0.178.0](https://github.com/openai/codex/tree/rust-v0.178.0/codex-rs). The trial scripts are not kept here.

## First: a finished session (issue 37)

**1. Continue it as the same thread.** `codex exec resume --json --skip-git-repo-check <id> -`, text on stdin.
- It kept model, sandbox, approval rule and folder of the saved thread, also when started from another folder. **T** with a read-only session with its own model. So the fact in issue 37 ("can only read files unless the settings allow more") is wrong for this version.
- First releases with this: saved sandbox [0.172.0](https://github.com/openai/codex/commit/89feadf3c), saved approvals [0.174.0](https://github.com/openai/codex/commit/6b776372f). **S** Ask for 0.174.0.
- It writes to the same transcript. `codex resume <id>` showed every turn afterwards. **T** A new app server read the new turns too. **T**
- It works after the person had stopped the last turn. **T**
- Limit: nobody can answer an approval. Codex rejects it at once and the agent goes on. The saved rule stays as it was. **T**
- Full access stays full access. **T** The box must say so. A teammate's follow-up would run with it too: decide this before issue 37 covers other computers.

**2. Be sure that nobody has it open.** Codex guards this itself. Every writer takes the lock `thread-writer-locks/<id>.lock` (`rollout/src/writer_lock.rs` 45-90 **S**). If anyone holds it, `exec resume` ends with an error, "already has an active writer", and sends nothing. **T** So start it without fear, and on that error use `codex queue`.
- An app server like the one of the desktop app holds the lock from the moment it starts or opens a thread, not only during a turn. **T** with 0.178.0 and the app version. So we do **not** call its open sessions finished. We call them open and then refuse them (`TerminalOnly`), which is also wrong, see below.
- It drops the lock 60 seconds after the last window left the thread (`thread_unload_delay_secs`, [D](https://learn.chatgpt.com/docs/app-server.md)). **T** Only reading a thread takes no lock. **T** So a thread that is visible in the app can still have no lock (**G**: we do not know when the app reads and when it opens). Continuing it is then safe for the transcript.
- An old report says the app kept the lock until it quit ([37450](https://github.com/openai/codex/issues/37450), 0.147 **U**).

**3. What the app shows when another program adds a turn.**
- App has the thread open: only `codex queue` gets in, and the app's own server runs the turn with full live events, 9.2 and 9.3 seconds later. **T**
- App has let go of it: its server gets no event at all; a new read returns the new turn. **T** So the window probably stays old until the person opens the thread again. **G**
- While AgentMind runs the turn, the app and the terminal cannot write. The terminal says "This conversation is open in another app" (`tui/src/chatwidget/rendering.rs` 126 **S**). Users report the same for the app, as a still picture without live updates ([67574](https://github.com/openai/codex/issues/67574) **U**). `exec resume` frees the thread as soon as it ends.

## A bug in our code that hits most terminal sessions

Since 0.158.0 or shortly before, `codex` in a terminal starts a **shared background server** by default and runs the thread there (`features/src/lib.rs` 1277; off or absent at 0.155.0 **S**). Such a session has `source: "vscode"` and `originator: "codex-tui"` in its transcript. **T** Only `--no-daemon`, `--profile`, most `-c` options and a few others still give `source: "cli"`. **T/S** (`tui/src/daemon_startup.rs`)

`codex_sessions` in `crates/messaging/src/agents.rs` allows only `source == "cli"`. So AgentMind refuses normal terminal sessions of today's Codex with "can only receive follow-ups when they were started in a terminal".
The restriction is not needed: every app server watches the queue, whoever started the session (`ext/queue/src/service.rs` 119-290, `app-server/src/extensions.rs` 91 **S**; **T** for shared server, `--no-daemon` terminal and app version). ADR 0003 says "A Codex session opened in the Codex app cannot receive follow-ups": outdated.

## How `codex queue` works

- [Documented](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli). First in 0.149.0; `--resume` since 0.166.0.
- It writes a row to `queue_1.sqlite` in `CODEX_HOME`, at most 100 per thread and about a million characters each. **S** It goes through the shared server when one runs, else through one of its own. **S**
- Who starts it: the server that holds the thread, when the thread is idle. Same server: at once (under 50 ms). Another server: it looks every 10 seconds. **T**
- It counts as the person's words (role `user`), and an open terminal shows it live like typed text. **T** Users report that the app sometimes does not show a waiting message ([52079](https://github.com/openai/codex/issues/52079) **U**).
- Session waits for an approval: the message waits until the turn ends. **T**
- **After the person stopped a turn, nothing starts.** The message stays, also after `queue --resume` and a new opening, until a later turn ends. **T** `codex queue` still prints success. We then show "sent" for something that nobody reads.
- Closed session: the message waits until someone opens it. `--resume` opens it in the shared server (0.2 s, saved rights kept **T**), but only if that server runs. Otherwise it prints a warning and ends with success. [D](https://learn.chatgpt.com/docs/developer-commands.md?surface=cli)
- The command cannot list, change or remove. The app server can: `thread/queue/list`, `update`, `reorder`, `delete`, `start`, all **T**. They are experimental and need `experimentalApi: true`.
- **Used-up credit:** three waiting messages were started, refused and gone within 25 ms. **T** This confirms issue 33.
- **Trap:** two messages waited in a finished session, then `exec resume` ran. The first joined the turn; the second was started and cut off when the command ended. **T** Hand over one at a time and this cannot happen.

## The app server

JSON-RPC, [documented](https://learn.chatgpt.com/docs/app-server.md), though the command page says it "may change without notice". `codex app-server generate-json-schema --out <dir>` prints the exact schema of the installed version. **T** Without the experimental flag it has `thread/start`, `resume`, `read`, `list`, `loaded/list`, `unsubscribe`, `turns/list`, `turn/start`, `steer`, `interrupt`.

| Way in | Use |
|---|---|
| `app-server-control/app-server-control.sock` in `CODEX_HOME`, WebSocket on a Unix socket | the shared server; terminal sessions live here |
| `codex app-server proxy` | the same, over stdin and stdout, so no socket code for each system. Handshake **T** on macOS |
| `codex app-server` | a server of our own over stdio, one JSON object per line. The app is started this way (seen in the process list) |
| `codex app-server daemon start` | starts the shared server. For an npm install it first copied itself into `CODEX_HOME` (362 MB, 2.4 s **T**) and can update itself. AgentMind should not do this unasked |

- **Many clients on one thread: yes, in the same server.** A second client joined a terminal's thread, and both saw everything. **T** Two servers cannot share a thread: `thread/resume` is refused. **T**
- `turn/steer` joins the running turn; the terminal showed it. **T** The model's running answer was cut and asked again.
- `turn/interrupt` stops it. **T** The terminal shows "Conversation interrupted".
- **Approvals:** each client gets `item/commandExecution/requestApproval` with command, folder, reason and allowed answers; one that joins later gets it again. Answered with `{"decision":"accept"}` or `"cancel"` from the second client; the terminal went on. **T** Without any client the turn waits. **T** File changes, permissions and questions (`item/tool/requestUserInput`) have the same form. [D](https://learn.chatgpt.com/docs/app-server.md), not tried.
- `thread/read` gives the true state: `idle`, `active` with `waitingOnApproval` or `waitingOnUserInput`, `systemError`, `notLoaded`. `notLoaded` can also mean that another server has it. **T**
- After resuming, call `thread/unsubscribe`, or the app stays locked out. With `config: {"thread_unload_delay_secs": 0}` on `thread/resume` the lock went at once. **T**
- Closing the terminal does not end a running turn; it goes on in the shared server. **S/T** for a dropped client.

**Proof and double sending.** Our `clientUserMessageId` comes back as `clientId` in the live event and as `client_id` in the transcript. **T** But Codex does not use it to refuse doubles: the same id queued twice ran twice, and steered twice arrived twice. **T** After a lost answer, look for the id in `thread/queue/list` and in the transcript before trying again. `codex queue` makes its own id and does not print it; there only the text, the time and `turn_trigger: "queue"` in `task_started` help.

## Desktop app and editor extension

- Both run threads through an app server ([D](https://learn.chatgpt.com/docs/app-server.md) names the extension). The supported way in is `codex queue`. No documented way to steer, stop, approve or follow live from outside.
- Links ([D](https://learn.chatgpt.com/docs/reference/commands.md)): `codex://threads/<id>` opens a chat. `codex://new?prompt=…&path=…` opens a new one with the text filled in, not sent. A link cannot put text into an existing chat. Good for "Open in Codex".

## 8. Live stream

- **Terminal session in the shared server: yes. T** `thread/resume` with `excludeTurns: true`, then events:
  `{"method":"item/reasoning/summaryTextDelta","params":{"threadId":"…","turnId":"…","itemId":"rs_1","delta":"**Counting ","summaryIndex":0}}`
  Also `turn/started`, `turn/completed` (with `durationMs`), `item/started`, `item/completed`, `item/agentMessage/delta`, `item/commandExecution/outputDelta`, `thread/status/changed`.
- **Joining in the middle or after a lost connection:** resume again. The turn goes on without us. The reply holds the unfinished turn with the thinking or words so far (`initialTurnsPage`, experimental; or resume without `excludeTurns`, deprecated). New pieces follow. **T** `item/completed` holds the final text and replaces the pieces.
- **App, extension, `--no-daemon` terminal: no.** Another server refuses. Only the transcript is left.
- **`codex exec --json`** prints whole items only: in a slow turn the thought came at 4.8 s and the answer at 17.4 s, no pieces. **T**
- **Transcript:** written when each item is done, within about 0.1 s. Nothing of an unfinished answer is in it. **T** So even without a stream we can show "thinking" titles, steps, turn start and turn end while it works.
- **Secrets** can be split between any two deltas, between the words of one `itemId` and also between two command output pieces. Join per `itemId` (and `summaryIndex`), clean the whole text each time, and hold back the last unfinished word or line. A key block over several lines must stay hidden until its end or `item/completed`.

## 9. What the transcript keeps

| What | Row and field |
|---|---|
| Thinking, readable | `response_item` / `reasoning`, `summary[].text`. Also `event_msg` / `item_completed`, `item.type: "Reasoning"`, `item.summary_text[]`. The first bold words are the title |
| Thinking, full | normally only `encrypted_content`. `content` and `raw_content` were empty (stand-in model) |
| Time of a thought | `started_at_ms` and `completed_at_ms` in that `item_completed` row |
| Time of a turn | `event_msg` / `task_complete`: `started_at`, `completed_at`, `duration_ms`. Stopped: `turn_aborted`, same fields, `reason` |

All **T**. New threads use "paginated" history ([D](https://learn.chatgpt.com/docs/app-server.md)); old ones have `event_msg` / `agent_reasoning` instead of `item_completed` (`rollout/src/policy.rs` 143-180 **S**). The `reasoning` row is in both. How often real models send a summary depends on the model and `model_reasoning_summary`; not checked.

## New tasks

- "Can only read files" is true only for a folder the person has not trusted. In a trusted one `codex exec` could write in the folder. **T** `-s workspace-write` gives that right explicitly. **T**
- A task from `codex exec` has `source: "exec"`, and Codex lists leave that out by default. **T** for `thread/list`. So the person does not find it in Codex. `thread/start` on an app server gives `source: "vscode"`, which is listed. **T**

## Best route per kind of session

| Session | Now, with commands only | Later, with an app server client |
|---|---|---|
| Terminal, idle or busy | `codex queue`, one at a time | live view, stop, steer, change or take back |
| App, extension, `--no-daemon` | `codex queue`, up to 10 s | the same; view from the transcript |
| Finished | `codex exec resume` | own `codex app-server` over stdio: also approvals and live view |
| Waits for an approval | queue; answer it in Codex | answer here, shared server only |
| Stopped by the person | hold it in AgentMind while the session is open | `turn/start` in the shared server |
| Out of credit | hold it, send one after the reset | the same |

**What cannot work, and the sentence**
- Stopped, and open in the app: "You stopped this session. Codex takes your follow-up after you write there once."
- Approval in the app or extension: "Codex waits for your answer. Open it in Codex to answer."
- Continued finished session that needs a permission: "Codex goes on with the rights this session had. What needs your permission is refused."
- Older than 0.174.0: "Update Codex to continue finished sessions here."

## Smallest changes, in order of value

1. Drop the `source == "cli"` check and `TerminalOnly` in `agents.rs` and `lib.rs`. A few lines; opens terminal, app and extension sessions at once.
2. Finished sessions: `start_codex` with `exec resume … <id> -`. On "already has an active writer" use `codex queue`. Show the saved rights from the last `turn_context` row before sending.
3. Hand over the next follow-up only after `task_complete` of the one before (issue 33). Hold all while the last turn ended with `turn_aborted` or a used-up limit. `busy` for Codex can come from the same rows: `task_started` without an end.
4. Read `reasoning` summaries and the durations in the reader.
5. Correct `docs/agents.md`, ADR 0003 and issue 37.
6. One small app server client for live view, stop and approvals. The WebSocket code of `vscode.rs` fits, over `codex app-server proxy`. New tasks through it would show up in Codex.

**Not found or not checked:** the app's own window; the extension's Codex version; questions and file approvals; Windows and Linux; whether our lock probe (`try_lock_shared`) can make Codex believe for a moment that the thread is taken (**G**: possible, very rare).
