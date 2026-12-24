# One follow-up through AgentMind's own code
Read at `main` e0bf1e0. Its code is the same as in 5ef08d2; everything after that is documents. `prompt-window` is read at 786b9f0, which now contains `prompt-engine` (ec56416). `follow-up-errors` and `thinking` hold no work of their own yet.

**How sure.** Everything is **read in source** unless marked *guess* or *possible*. Nothing was tried, built or measured. The delays are the limits in the code. Typical sums rest on *guessed* times for starting a program (0.05 to 0.3 s). What an agent does after it took a message was not checked here; the reports on the single agents say that.

Paths: **M** = `crates/messaging/src`, **mod** = `crates/messaging/claude-mod/hooks/register.js`, **E** = `crates/engine/src`, **S** = `crates/sync/src`, **D** = `crates/desktop/src`, **R** = `src`.

## 1. Every step, who waits for whom, and the longest delay
| # | Step | Waits for | Longest delay | Where |
|---|---|---|---|---|
| 1 | Enter, the text goes to the background | one `sending` flag for all sessions | none, or Enter does nothing | D/ui/composer.rs:213, 281 |
| 2 | Row saved as `waiting`, `.waiting` file written | the engine's one store lock, then SQLite's write lock (the reader can hold it) | 30 s, then "database is locked" | E/app.rs:326, M/lib.rs:556, R/store.rs:104 |
| 3 | All four engine threads are woken | nothing | about 0 | E/agents.rs:136 |
| 4a | Claude: the mod looks for the file | its own clock | 2 s, 1 s on average | mod:50 |
| 4b | Claude: `claude-next`, submit, `claude-done` | two program starts, each opens the graph | short (*guess*), plus the write lock | mod:29, 44 |
| 5 | Others: Codex, OpenCode and VS Code are all asked first | the slowest of the three | 10 s | M/lib.rs:420 |
| 6 | Others: sending, one session after another in one thread | every send before it | Codex 30 s, OpenCode 10 s, VS Code 10 s, each | M/lib.rs:485, M/agents.rs:18-20 |
| 7 | A busy session became free | the next round. `watch` sees it, but does not wake `deliver` | 3 s plus step 5 | E/agents.rs:415-456 |
| 8 | The row leaves the tray (Claude) | `deliver` notices a foreign write | 3 s | E/agents.rs:437-456 |
| T1 | Teammate: a new connection for each follow-up | the network | 2 x 10 s | S/contact.rs:261-281 |
| T2 | Teammate: question and answer | open, send, receive | 3 x 60 s | S/questions.rs:361 |
| T3 | Teammate: one at a time per computer, over all sessions | the one before it | an unsure one holds back all others | E/team.rs:253-272 |
| T4 | Teammate: then steps 3 to 7 over there | | as above | E/team.rs:297 |
| T5 | "Sent" comes back: their `deliver`, 0.2 s of gathering, a sync, our `Live` question, our `deliver` | each one | about 3 + 0.2 + 3 s; 30 s if a signal is missed | S/exchange.rs:17, S/contact.rs:19, 178 |

**From Enter until the agent has it**, session idle:

| Agent | Typical here | Worst here | On a teammate's computer |
|---|---|---|---|
| Claude Code | 1.1 to 1.5 s | about 2.5 s, plus 30 s if the graph is locked | plus 0.1 to 0.5 s; worst plus 200 s |
| Codex in a terminal | 0.3 to 1 s | 10 + 30 s | the same |
| OpenCode | below 0.2 s | 10 + 10 s | the same |
| Copilot in VS Code | below 0.3 s | 10 + 10 s | the same |
| Copilot in a terminal, Antigravity, Codex elsewhere | never | never | never |

- Sends to other sessions that stand before it in step 6 come on top of that.
- After a busy turn: Claude 1 s on average, OpenCode and Copilot 1.5 s, worst 3 s plus the round. Codex starts it by itself.
- Offline computer: noticed after 15 s, then the message waits up to 7 days (M/lib.rs:299). It goes at once when that computer calls, otherwise with the next try every 3 to 10 s.
- With the app closed, the Claude mod still delivers. The others wait for the app or `agentmind run` (`crates/cli/src/main.rs:111`).

**The delay a person feels is not mainly this one.** It is the silence afterwards: see 4 and the way back.

