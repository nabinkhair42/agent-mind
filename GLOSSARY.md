# AgentMind

One word for each thing, in code, tests, documents and on screen. Search for the word you need; nobody has to read all of it.

## The team of agents

**Agent**: A coding program that works in a project, such as Claude Code or Codex. Its maker's side of it is the **provider**.
_Avoid_: Bot, assistant, model

**Session**: One conversation between a person and an agent, in one folder on one computer.
_Avoid_: Thread, run

**Control room**: The session that leads the others: it keeps the goals, gives out tasks and hears the results, so that the work stays out of its own context. Only a click of the person makes one.
_Avoid_: Master, lead, orchestrator

**Task**: The first message of a new session, or work that one session gives another with `tell` or `start`. It Waits, Works, Needs you, and is Done or Failed.
_Avoid_: Job, ticket

**Ask**: To put a question to a session. An open one answers itself, else a copy of it does.
_Avoid_: Query, consult

**Tell**: To give a session a task as a follow-up. It has a number, such as `tell:42`.
_Avoid_: Delegate, hand off

**Read**: To get what AgentMind knows about a session, at once and without credit.
_Avoid_: Look up, inspect

**Exchange**: What two sessions say to each other about one question or task. The tab Talks lists them.
_Avoid_: Thread, chat, conversation

**Chat**: A session together with the earlier ones that it goes on with, each of its own agent. The person sees one conversation.
_Avoid_: Thread, merged session

**Go on with another agent**: To send the next message of a session to an agent of another provider. Both are one chat from then on.
_Avoid_: Hand-over, migrate, transfer

**Account**: One login of an agent on this computer, with the folder of its settings and sessions.
_Avoid_: Profile, instance, user

**Receiver**: Who gets the next message of a session: agent, account, model, effort and mode. All parts of the page read this one value.
_Avoid_: Target, recipient, next agent

**Sub-agent**: An agent that a session started for a part of its work. It belongs to that session and takes no follow-ups.
_Avoid_: Child, worker

**Knowledge graph**: What the team's sessions said, changed and committed, and how those things connect.
_Avoid_: Memory, database, index

## Messages

**Follow-up**: A message for a session that already exists. It waits until the session is free, unless a person sends it now.
_Avoid_: Reply, prompt, interrupt

**Queue**: The follow-ups that wait for one session, in their order. **Paused** is one that waits although the session is free, after a stop, an error or used-up credit.
_Avoid_: Blocked, stuck

**Turn**: What an agent does from one message until it waits for the next one. A **step** is one thing in it, such as a command or a changed file.
_Avoid_: Run, round; tool call, action

**Stop**: To end the turn that runs. The session stays open, and its queue is paused.
_Avoid_: Cancel, interrupt, kill, abort

**Mode**: What an agent may do without a question, by the agent's own name, such as Plan or Read only.
_Avoid_: Permission, role, profile

**Effort**: How long a model thinks before it answers, in the agent's own words.
_Avoid_: Reasoning level, variant, thinking

**Permission question**: What an agent asks before it uses a tool. A person allows or denies it.
_Avoid_: Approval, prompt, request

**Approval**: What an agent wants from AgentMind and only a click of the person allows, such as a new session.
_Avoid_: Request, permission, wish

**Wish**: What a session does later. When a turn ended well, the top one goes to it by itself. One that an agent wrote needs the yes of the person first.
_Avoid_: Backlog item, to-do, follow-up

**Suggested task**: A task that a session proposes for a session of its own, as a card. Only the person starts it.
_Avoid_: Proposal, chip, wish

**Mention**: A file named with `@`, or a session with `#`, in a follow-up or a task.
_Avoid_: Tag, reference

**Command**: A follow-up that begins with `/` and a name that the agent lists. The agent runs it instead of reading it.

**Skill note**: The lines below a message that name a skill the agent does not list, with the path of its `SKILL.md` ([decision 0054](docs/adr/0054-a-skill-goes-with-a-note.md)).
_Avoid_: Skill hint

**Side chat**: What a person asks a session on the side, also with `/btw`. A copy answers, and the session hears nothing of it.
_Avoid_: Side question, fork

## What a session does

| State | Means | _Avoid_ |
|---|---|---|
| **Needs you** | The agent has stopped and waits for a person | Blocked, pending |
| **Working** | It is busy with a turn, or agents that it started still work | Running, active |
| **Ready** | It is open and can take a follow-up now | Idle, waiting |
| **Starting** | AgentMind starts the program of a finished session again | |
| **Stopping** | A person stopped the turn, and nothing says yet that it is over | Stopped, cancelling |
| **Limit reached** | Its account has no credit left. In the window: "Out of credit" | |
| **Failed** | Its last turn ended with an error. In the window: "Stopped with an error" | |
| **Unknown** | The agent does not answer. In the window: "Claude does not answer" | |
| **Finished** | It is no longer open. In the code `State::Closed` | Done, closed, archived |
| **Unfinished** | Only of a sub-agent for which no end was recorded | Unknown |

## What a person does with a session

**Fork**: A new session that goes on from another one with all it knows. A **branch** knows it only up to one answer.
_Avoid_: Duplicate; rewind, checkpoint

**Edit**: To send other words in place of an earlier message. The work goes on in a new session, without what came after it.
_Avoid_: Rewrite, revert

**Continue here**: To go on in AgentMind with a session that another program has open, once the person closed it there. **Let go** is the way back.
_Avoid_: Take over, move, import; release, detach

**Archived**: Out of the sidebar and the board on every connected device, until something happens in it.
_Avoid_: Deleted, hidden, closed

