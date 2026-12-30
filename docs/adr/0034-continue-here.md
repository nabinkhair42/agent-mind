# A session that is open elsewhere goes on here after the person closed it there

A session in another program's window can only do what that program lets others do. In Claude Code that is Plan and no other mode, simple yes and no, and a stop that leaves commands running. Other agents allow less. Each of the owner's complaints about "answer it there" came from such a session. The owner decided on 29 December 2026 that AgentMind runs the sessions that a person controls, completely and reliably.

So such a session has one button, **Continue here**. AgentMind says what to close, waits, and then goes on with the same session, the same id and the same transcript, in a program of its own.

## How it behaves

- **Only proof starts anything.** While the other program has the session, or nobody can tell, nothing starts. The proof is looked for right before each start.
- **AgentMind never ends somebody else's program** and never copies the session. The person closes it.
- **What the person writes or chooses waits with it,** also another account, over a restart of AgentMind too. The add-on in the other window gets nothing meanwhile. "Send it there" ends the waiting, and what waits goes where it is open, also the words that were for another account. While nothing waits, the button is Cancel.
- **The session goes on as it was:** its model, its effort and its mode. Without checks only as [decision 0016](0016-modes.md) says.
- **The device with the session decides.** Only its person can ask for this, there or on "My device".
- **"Let go" is the way back.** It ends our program at once when nothing runs, and after a question when something does. For Claude Code AgentMind then offers to open the session in Claude's app, with [`claude --desktop --resume <id>`](https://code.claude.com/docs/en/desktop#coming-from-the-cli).

| Provider | Proof that the other program let go |
|---|---|
| Claude Code | `claude agents --json --all` of every account names no process for it |
| Codex | its lock `thread-writer-locks/<id>.lock` is free, and Codex itself refuses a second writer |
| Copilot in a terminal | no process of an `inuse.<pid>.lock` beside its transcript runs (not documented) |
| Kiro 3 | the process of its lease in `session-leases` does not run (not documented) |
| Antigravity's `agy` | `agy conversations list` calls it idle. It does not see editors that use the protocol, and the line says so |
| Grok Build 1 | its `active_sessions.json` names no process for it |
| Cursor's own window, Antigravity's app, older Kiro | none: their programs do not open these sessions for others |
| Grok Build 2 | none: nothing says whether it is open |
| Cline | none: AgentMind only reads it |
| OpenCode, Copilot in VS Code, Codex's shared server | not needed: they are made for several programs |

Where there is no proof there is no button, and the line says what works instead.

## Considered options

- **Ending or killing the other program:** rejected. There is no documented way, and it can lose work.
- **A copy:** rejected. The old session would stay behind in the other app, as before [decision 0033](0033-the-same-session-under-another-account.md).
- **Starting beside the other program:** rejected. Claude Code [does not stop two that write](https://code.claude.com/docs/en/sessions), and rows can be lost.
- **Showing open sessions only to read:** rejected. Agents that ask and task sessions in a terminal are the core of [the vision](../vision.md), and that works.
- **More features in the add-on:** rejected. Each new version of Claude Code can break one, and a session of our own needs none.

## Consequences

- Two programs that open a session in the same moment remain possible for Claude Code, which has no lock. AgentMind ends its own as soon as it sees another one and no turn runs.
- Whether Claude's app lets go of a session that is only closed there has to be seen in the real app. The line says to quit the app when closing is not enough.
