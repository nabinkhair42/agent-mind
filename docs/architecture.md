# How AgentMind is built

AgentMind runs entirely on each person's computer. It reads the files that agents already write, keeps a graph in SQLite, and shows it in a native window. Words are defined in the [glossary](../GLOSSARY.md); what is finished is on the [product page](product.md).

## Parts

One engine on each computer does the work; the window shows it.

```mermaid
flowchart LR
  T["Agents' transcript files"] --> R[Reader]
  R --> F[Secret filter]
  F --> G[(Knowledge graph)]
  G --> W[Window]
  G --> M["MCP server, for agents"]
  G <--> S[Team sync]
  S <--> O[Other computers]
  W --> Q[(Follow-up queue)]
  Q --> A[Running agents]
  A -- live state --> W
  P[Project folder] -- git --> C[Changes]
  C --> W
```

| Part | Where | Depends on |
|---|---|---|
| Reader, graph, MCP server | `crates/graph/` | SQLite only |
| Follow-ups and live states | `crates/messaging/` | the graph, and the agents' own commands |
| Changes, and the worktrees that AgentMind makes | `crates/changes/` | the `git` program |
| Team sync | `crates/sync/` | the graph, changes, iroh |
| Engine | `crates/engine/` | all parts above |
| Window | `crates/desktop/` | the engine |
| Command line | `crates/cli/` | the engine, the follow-ups, and the graph for agents |

A large part is one file with a folder of the same name beside it, and tests of some length are in a `tests.rs` there, by topic in `tests/` when they are many:

| File | Its folder has |
|---|---|
| `crates/graph/src/ingest.rs`, the reader | where transcripts are, the project of a folder, commits, one pass over a transcript (`read.rs`), and what the rows of each agent say |
| `crates/graph/src/store.rs`, the graph | the upgrade of an older graph |
| `crates/messaging/src/lib.rs` | `log.rs` for the activity log, `silent.rs` for messages without an answer, `queue.rs` for what waits, `delivery.rs` for how it reaches the agent, `outgoing.rs` for other computers, `begin.rs` for new tasks and forks, and one file for each agent. `acp/` and `claude/line/` run a program for each session, over `pipe.rs` |
| `crates/engine/src/app.rs`, all that the window can ask | changes, files, conversations, follow-ups, devices, and new tasks |
| `crates/engine/src/keeper.rs`, what a session does and what can be done with it | `kept.rs` remembers what was said |
| `crates/engine/src/agents.rs`, the work in the background | `read.rs` reads the transcripts, `rounds.rs` sends what waits |
| `crates/engine/src/team.rs`, the other computers | `here.rs` answers what they ask this one |
| `crates/sync/src/questions.rs`, what a computer can ask another | `calls.rs` asks, `answers.rs` answers, and `handler.rs` is what the engine does for an answer |
| `crates/desktop/src/ui/` | one file for each page and shared part; `popup/` is every menu, `terminal/` the shell of a session and how it is drawn, `parts/` the buttons, badges and toasts, `panel.rs` the cards. What a large page draws stands in its folder, mostly in `drawn.rs` |

The library in `crates/graph/` must not depend on the other parts. The command line is a separate crate for that reason: it needs both the graph and the follow-ups.

## Knowledge graph

A node has an id, a kind, a label, a body and a time. An edge joins two nodes.

| Edge | From | To |
|---|---|---|
| `in` | session | project |
| `said_in` | message | session |
| `committed` | session, sub-agent | commit |
| `edited` | session, sub-agent | file |
| `part_of` | sub-agent | session; its time is when the sub-agent started |
| `started_by` | sub-agent | the sub-agent that started it |
| `said_in` | sub-agent's message | sub-agent |

