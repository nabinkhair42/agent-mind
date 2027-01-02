# How AgentMind is built

AgentMind runs entirely on each person's computer. It reads the files that agents already write, of the agents that the person said yes to ([decision 0049](adr/0049-ask-before-the-import.md)), keeps a graph in SQLite, and shows it in a native window. This page has what holds between the parts. The first line of every source file says what that file holds.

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

## Rules between the parts

- `crates/graph/` depends on no other part. That is why the command line is a crate of its own: it needs both the graph and the follow-ups.
- The window calls the engine and nothing below it. Its thread only draws. What holds data and decides things has no window code, so it can be tested without one.
- **The window names a session, never a folder or a computer.** The engine finds out where the session lives and asks that computer.
- What differs between providers stands in `crates/messaging/src/facts.rs`. In the engine and the window a provider is only asked for its name, its icon and its settings.
- **Parts fail separately.** Reading, sending and team sync each have a thread and a connection to the graph. Every agent has two threads, one that watches and one that sends.
- A large part is one file with a folder of the same name beside it.

## Knowledge graph

A node has an id, a kind, a label, a body and a time. An edge joins two nodes.

| Edge | From | To |
|---|---|---|
| `in` | session | project |
| `said_in` | message, or a sub-agent's message | session, or sub-agent |
| `committed`, `edited` | session, sub-agent | commit, file |
| `part_of` | sub-agent | session |
| `started_by` | sub-agent | the sub-agent that started it |

- **A device with chosen projects gets only their rows** ([decision 0055](adr/0055-share-only-chosen-projects.md)). A project added later, and a session that comes into one, are logged as changed once more, so their history follows.
- **Only projects with a git remote, and their files, have the same id on every computer.** Everything else from a teammate is kept under that computer's number, as in `session:@2/<id>` ([decision 0004](adr/0004-direct-team-sync.md)).
- When a folder gets a git remote, its sessions move to the project's new name by themselves. When a remote changes, a session that also worked in another checkout stays there.
- **Private tables never leave the computer:** how far a transcript was read, thoughts, turns and the activity log. They have no triggers, so neither search nor agents see them. Tokens go to the team as sums. Which accounts there are, what is left of them and the log of one session are told when a connected device asks.
- **What an agent does right now never gets into the graph**, and neither do steps, pictures or what a command printed. They are read from the transcript when somebody opens them. A teammate's computer is asked for them, and nothing of that is stored here.
- **Suggested tasks are private to the device with the session.** The other devices ask it for them ([decision 0042](adr/0042-suggested-tasks.md)).
- **Wishes are no part of the graph.** The connected devices send them to each other, apart from the changes for the team ([decision 0041](adr/0041-wishes-of-a-session.md)).
- The state of a sub-agent is decided when someone looks. It is Finished only when its transcript says that it ended.
- Reading is incremental, and leaves a half-written row for next time. Sub-agents come last. While much is read, the newest files go first, and a sub-agent right after its session, so that a list by the newest grows at its end (`newest_first`).
- **Nothing touches an agent without a yes:** the reader, `watch`, the limits and `agentmind scan` ask `import::allowed` first. A session that the person began or went on with here is read all the same.
- **Nothing waits for git while a transcript is read**, because nobody else can write meanwhile. Git runs on a thread of its own, and the transcript is read again when it answered. A session waits 2 seconds for it, then stands under its folder's own project until git names the real one.
- A session that was started here is read by its start, apart from the reader, which can be busy with an import.
- Change nodes with plain INSERT, UPDATE and DELETE, because triggers keep the search in step.
- When more than 5,000 messages match a search, the newest 5,000 count instead of the best.
- A message and its `said_in` edge carry the same time. The board relies on it.
- **A change to the graph only adds** a table, or a column with a default. Older and newer versions open the same one, and teammates have both.

## Engine

- One for each data folder, held by a lock. A newer window asks the running engine to end and takes its place ([decision 0009](adr/0009-updates.md)). It goes on without a window ([decision 0005](adr/0005-one-engine.md)). On Linux without a tray, closing the window quits.
- **One keeper says what a session does and what can be done with it** (`crates/engine/src/keeper.rs`, [decision 0030](adr/0030-one-keeper-one-contract.md)). The board, the page, notifications, the commands and other devices all ask there.
  - The better source counts: our own program, then the provider's server, its list, and last the transcript. Only on the open page a newer transcript counts before a list.
  - A provider's answer counts for 60 seconds. It is asked again after 30, and that can take 30.
  - When two sources disagree for ten seconds, the activity log notes it.
  - `can` answers yes, "only where it runs", or no with the reason. The window has a button only for a yes.
- **What nobody has said yet is no "no".** Until its agent answered, a finished session is looked for, with an open prompt box.
- A teammate that is offline holds up nothing: a request to it fails at once. What was open there is kept, so the window can say after a restart that a follow-up would reach nobody.
- **All computers of a team need the same protocol.** Raise the numbers in `crates/sync/src/lib.rs`, or `NEARBY` in `nearby.rs`, when a message changes. A small addition needs none: a new field in `Live` says that a computer can do something, and one that does not say so is not asked.
- `Store::team` is the one rule that says who is in the team. `Store::peers` is the longer list that the person sees.
- **Without a team nothing contacts a server**, except for the card of a link.
- **A command of an agent is a program of its own.** What needs the engine or a click of the person goes through a row that the engine reads: `question` for another device or an act of the control room, `approval` for a yes in the window. Without an engine the command says so, or prints what the graph has.
- Only the running engine can use the network, because the key of the computer belongs to it. So `agentmind invite` and `agentmind join` are engines themselves and refuse to start beside another.