## 2. What the person can read
| Sentence | When | Verdict |
|---|---|---|
| "This session is finished. Open it again to send a follow-up." (D/words.rs:60) | no agent lists the session | **Often false.** Also for terminal Copilot and Antigravity, where opening does not help; for every session at app start; for all Claude sessions after one failed `claude agents --json` (M/agents.rs:201); for OpenCode sessions beyond the last 24 hours, although OpenCode can go on with them (issue 37) |
| "Ready" (D/words.rs:76) | also for `State::Open` | **False for Codex**, which never says whether it works |
| "Install the AgentMind plugin in Claude Code to send follow-ups here." (M/lib.rs:89) | no plugin answers | True but no help: no button, no how. **False** when it is only switched off, or Claude did not answer (`_ =>`, M/agents.rs:115). Settings has the right words and command (D/settings.rs:260-270); the box does not use them. The box says "plugin", Settings says "mod" |
| "Type /reload-plugins in this session, or restart it, ..." | mod on, no `.alive` file | True and clear, but no help if the mod cannot find `agentmind` (mod:18) |
| "Update Claude Code to version 2.1.333 or later ..." | old version | True and clear |
| "Codex sessions can only receive follow-ups when they were started in a terminal." | first row is not `cli` | True for our route. Says nothing to do |
| "This session cannot take follow-ups. Type your message in the session itself." (E/graph.rs:273) | no known reason | Clear |
| "Working. It gets your follow-up when it finishes." | busy | True for Claude, OpenCode, Copilot |
| "... Answer it in the session." | needs the person | True, clear |
| "X is offline. It gets your follow-up when it is back within 7 days." | offline | True only if AgentMind runs there and the session is open |
| "Waits until the session is free" (D/words.rs:96) | waiting here | **Not the whole truth** after a Stop, or when it needs an answer |
| "Waits until the session is open again" | closed, still queued | True, but has no time limit (3h) |
| "Goes to X in a moment", "On its way to X", "May have reached X ...", "X has it ..." | teammate | True and good |
| "Being sent" | claimed | Can stand for 2 minutes after a crash |
| "Not delivered. ..." (D/words.rs:147) | failed | **False** in two cases, see 3j |
| "Your follow-up was not queued. ..." and the like | the engine refused | True. The part after it can be "database is locked", which is not plain |

**Closed box** (D/words.rs:58, D/ui/composer.rs:180). Does it have to be closed?
- Finished: **no**. The queue already keeps such messages; the box only refuses new ones.
- Plugin missing, off or not loaded: **no**. A mod that starts later finds the `.waiting` file. Take the text, offer the one step.
- Not asked yet (app start), or an agent did not answer once: **no**. We do not know, so say "Looking for this session".
- Codex outside a terminal, terminal Copilot, Antigravity, a removed teammate: **yes** today, with a true reason.

## 3. How a message goes wrong
**Certain in our code**
- a. **Codex gets the whole queue at once and each row counts as "sent" when `codex queue` accepts it** (M/lib.rs:489-501). It leaves our tray before Codex starts on it. It can no longer be edited, moved or removed here. If Codex never starts it, nobody is told.
- b. OpenCode and Copilot: also the whole queue on one old look at the session (`while let`, M/lib.rs:490). The comment above it says a follow-up waits while the session is busy; from the second message on that is not so.
- c. After a Stop in Claude Code the message goes back to `waiting` and the mod pauses until the person's next turn there (M/lib.rs:519, mod:5). We say "Ready" and "Waits until the session is free". It waits forever without a word. The same for the turn and budget limits.
- d. One failed answer makes all sessions of an agent "finished" for 3 to 30 s and closes the box (M/agents.rs:201, M/opencode.rs:38, E/agents.rs:415).
- e. Drafts live in memory only and are lost on quit or crash (D/main.rs:20-33).
- f. Whoever types on after Enter finds the sent text still in the box (D/ui/composer.rs:242): easily sent twice.
- g. Enter does nothing while another session's message is being saved (213). An error for a session no longer on screen is dropped (292).
- h. A follow-up for a closed local session has no end date: it goes out when that session is opened, even months later. Only those for other computers end (M/lib.rs:299).
- i. A secret in a follow-up to a teammate is replaced on its way, and the sender is not told (S/questions.rs:312, 364).
- j. "Not delivered" although it may have arrived: OpenCode's answer was lost (M/opencode.rs:106), or the teammate's app crashed ("was received earlier but may not have finished", S/questions.rs:229). `unsure` looks only for "may have arrived" and "can still arrive" (D/words.rs:142).
- k. An earlier failure is hidden when a later follow-up has the same words, such as "continue" (E/agents.rs:224).
- l. A teammate's computer accepts a message for a session that is closed or can never take one (E/team.rs:297). The sender cannot take it back.

