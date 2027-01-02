# The person makes one session the control room of their others

> Changed on 2 January 2027 by [decision 0016](0016-modes.md) (issue 139): every session gives work to one without checks now, so that is no part of the role any more. Turning on a mode without checks still is, only after the person allowed it.
>
> Changed by [decision 0045](0045-one-kind-of-connected-device.md): the role can be given, taken back and allowed from every connected device, and it reaches the sessions of all of them. [Decision 0048](0048-a-task-until-its-end-was-heard.md): it hears at once when a session that it gave work needs its person, and its sidebar folds the done ones.

The owner wants one session that leads the others: it gives them work in whatever mode they are, also without checks, and can change that mode (29 December 2026). [Decision 0016](0016-modes.md) refuses that for words of an agent, because they would run without anybody looking. So it is a role that the person gives, and all other sessions stay as they were.

- **Only a click gives it:** "Make this the control room" in the menu of a session, on the device with that session, after a question. No command and no tool can, and nothing that arrives from another device gives a role to a session here. There is one for each project, and one for all projects. The newest wins, also between two devices. A mark on the card and in the header shows it, and the same menu takes it back.
- **What it may do** with every session of the person on their own devices: read it, ask it, give it work, stop it, and change its model, effort and mode. Its work goes into the running turn, also into a session without checks.
- **Another mode comes with the work:** `agentmind tell --mode Auto <session> "<work>"`. For a session that AgentMind runs, `agentmind mode` counts at once where the agent can do that. The conversation shows "Mode: Auto, by Fix the cart". The session stays in that mode afterwards.
- **A mode without checks** it turns on only when the person allowed that too, with a switch of its own in the question, off at first. A session that is in one already stays in it.
- **Where a mode cannot be had, the work arrives all the same,** and the control room hears why.
- **It answers no question for the person.** What the other session asks because of its mode, it still asks them. Each message keeps the line that no person typed it.
- **It puts finished sessions away** with `agentmind archive`, and so does every session with those that it began itself (30 December 2026). That is the archive of the device on which it asks, as after a click of the person there. A session that works, needs the person or has changes in its worktree that are not committed stays. Since 1 January 2027 a task that another session began also goes by itself once its work is over ([between-sessions.md](../between-sessions.md#a-finished-task-goes-away-by-itself)).
- **Its own stop** does not hold back what it says next. A stop of the person does, as always.
- **Sixty new exchanges in an hour,** where others have ten. An exchange still ends at 20 messages.

The role is looked at on the device with the session that gets something, at the moment when it goes. So work that waits when the person takes the role back goes by the rules for every agent. A device hears of the roles on the person's other devices with the state of their sessions (`Live::leads`), and believes only a device that it calls "My device" ([decision 0017](0017-my-other-computer.md)). A session of a teammate is never led, and never leads.

Every session without checks hears the answers in the exchanges that it began ([decision 0050](0050-a-session-without-checks-hears-what-it-began.md)), and since 2 January 2027 all that another session writes to it.

## Considered options

- **A switch in Settings for all sessions:** rejected. Then every agent could write to a session without checks.
- **A mode only for the work, and the old one after it:** not now. Nobody can tell when work with questions back is over.
- **Refuse work whose mode cannot be had:** rejected by the owner. The work matters more.

## Consequences

- **Whoever leads has the rights of all that it leads.** A page or a file that misleads the control room can make a session without checks do harm. The question says that its work runs there too.
- **The id of the control room is not enough for its role** (`crates/messaging/src/runs.rs`). Every command can say an id. So each program that AgentMind runs gets a new random key at its start, in `AGENTMIND_RUN`, and the commands and the MCP server of its agent inherit it. AgentMind keeps only its hash, in a file that only the person can read. The device of the control room looks at the key and vouches for the message on the way to another device, which never gets the key.
- **A control room in a program that AgentMind did not start has no key.** The first time that it uses the role, the window asks: "Allow the control room?" Nothing goes before that, and the yes ends with that program, or after an hour when AgentMind cannot see when it ends. It is for one MCP server, which makes a key of its own, or for all commands that name this session. After a yes for commands, another agent that says the same id gets through until the program ends. The tools of the MCP server are the safer way.
- **This stops an agent that pretends, and no malware.** A program with the rights of the person can read the memory, the variables and the files of others, and can change AgentMind's files. Only a sandbox helps against that.
- When an agent does not pass its variables on to its commands, a control room of ours is asked for as well.
- The role belongs to one session. A chat that goes on in another session, as after `/clear` or with another provider, begins without it.
- A device that is offline when the person takes the role back hears it when it is there again. Until then the control room cannot reach it either, but work that already waits there can still go.

## What it can do with each provider

"Ours" is a session that AgentMind runs, also a closed one that it starts again.

| | Work without a mode | Mode | Model | Stop |
|---|---|---|---|---|
| Claude Code, ours | into the turn | at once | at once while it works, else with the work | yes |
| Claude Code, open with the add-on | into the turn | Plan with the work, else it keeps its own | with the work | yes |
| Codex, ours or in its shared server | into the turn | with the work | with the work | yes |
| Codex in a program of its own | first after the turn | keeps its own | keeps its own | no |
| OpenCode | into the turn | with the work, its own agents | at once | yes |
| Copilot in VS Code | into the turn | with the work | with the work | yes |
| Copilot in a terminal, ours | into the turn where it can, else first | at once | with the work | yes |
| Cursor, ours | first after the turn | at once, it has none without checks | with the work | yes |
| Antigravity, Kiro, Grok Build, ours | into the turn | at once | with the work | yes |
| The last five, open in their own window | waits, or fails with the reason | no | no | no |
| Cline | no | no | no | no |

A mode without checks that counts at once does so for Claude Code. The others of these take it with the work.
