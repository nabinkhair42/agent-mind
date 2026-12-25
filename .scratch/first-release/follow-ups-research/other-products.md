# How other products let a person write to agent sessions

25 December 2026. Marks: **[D]** documented by the maker, **[S]** read in public source, **[R]** reported by users in an issue or forum (not checked by me), **[G]** my guess. **Nothing was tried**: no app was run and no installed app was opened, so the look of closed apps (Codex app, Claude Desktop, Conductor) comes from their documents and from issues. Sources pinned at: openai/codex `69820490a3b0` (Apache-2.0), microsoft/vscode `37fc5ba5256b` (MIT), pingdotgg/t3code `e9754a4dd640` (MIT), zed `51241d4560e9` (GPL parts: described only).

## 1. The hard case: sessions that were started somewhere else

**I found no product that writes to any already open terminal session with nothing done before.** Each one owns the process, asks for one step, or takes the session over.

| Product | Owns or joins | What the person does for an outside session |
|---|---|---|
| Codex app, phone | Owns; the phone pairs with the desktop app by QR code, the CLI cannot set it up [[D]](https://learn.chatgpt.com/docs/remote-connections) | `codex queue --thread <id> --message`, with `--resume` for one that is not loaded [[D]](https://learn.chatgpt.com/docs/developer-commands?surface=cli). Joining a running CLI session live from the app is an open wish [[R]](https://github.com/openai/codex/issues/27565) |
| Claude Remote Control | Joins its own sessions (terminal, VS Code, Desktop) | `/remote-control` once per session, or once "Enable for all sessions" in `/config`. Needs a claude.ai plan, not an API key [[D]](https://code.claude.com/docs/en/remote-control) |
| Claude agent view | Owns background sessions | A reply to an exited session starts it again from its saved conversation [[D]](https://code.claude.com/docs/en/agent-view) |
| VS Code | Owns; lists outside Copilot CLI, Claude and Codex sessions of the last 7 days | Open it and write; from then on it is VS Code's. Codex: "This chat is open in another app": quit the other app, then Retry. The draft stays [[D]](https://code.visualstudio.com/docs/copilot/chat/chat-sessions) |
| Cursor (now documented as "Grok Build Agents Window") | Owns | `/remote-control` in its own window; the agent loop then moves to the cloud, tools stay on the computer [[D]](https://docs.grok.com/build/agents-window/help/ai-features/mobile-app.md) |
| Happier | Owns, or follows outside ones as "Direct" | Read at once; to write choose "Take over", "Take over + import" or "Stop and take over" [[D]](https://docs.happier.dev/sessions/continuing-a-session). Its optional shared Claude terminal must be started by Happier [[D]](https://docs.happier.dev/sessions/claude-unified-terminal) |
| Happy | Wraps | Must start with `happy claude` [[D]](https://github.com/slopus/happy). A phone message to an idle local session was queued in silence until the terminal quit [[R]](https://github.com/slopus/happy/issues/1388) |
| Nimbalyst (Crystal ended Feb 2026 [[D]](https://github.com/stravu/crystal)) | Owns | File > Import Claude Code Sessions, then resume [[D]](https://nimbalyst.com/docs/session-management/import-claude-code-sessions.md) |
| Zed | Owns | "Import Threads", then restore one [[D]](https://zed.dev/docs/ai/external-agents) |
| Superset (now Paradev) | Owns | Resume or fork by session id [[D]](https://docs.paradev.com/agent-sessions.md) |
| Warp | It is the terminal, so it joins what runs in it | One click on a chip to share. For Claude notifications it offers a **one-click plugin install** when it is missing; by hand, `/reload-plugins` is needed [[D]](https://docs.warp.dev/_llms-txt/agents.txt) |
| Conductor, Vibe Kanban, T3 Code | Own | No way in found in their documents |
| Omnara | Became a platform for hosted agents [[D]](https://docs.omnara.com/llms.txt) | No longer comparable |

Vibe Kanban's company closed in April 2026; the project lives on as open source [[D]](https://www.vibekanban.com/blog/shutdown).

What this means for us:
- Warp has the same problem and solves it with a button, not an instruction. That supports issue 34.
- Two apps on one session get out of step: messages missing until reload [[R]](https://github.com/microsoft/vscode/issues/331259), no history shown [[R]](https://github.com/microsoft/vscode/issues/334547). So never open a second writer beside a live one.
- [Decision 0003](../../../docs/adr/0003-queued-follow-ups.md) turned down Claude Code's inbox socket as undocumented. The socket is now documented, also for "a script or hook to post into a session" [[D]](https://code.claude.com/docs/en/cross-session-messaging#the-sessions-inbox-socket). But a message there counts as from **another session, not from the person**, and cannot approve anything. The Claude report should judge it; it is no clean replacement for the mod.

## 2. Queue, steer or interrupt

*Queue*: after the turn. *Steer*: read at the next step, the turn goes on. *Interrupt*: the turn is cut off.

| Product | Default while busy | The other way | Waiting message |
|---|---|---|---|
| Codex CLI | Steer: Enter | Tab queues; Esc interrupts and sends [[D]](https://learn.chatgpt.com/docs/developer-commands?surface=cli) | Three titled groups: after next tool call, at end of turn, queued; Shift+Left edits the last [[S]](https://github.com/openai/codex/blob/69820490a3b0/codex-rs/tui/src/bottom_pane/pending_input_preview.rs) |
| Codex in an editor | **Queue** | Cmd/Ctrl+Shift+Enter for one message [[D]](https://learn.chatgpt.com/docs/developer-settings) | |
| Codex app | A setting; the page does not name the default [[D]](https://learn.chatgpt.com/docs/reference/settings) | OpenAI's own guide: "Queue is the safe default" [[D]](https://developers.openai.com/blog/mastering-codex-remote-for-engineering) | |
| Claude Code terminal | Between: read after the running tool calls, in the same turn; else at its end | Ctrl+Enter sends now; Esc stops and sends what waits [[D]](https://code.claude.com/docs/en/interactive-mode#queue-messages-while-claude-works) | Grey until Claude starts on it; Up takes all back |
| Claude Desktop | Steer: Enter | Stop button [[D]](https://code.claude.com/docs/en/desktop) | |
| Cursor | **Queue** | Ctrl/Cmd+Enter sends now; Steer is a setting [[D]](https://docs.grok.com/build/agents-window/agent/overview.md) [[R, staff]](https://forum.cursor.com/t/options-to-queue-requests-like-it-was-before/172313) | Drag to reorder |
| VS Code | Its pages disagree: [`steer`](https://code.visualstudio.com/docs/chat/chat-overview) and [`queue`](https://code.visualstudio.com/docs/agents/reference/ai-settings) [D]. An issue calls steer the default | Send menu: Add to Queue, Steer with Message, Stop and Send | Drag to reorder |
| Happier | Steer; waits if it cannot | Queue, or Interrupt and send [[D]](https://docs.happier.dev/sessions/pending-queue) | "Pending (N)": up, down, edit, remove, send now; saved first |
| Zed | **Queue** | "Steer" per message, own agent only: it cannot see the steps of others. Enter twice interrupts [[D]](https://zed.dev/docs/ai/agent-panel) | Edit, remove one or all |
| Superset/Paradev | Steer; queues if it cannot | Cmd/Ctrl+Enter does the opposite once [[D]](https://docs.paradev.com/chat.md) | Above the box, Steer on each |
| Replit | Steer | Queue in settings [[D]](https://docs.replit.com/features/agent/steer-and-queue-messages) | Drawer: steer now, edit, delete, reorder |
| Warp | **Interrupt** | Auto-queue switch, `/queue` [[D]](https://docs.warp.dev/_llms-txt/agents.txt) | Reorder, edit, remove; lost on restart |
| Vibe Kanban | **Queue** button | Stop [[D]](https://vibekanban.com/docs/workspaces/chat-interface.md) | "Queued", "Sending" |
| T3 Code | A setting | Send now [[D]](https://github.com/pingdotgg/t3code/blob/e9754a4dd640/docs/user/composer.md) | Edit, remove; paused after a stop, with Resume |
| Conductor | Not found | | Its log first dropped editing and reordering, then brought them back [[D]](https://www.conductor.build/changelog) |

## 3. Between Enter and the start, and when things go wrong

- **Proof, not hope.** Claude Code: grey until Claude starts on it [D]. Happier: "Queued in Claude" only when it saw Claude's own banner, and waiting until the transcript confirms (development build) [D].
- **Offline.** Happier: saved, box stays open, banner names the state and offers "Process when online" (development build) [D]. Claude: Remote Control reconnects itself, and the page admits that the message does not tell whether Claude still works [D]. Users report "Sending..." for two minutes, then "offline", while the host was connected [[R]](https://github.com/anthropics/claude-code/issues/98310), and silent drops [[R]](https://github.com/anthropics/claude-code/issues/34255).
- **Where the queue lives decides trust.** Codex Remote keeps it on the sending device: when that sleeps, nothing goes out though the host is awake [[R]](https://github.com/openai/codex/issues/33416). Android: six messages lost [[R]](https://github.com/openai/codex/issues/41708). AgentMind's hand-over to the other computer is the better design.
- **Error or stop.** Conductor: a failed turn pauses the queue, "Queue paused", with Resume. T3 Code: a stop or restart pauses it. Both keep the order [D].
- **Used-up credit.** Conductor can go on by itself after the reset, if switched on [D]. Codex users ask for the same [[R]](https://github.com/openai/codex/issues/21073).
- **The agent asks something.** Happier holds the message [D]. In VS Code a queued message swept the open question away [[R]](https://github.com/microsoft/vscode/issues/350020). Claude's agent view: a reply answers a question, but not a permission [D].
- **Several computers.** Phones pair once per computer (Codex, Conductor, Grok Build); an offline one shows as offline [D].

## 4. What people praise and what they hate

Praise: queue and steer together ("really nice touch") in [VS Code](https://github.com/microsoft/vscode/issues/260330); steering as a nudge, "so much better than queuing", in the [Codex app](https://thecartine.substack.com/p/codex-app-doesnt-suck); leaving 30 tasks in Cursor's queue and walking away, told by someone [angry that it broke](https://forum.cursor.com/t/critical-regression-task-queues-no-longer-work-new-messages-cancel-previous-tasks/171529).

Complaints, by how often I met them [R]:
1. **The message vanishes or stays queued**: Codex [25928](https://github.com/openai/codex/issues/25928), [50118](https://github.com/openai/codex/issues/50118); VS Code [317129](https://github.com/microsoft/vscode/issues/317129); Claude phone [93801](https://github.com/anthropics/claude-code/issues/93801).
2. **It says the wrong thing**: shown as sent while queued, then twice ([Nimbalyst 951](https://github.com/nimbalyst/nimbalyst/issues/951)); "Delivering" long after it arrived ([Happier 354](https://github.com/happier-dev/happier/issues/354)); a queued follow-up shown as "waiting for you" ([Nimbalyst 1693](https://github.com/nimbalyst/nimbalyst/issues/1693)).
3. **Queue that behaves like steer**: [T3 12100](https://github.com/pingdotgg/t3code/issues/12100), [Cursor 171197](https://forum.cursor.com/t/agent-is-acting-on-queued-messages-before-they-are-sent/171197). And **no way to steer**: [Claude Desktop 71726](https://github.com/anthropics/claude-code/issues/71726), [Zed 48175](https://github.com/zed-industries/zed/issues/48175), [Cursor 158542](https://forum.cursor.com/t/cursors-queued-message-doesnt-work-well-with-codex-models/158542).
4. **It goes out while being edited, or after removal**: [T3 15611](https://github.com/pingdotgg/t3code/issues/15611), [VS Code 336466](https://github.com/microsoft/vscode/issues/336466).
5. **"Send now" breaks work**: it stopped background agents ([Claude 97705](https://github.com/anthropics/claude-code/issues/97705)); a steer cancelled a tool and looked like the person's refusal ([T3 21895](https://github.com/pingdotgg/t3code/issues/21895)).
6. **A steered message is not shown** ([VS Code 337904](https://github.com/microsoft/vscode/issues/337904), [Codex 59718](https://github.com/openai/codex/issues/59718), hidden inside "Worked for").
7. **Wrong rights**: a queued message without the session's approval level ([VS Code 341837](https://github.com/microsoft/vscode/issues/341837)), a resumed one without its mode ([Happy 1695](https://github.com/slopus/happy/issues/1695)).
8. **Typing into someone's terminal** is fragile: [Happier 547](https://github.com/happier-dev/happier/issues/547), [1218](https://github.com/happier-dev/happier/issues/1218).

## 5. Thinking, streaming and time

| Product | While it thinks | Afterwards | Time |
|---|---|---|---|
| Codex CLI | One line: the bold title from the thinking replaces "Working", plus "(12s, esc to interrupt)" [[S]](https://github.com/openai/codex/blob/69820490a3b0/codex-rs/tui/src/chatwidget/streaming.rs) | Leaves the main view; kept in the full transcript [[S]](https://github.com/openai/codex/blob/69820490a3b0/codex-rs/tui/src/history_cell/messages.rs) | "Worked for 1m 5s • 14:32" below the answer, also from history [[S]](https://github.com/openai/codex/blob/69820490a3b0/codex-rs/tui/src/history_cell/separators.rs) |
| Codex app | Steps shown | All steps fold into "Worked for ..." when the final answer begins [[R]](https://github.com/openai/codex/issues/65908) | In that line |
| VS Code | Without its progress mode: a box of at most 200 px that scrolls by itself; title from the thinking, else "Thinking" | Closed: "Title - 3s" or "Thought for 3s" [[S]](https://github.com/microsoft/vscode/blob/37fc5ba5256b/src/vs/workbench/contrib/chat/browser/widget/chatContentParts/chatThinkingContentPart.ts) | "Working · 12s"; end time, duration on hover; waiting for the person is not counted [[D]](https://code.visualstudio.com/docs/chat/chat-overview) |
| Zed | Open while it streams | Closes itself, can be opened [[S]](https://github.com/zed-industries/zed/blob/51241d4560e9/crates/settings_content/src/agent.rs) | Off by default |
| Claude Code terminal | Closed; Ctrl+O opens. Thinking is **redacted by default** unless `showThinkingSummaries` is on [[D]](https://code.claude.com/docs/en/model-config#extended-thinking) | Same | |
| Claude Desktop | Hidden in "Normal", shown in the "Thinking" view [[D]](https://code.claude.com/docs/en/desktop#switch-view-modes) | Once lost after reopening [[R]](https://github.com/anthropics/claude-code/issues/79021) | |
| T3 Code | Live timer in the row where "Worked for" lands later | Folds; work after a steer gets its own "Continued for ..." below that message [[S]](https://github.com/pingdotgg/t3code/blob/e9754a4dd640/packages/client-runtime/src/work-log/threadFeed.ts) | "You stopped after ..." |

**Words without jumping.** Codex CLI shows whole lines at a steady pace and catches up at once when 8 lines wait or the oldest is 120 ms old; an unfinished table stays changeable [[S]](https://github.com/openai/codex/blob/69820490a3b0/codex-rs/tui/src/streaming/chunking.rs). VS Code follows the end only while the reader is there, else shows a button [[S]](https://github.com/microsoft/vscode/blob/37fc5ba5256b/src/vs/workbench/contrib/chat/browser/widget/chatListWidget.ts). Known faults: page moves when a thinking block closes ([VS Code 302099](https://github.com/microsoft/vscode/issues/302099)); page jumps while words arrive ([Codex 37872](https://github.com/openai/codex/issues/37872)); steps fold and unfold on every tool call because a text was taken for the final answer (Codex 65908).

**Without a stream** I found no documented model to copy. Happier says plainly that thinking may be missing and never shows encrypted thinking [[D]](https://docs.happier.dev/agents/codex).

## 6. Patterns that feel instant and can be trusted

1. The text leaves the box and stands in the queue in the same moment; it is saved before anything is sent.
2. A message is in **one** place: in the tray until the agent starts on it, then in the conversation. Never both.
3. Each state rests on evidence. "Delivered" is not "started".
4. The owner of the queue is the computer that runs the agent.
5. Opening Edit holds the message, and also those behind it. Removed means never sent, or the app says that it is too late.
6. After an error, a stop or used-up credit the queue pauses. It does not burn the next message.
7. An open question is never swept away by a queued message.
8. What is not possible has one reason and one button.

## 7. Proposal for AgentMind

**Queue or steer: keep Queue as the default. Change "never" into "not unless the person says so".**
- *For Queue:* Codex in the editor, Cursor, Zed and Vibe Kanban do it, and OpenAI's guide advises it. A wrong steer costs more than a wait. Our follow-ups can come from another computer or a teammate, hours later, from someone who does not see the running step. Steering is also where the worst faults sit (no. 5 and 6 above).
- *Against "never":* most other products steer by default (Codex CLI, Claude Desktop, Happier, Paradev, Replit), and **nearly every product in the table offers both ways**, at least per message (Vibe Kanban and Claude Desktop only add Stop). "I cannot correct it" is a repeated complaint. Claude Code itself reads a typed message between two steps, so ours is slower than the person's own terminal. The evidence does speak for changing this part of decision 0003.
- *So:* Enter queues. A waiting row gets **Send now**, and Cmd/Ctrl+Enter does it for one message, as in Cursor. It means "join at the next step", never "cut off". Offer it only where the agent has a supported way to join without stopping a tool: OpenCode has `steer`, VS Code has steering, Codex has `turn/steer` for the program that runs the thread; for Claude Code the other report must decide. Teammates' messages always queue: users ask that the [receiver stays in control](https://community.openai.com/t/let-cross-task-messages-respect-the-recipient-chat-s-queue-setting/1401612).
- Interrupting stays a separate **Stop**, if it is ever built. No setting for the default until people ask.

**States and sentences** (`{agent}`, `{computer}` are names; row in the tray unless noted)

| State | Sentence |
|---|---|
| Saved, session free | "Sending to {agent}." |
| Agent busy | "Waits until {agent} is done." |
| Send now pressed | "{agent} reads it after this step." |
| Handed over, not started | "{agent} has it and has not started yet." |
| Started | Row goes; message in the conversation; below it "Working · 12 s" |
| Agent asks something | "Waits until you answer {agent}." |
| Session closed, can go on | Box: "Closed. Your message starts it again here." |
| Session closed, cannot | "Open this session in {agent} to send it." |
| Computer offline | "Waits until {computer} is online." |
| Being edited | "Not sent while you edit it." |
| After an error | "{agent} stopped with an error. Your follow-ups wait." Button: Continue |
| After the person stopped it | "You stopped {agent}. Your follow-ups wait." Button: Continue |
| Out of credit | "{agent} is out of credit until 14:00. Your follow-ups wait." Without a known time: "{agent} is out of credit. Your follow-ups wait." |
| Failed for certain | "Not sent. {reason}" Button: Send again |
| Answer lost | "It may have arrived. Look in {agent} before you send it again." |
| Claude Code needs the mod | "Allow AgentMind to write to Claude Code." Button: Allow |
| Mod is on, session older | "Type /reload-plugins in this session once." |

"Your message starts it again" is only true once the permission mode of the continued session is known; say it in the box when it differs.

**Thinking and streaming**, Codex as the main reference:
1. *While it works:* one quiet line at the end: the thought's title, else "Thinking", else the step, plus a timer: "Checking the cart · 12 s". Closed by default, as in Codex; a click opens the text in a box of fixed height that scrolls by itself.
2. *When the turn ends:* that line becomes our existing "Worked for 4 min" **in the same place**, above the answer. Opened, it lists thoughts ("Title · 3 s"), steps, files and commits. Add the end time, "14:32", quietly below the answer. No duration when unknown. Do not count time spent waiting for the person.
3. *Fold only at the real end of the turn* (turn-end event or an idle state), never when some text appears.
4. *Never fold a person's message.* A steered one stands on its own, with the work after it below.
5. *No jumping:* follow the end only if the reader is there; else keep the line under their eyes and show a "to the end" button. Reserve the row's height when a thought closes. Add whole lines at a steady pace; catch up at once when behind.
6. *No stream:* no typing effect. Show "Working · 12 s" from the live state, add finished parts when the transcript has them. *Thinking only encrypted or absent:* show "Thinking" and the time, nothing to open.
7. *Secrets:* filter the joined text, not each piece, and hold back the unfinished end (at least the last line, more inside an open key block), because a key can be split between two pieces. The steady line-by-line pace hides this delay [G].

**What not to copy**
- Interrupt as the default (Warp), or one "Send now" that sometimes joins and sometimes cuts off.
- A queue in the window or on the sending device; "Sending..." without an end.
- Typing into the person's terminal through tmux (Happier): many guard rules and still stuck queues.
- Take over, import, or kill the other program. Moving the loop to a cloud (Cursor).
- Joke texts while waiting; four view modes for steps and thinking.
- Two defaults in two windows (Codex CLI and editor): people cannot learn it.

**Smallest changes, in order of value** (nothing was checked against our code beyond the sentences in `crates/desktop/src/words.rs` and `docs/design.md`)
1. Allow button for the mod, as in issue 34. 2. Pause the queue after an error, a stop or used-up credit (issue 33). 3. "Has it and has not started yet" as its own state. 4. Working line with a timer from the live states, no stream needed. 5. Edit holds the message and those behind it. 6. Closed sessions go on from the box. 7. Thinking in "Worked for". 8. Send now, first for OpenCode and VS Code. 9. Real streaming.

**Not found or not certain:** the Codex app's default for follow-ups; VS Code's true default; Conductor's keys and default; how the Codex app draws thinking while it runs; how T3 Code or Conductor treat outside sessions. Issue counts are what search showed me, not a survey; people report faults more than praise.