- **Sub-agents are kinds of their own**, `subagent` and `submessage`, and the search leaves them out. What they edit and commit counts for their session too. [Decision 0006](adr/0006-sub-agents-in-the-graph.md) has the reason.
- **Whether a sub-agent works is decided when someone looks**, from its last rows and from whether its session is open. In an open session it is Working when it waits for a tool or wrote something in the last ten minutes, and not when its last row is from before the session was opened. Codex does not say when that was, so there it is the time at which AgentMind last saw the session closed. It is Finished only when its transcript says that it ended. Everything else is Unknown, which the window calls "unfinished".
- **Only projects with a git remote, and their files, have the same id on every computer.** Everything else from a teammate is kept under that computer's number, as in `session:@2/<id>`. [Decision 0004](adr/0004-direct-team-sync.md) has the reason.
- **When a folder gets a git remote, its sessions move to the project's new name** (`Ingester::project`). The reader looks for the repository each time, and asks git for the remote once a minute at most, so nobody has to start AgentMind again. Before, the folder had an id of its own, `meta` `folder:<path>`, and an edge to that id is the same project under its old name. It is replaced, for quiet sessions too, once at each start (`move_quiet`). An edge to the id of another folder means that the session worked there as well, and stays. When a remote changes, `meta` `remote:<path>` has the name from before; a session that also worked in another checkout stays there. Graphs from before this note cannot tell a changed remote from a second project, so those sessions stay as they are. Teammates get the session again with its new edges, as for any change, also those with an older AgentMind.
- **A session's `body` is the model and effort it last used**, each on a line of its own. They travel to teammates with the session, and an AgentMind that does not know them ignores them. A teammate gets its agent as a third line (`tell_agent` in `crates/graph/src/team/rows.rs`), because only the private `source` table knows it. An AgentMind from before that then does not show the effort.
- **The `source` table is private to one computer.** It remembers how far each transcript was read, and is never shared. `thought`, `turn_time` and `worked` are private too: that an agent thought or used a tool, and when its turns ended. They have no triggers, so neither search nor agents see them, and they are never synced. What was thought and done stays in the transcript, and is read and cleaned only when somebody opens it (`App::steps`). For a teammate's message the computer where the agent ran does that, when it is asked. The same holds for what came back from one step (`App::output`): it is looked up by the agent's own id of the step when somebody opens it, and only for commands, searches, started agents and other tools. What was in a file that the agent read is never given out. A session that an older AgentMind read lacks these notes: `source.noted` is 0. When somebody opens it, the usual reader reads its transcript once more into a graph in memory, and only the three tables are copied (`steps::unnoted`), so nothing else can come twice.
- **The mode of a session is not in the graph.** `session_modes` in `crates/messaging/src/modes.rs` reads it when a page asks: from the transcript, from OpenCode's server or from the editor. `crates/graph/src/modes.rs` has the names, and says which ones are offered.
- **Tokens are private rows too**, in `usage` and `context` (`crates/graph/src/usage.rs`): one row for each answer of a model, with new input, cache read, cache write, output and thinking apart, and what else its price depends on. `crates/graph/src/usage/price.rs` works out the cost when somebody asks. `allowance` (`crates/graph/src/usage/limits.rs`) has what is left of each subscription; only the person's own devices get it, never a teammate. A `Meter` picks them out of the rows that the reader has in its hands anyway. Its key makes a copy of an answer the same row, so sums need no other check. Sessions from before have `source.counted` 0, and the reader's thread counts them from their start, the latest first, about a second at a time and only when it has nothing else to read (`usage::fill`). Teammates get them as lines below the agent in the body of a session, one for each day and model, and for each hour in the last 26. `crates/graph/src/usage_by_time.rs` adds them up for the page Usage by hour or day in local time, from an index that holds all it needs, and on a connection of its own. `store_row` in `crates/graph/src/team/rows.rs` takes them out again, so they are never in the text of a node; an older AgentMind keeps the lines there and shows none.
- **Reading is incremental.** The reader continues where it stopped, and leaves a half-written row for next time. Sub-agents come last, and after ten seconds of them the sessions get another turn. So when an update has to read all of them again, that takes a while, but what open sessions say arrives as usual.
- **Search uses SQLite's full-text index.** Triggers keep it in step with the nodes, so change nodes with plain INSERT, UPDATE and DELETE. The best matches come first. Ranking has to look at every match, so when more than 5,000 messages match, the newest 5,000 count instead, the newest first. Titles are not looked up there: the window has them in memory.
- **A message and its `said_in` edge carry the same time.** The board relies on it to find a session's latest message from an index, without reading the others.