**Delete**: To take a chat out of AgentMind for good, here and for the team. The agent keeps its own transcript.
_Avoid_: Remove, erase, clear

**Pinned**: Kept first on this computer: a session in its project, or a project in the sidebar.
_Avoid_: Favorite, starred

**Name**: What a person called a session, on every connected device, in place of the agent's title.
_Avoid_: Label, alias

**Moved**: Shown in another project than that of its folder. New tasks from it stay with its own project.
_Avoid_: Reassigned

**Unread**: Finished its work while the person looked elsewhere, or marked so, on this computer.
_Avoid_: New, unseen, notification

**Export**: To save the conversation as a file.
_Avoid_: Download, share

## Projects and files

**Project**: The code that sessions work on. Copies of one repository on several computers are one project.
_Avoid_: Repo, workspace, folder

**Worktree**: A second checkout of a project with a branch of its own. The **main checkout** is the folder that it belongs to.
_Avoid_: Copy, clone, sandbox; local, root

**Bring back**: To put the work of a worktree into the main checkout, as changes that are not committed there.
_Avoid_: Merge, handoff, apply

**Restore**: To make a worktree that AgentMind removed again, in its place and with its branch.
_Avoid_: Undo, recreate

**Changes**: The difference between a project's files now and at an earlier point.
_Avoid_: Patch, edits

**Unsaved**: What the person typed into a file and has not saved.
_Avoid_: Draft (a follow-up being written), dirty

**Stamp**: When a file was last changed and how large it was. A save that finds another one asks the person.
_Avoid_: Version, hash, etag

## The window

**Board**: The first screen: every session as a card, in one column for each state.
_Avoid_: Dashboard, home

**Needs you**: The page with every session that asks the person, the same as the board's column of that name, where each is answered without opening it.
_Avoid_: Inbox, queue, notifications

**Session view**: The screen for one session.
_Avoid_: Workspace, detail page

**Session panel**: What matters about one session in one list, beside its conversation or as a card over it.
_Avoid_: Activity panel, details

**Right panel**: The part with the tabs beside the conversation, such as Changes, Files and Talks.
_Avoid_: Drawer, inspector

**Prompt box**: Where a person writes a follow-up or a task. In the code `composer`.
_Avoid_: Input, composer

**Tray**: The grey surface behind the prompt box with its queue or a question. Also the outer part of a panel.

**Mark**: A short line beside the conversation that stands for one message of the person and leads to it.
_Avoid_: Tick, minimap, bookmark

**The ground**: The empty room below the rows of a tree or a list.
_Avoid_: Background, blank area

**Terminal**: The person's own shell in the folder of a session. No agent uses it.
_Avoid_: Console

**Held terminal**: A terminal that the system keeps below the folder of its session, for a device that gets only that project. The usual one is **free**.
_Avoid_: Sandboxed terminal, jail

**Status bar**: The thin row at the bottom of the window, on until the person switches it off. All of it has a place elsewhere.
_Avoid_: Footer, toolbar

## The team of people

**Computer**: A machine that runs agents and AgentMind. The window calls it a device.
_Avoid_: Node, host

**Team**: The computers that share one knowledge graph. Each computer chooses for every other one whether it gets everything or only some projects; in those it can do everything.
_Avoid_: Organization, group

**Connected device**: Another computer of the team. There is one kind.
_Avoid_: My device, own device, trusted computer, paired

**Shared project**: A project that a computer gives to one connected device. The others do not exist for that device.
_Avoid_: Shared folder, workspace, permission

**Invite**: A text that adds one computer to a team, once. The **code** is the six digits for the same on one network.
_Avoid_: Link, key; PIN, password

**Key**: What a computer proves with that it is the same one as before.
_Avoid_: Identity, certificate

**Disconnect**: To break the connection to a computer until a person presses Reconnect here.
_Avoid_: Block, pause, sign out

**Remove**: To take a computer out of the team for good. In Settings > Import: to take the sessions of one agent out of AgentMind.
_Avoid_: Delete, disconnect, forget

**Look for devices**: To show this computer on its network for ten minutes, and to find others that do the same.
_Avoid_: Scan, discover, pair

## Usage

**Tokens**: What a model reads and writes, as the agent counted it: new input, cache read, cache write, and output with the thinking.
_Avoid_: Credits, words

**Usage**: The tokens of sessions in a time. **Cost** is what they would cost at public API prices. It is no bill.
_Avoid_: Spending, consumption, bill

**Allowance**: How much of a subscription is used in each of its windows. On screen it is what is left.
_Avoid_: Quota, credits, rate limit

**Context window**: How much a model can have in front of it at once.
_Avoid_: Memory, limit

## Inside the code

**Engine**: The part that works in the background on one computer, with or without a window.
_Avoid_: Backend, daemon, server

**Keeper**: The one part that says what a session does and what can be done with it.
_Avoid_: Tracker, monitor, state machine

**Fact**: What one source said about one session, and when.

**Add-on**: The small part that a person adds to Claude Code, so that its open sessions take follow-ups. Its code calls it a mod.
_Avoid_: Plugin, extension

**Direct line**: AgentMind runs an agent's own program for one session and hears all that it says, in place of the add-on.
_Avoid_: Bridge, adapter, harness

**Activity log**: What AgentMind did for each session, without words of the conversation. Its page is called Diagnostics.
_Avoid_: History, telemetry

**Secret filter**: The step that removes keys, tokens and passwords before text enters the graph or leaves the computer.
_Avoid_: Redaction, scrubber
