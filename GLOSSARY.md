# AgentMind

AgentMind shows the coding agent sessions on every computer a team uses, and lets people and agents share what those sessions learned.

## Language

### Work

**Agent**:
A coding program that does work in a project, such as Claude Code or Codex.
_Avoid_: Bot, assistant, model

**Session**:
One conversation between a person and an agent, in one folder on one computer.
_Avoid_: Thread, run

**Chat**:
A session together with the earlier ones that it goes on with, each of its own agent. The person sees them as one conversation.
_Avoid_: Thread, merged session

**Project**:
The code that sessions work on. Copies of the same repository on different computers are one project. Tasks that belong to none stand under "No project".
_Avoid_: Repo, workspace, folder

**Worktree**:
A second checkout of a project with a branch of its own, where an agent works beside the person.
_Avoid_: Copy, clone, sandbox

**Main checkout**:
The folder with the project itself, which its worktrees belong to.
_Avoid_: Local, root

**Bring back**:
To put the work of a worktree into the main checkout, as changes that are not committed there.
_Avoid_: Merge, handoff, apply

**Restore**:
To make a worktree that AgentMind removed again, in its place and with its branch.
_Avoid_: Undo, recreate

**Task**:
The first message that starts a new session on a chosen computer. Work that one session gives another, with `tell` or `start`, is a task too, from the moment it is given until its end was heard. It Waits, Works, Needs you, and is Done or Failed at the end.
_Avoid_: Job, ticket

**Suggested task**:
A task that a session proposes for a session of its own. It stands as a card in the conversation, and only the person starts it or dismisses it.
_Avoid_: Proposal, chip, wish (that one stays in the same session)

**Wish**:
What a session does later, put down by its person or by its agent. When a turn of the session ended well, the top one goes to it by itself as its next message. One that an agent wrote needs the yes of the person first. All of a session in their order are its wish list.
_Avoid_: Backlog item, draft, to-do, follow-up (that one was sent already)

**Model**:
The language model that an agent uses for a session, such as Claude Opus.
_Avoid_: Engine, agent, provider

**Effort**:
How long a model thinks before it answers, in the agent's own words, such as `low` or `high`.
_Avoid_: Reasoning level, variant, thinking

**Mode**:
What an agent may do without a question, or how it goes about its work, by the agent's own name, such as Plan or Read only.
_Avoid_: Permission, role, profile

**Follow-up**:
A message for a session that already exists. It waits until the session is free, unless a person sends it now.
_Avoid_: Reply, prompt, interrupt

**Command**:
A follow-up that begins with `/` and a name the session's agent lists, such as `/compact`. The agent runs it instead of reading it.

**Add-on**:
The small part of AgentMind that a person adds to Claude Code, so that its open sessions take follow-ups. Its code calls it a mod, as Claude Code does.
_Avoid_: Plugin, extension, mod

**Direct line**:
The way in which AgentMind runs an agent's own program for one session and hears all that it says, in place of the add-on.
_Avoid_: Bridge, adapter, harness

**Mention**:
A file that a person names with `@`, or a session with `#`, in a follow-up or a task.
_Avoid_: Tag, reference

**Continue here**:
To go on in AgentMind with a session that another program has open, once the person has closed it there.
_Avoid_: Take over, move, import

**Let go**:
To end AgentMind's own program for a session, so that the person can open it somewhere else.
_Avoid_: Release, detach, close

**Queue**:
The follow-ups that wait for one session, in their order.

**Paused**:
Said of a queue whose follow-ups wait although the session is free, after a stop, an error or used-up credit.
_Avoid_: Blocked, stuck

**Turn**:
What an agent does from one question of the person until it waits for the next one.
_Avoid_: Run, round

**Step**:
One thing an agent does in a turn, such as a command, a file it reads or changes, or a search.
_Avoid_: Tool call, action

**Thinking**:
What a model writes for itself before it answers. The finished piece is a thought.
_Avoid_: Reasoning

**Stop**:
To end the turn that runs, before the agent is done. The session stays open, and its queue is paused.
_Avoid_: Cancel, interrupt, kill, abort

**Permission question**:
What an agent asks before it uses a tool that it may not use by itself. A person allows or denies it.
_Avoid_: Approval, prompt, request

**Changes**:
The difference between a project's files now and at an earlier point, such as the last commit.
_Avoid_: Patch, edits

**Unsaved**:
What the person typed into a file in the Files tab and has not saved. It stays until the window ends, also in another tab or session, and closing or quitting asks first. A blue dot after the title says so.
_Avoid_: Draft (that is a follow-up being written), dirty