## Engine

- **One for each data folder.** A lock file keeps a second one from starting. A newer window asks the engine that runs to end, through `start.version` in the private data folder, and takes its place: `crates/engine/src/start.rs`. An older one never does. [Decision 0009](adr/0009-updates.md) has this and how AgentMind updates itself.
- **It runs without a window.** On a Mac it keeps running when the window is closed, and the Dock opens the window again. On Windows and Linux it goes on behind an icon in the tray (`ui/tray.rs`, `ui/tray_linux.rs`), which opens the window and quits. Where no tray shows the icon, as in GNOME without an extension, closing the window quits. On every system, `agentmind run` starts it alone. [Decision 0005](adr/0005-one-engine.md) has the reason.
- **Notifications go by the same reading of the sessions as the board.** `crates/desktop/src/notify.rs` compares each one with the one before and decides what the system tells, and `ui/notify.rs` hands that to the window library. The window reads as long as it is open. After that `Main::read_alone` does it, once a second at most, so `agentmind run` tells nothing.
- **The first list is there before the window.** `read_first` in `crates/desktop/src/main.rs` reads the sessions while the window is made, and before the engine starts its work, because opening the graph waits for who writes into it. The latest line of each session comes from the table `shown`, which the list before the last end noted. It is private to this computer, and a row counts only when the session did nothing since. The next list reads all of them anew. What a session does is never noted there. A window that opens again begins with `App::seen`, the last list in memory. No list waits to write a note.
- **The parts fail separately.** Reading, watching agents, sending follow-ups and team sync each have their own thread and their own connection to the graph, and start again after a failure. Every agent has two of its own, one that watches and one that sends, so one that is slow or silent holds up no other.
- **One keeper says what a session does and what can be done with it** ([decision 0030](adr/0030-one-keeper-one-contract.md)): `crates/engine/src/keeper.rs`. Nobody else decides it: the board, the page, notifications, `agentmind sessions`, the agents and the other devices ask there. `best`, `works`, `state` and `can` have no side effects, and `Keeper` in `kept.rs` remembers what was said.
  - **Facts:** `messaging::facts` gives for each session who says it: our own program, the provider's server, its list, or the transcript. The better one counts. Only on the open page a transcript is heard before a list, when it is newer than that or at most ten seconds older, because both are read one after the other.
  - **Age:** what our own program says is read at that moment. The answer of a provider counts for 60 seconds, because it is asked again after 30 at the latest and can take 30, and it no longer counts after two questions without an answer. An agent that nobody lists counts as working for two minutes after its last row. Then the session is Unknown, and `Session::was` has what it did before.
  - **Contradictions:** when two sources say different things for ten seconds, the better one counts and the activity log notes it once, "Two answers about what Claude does".
  - **What can be done:** `can` answers yes, "only where it runs", or no with the reason, for a follow-up, Send now, a stop, an answer, another model or mode, and Continue. The window has a button only for a yes. A stop needs the name of the turn: when the page did not hear it within three seconds, the button gives way to the words that say where.
  - **A stop** is Stopping from the click until the provider confirms it, also on a page that was opened since and on the other device. After 15 seconds, or when the provider says why, the session works again and `Session::still` has what the page says: "It is still working. Stop it in Claude Code." An answer is on its way until the question is gone, for 15 seconds at most.
  - **Other devices** get the facts with `LiveSession` (`stopping`, `still`, `stops`, `answers`) and `Live::unknown`. An older AgentMind ignores them and sees a session that works, and what an older one says is understood as before.
  - **What differs from one provider to the next** stands in `crates/messaging/src/facts.rs`. In the engine and the window a provider is only asked for its name, its icon and its settings.
