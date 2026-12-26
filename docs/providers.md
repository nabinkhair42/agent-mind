# What works with which provider

The goal is one row of "yes" for every feature. "no" means not built yet, "impossible" means that nothing public allows it, with the reason below. How each one works is in [Working with the agents](agents.md), and what was tried with a real program is on the [product page](product.md).

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro |
|---|---|---|---|---|---|---|---|---|
| Show its sessions | yes | yes | yes | yes | yes | yes | yes | yes |
| Follow an answer as it is written | yes | yes | yes | yes | yes | yes | yes | yes |
| Start a task | yes | yes | yes | yes⁴ | yes | yes | yes | yes |
| Another provider's chat goes on in it | yes | yes | yes | yes⁴ | yes | yes | yes | yes |
| Send a follow-up | yes | yes | yes | yes | yes | yes | yes | yes |
| Go on with a finished session from "My device" | yes | yes | yes | yes | yes | yes | yes | yes |
| Send now, into the running turn | yes | yes | yes | yes | yes | impossible¹ | yes | yes |
| Stop | yes | yes | yes | yes | yes | yes | yes | yes |
| Choose model and strength | yes | yes | yes | yes | yes | yes | yes | yes |
| Choose the mode | yes | yes | yes | yes | yes | yes | yes | yes |
| [The mode without checks](modes.md#without-checks) | yes | yes | impossible⁹ | yes | yes | impossible⁹ | yes | yes |
| Allow or deny what it asks | yes | [in its shared server](agents.md#answering-a-question) | yes | yes | yes | yes | yes | yes |
| Its own `/commands` | yes | yes⁷ | yes | yes | yes | yes | yes | yes |
| Pictures and files | yes | yes | yes | yes | yes | yes | yes | yes |
| Fork | yes | yes | yes | yes⁸ | impossible⁸ | impossible⁸ | yes⁸ | impossible⁸ |
| Edit a message, branch at an answer | yes | yes | yes | yes⁸ | impossible⁸ | impossible⁸ | impossible⁸ | impossible⁸ |
| Its steps open | yes | yes | yes | yes | yes | yes | no² | no² |
| Its sub-agents | yes | yes | yes | yes | yes | yes¹⁰ | no¹⁰ | yes¹⁰ |
| Tokens | yes | yes | yes | yes | yes | impossible³ | no³ | impossible³ |
| How full its context window is, in percent | yes | yes | yes⁵ | yes⁵ | yes⁵ | yes⁵ | yes⁵ | yes⁵ |
| Knows by itself how to find, read, ask and tell other sessions | with the add-on | yes¹¹ | with our MCP server¹¹ | with our MCP server¹¹ | yes¹¹ | yes¹¹ | yes¹¹ | yes¹¹ |
| A copy of the session answers another agent | yes | yes | yes | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ |

Copilot in a terminal, Cursor, Antigravity and Kiro each have a server that speaks the [Agent Client Protocol](https://agentclientprotocol.com), and AgentMind [runs it](adr/0022-agent-client-protocol.md) for the sessions that it starts and for closed ones. The "yes" of these four is about such sessions, and was tested with stand-ins only. No protocol joins a session that a person has open in the provider's own window. Which closed ones go on:

- **Copilot:** all of its terminal.
- **Cursor:** those that began in AgentMind. Its server finds no others.
- **Antigravity:** those of its command line `agy`.
- **Kiro:** those of version 3.

The notes in the table:

- ¹ In Cursor a second message ends the running turn, so it waits instead.
- ² Their files do not say what came back from a tool, or only one source says so. While AgentMind follows an answer, its steps are shown. Their servers tell all of it again, but only to a program that opens the session, and AgentMind does not open one just to show a step.
- ³ Cursor and Antigravity do not write tokens down, and Kiro counts credits. Antigravity's server tells those of a turn, but not of the turns before, so a sum would be wrong.
- ⁴ A new task for Copilot goes to its program `copilot`, which needs no open window. Where that is not installed, VS Code takes it, and has to run.
- ⁵ OpenCode and VS Code tell the size of the window only while the session is open there. Of the other four, AgentMind hears it in sessions that it runs, where the provider's server says it.
- ⁶ Such a copy must use no tool and leave nothing behind. These save every chat, and none can be told over a public way to use no tools. The knowledge graph answers instead. [More](agents.md#one-session-asks-another)
- ⁷ Its skills, and `/compact` and `/review` for a session in its shared server. The rest is impossible: only the terminal reads the other commands, and Codex lists neither them nor the old prompts to another program. [More](agents.md#commands)
- ⁸ VS Code makes the copy while the session is open there, and Antigravity's server only of a whole session. The other three have no public way: Copilot's `/fork` works only inside its terminal, and the servers of Cursor and Kiro name none. [More](agents.md#forking-a-session)
- ⁹ OpenCode has no such mode: the person's own rules say what its agents may do. For Cursor nothing public says how to set it for its server.
- ¹⁰ From what other programs say about the files of Cursor and Kiro, never tried with a real one. Cursor names no type of a sub-agent, and its files do not say what came back from a tool. Sub-agents of version 2 of Kiro are not known to be written down, and nothing is known about those of Antigravity.
- ¹¹ AgentMind passes its MCP server along with the sessions that it runs itself, and changes no setting. A session in the provider's own window has it when its person set it up. In every other one the text behind a `#` says how. [More](agents.md#one-session-asks-another)
