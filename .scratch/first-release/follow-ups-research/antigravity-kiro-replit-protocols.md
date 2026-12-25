# Follow-ups for Antigravity, Kiro and Replit, and the shared protocols (ACP, AHP)

Checked 25 December 2026. Newest versions seen: Antigravity CLI 1.6.4, Kiro CLI 3.13.0 and IDE 1.7.76, AHP 1.1.0, VS Code 1.151.1.
None of the three agents is installed here, so **nothing below was tried**. Marks: [doc] = the maker's documentation, [src] = read in public source, [report] = one user's or other project's account, not confirmed by us, [guess] = our conclusion.

## Short answer

- No shared route reaches a session the person opened in a terminal. ACP covers sessions AgentMind starts, or closed ones it opens again.
- AHP does let a second program join, follow live with thinking, queue, steer, answer and stop. But only for sessions inside VS Code's agent host: Copilot, Claude and Codex there.
- Antigravity and Kiro: closed command line sessions can be continued through ACP. Open ones cannot be reached, except in the Antigravity app through a "sidecar".
- Replit: nothing to build.

## 1. Google Antigravity

**Routes in (questions 1, 5)**

| Session | Route | Evidence |
|---|---|---|
| Open in a terminal | None for another program. `agy server` (1.6.0+, off by default) lets several terminals share one session, but its protocol is not described | [doc] [Agent View](https://antigravity.google/docs/cli/agent-view); request for `agy queue` still open, [#2300](https://github.com/google-antigravity/antigravity-cli/issues/2300) |
| Open in the app | A sidecar: a small program of ours that the app starts. It may run `agentapi send-message <conversation> <text>` | [doc] [Sidecars](https://antigravity.google/docs/sidecars) |
| Open in VS Code or another editor | None found | [doc] [VS Code](https://antigravity.google/docs/ide/extensions/vscode) |
| Closed, command line | `agy acp`, or `agy -p "<text>" --conversation <id>` | [doc] [ACP](https://antigravity.google/docs/cli/acp), [headless](https://antigravity.google/docs/cli/headless) |
| Closed, app or editor | Only the sidecar, while the app runs. `agy acp` answers `-32002` for these | [doc] [ACP in editors](https://antigravity.google/docs/ide/extensions/acp) |
| New task | `agy acp` or `agy -p`; in the app `agentapi new-conversation` from the sidecar | [doc] same pages |

- **Danger:** `agy acp` accepts a message for a conversation that is open in a terminal, and the model answers, but the terminal shows nothing, and a message sent during a turn was gone after a reload. [report, 1.6.1 on Linux] [#2300, comment](https://github.com/google-antigravity/antigravity-cli/issues/2300). So send only when `agy conversations list` says `idle`; `active` means open in any Antigravity program. [doc] [Conversations](https://antigravity.google/docs/cli/conversations)
- `agy --hub` (a web page on localhost) and Remote Control are for people. Neither has a described interface for programs. [doc] [Hub](https://antigravity.google/docs/cli/hub), [Remote Control](https://antigravity.google/docs/remote-control)
- `agentapi` outside a sidecar is "not meant to be called directly", says a Google collaborator. [#519](https://github.com/google-antigravity/antigravity-cli/issues/519#issuecomment-4845693162)
- **To allow the sidecar:** put a folder in `~/.gemini/config/sidecars/`; the person turns it on in the app's Automations page. A program can also write the switch into `config.json`, which skips the app's own review step. [doc] Sidecars page. AgentMind should ask first.
- `agy acp` (since 1.5.0) needs one earlier sign-in and nothing else. [doc] ACP page. That it works the same on macOS, Linux and Windows is not stated there. [guess]

**Whose words, queue, proof (2, 3, 4)**
- Through ACP the message is the person's prompt. A prompt during a turn that the same ACP connection runs **steers**; no waiting list was found. [doc] ACP in editors
- Through the sidecar it joins the running turn; whether it counts as the person's words by default is unclear (there is an `--as-user` flag). It reports success even for an unknown conversation, has no key against double sending, and on Windows keeps only the first line. [report] [#2788](https://github.com/google-antigravity/antigravity-cli/issues/2788) and `.scratch/first-release/more-agents-research.md`
- A hook cannot wake an idle conversation. `Stop` can continue with a text, as a system message; `PreInvocation` can add a `userMessage`, but only while a turn runs. Both work in app and terminal. [doc] [Hooks](https://antigravity.google/docs/hooks). So hooks can carry a waiting follow-up into an open session **at the end of a turn or during one, never when it is idle**. [guess, from that page]
- Proof: over ACP, the first `session/update`; else the new row in the transcript. Speed not found. If the answer is lost, it can arrive twice. [guess]

**Answers, stop, settings (6, 7)**
- ACP: approvals and questions come to AgentMind, and `session/cancel` stops. Mode, model and thinking level can be set; the folder is the one AgentMind gives. With `-p`, anything that would ask is refused. [doc] ACP in editors, headless
- Which model a continued conversation gets is not documented. Set it from the last one in the transcript, if known.

**Live stream (8)**
- Session the person opened: no stream for other programs. Google's own Remote Control page shows thoughts and tool steps live, so the data exists, but only there. [doc]
- Session AgentMind runs: `agy acp` sends `agent_thought_chunk`, `agent_message_chunk` and tool updates ([changelog](https://github.com/google-antigravity/antigravity-cli/blob/main/CHANGELOG.md)). `-p --output-format stream-json` gives words and duration, but only a count for thinking. [doc] After a lost connection, load again and it replays.

**Transcript (9)**
- `PLANNER_RESPONSE` rows have a `thinking` field with text, and every row has `created_at`. No duration field. [report] [CommandMate, lines 101 to 206](https://github.com/Kewton/CommandMate/blob/c813e22766c46748b6808fa00bf4fd8ebe9c3a4c/docs/design/antigravity-transcript-reader.md)
- One row per finished step, so an unfinished answer is not there. [guess] No row ends a turn; the `Stop` hook tells that. [report] same file
- Correction for `docs/agents.md` line 58: `transcript_full.jsonl` is **not** uncut. Tool output stops at about 10 KB without a mark. [report] [#2774](https://github.com/google-antigravity/antigravity-cli/issues/2774)

## 2. Kiro (Amazon)

**Routes in (1, 5)**

| Session | Route | Evidence |
|---|---|---|
| Open in terminal or IDE | None. "Sessions can only be active in one process at a time" | [doc] [Sessions](https://kiro.dev/docs/cli/chat/session-management) |
| Closed | `kiro-cli acp --agent-engine=v3`, then `session/load` and `session/prompt`; or `kiro-cli chat --v3 --no-interactive --resume-id <id> "<text>"` | [doc] [ACP](https://kiro.dev/docs/cli/acp), [headless](https://kiro.dev/docs/cli/headless) |
| New task | The same, with `session/new` | [doc] |

- The IDE and the CLI talk ACP to a separate helper over stdio, so there is no local port to join. [doc] [How Kiro works](https://kiro.dev/docs/how-kiro-works)
- A message to an open session is refused with "This session is loaded in another program", so nothing is lost in silence. [report, IDE 1.7.25] [#12853](https://github.com/kirodotdev/Kiro/issues/12853). A lease file under `~/.kiro/session-leases/` holds the owner's process number. [report, not documented]
- Requests for a way in are open: [#12175](https://github.com/kirodotdev/Kiro/issues/12175), [#9748](https://github.com/kirodotdev/Kiro/issues/9748).
- That CLI ACP also opens **IDE** sessions is likely, because both use the same V3 store. [guess] Test it first.
- **Correction:** the reply of the `Stop` hook is now documented. `{"decision":"block","reason":"<text>"}` starts another turn in the CLI. In the IDE the output only becomes context. [doc] [Hook types](https://kiro.dev/docs/hooks/types), [actions](https://kiro.dev/docs/hooks/actions). It works only when a turn ends, not in an untrusted folder, and the page does not say whose words it is.

**Queue, proof, answers, settings (2, 3, 4, 6, 7)**
- Counts as the person's words; another sender cannot be named. [report] [#12325](https://github.com/kirodotdev/Kiro/issues/12325)
- On AgentMind's own connection: `session/prompt` when idle, `_session/steer` during a turn, with `steering_queued` and `steering_injected` as proof. The person's own queue in the terminal cannot be reached. [doc] [ACP migration](https://kiro.dev/docs/cli/v3/acp-migration), [queue](https://kiro.dev/docs/cli/chat/queue-steering)
- A lost answer can mean it arrived: "Do not automatically resend the prompt". [doc] ACP migration
- Approvals come to AgentMind and `session/cancel` stops. Without ACP, tools that need approval are refused. [doc]
- A continued session keeps its agent and model. Permissions given for that session only are asked again. The folder is sent by the caller. Always name the engine, because headless uses V2 by default. [doc] headless page

**Live stream (8)**
- Only for the program that owns the session: `agent_thought_chunk`, `agent_message_chunk`, `tool_call`, `tool_call_update`, and `session_info_update` of kind `turn_completion` with the elapsed time. Nothing is kept for later listeners; after a drop, `session/load` replays. [doc] ACP migration

**Transcript (9)**
- `~/.kiro/sessions/<hash>/sess_<id>/messages.jsonl`. Thinking is a row with `payload.type: "assistant"`, `operationType: "Reasoning"` and the text in `content`, often only `...` or empty. [src of another reader] [Atuin](https://github.com/atuinsh/atuin/blob/1c0ee691f91544d0debcaef1bf234ca9e5eb602d/crates/atuin-common/src/harnesstools/kiro/session.rs)
- It can be cut in the middle of a word. [report] [#12763](https://github.com/kirodotdev/Kiro/issues/12763)
- `turn_start` and `turn_end` rows have a `timestamp`, so a turn's time can be worked out, roughly. No duration field. `pending_interaction` without `interaction_resolved` means it waits for the person. [src] same file. An unfinished answer is not in the file. [guess]

## 3. Replit

- It runs in the cloud. Its own chat can steer (default) or queue, and waiting messages can be edited, moved and deleted, only while the project is open in the browser. No way in for other programs. [doc] [Steer and queue](https://docs.replit.com/features/agent/steer-and-queue-messages)
- Its MCP server can create an app or ask for a change, after a sign-in in the browser. That starts work; it does not name a chat to continue, and says nothing about double sending. [doc] [Replit MCP](https://docs.replit.com/llms.txt)
- No live stream, no transcript on the computer, no thinking. [not found]

## 4. ACP and AHP

| Agent | ACP | AHP |
|---|---|---|
| Claude Code | Only through a Node adapter, [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) | Only when VS Code's agent host runs it |
| Codex | Only through a Node adapter, [codex-acp](https://github.com/agentclientprotocol/codex-acp) | Only when VS Code's agent host runs it |
| OpenCode | `opencode acp`, a private server that does not join the shared one ([doc](https://opencode.ai/docs/cli/acp)) | No |
| Copilot | `copilot --acp`, its own server, does not join an open terminal ([doc](https://docs.github.com/en/copilot/reference/copilot-cli-reference/acp-server)) | In VS Code's agent host. A terminal session only after it is handed over |
| Kiro | `kiro-cli acp` | No |
| Antigravity | `agy acp` | No |

**Can a second program join a session that is already open?**
- **ACP: no.** The client starts the agent and talks over stdio, the only transport defined today. [doc] [Transports](https://agentclientprotocol.com/protocol/v1/transports). The proposal for joining, `session/attach`, is still open and says "ACP currently assumes a 1:1 relationship". [#533](https://github.com/agentclientprotocol/agent-client-protocol/pull/533). Version 2 (preview) leaves it to each agent, but adds an `idempotencyKey` against double sending. [doc] [v2 sessions](https://agentclientprotocol.com/protocol/v2/session-setup)
- The Codex and Claude adapters can read a session another program owns (`_session/read`), but only its stored history. AgentMind's reader already does that. [src] [session-read.md](https://github.com/agentclientprotocol/codex-acp/blob/17f365649b0fdda2a473268d67d3b62ad8539430/docs/session-read.md)
- **AHP: yes, that is its purpose.** VS Code documents the local address for "other processes running as the same user". [doc] [LOCAL_ENDPOINT.md](https://github.com/microsoft/vscode/blob/1.151.1/src/vs/platform/agentHost/LOCAL_ENDPOINT.md). Claude and Codex are on by default there. [doc] [Harnesses](https://code.visualstudio.com/docs/agents/run/agent-harnesses). The makers' own Claude and Codex extensions, and terminals, are not part of it.

**Following live, with thinking (8), over AHP** [src, [v1.1.0](https://github.com/microsoft/agent-host-protocol/tree/a501ea480fde1adc2675243039cb6195085f4b96)]
- Start, also in the middle of a turn: `subscribe` to the chat returns a snapshot with `activeTurn` and all its parts so far, and `fromSeq`. Then `action` messages follow.
- Events: `chat/turnStarted`, `chat/responsePart`, `chat/reasoning`, `chat/delta`, `chat/toolCallStart` to `chat/toolCallComplete`, `chat/turnComplete`, `chat/turnCancelled`, `chat/error`.
- Made-up example: `{"channel":"ahp-chat:/1","action":{"type":"chat/reasoning","turnId":"t1","partId":"r1","content":"Checking the coupon"},"serverSeq":43}`
- Time: `chat/reasoning` can carry the final `duration` in milliseconds, and `chat/turnComplete` always does (`types/channels-chat/actions.ts` lines 434 and 714). That is probably VS Code's "3s". [guess]
- Lost connection: `reconnect` with `lastSeenServerSeq` returns what was missed, or a new snapshot (`docs/specification/lifecycle.md`, "Reconnection").
- Also there: replace, remove and reorder waiting messages, steer, approve a tool, answer a question, stop a turn (`types/common/actions.ts` lines 166 to 211).

Over ACP, for sessions AgentMind runs, a made-up example: `{"method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_thought_chunk","content":{"type":"text","text":"Checking the coupon"}}}}`

**Judgement.** One route for all agents does not exist. Use AHP for everything inside VS Code, because our code already speaks it. Use ACP only for Kiro and the Antigravity CLI, for closed sessions and new tasks. For Claude, Codex, OpenCode and Copilot in a terminal ACP adds nothing over their own routes, and two need Node. Making AgentMind itself a host would cover only sessions started through it.

## 5. Secrets in streamed text

A key can be cut between two `chat/delta`, `chat/reasoning` or ACP chunk messages, and Kiro's stored thinking can end inside one. `clean` (`src/secrets.rs` line 39) works on whole text, and several rules need the text before: `Private Key:` on one line and the value on the next, or a `BEGIN PRIVATE KEY` block. So: join all pieces of one part, hold back the last unfinished word until a space or the end of the part, and clean the **whole joined text** again each time, a few times a second in the background. Never clean, store or share a single piece. One small gap by reading the rules: the first 5 characters of a cookie value with spaces can show for a moment. Holding back the whole last line closes it, but the text then appears in jumps. [src, not tried]

## 6. Best route per kind of session

| Session | Route |
|---|---|
| Copilot, Claude or Codex inside VS Code's agent host | AHP: live, queue, steer, answer, stop |
| Antigravity CLI, closed | `agy acp`, only when listed as `idle` |
| Antigravity CLI, open | Wait until it is closed. A hook could deliver at the end of a turn, not when idle |
| Antigravity app, idle, busy or closed there | Sidecar, after the person allows it and after a test. Send only when idle |
| Antigravity in an editor | None |
| Kiro, closed (also stopped by the person) | `kiro-cli acp` with the V3 engine |
| Kiro, open: idle, busy or waiting | None. Keep the follow-up and send it after closing. In the CLI the `Stop` hook could deliver at the end of a turn |
| Waiting for an answer, Antigravity or Kiro | Only in its own window, unless AgentMind runs the session |
| Out of credit | How these agents report it was not found. Show their error and do not send again |
| Replit | Open it in the browser |

**What cannot work, and what the person should see**
- Antigravity, open in a terminal: "This conversation is open in a terminal. Close it there and AgentMind will send your message."
- Antigravity, app or editor without the sidecar: "Antigravity takes messages for this conversation only in its own window."
- Kiro, open: "Kiro lets only one program use a session. Close it in Kiro and AgentMind will send your message."
- Waiting for an answer: "It is waiting for your answer in its own window."
- Lost answer: "This may have arrived. Check before you send it again."
- Replit: "Replit runs in the cloud. Continue there."

## 7. Smallest changes to our code, in order of value

1. **Live view for VS Code.** `crates/messaging/src/vscode.rs` already connects and subscribes, but `ask` (line 216) drops the `action` messages. Keep one connection open for the session on screen, and show thinking, words, tool steps and times through the filter as in part 5.
2. **Claude and Codex in VS Code.** `Host::sessions` (line 188) keeps only `copilotcli`. Let the other two in, for the same queue and live view. How the host names them, and how to match their ids to our transcripts, must be checked first.
3. **Keep thinking from transcripts.** Antigravity `thinking` and Kiro `Reasoning` (skip empty and `...`). `src/ingest.rs` (near line 936) reads neither today.
4. **One small ACP client** over stdio for Kiro and `agy`: closed sessions, new tasks, approvals, stop. Never resend after a lost answer. An official [Rust library](https://agentclientprotocol.com/libraries/rust) exists.
5. **Antigravity sidecar**, only after a test on a computer that is signed in.
6. **Fix `docs/agents.md`:** line 58 ("uncut") and line 125 (the sidecar is documented; it steers, by report).

## 8. Not found or not checked

Nothing was run. Not found: delivery speed for any of the three, behaviour out of credit, the model of a continued Antigravity conversation, whether Kiro's ACP opens IDE sessions, and how often either transcript is written during a long answer. Points marked [report] come from single accounts and can change with the next version.
