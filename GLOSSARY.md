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
A session together with the earlier ones that it goes on with, each of its own agent. The person sees them as one conversation, and the newest one goes on. A session that no other agent took over is a chat by itself.
_Avoid_: Thread, merged session

**Project**:
The code that sessions work on. Copies of the same repository on different computers are one project. Tasks that belong to none stand together under "No project".
_Avoid_: Repo, workspace, folder

**Worktree**:
A second checkout of a project with a branch of its own, where an agent works beside the person and not in their files. Its sessions stand under the project. AgentMind makes one for a task when asked, and agents make their own.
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
The first message that starts a new session on a chosen computer.
_Avoid_: Job, ticket

**Wish**:
An idea for a project that a person or an agent put down for later. It starts nothing and has no agent until the person makes a task of it. All of them in their order are the wish list, and only the person's own devices have it.
_Avoid_: Backlog item, draft, to-do

**Model**:
The language model that an agent uses for a session, such as Claude Opus. Whoever starts a task can choose it, or leave it to the agent, and where the agent allows it another one for the next follow-up.
_Avoid_: Engine, agent, provider

**Effort**:
How long a model thinks before it answers, in the agent's own words, such as `low` or `high`.
_Avoid_: Reasoning level, variant, thinking

**Mode**:
What an agent may do without a question, or how it goes about its work, by the agent's own name, such as Plan or Read only.
_Avoid_: Permission, role, profile

**Continue here**:
To go on in AgentMind with a session that another program has open, once the person has closed it there.
_Avoid_: Take over, move, import

**Let go**:
To end AgentMind's own program for a session, so that the person can open it somewhere else.
_Avoid_: Release, detach, close

**Follow-up**:
A message for a session that already exists. It waits until the session is free, unless a person sends it now.
_Avoid_: Reply, prompt, interrupt

**Command**:
A follow-up that begins with `/` and a name the session's agent lists, such as `/compact`. The agent runs it instead of reading it.

**Add-on**:
The small part of AgentMind that a person adds to Claude Code with one click, so that its open sessions take follow-ups. Its code calls it a mod, as Claude Code does.
_Avoid_: Plugin, extension, mod

**Mention**:
A file that a person names with `@`, or a session with `#`, in a follow-up or a task. A session goes along as a short quote about it.
_Avoid_: Tag, reference

**Queue**:
The follow-ups that wait for one session, in the order they were written until a person gives one another place. In the window it stands on a tray behind the composer, together with those that were not delivered.

**Turn**:
What an agent does from one question of the person until it waits for the next one.
_Avoid_: Run, round

**Stop**:
To end the turn that runs, before the agent is done. The session stays open, and its queue is paused.
_Avoid_: Cancel, interrupt, kill, abort

**Permission question**:
What an agent asks before it uses a tool that it may not use by itself. A person allows or denies it.
_Avoid_: Approval, prompt, request

**Thinking**:
What a model writes for itself before it answers. The finished piece is a thought.
_Avoid_: Reasoning

**Step**:
One thing an agent does in a turn, such as a command, a file it reads or changes, or a search.
_Avoid_: Tool call, action

**Paused**:
Said of a queue whose follow-ups wait although the session is free: the person stopped it, its turn ended with an error, or its credit is used up. It goes on when the person says so, or by itself at the time the agent named for new credit.
_Avoid_: Blocked, stuck

**Changes**:
The difference between a project's files now and at an earlier point, such as the last commit.
_Avoid_: Patch, edits

**Engine**:
The part of AgentMind that works in the background on one computer, with or without a window.
_Avoid_: Backend, daemon, server

**Account**:
One login of an agent on this computer, with the folder that its settings and sessions are in. The one that was there before AgentMind knew of accounts is called Default until AgentMind knows whose login it is.
_Avoid_: Profile, instance, user

**Direct line**:
The way in which AgentMind runs Claude Code itself for one session and hears all that it says, in place of the add-on.
_Avoid_: Bridge, adapter, harness