**Account**:
One login of an agent on this computer, with the folder that its settings and sessions are in.
_Avoid_: Profile, instance, user

**Sub-agent**:
An agent that a session started for a part of its work. It belongs to that session and takes no follow-ups.
_Avoid_: Child, worker

### Session states

**Needs you**:
The agent has stopped and waits for a person, for example to allow a command.
_Avoid_: Blocked, pending

**Working**:
The agent is busy with a turn, or agents that it started still work.
_Avoid_: Running, active

**Ready**:
The session is open and can take a follow-up now.
_Avoid_: Idle, waiting

**Starting**:
AgentMind starts the program of a finished session again, for a follow-up.

**Stopping**:
A person stopped the turn, and nothing says yet that it is over.
_Avoid_: Stopped, cancelling

**Limit reached**:
The account of the session has no credit left. In the window: "Out of credit".

**Failed**:
The last turn of the session ended with an error. In the window: "Stopped with an error".

**Unknown**:
The agent does not answer, so nobody can tell what the session does. In the window: "Claude does not answer".

**Finished**:
The session is no longer open. In the code it is `State::Closed`.
_Avoid_: Done, closed, archived

**Unfinished**:
Said of a sub-agent for which no end was recorded.
_Avoid_: Unknown

### Parts of a session's page

**Session panel**:
What matters about one session in one list, as a column beside its conversation or as a card over it.
_Avoid_: Activity panel, details, right panel (that one has the tabs)

**The ground**:
The empty room below the rows of a tree or a list. In the Files tab its menu is the one of the session's folder.
_Avoid_: Background, empty space, blank area

### What a person does with a session

**Pinned**:
Kept first, on this computer: a session in its own project, also after it has finished, and a project at the top of the sidebar.
_Avoid_: Favorite, starred

**Name**:
What a person called a session in AgentMind, in place of the title from its agent, on every connected device.
_Avoid_: Label, alias

**Moved**:
Shown in another project than that of its folder, because a person chose it, on every connected device. Its folder, its agent and new tasks from it stay with its own project.
_Avoid_: Reassigned, relocated

**Archived**:
Taken out of the sidebar and the board by a person, or by the session that began or leads it, on every connected device, until something happens in it.
_Avoid_: Deleted, hidden, closed

**Delete**:
To take a chat out of AgentMind for good, here and for the team. The agent keeps its own transcript.
_Avoid_: Remove, erase, clear

**Unread**:
Finished its work while the person looked elsewhere, or marked so by a person, on this computer.
_Avoid_: New, unseen, notification

**Fork**:
A new session that goes on from another one with all it knows. The other one stays as it is.
_Avoid_: Duplicate

**Branch**:
A fork that knows the other session only up to one answer.
_Avoid_: Rewind, checkpoint

**Edit**:
To send other words in place of something the person wrote. The work goes on in a new session, without that message and all that came after it.
_Avoid_: Rewrite, revert

**Go on with another agent**:
To send the next message of a session to an agent of another provider, which is chosen in the prompt box and works in the same folder. Both are one chat from then on.
_Avoid_: Hand-over, migrate, transfer, switch

**Receiver**:
Who gets the next message of a session: the agent with its account, model, effort and mode, and whether it begins with an empty context window. It is the session itself, the one that was chosen in the prompt box, or from Enter on the one that goes on. All parts of the page read this one value.
_Avoid_: Target, recipient, next agent

**Export**:
To save the conversation of a session as a file.
_Avoid_: Download, save as, share

### What an agent does with another session

**Read**:
To get what AgentMind knows about a session, at once and without credit.
_Avoid_: Look up, inspect

**Ask**:
To put a question to a session. An open one answers itself. When that takes longer, a copy of it answers and is gone then, and the session's own answer comes later.
_Avoid_: Query, consult

**Tell**:
To give a session a task as a follow-up. It has a number such as `tell:42`. The graph says Waiting, Taken, Working or Needs its person, and at the end Answered, Stopped, Failed, Refused or Removed. The window shows these as the five words of a task.
_Avoid_: Delegate, hand off, job

**Exchange**:
What two agent sessions say to each other about one question or one piece of work. Both can write in it with `agentmind reply`. The window lists them in the tab Talks.
_Avoid_: Thread, chat, conversation

**Control room**:
The session that the person lets lead their other sessions, of one project or of all. Only a click of the person makes one.
_Avoid_: Master, lead, orchestrator