## Follow-ups

A follow-up is a row in the queue: waiting, sending, given, sent or failed. ["Given" and "sent"](agents.md#follow-ups) are not the same.

- Only one process can claim a row, and a session never has two in progress, so the order is kept.
- **When AgentMind stops in the middle of sending, the row fails** and does not wait again. The message may have arrived, and the person decides.
- A change or a removal checks in the same statement that the row still waits with the text that the person saw.
- Right before a follow-up goes, the session's own record is read once more, because the reader can be behind. While a record cannot be read its follow-ups wait. After five minutes the first one fails with the reason, and the others wait for the person.
- What waits for 7 days fails, here as on another computer.
- One for another computer goes with the same request id at each try, so it arrives once. After it may have left, it cannot be changed. Send now on one that is still on its way is said again until that computer has heard it.
- **What another agent writes never counts as the person's words.** It ends no pause and brings no mode. The control room is the exception for a mode. It goes into a session without checks as into any other, and runs in that session's mode ([decision 0016](adr/0016-modes.md), 2 January 2027). What a person writes on a connected device counts as typed here ([decision 0045](adr/0045-one-kind-of-connected-device.md)).
- **Words of another session go into the running turn by themselves**, or stand before the others that wait. The role of the control room ([decision 0038](adr/0038-the-control-room.md)) is looked at on the device with the session, at the moment when the row goes.
- A notice, a question or an answer alone starts no finished session.
- An exchange is no table of its own: it is all rows with the same `thread` ([decision 0036](adr/0036-two-sessions-talk.md)).
- While a session waits for "Continue here", nothing goes to it. That is a note in `meta`, which no other device gets.
- **The top wish of a session comes into the queue by itself** when a turn ended well (`crates/engine/src/wishes/runs.rs`). It leaves its list in the same transaction, and ends no pause.
- When a row was delivered, its words are taken out of the queue, because they can hold a secret.
- A command goes only when the session's own agent lists it, and never from or to another computer.
- A stop is no row and never waits.

**A program for each session.** AgentMind runs Claude Code, Codex and the agents of the [Agent Client Protocol](providers/acp.md) behind one contract, `crates/messaging/src/line.rs`. A program lives for five minutes after its last turn, and longer while a command goes on behind it. One of Claude Code [starts at the first letter](agents.md#ready-before-enter). A message to a Claude Code program that ended before it could take a word starts a new one, once. A file stands for each turn that runs. One without a program was cut off, and goes on at the next start, or waits for the person where the agent takes no id with a message. OpenCode's server and VS Code's host are not on that contract, because the person's own program runs them, and one has many sessions.

**Several accounts.** A session can lie in the folder of one account and work with the login of another ([decision 0040](adr/0040-the-same-session-for-every-provider.md)). `accounts::of` in `crates/graph` says whose it is, by the choice of the person or else by its folder. `enter` in `crates/messaging/src/accounts.rs` is the one place that gives a program the folder of an account. Which provider can have several is the list `SEVERAL`.

## Activity log

Every part notes what it did with `log::note`. Changes of the queue are noted by themselves. **It holds no words of a conversation, a command or a file.** Only an error has words, and they pass the secret filter and lose addresses, ids and paths.

## What must not be trusted

- **Transcripts, synced data and file contents** can hold text that was written to steer an agent. Show them as text, and tell agents that ask through MCP that it is quoted.
- **Secrets** pass through the filter before text is stored, shown or shared.
- **A project folder** can hold git settings that run programs. Switch those off for every git command.
- **A link or a path in a conversation** was written by an agent. Nothing starts before the pointer has rested on it. Then a pull request on github.com starts `gh` with the person's login. For any other link only `/favicon.ico` of a public name is asked for, never the rest of the address, a number, a port or a name of the own network. A site that redirects is not followed, because that could lead to such a name. A path opens only where it really lies, also after following links, and never through a shell.
- **A picture on the network** is never loaded. One on the disk is read with limits on its file, its sides and its memory.
- **A device gets everything, or only the projects that its person chose** ([0055](adr/0055-share-only-chosen-projects.md)), kept on the computer that shares and closed by default. `changes_for` sends only their rows, and the gate in `crates/sync/src/questions/gate.rs` answers a question about anything else as about what is not here. It hides the other projects, it does not lock them: an agent in a shared project can read the whole computer.
- **Another computer of the team** may ask only for a session, sub-agent or message by name, never for a folder of its choice. A task from there starts only in a folder that this computer offered. The computer that has the files gives nothing outside of the folder of the session. A connected person can do everything else there, also in a terminal ([0045](adr/0045-one-kind-of-connected-device.md)). Each question passes `check` in `crates/sync/src/questions.rs`. What leaves is cleaned there, and once more where it arrives.
- **A block of code that a person runs** was written by an agent. It has no Run when it holds a control sign or an unseen character, or was cut ([0023](adr/0023-terminal.md)).
- **An agent that says who it is** can say any id. So a role needs the key of its program ([0038](adr/0038-the-control-room.md)).
- **A file from another computer** is written only into the folder for its sender, under a name that we choose, without the right to be executed, and is never opened, except a picture to show it ([0013](adr/0013-files-between-computers.md)).

## Data on disk

Everything is in `~/.agentmind`, or in `AGENTMIND_HOME`. On macOS and Linux only the owner can open the folder. In `accounts/` the agent's own program writes its login, settings and sessions. AgentMind reads only the sessions there.