**Sub-agent**:
An agent that a session started for a part of its work. It belongs to that session and takes no follow-ups. It is Working, Finished, or Unfinished when no end was recorded.
_Avoid_: Child, worker

### Session states

**Needs you**:
The agent has stopped and waits for a person, for example to allow a command.
_Avoid_: Blocked, pending

**Working**:
The agent is busy with a turn, or agents that it started still work. Follow-ups wait during a turn.
_Avoid_: Running, active

**Ready**:
The session is open and can take a follow-up now.
_Avoid_: Idle, waiting

**Starting**:
AgentMind starts the program of a finished session again, for a follow-up.

**Stopping**:
A person stopped the turn, and nothing says yet that it is over. It ends with "It is still working" when nobody confirms it in 15 seconds.
_Avoid_: Stopped, cancelling

**Limit reached**:
The account of the session has no credit left. In the window: "Out of credit".

**Failed**:
The last turn of the session ended with an error. In the window: "Stopped with an error".

**Unknown**:
The agent does not answer, so nobody can tell what the session does. In the window: "Claude does not answer".

**Keeper**:
The one part of AgentMind that says what a session does and what can be done with it. It weighs what the different sources say.
_Avoid_: Tracker, monitor, state machine

**Fact**:
What one source said about one session, and when.

**Finished**:
The session is no longer open. In the code it is `State::Closed`.
_Avoid_: Done, closed, archived

### What a person does with a session

**Pinned**:
Kept in a group at the top of the sidebar, on this computer, also after it has finished.
_Avoid_: Favorite, starred

**Archived**:
Taken out of the sidebar and the board by a person, on this computer. Nothing is deleted, and it comes back when something happens in it. A finished session is not archived by itself.
_Avoid_: Deleted, hidden, closed

**Delete**:
To take a chat out of AgentMind for good, here and for the team. The agent keeps its own transcript.
_Avoid_: Remove, erase, clear

**Unread**:
Finished its work while it was not on screen or another app was in front, or marked so by a person, on this computer. Opening the session ends it.
_Avoid_: New, unseen, notification

**Fork**:
A new session that goes on from another one with all it knows. The other one stays as it is.
_Avoid_: Duplicate

**Branch**:
A fork that knows the other session only up to one answer. Made with "Branch in new chat" below that answer.
_Avoid_: Rewind, checkpoint

**Edit**:
Sends other words in place of something the person wrote in a session, from the pencil below it. The work goes on in a new session, without that message and all that came after it. The old session stays as it is, and so do the files.
_Avoid_: Rewrite, revert

**Read**:
What an agent does first when it needs to know something about another session: AgentMind says what it knows, at once and without credit.
_Avoid_: Look up, inspect

**Ask**:
What an agent does to another session when it needs to know something from it. An open session answers itself. When that takes longer, a copy of it answers and is gone then, and the session's own answer comes later.
_Avoid_: Query, consult

**Side chat**:
What a person asks a session on the side, in a tab beside its conversation or with `/btw`. A copy answers, as with Ask, and the session hears nothing of it.
_Avoid_: Side question, fork

**Exchange**:
What two agent sessions say to each other about one question or one piece of work. It has the number of that, such as `ask:57` or `tell:42`, and both can write in it with `agentmind reply`. The window lists them in the tab Talks.
_Avoid_: Thread, chat, conversation

**Control room**:
The session that the person lets lead their other sessions, of one project or of all. It gives them work in every mode and can change their mode and model. Only a click of the person makes one.
_Avoid_: Master, lead, orchestrator

**Approval**:
What an agent wants and only the person can allow, with a click in the window: the first use of the control room by a program that AgentMind did not start, or a new session.
_Avoid_: Request, permission, wish