- **What an agent does right now never gets into the graph.** `App::follow` in `crates/engine/src/live.rs` follows one open page on a thread of its own and tells the window each new picture: the thought, the step, the unfinished words and since when. It ends when the window drops what it got. So search and MCP see only what was said to its end. A page of a teammate's session or sub-agent is followed on the computer where the agent runs (`follow_here`): one question stays open, and each answer has only the steps that are new, at most four times a second and none while nothing changes. Both sides forget it when the page closes.
- **A picture that a person sent never gets into the graph either.** The message only has a line `[Picture]` for each. `App::pictures` reads them from the agent's record when the message comes near the screen. [Decision 0010](adr/0010-pictures-of-a-person.md) has the reason. One that is sent from here is a copy in `pictures/` in the data folder, which the text for the agent names ([decision 0011](adr/0011-pictures-for-an-agent.md)). `crates/graph/src/pictures.rs` makes, finds and deletes these copies.
- **A picture that came back from a step** is found the same way, by `Record::pictures` in `crates/graph/src/steps/output.rs`, when somebody opens the step ([decision 0025](adr/0025-pictures-of-tools.md)). `Step::pictures` and `Output::pictures` say how many there are.
- **All pictures of a conversation** for the large view come from `App::pictured`: those of messages and texts from the graph, and those of steps from one pass through each transcript of the chat (`crates/graph/src/steps/shots.rs`). For a session on another computer that one is asked about one message after the other (`App::pictured_before`), and the window shows a number only once it is certain.
- **Pictures and files go to another computer before the message that names them** ([decision 0013](adr/0013-files-between-computers.md)). `crates/graph/src/attached.rs` puts marks in place of the paths, checks what comes and names it there. `Team::give_files` in `crates/sync/src/files.rs` carries the bytes over a connection that nothing else uses meanwhile, and `Team::pictures` gets those of a teammate's message. `App::pictures` keeps the last ones in memory.
- **What nobody has said yet is no "no".** A finished session is `Looking`, with an open prompt box, until its agent has said whether it is open and whether it can go on (`Agents::goes_on` is None until then). Another device tells the same of itself in `Live::looks`, also for an agent that no longer answers. What was open there before stays noted meanwhile. The page of such a session goes by its transcript alone, and its worktree is not removed. When one of two VS Code editors is silent, the sessions that it listed last stay open, and nobody knows what they do.
- **A question to Claude Code starts its program, so it is not asked for every line.** A sign of the add-on, or a page that sees a turn begin or end (`Agents::turned`), has it asked at once. While a session of it works, a new line in a transcript does not, and it is asked every three seconds or a little slower. Otherwise a session without the add-on could count as working for half a minute after its turn.
- **It hides where a session lives.** The window names a session, never a folder or a computer. `App::elsewhere` in `crates/engine/src/app.rs` finds out whose it is, and the engine asks that computer when it is not this one.
- **A teammate that is offline holds up nothing.** The engine keeps a connection to each one, asks what its sessions do whenever that computer calls, and every 30 seconds in case a call was missed. It remembers the answer. The overview only reads that, and a request to a computer known to be offline fails at once. Which sessions were open there, and why one took no follow-ups, is also kept in the graph (`meta`, `open:<computer>`), so that the window can say after a restart that a follow-up would reach nobody.
- **One connection to each computer stays open for a minute after a question**, for the next one (`crates/sync/src/kept.rs`). On one Mac a small question then takes 0.5 ms instead of 2.8 ms, and between two networks it saves the way there and back that a new connection needs. Whoever asks has it alone: a question at the same time opens its own, so a slow answer or a large file holds up nothing. A removal and Disconnect close it, and the other computer checks for each question who asks and whether that computer is its person's own. When it does not confirm a question within half a second, beside the time that the way takes, a new connection asks once more. Diffs always get a new one, because the other computer remembers what to compare as long as the connection.
- **Two computers sync only when one of them has something new.** Whoever has news calls the others at once. For each teammate the engine remembers, in memory only, what that computer was last told: the last own change, the name, the address, the members and the removals. After a sleep or a lost connection it syncs only when one of these is different now. A sync every five minutes finds whatever was missed.
- **Computers come back by themselves.** One that starts, wakes up or changes its network calls everyone, and whoever is called looks at it again at once. A computer that is silent for 15 seconds counts as offline. Each one also remembers where the others were last, keeps its own port, and passes on where it met others, for when iroh's lookup servers cannot be reached.
- **A small addition needs no new protocol.** `Live::chooses` tells that a computer takes a model for a task, and `Live::switches` that it takes one with a follow-up. One that does not say so gets the task only without a choice, and otherwise the person is told to update it. `Live::modes` tells that it takes a mode, and it says so only to a device that its person called theirs ([decision 0016](adr/0016-modes.md)). `Live::answers` tells that its sessions answer questions, and `Live::hands_over` that another agent can go on with them ([decision 0027](adr/0027-another-agent-on-my-other-device.md)). `Live::choices` tells the person's own devices what is chosen for the next messages ([decision 0031](adr/0031-one-choice-on-all-devices.md)), and `Live::joined` which of the asker's messages went into a running turn. `Live::shows` tells that a computer shows what runs in the background of its sessions, ends it and names their branches: false for one that it does not call its person's own. `Live::version` is what Settings shows for a computer with an older AgentMind.
- **All computers of a team need the same protocol.** Raise the numbers in `crates/sync/src/lib.rs` (`JOIN`, `SYNC`, `ASK`), or `NEARBY` in `nearby.rs`, when a message changes. Then an older and a newer AgentMind tell the person to update instead of saying "offline".
- **One rule says who is in the team**: `Store::team`. It is what the counts use, and what a computer tells the others. `Store::peers` is the longer list that the person sees, also with computers that refused this one. `Store::former` are those of them that get nothing any more, because somebody new joined since.
- **Without a team nothing contacts a server, except for the card of a link** (see [What must not be trusted](#what-must-not-be-trusted)). The first invite, made or used, opens the connection of a team. After "Look for devices", a second endpoint with a throwaway key is open for at most ten minutes, for this network only: `crates/sync/src/nearby.rs`. Two ways to find computers run beside it, mDNS and `hello.rs`. An attempt that both people confirmed is finished by the engine, also when the page is closed.
- **A second process cannot use the network**, because the computer's key belongs to the running engine. So `agentmind invite` and `agentmind join` are engines themselves, and refuse to start beside another one. `agentmind team` and `agentmind remove` only need the graph and work at any time.

## Follow-ups

A follow-up is a row in the queue with the status waiting, sending, given, sent or failed.

- Only one process can claim a row, and a session never has two in progress, so order is kept. The next one goes only when the agent started on the one before and is free again.
- If AgentMind stops in the middle of sending, the row becomes failed, not waiting. The message may have arrived, and sending it twice could make an agent do the work twice. The person decides.
- A person can change or remove a row while it waits. That is one statement which also checks that the row still waits and still has the text the person saw, so it wins against a send at the same moment completely or not at all.
- "Given" means that the agent took the message. "Sent" means that its own transcript shows that it started on it, not that it answered. [What shows that a follow-up arrived](agents.md#what-shows-that-a-follow-up-arrived) has the details.
- After a stop by the person, an error, used-up credit or a follow-up that failed, the queue of that session pauses (`turn`, written by `crates/graph/src/turns.rs`) and keeps its order. It goes on when the person says so or writes something new, and after used-up credit by itself once the time has passed that the agent named. The person can let it go on before that time, because they may have signed in to another account. New words bring no credit, and a teammate's never end a pause.
- Right before a follow-up may go, `deliver` reads that session's own record, because the reader can be behind, most of all at the start. A session whose record cannot be read keeps its follow-ups. Claude Code's mod says itself that a turn was stopped.
- While a person edits a waiting row, it and those behind it are held (`held`). That ends by itself 30 seconds after the window last said so.
- "Send now" (`now`) puts one row before the others and into the running turn, for the person at this computer. What they write on their other device goes there by itself: [decision 0007](adr/0007-send-now.md). When the turn has ended by then, it goes as a normal one.
- A stop (`App::stop_turn`) is no row and never waits. It carries the name of the turn from the live picture (`Live::turn`), so it cannot end the next one: [decision 0014](adr/0014-stop-one-turn.md). For an open Claude Code session it goes through a small file that the child of the mod takes away, and the mod writes another one when the turn is over. For each session that AgentMind runs it goes to its program.
- What waits for 7 days fails, here as on another computer.
- A person can give a waiting row another place (`place`, or else its id). Only rows that wait in the same queue change places, in one transaction, so an agent that takes one at that moment gets the first of the old or of the new order. A teammate can only move their own rows among themselves.
- A row whose text begins with `/` is a command. It goes only when the session's own agent lists it, and never from or for another computer: a follow-up from there begins with who sent it. Claude Code's list is a file, so the engine looks before it queues one. OpenCode and VS Code can take ten seconds to answer, so for them it is queued at once and looked at when it goes.
- A follow-up for another computer waits here until that computer can be reached, for 7 days at most. If it stays away longer, the follow-up fails. Else it goes to the queue there, once: each try carries the same request id, which that computer remembers for 7 days. When an answer was lost, it goes again with that id, and it can no longer be changed.
- When the session is closed by the time it gets there, it waits in that computer's queue and goes out once the session is open again. After 6 days without an answer it shows as failed here, with the words that it can still arrive.
- When a follow-up was delivered, a trigger takes the words out of its row and out of its earlier tries, in the same step, because they can hold a secret. The row stays: `again`, `key` and `arrived` still say which failure is over and which message was found. Rows from before that are emptied once, by the thread that keeps the queue.
- The row stays in the sender's queue until the other computer says that the agent has the message, or why not. One question asks about 100 of them at most, because an older AgentMind leaves out what is more. With more the next question follows at once.
- A follow-up from another computer names its sender, and does not count as the words of the person at this one, unless they called that computer theirs too ([decision 0017](adr/0017-my-other-computer.md)). The note `mine:<id>` in `meta` says so, and is never shared.
- `agentmind tell` writes such a row for another agent session (`told`, the id of the session that wrote it). It goes by the rules for what the person here writes, but it never counts as their words: it ends no pause, and the person can only remove it. It goes into a running turn by itself (`next_now`), and `agents_first` puts it before the others that wait.
- Without `--quiet` the row has `back` until its session heard what came of it. `tell::report` looks in each round of the queue (`Store::reports`) and queues one message for that session, whose `told` is `tell:<number>`. Such a row alone starts no finished session (`STARTS`), and neither does a question or an answer. The row stays with the computer that gave the work, so other computers need nothing new. `line::sessions` keeps a program open while its session waits.
- An exchange of two sessions is all rows with the same `thread` ([decision 0036](adr/0036-two-sessions-talk.md)). `crates/messaging/src/exchange.rs` writes them and `crates/graph/src/store/exchanges.rs` reads them, with the words from the queue or, once delivered, from the conversation. `App::exchanges` gives them to the window. The status `kept` is an answer that a command printed or that waits for a session without checks to look; no queue shows it.
- A task from another computer can only start in a folder where an agent has already worked. The person at this one can choose any folder.

- A message that an agent took and did not answer for five minutes comes back into the queue as one that failed (`silent.rs`), with the words that the graph has of it. When a secret, a picture or the end was left out of these, or somebody else wrote them, "Send again" sends "Continue". The rule asks what the session does: one that nobody can ask is left alone, and a closed one counts only when AgentMind gave it the message. An answer takes the row away again. The same rule and the same row serve a session whose limit is over (`resets.rs`).
- After a stop, AgentMind looks for five seconds whether the turn ended in Codex, OpenCode and VS Code, and says "It is still working" when it did not, or that nobody says it when no answer comes.

How each agent receives a message is in [Working with the agents](agents.md).

A branch and an edit at one message (`crates/messaging/src/cut.rs`) have the agent make a copy that ends there, look into it, and put the new words into the copy's queue. A message is named by the place of its row in the transcript. The id that the agent has for it is read there at that moment, and its form is checked before it becomes an argument.

**A program for each session.** AgentMind runs the agents of the Agent Client Protocol itself ([decision 0022](adr/0022-agent-client-protocol.md)), and Claude Code and Codex for what it starts and for finished sessions that go on ([decision 0028](adr/0028-a-direct-line-to-claude.md), [decision 0030](adr/0030-one-keeper-one-contract.md)). For these two `line/session.rs` holds the program, `line/now.rs` makes a picture of its rows, and `line.rs` beside them takes their notes into the graph. `crates/messaging/src/line.rs` keeps the list of all that run. `link.rs` has the requests and answers of JSON-RPC, for Codex and the Agent Client Protocol.

- The program lives for five minutes after its last turn, and longer while a command goes on behind it. A stop ends it too.
- What such a session does comes from the program at once. That of Claude Code touches `claude/<id>.state`, as the add-on does in other sessions, so that the engine looks.
- `claude agents` lists these programs too, and there ours count. One that the person opened in a window as well loses our program when that is free.
- A file in `claude-line/` or `codex-line/` stands for each turn that runs. One without a program was cut off, and `cut_off.rs` lets it go on, after it read what the transcript has of it. The agents of the Agent Client Protocol have such files too. There the person hears it and sends "Continue".
- `claude/account.rs` holds the sessions that ask whose account they go on with. They count as open and as waiting for their person, although no program runs. The yes for one session stays in memory; the yes for all is the file `claude-any-account`.

OpenCode's server and the editor's host are not on that contract: the person's own program runs them, and one has many sessions. Each has functions for the same things in `opencode.rs` and `vscode.rs`, and `lib.rs` calls them. A contract of their own would only move that choice to another place.

**Several accounts of one agent** ([decision 0029](adr/0029-several-accounts.md)). `crates/graph/src/accounts.rs` has the list, whose login each one is (`logins.json`, which never leaves the computer), and says whose a transcript is: that of the folder it lies in, or the one that the person chose for the session (`session-accounts.json`, [decision 0033](adr/0033-the-same-session-under-another-account.md)). `crates/messaging/src/accounts.rs` has `enter`, the one place that gives a program the folder of an account and takes logins out of its environment.

- Every function that starts Claude Code or Codex takes the folder of the account, or None for the usual one. Codex's functions take its home folder, and `accounts::codex` says whether that has to be named.
- `claude agents`, the add-on, the models and the locks of Codex are asked for each account. When one does not answer twice in a row, the state of its sessions is unknown; an added account that is silent counts as it last was.
- `allowance` has the limits of an added account under its id, and `usage_by_time` puts the name of the account behind that of the agent. Another device gets the limits of the usual account only.
- Another agent is one line in `SEVERAL`, once two logins were tried there.

## Activity log

The table `event` says what AgentMind did for each session and what came of it. It is private to this computer, is never shared, and keeps 14 days and at most 20,000 rows. Deleting a session deletes its events.

- **Every part calls `log::note`** with the session and one of the cases of `What`. It finds the agent and the way by itself. When it fails, nothing else does.
- **Nobody has to note what happens to a follow-up.** `log::follow` compares each row of the queue with its column `noted`, in the transaction that changed it, and once more in each round of the queue for what changed elsewhere. Used-up credit, errors and stops that only a transcript shows come from the table `turn` in the same round, and first and last answers from the graph.
- **It holds no words of a conversation, a command or a file.** Only an error has words. They pass the secret filter, and then addresses, long ids and paths are taken out. A title is looked up when somebody reads the log, and `log::report` leaves it out.

## Questions from one session to another

`agentmind ask` is a program of its own, and needs no engine for a session of this computer: it starts the copy itself (`crates/messaging/src/ask.rs`). Only the engine has the connection to the team. So for a session elsewhere the command writes a row into the table `question` and waits. The engine looks there every second, asks the other computer, and writes the answer into the row, which the command then deletes. After five seconds without an engine, after 110 seconds without an answer, or with any other reason, the command prints what the graph has. The other computer makes the copy with its own rules, two at a time at most, and cleans what it sends. It is cleaned here once more.

`agentmind sessions` and the MCP tool `find_session` are programs of their own too (`crates/graph/src/store/find.rs`). Which sessions are open only the engine knows, so it notes that in the private table `meta`, under `states`: when it changes, and at least each minute. A note older than 150 seconds counts for nothing, and then the state is "not known". Our program only lists what fits. The agent that asked picks the session.

The window recognizes `agentmind ask`, `tell`, `read` and `sessions` in the text of a step (`crates/desktop/src/talk.rs`). So the graph and what devices send each other stay as they are, and older sessions show it too.

## Window

The window's thread only draws. It asks the engine in the background and gets finished data back. The parts that hold data and decide things have no window code in them, so they can be tested without one.

Any change has the whole board read again, and that is cheap: taking it over costs the window's thread about 1 ms with 1,800 sessions. Programs are what is slow. So one look at the changes of a session opens its repository once (`of_session` in `crates/changes`), the diffs begin where that look began, news of an agent has git asked every two seconds at most, and the numbers in the menu Compare are read the first time and when the menu opens.

## What must not be trusted

- **Transcripts, synced data and file contents** can contain anything, including text written to steer an agent. Show them as text, and tell agents that ask through MCP that it is quoted information.
- **A file from a teammate's computer** has a size, an id and a name that are checked in `crates/graph/src/attached.rs`. It is written only into the folder for that sender, under a name that we choose, without the right to be executed, and AgentMind never opens it, except a picture to show it, with the limits below.
- **A link or a path in a conversation** was written by an agent. Nothing starts before the pointer has rested on it. Then the exact address of a pull request or an issue on github.com starts `gh` with the person's own login, and `curl` for the author's picture. Any other `https` link starts `curl` for the icon of its site, once until AgentMind is closed: only `/favicon.ico` of a public name is asked for, never the rest of the address, and never a number, a port or a name of the own network. The site then knows that somebody at this internet address looked at a link to it. `crates/messaging/src/github.rs` builds all three addresses again from checked parts. An answer about a pull request counts for a minute. A path is read or opened only when it really lies below the session's folder, also after following links, and never through a shell: `crates/desktop/src/files.rs`. The tab Files reads through the same check. The text of a file goes through the filter for secrets, and its hidden characters are made visible, as in a diff; it is never stored. A picture is read with limits on its file, its sides and its memory. Nothing is loaded for a picture on the network.
- **A project folder** can hold git settings that run programs. Switch those off for every git command.
- **Another computer in the team** may ask only for one of this computer's own sessions, sub-agents and messages by name, never for a folder of its choice. It may read the files of a session's project ([decision 0024](adr/0024-files-for-teammates.md)): only below the session's folder, only where the file really lies there, nothing of `.git`, nothing that git ignores and nothing that can hold keys. This computer decides that, in `crates/engine/src/files.rs`. One that the person here called "My device" gets all files of the project, and others that a conversation names if they cannot hold keys, through the same check as the tab Files. What it gets of thoughts and steps is cleaned here before it leaves, and cleaned and cut to size again where it arrives. A new task can only start in a folder that this computer offered, and only for such a folder does it list the files, by name and without what git ignores.
- **Secrets** pass through the filter before text is stored, shown or shared.

## Data on disk

Everything is in `~/.agentmind`, or in `AGENTMIND_HOME` when that is set. On macOS and Linux only the owner can open the folder. `accounts/` has a folder for each account that the person added; the agent's own program writes its login, its settings and its sessions there, and AgentMind reads only the sessions.