**Approval**:
What an agent wants and only the person can allow with a click in the window, such as a new session.
_Avoid_: Request, permission, wish

**Side chat**:
What a person asks a session on the side, in a tab beside its conversation or with `/btw`. A copy answers, and the session hears nothing of it.
_Avoid_: Side question, fork

**Skill note**:
The lines below a person's message that name a skill the agent does not list, with the path of its `SKILL.md`. Only the agent reads them ([decision 0054](docs/adr/0054-a-skill-goes-with-a-note.md)).
_Avoid_: Skill hint, skill prompt

### Screens

**Board**:
The first screen: every session as a card, in one column for each session state.
_Avoid_: Dashboard, home

**Session view**:
The screen for one session: its conversation, with the right panel next to it when it is open.
_Avoid_: Workspace, detail page

**Prompt box**:
The box in which a person writes a follow-up or a task. In the code it is `composer`.
_Avoid_: Input, composer

**Tray**:
The grey surface behind the prompt box that shows its queue, a question, or what the person should know. Also the outer part of a panel.

**Mark**:
A short line beside the conversation that stands for one message a person sent, and leads to it.
_Avoid_: Tick, minimap, bookmark

**Right panel**:
The part of the session view with the tabs beside the conversation, such as Changes, Files, Terminal and Talks.
_Avoid_: Drawer, inspector

**Terminal**:
The person's own shell in the folder of a session, on this device or on a connected one. No agent uses it. A session hears only what a command of the button Run printed.
_Avoid_: Console, command line

### Team

**Computer**:
A machine that runs agents and AgentMind. Every session belongs to exactly one computer. The window calls it a device.
_Avoid_: Node, host

**Connected device**:
Another computer of the team that this one is connected with. There is one kind: its person can do everything here that can be done at this one.
_Avoid_: My device, own device, trusted computer, teammate's device, paired

**Team**:
The computers that share one knowledge graph. Everyone in a team sees all of it, and can do everything on each of its computers.
_Avoid_: Organization, group

**Invite**:
A code that adds one computer to a team, once.
_Avoid_: Link, key

**Key**:
What a computer proves with that it is the same one as before. One that comes back after it was removed gets a new key.
_Avoid_: Identity, certificate

**Disconnect**:
To break the connection to a computer of the team, on this computer, until a person presses Reconnect here.
_Avoid_: Block, pause, sign out

**Remove**:
To take a computer out of the whole team for good. It comes back only as a new computer. In Settings > Import: to take the sessions of one agent out of AgentMind, here and for the team, until that agent is switched on again.
_Avoid_: Delete, disconnect, forget

**Look for devices**:
To show this computer to everyone on the same network for ten minutes, and to find others that do the same.
_Avoid_: Scan, discover, pair

**Code**:
The six digits that one computer shows and a person types on the other one, to connect the two.
_Avoid_: PIN, password, passkey

### Usage

**Tokens**:
What a model reads and writes, as the agent counted it: new input, cache read, cache write, and output, which includes the thinking.
_Avoid_: Cost, credits, words

**Context window**:
How much a model can have in front of it at once.
_Avoid_: Memory, limit

**Usage**:
The tokens that sessions used in a time.
_Avoid_: Spending, consumption

**Cost**:
What the tokens of a usage would cost at the public prices of the provider's API. It is no bill.
_Avoid_: Spending, bill, credits

**Allowance**:
How much of a subscription is used in each of its windows, such as five hours or a week. The window calls it what is left.
_Avoid_: Quota, credits, rate limit

### Inside AgentMind

**Knowledge graph**:
What the team's sessions said, changed and committed, and how those things connect.
_Avoid_: Memory, database, index

**Engine**:
The part of AgentMind that works in the background on one computer, with or without a window.
_Avoid_: Backend, daemon, server

**Keeper**:
The one part that says what a session does and what can be done with it.
_Avoid_: Tracker, monitor, state machine

**Fact**:
What one source said about one session, and when.

**Activity log**:
What AgentMind did for each session on this computer and what came of it, without any words of the conversation. Its page is called Diagnostics.
_Avoid_: History, telemetry, audit log

**Stamp**:
When a file was last changed and how large it was then. A save writes only while the file still has the stamp it was opened with, and otherwise asks the person.
_Avoid_: Version, hash, etag, revision

**Secret filter**:
The step that removes keys, tokens and passwords from text before it enters the knowledge graph or leaves the computer.
_Avoid_: Redaction, sanitizer, scrubber