**Tell**:
What an agent does to give another session work, when its person wants that. It becomes a follow-up there, which names the session it is from, and has a number such as `tell:42`. Between sessions of one person it goes into the running turn, or first in the queue. It is Waiting, Taken, Working, or Needs its person, and at the end Answered, Stopped, Failed, Refused, or Removed when a person took it out of the queue. Then it stays so. The session that gave it hears once by itself what came of it, unless it did not want to.
_Avoid_: Delegate, hand off, job

**Continue in another agent**:
To start a new task in which another agent goes on with the work of a session, in the folder and on the computer of that session, told by the knowledge graph what happened there. Both are one chat from then on.
_Avoid_: Hand-over, migrate, transfer, switch

### Screens

**Board**:
The first screen: every session as a card, in one column for each session state.
_Avoid_: Dashboard, home

**Session view**:
The screen for one session: its conversation, with the right panel next to it when it is open.
_Avoid_: Workspace, detail page

**Mark**:
A short line beside the conversation that stands for one message a person sent, and leads to it.
_Avoid_: Tick, minimap, bookmark

**Right panel**:
The part of the session view that shows the session's changes, commits, files, terminal and sub-agents. Beside a new task it shows those of its project that need no session.
_Avoid_: Drawer, inspector

**Terminal**:
The person's own shell in the folder of a session, in the right panel, on this device or on another one of theirs. It belongs to the person: no agent uses it. A session hears only what a command of the button Run printed.
_Avoid_: Console, command line

**Composer**:
The box in which a person writes a follow-up or a task.
_Avoid_: Input, prompt box

### Team

**Computer**:
A machine that runs agents and AgentMind. Every session belongs to exactly one computer. The window calls it a device.
_Avoid_: Node, host

**My device**:
Another computer that the person here called their own. What it sends counts as typed here.
_Avoid_: Trusted computer, paired

**Team**:
The computers that share one knowledge graph. Everyone in a team sees all of it.
_Avoid_: Organization, group

**Invite**:
A code that adds one computer to a team, once.
_Avoid_: Link, key

**Key**:
What a computer proves with that it is the same one as before. One that comes back after it was removed gets a new key, so it counts as a new computer.
_Avoid_: Identity, certificate

**Disconnect**:
To break the connection to a computer of the team, on this computer, until a person presses Reconnect here. It stays in the list, and its sessions leave every list but stay stored.
_Avoid_: Block, pause, sign out

**Remove**:
To take a computer out of the whole team for good. It comes back only with an invite or a comparison, as a new computer.
_Avoid_: Delete, disconnect, forget

**Look for devices**:
To show this computer to everyone on the same network for ten minutes, and to find others that do the same.
_Avoid_: Scan, discover, pair

**Code**:
The six digits that one computer shows and a person types on the other one, to connect the two.
_Avoid_: PIN, password, passkey

**Tokens**:
What a model reads and writes, as the agent counted it: new input, input read from or written to the cache, and output, which includes the thinking.
_Avoid_: Cost, credits, words

**Context window**:
How much a model can have in front of it at once. A session shows how full it is after its last answer, and with which parts, such as files, commands, thinking and skills.
_Avoid_: Memory, limit

**Usage**:
The tokens that sessions used in a time, by hour or day, by type, by agent and by model.
_Avoid_: Spending, consumption

**Cost**:
What the tokens of a usage would cost at the public prices of the provider's API. It is no bill: a subscription is not billed by token.
_Avoid_: Spending, bill, credits

**Allowance**:
How much of a subscription is used in each of its windows, such as five hours or a week, and when each begins anew. The window calls it what is left.
_Avoid_: Quota, credits, rate limit

**Knowledge graph**:
What the team's sessions said, changed and committed, and how those things connect.
_Avoid_: Memory, database, index

**Activity log**:
What AgentMind did for each session on this computer and what came of it, without any words of the conversation. The page that shows it is called Diagnostics.
_Avoid_: History, telemetry, audit log

**Secret filter**:
The step that removes keys, tokens and passwords from text before it enters the knowledge graph or leaves the computer.
_Avoid_: Redaction, sanitizer, scrubber