**Possible**
- m. VS Code accepts a message after an error but does not start it, and it can clear the chosen custom agent (issue 33).
- n. A Codex session started in a terminal but now open in the app or editor: we look at where it was started (M/agents.rs:260). It may accept and never start.
- o. `claude-done` fails after a successful submit: later "may have arrived", and the person sends it twice (mod:44).
- p. The `agentmind` program moves (an update) after the mod started: every tick fails, but `.alive` goes on, so we say "Ready" forever (mod:18-29).
- q. Two Claude processes with one session id: either can take it.
- r. Windows: named pipes to VS Code have no read limit (`crates/messaging/src/local.rs:37`). A silent host can stop the one delivery thread for all agents.
- s. The status is not saved after a successful send: 2 minutes "Being sent", then "may have arrived".

A message to the wrong session: no way found. The session id is always given explicitly.

## 4. What the person sees
- **Enter to start:** the send button spins, the box empties, a tray row says "Waits until the session is free", then the row vanishes. The message itself appears in the conversation only when the agent has written it and we have read it. **Between the two the message is nowhere on the screen**: up to 1.5 s for most, longer for Codex, for good in 3a.
- **While it works:** a state word and a spinner. No thinking, no words, no steps except edits and commits.
- **After an error:** the row stays with its reason and "send again". Good, except for 3g, 3j and 3k.
- **After an app restart:** the queue is kept, drafts are not. All boxes are closed until the agents have answered. A Claude message goes on without the app.
- **After a computer restart:** sessions are closed, messages wait for them without end. One that was being sent becomes "may have arrived" after 2 minutes.
- **Offline computer:** the best part. True words, an end date, no loss and no doubles found (the request id is kept, S/questions.rs:207).

## 4b. The way back: from the agent's first piece to the screen
| Step | Longest delay | Where |
|---|---|---|
| The agent writes a finished piece to its transcript | the whole thought or paragraph. **This is the largest delay and not ours** | issue 35 |
| Our reader looks at the files | 1.5 s plus the look itself; longer in a first import | E/agents.rs:28, 407 |
| OpenCode's database, instead of files | 100 x its answer time, **up to 30 s** | E/agents.rs:307 |
| One signal, then **all** sessions are read again for the board, then the open conversation | *guess*: tens of ms, grows with the number of sessions | D/ui/shell.rs:74, D/ui/session_view.rs:139 |
| Only rows after the last known one are fetched | a message that grows in place (OpenCode, Antigravity) **stays half on the screen until it is opened again** | D/ui/transcript.rs:151 |
| Teammate: their reader, 0.2 s, a new connection, a sync, our signal | about 2 to 3 s; 5 minutes if a signal is missed | S/exchange.rs:15-17, 222 |

**Where thinking is dropped**
- Claude Code: `texts()` takes only parts with `text` (R/ingest.rs:792), other parts end in `_ => {}` (836).
- Codex: `reasoning` rows are let in by the row filter but end in `_ => {}` (R/ingest.rs:890). Live `event_msg` rows are skipped before that, except `task_started` (712).
- Copilot: only `data.content` is taken (R/ingest.rs:912), other row types are skipped (713-715).
- OpenCode: only `text` and `tool` parts, the rest ends in `_ => {}` (R/opencode.rs:194).
- Antigravity: only `content` of `PLANNER_RESPONSE` (R/ingest.rs:934).
- The time of a turn is not read either: "Worked for N min" is the gap between two messages (D/words.rs:245).

**What storing thinking would touch**
- Store: a node kind of its own. As `message` it would be taken for an answer by the board, the search and the message pages (R/store.rs:134, E/graph.rs:516). `subagent` shows the pattern (R/subagents.rs:1). `put_node` cleans it and cuts it at 8,000 characters. Old transcripts must be read again.
- Search index: left out in three places (R/store.rs:40, 66, 448).
- Sync: a new kind stays private until it is listed (R/team.rs:30-41). Listing it needs change triggers and a cursor reset (98-127), and counts against the 4 GB limit.
- **Smaller and better: do not store it.** Keep only its time. Read the text from the transcript when somebody opens the line, through `secrets::clean`. For a teammate this is one new question. It fails only when the transcript is gone, and then says so.

**Where a live stream can enter**
- Engine: a part in memory for the **open session only**, with a channel of its own. The present signal would read all sessions again for each word. It never calls `put_node`, so nothing unfinished reaches the graph, the search, MCP or a sync.
- Agents: `crates/messaging`, beside `send`. For VS Code we already subscribe to the chat and then throw the events away (`Host::ask`, M/vscode.rs:216).
- Window: one unfinished row below `rows` in D/ui/transcript.rs, at most about 10 updates a second, Markdown prepared in the background. It goes when the finished message is read.
- Teammate: one long question on the `ask` connection, only while the session is open on the screen, and only when their `Live` says they know it. An older version hangs up on an unknown question.
- **Secrets in two pieces:** always clean the whole text so far, never a piece. Hold back the last unfinished line: a token is known only from its minimum length, `password = value` needs the name before it, a password in an address is known only at the `@` (R/secrets.rs). A private key is covered to the end as soon as its BEGIN line is complete. Cost: words come line by line inside code, and a long paragraph needs a softer rule, such as holding back only the last word when the line has no `=`, `:` or `@`. That rule needs its own test.

## 5. What is missing, by what a person feels most
| # | Missing | Smallest change | Files | In a branch? |
|---|---|---|---|---|
| 1 | The agent's work between Enter and the answer | live row for the open session, VS Code first; elsewhere "Thinking for 12 s" from the state | M/vscode.rs, E (new part), D/ui/transcript.rs | no (`thinking` is empty) |
| 2 | A box that is open for Claude | button that runs the install command which Settings already builds (D/settings.rs:297); take text meanwhile | D/words.rs, D/ui/composer.rs, M/agents.rs | no (issue 34) |
| 3 | The message stays visible until the agent has it | keep a "sent" row as "Given to Codex, not started yet" until the same text appears as a message | E/agents.rs:226, D/words.rs | no |
| 4 | One message at a time | `if let` instead of `while let`; look again before the next. Codex: hand over only the first, the next after its row appeared | M/lib.rs:490 | no (issue 33) |
| 5 | No false "finished" | an agent that did not answer returns "unknown", keep its last sessions; a state "Looking" at start | M/agents.rs:201, M/opencode.rs, M/vscode.rs, E/agents.rs:415 | no |
| 6 | Enter always works, the box is empty at once | clear at Enter, put the text back on failure; flag and error per session | D/ui/composer.rs:211-300 | no, the same code is there (233, 301) |
| 7 | A stopped session says so | the mod writes a `.paused` file: "You stopped Claude there. Type anything in the session, then it gets this." | mod, M/lib.rs, D/words.rs | no |
| 8 | Quick reactions | `watch` wakes `deliver` when a session becomes free; OpenCode's database read every 1.5 s while such a session is open; refresh the last row too | E/agents.rs, D/ui/transcript.rs:151 | no |
| 9 | Drafts after a restart | save them beside the window's layout, through the secret filter | D/kept.rs, D/main.rs | no |
| 10 | True words | the rows marked false in 2, and 3i, 3j | D/words.rs, M/agents.rs:115 | no |
| 11 | One slow agent holds up nobody | one delivery thread per agent, a limit for Windows pipes | E/agents.rs, M/local.rs | no |
| 12 | Order, files, sessions, commands | | | **yes**, `prompt-window` |

**So `prompt-window` solves only 12.** It adds one delay: a text that begins with `/` first asks the agent for its commands, up to 10 s, before it is queued. And one risk: an OpenCode command carries no message id, so it can arrive twice. Moving helps little with 3a: Codex messages have left the queue.

**Is the design right?** The queue in the graph, one claim at a time, and "unsure" instead of sending again are right. Three things are not: "accepted" is treated as "started"; "no answer" is treated as "closed"; and a transcript is the only way back.

## Best route per kind of session (from our side; the reports on each agent decide)
- Claude Code, open: the mod. Its `session.state` event could look for a message at once, instead of the 2 s clock. Closed: see issue 37.
- Codex in a terminal: `codex queue`, one at a time. OpenCode: its server, one at a time.
- Copilot in VS Code: the agent host, and stay connected to follow the answer.

**What still cannot work, and the sentence for it**
- Copilot in a terminal: "Copilot in a terminal takes no messages from outside. Type it there, or go on in VS Code."
- Antigravity: "Antigravity takes no messages from outside yet. Type it there."
- Codex in its app or an editor: "This Codex session was not started in a terminal, so it takes messages only in its own window."

## Smallest changes, in order of value
6, 8, 10 and the OpenCode and Copilot half of 4 are a few lines each and need no decision: do them first. Then 2 and 5. Then 3 with the Codex half of 4, because both need to know that the agent's own row appeared. Then 7, then 1, which is the largest and will be felt most.

**Not found or not checked:** real times (nothing was run); whether OpenCode saves half messages; how Codex and VS Code behave after they accept (3a, 3m, 3n).
