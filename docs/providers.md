# What works with which provider

The goal is one row of "yes" for every feature. "no" means not built yet, "impossible" means that nothing public allows it, with the reason below. How each one works is in [Working with the agents](agents.md), and what was tried with a real program is on the [product page](product.md). See [changing the model, provider or account](switching.md) for when a choice takes effect, what survives a restart and known failures.

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro | Grok Build | Cline |
|---|---|---|---|---|---|---|---|---|---|---|
| Show its sessions | yes | yes | yes | yes | yes | yes | yes | yes | yes¹² | yes¹⁷ |
| Follow an answer as it is written | yes | yes | yes | yes | yes | yes | yes | yes | yes | after each step¹⁷ |
| Start a task | yes | yes | yes | yes⁴ | yes | yes | yes | yes | yes | no¹⁸ |
| Another provider's chat goes on in it | yes | yes | yes | yes⁴ | yes | yes | yes | yes | yes | no¹⁸ |
| Choose between saved accounts in AgentMind | yes¹⁹ | yes¹⁹ | no¹⁹ | no¹⁹ | yes¹⁹ | no¹⁹ | no¹⁹ | no¹⁹ | yes¹⁹ | no¹⁹ |
| Send a follow-up | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Go on with a finished session from "My device" | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Send now, into the running turn | yes | yes | yes | yes | yes | impossible¹ | yes | yes | yes¹ | no¹⁸ |
| Stop | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Choose model and strength where offered²⁰ | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Choose the mode | yes | yes | yes | yes | yes | yes | yes | yes | yes¹³ | no¹⁸ |
| [The mode without checks](modes.md#without-checks) | yes | yes | impossible⁹ | yes | yes | impossible⁹ | yes | yes | yes¹³ | no¹⁸ |
| Allow or deny what it asks | yes | [in its shared server](agents.md#answering-a-question) | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Allow it for the rest of the session | yes | in its shared server | impossible¹⁴ | yes | impossible¹⁴ | impossible¹⁴ | impossible¹⁴ | impossible¹⁴ | impossible¹⁴ | no¹⁸ |
| Answer its question | yes | in its shared server, or run by AgentMind | yes | yes | yes¹⁵ | yes¹⁵ | yes¹⁵ | yes¹⁵ | yes¹⁵ | no¹⁸ |
| An error or a used-up limit holds the queue | yes | yes | yes | yes | yes²² | yes²² | yes²² | yes | yes | no¹⁸ |
| Approve its plan | yes¹⁶ | impossible¹⁶ | impossible¹⁶ | yes | no¹⁶ | no¹⁶ | no¹⁶ | no¹⁶ | no¹⁶ | no¹⁸ |
| Its own `/commands` | yes | yes⁷ | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Pictures and files | yes | yes | yes | yes | yes | yes | yes | yes | yes | no¹⁸ |
| Fork | yes | yes | yes | yes⁸ | impossible⁸ | impossible⁸ | yes⁸ | impossible⁸ | impossible⁸ | impossible⁸ |
| Edit a message, branch at an answer | yes | yes | yes | yes⁸ | impossible⁸ | impossible⁸ | impossible⁸ | impossible⁸ | impossible⁸ | impossible⁸ |
| Its steps open | yes | yes | yes | yes | yes | yes | yes² | yes² | version 1² | yes |
| Its commands in the background, in a tab | yes | yes²¹ | yes | yes | yes²¹ | impossible²¹ | yes²¹ | impossible²¹ | yes²¹ | impossible²¹ |
| Its sub-agents | yes | yes | yes | yes | yes | yes¹⁰ | no¹⁰ | yes¹⁰ | yes¹⁰ | yes |
| Tokens | yes | yes | yes | yes | yes | impossible³ | no³ | impossible³ | yes | yes |
| How full its context window is, in percent | yes | yes | yes⁵ | yes⁵ | yes⁵ | yes⁵ | yes⁵ | yes⁵ | yes⁵ | no⁵ |
| Knows by itself how to find, read, ask and tell other sessions | with the add-on | yes¹¹ | with our MCP server¹¹ | with our MCP server¹¹ | yes¹¹ | yes¹¹ | yes¹¹ | yes¹¹ | yes¹¹ | no¹⁸ |
| A copy of the session answers another agent, or a person in the tab Side chat | yes | yes | yes | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ | impossible⁶ |

Copilot in a terminal, Cursor, Antigravity, Kiro and Grok Build each have a server that speaks the [Agent Client Protocol](https://agentclientprotocol.com), and AgentMind [runs it](adr/0022-agent-client-protocol.md) for the sessions that it starts and for closed ones. The "yes" of these five is about such sessions, and was tested with stand-ins only. No protocol joins a session that a person has open in the provider's own window. Which closed ones go on:

- **Copilot:** all of its terminal.
- **Cursor:** those that began in AgentMind. Its server finds no others.
- **Antigravity:** those of its command line `agy`.
- **Kiro:** those of version 3.
- **Grok Build:** all of version 1 that no terminal has open. Of version 2 those that began in AgentMind, because nothing known says whether another one is open.

One test drives the same checks for every provider with stand-ins: `crates/messaging/tests/contract`. Its table `ELSE` has what does not work, with the reason that the window shows, and a change of it fails the test.

The notes in the table:

- ¹ In Cursor a second message ends the running turn, so it waits instead. Grok Build takes words by `_x.ai/interject`, but no pictures. That and its answers were recorded with the real 2.0.25; AgentMind's part was tried with a stand-in.
- ² Of Antigravity and Kiro when the turn is over, as [other programs that read their files](agents.md#transcripts) say, never tried with a real one. The files of version 2 of Grok Build do not say what came back from a tool, and AgentMind does not open a session just to show a step.
- ³ Cursor and Antigravity do not write tokens down, and Kiro counts credits. Antigravity's server tells those of a turn, but not of the turns before, so a sum would be wrong.
- ⁴ A new task for Copilot goes to its program `copilot`, which needs no open window. Where that is not installed, VS Code takes it, and has to run.
- ⁵ OpenCode and VS Code tell the size of the window only while the session is open there. Of the other five that have a server here, AgentMind hears it in sessions that it runs, where the provider's server says it. Cline's files name only what stands in the window.
- ⁶ Such a copy must use no tool and leave nothing behind. These save every chat, and none can be told over a public way to use no tools. The knowledge graph answers another agent instead, and the tab says that it cannot. [More](agents.md#one-session-asks-another)
- ⁷ Its skills, and `/compact` and `/review` for a session in its shared server or run by AgentMind. The rest is impossible: only the terminal reads the other commands, and Codex lists neither them nor the old prompts to another program. [More](agents.md#commands)
- ⁸ VS Code makes the copy while the session is open there, and Antigravity's server only of a whole session. The others have no public way: Copilot's `/fork` works only inside its terminal, Grok Build's `--fork-session` too, and the servers of Cursor, Kiro and Cline name none. [More](agents.md#forking-a-session)
- ⁹ OpenCode has no such mode: the person's own rules say what its agents may do. For Cursor nothing public says how to set it for its server.
- ¹⁰ From what other programs say about the files of Cursor, Kiro and Grok Build, never tried with a real one. Cursor names no type of a sub-agent, and its files do not say what came back from a tool. Sub-agents of version 2 of Kiro are not known to be written down, and nothing is known about those of Antigravity.
- ¹¹ AgentMind passes its MCP server along with the sessions that it runs itself, and changes no setting. A session in the provider's own window has it when its person set it up. In every other one the text behind a `#` says how. [More](agents.md#one-session-asks-another)
- ¹² The command line, versions 1 and 2. New chats of Grok Build's app are in another format and are not read; its older ones are those of [Cursor](agents.md#transcripts).
- ¹³ Version 2. The server of version 1 names no modes, and its guide has the one without checks for a new session only. [More](modes.md#over-the-agent-client-protocol)
- ¹⁴ OpenCode and Kiro save an "always", also for later sessions, and the others do not say how long theirs lasts. AgentMind never sends one of these. [More](agents.md#answering-a-question)
- ¹⁵ Copilot and Antigravity by the form of the protocol, Cursor, Grok Build and Kiro by a request of their own. What they ask in their text is answered with a message.
- ¹⁶ In the Claude desktop app the plan is approved in the app, and only words go from here. Codex and OpenCode have no request for a plan: the next message goes on after it. The Agent Client Protocol names none either; what one of its five providers adds of its own was not looked into.
- ¹⁷ Those of the command line, the desktop app and the new code of the extension, [from Cline's public source](agents.md#transcripts), never tried with a real one. Older tasks of the extension are in another format and are not read. Cline writes a session down after each step, so nothing shows in between.
- ¹⁸ Cline has a server for the same protocol, but [important parts of it are broken](agents.md#why-nothing-is-sent-to-cline). Until they are repaired, its sessions are only shown, and another provider can go on with them.
- ¹⁹ Claude Code, Codex, Copilot in a terminal and Grok Build have an account picker for new tasks, and "Switch account" goes on in the same session. OpenCode saves several logins but activates one per integration on its shared server. VS Code manages its own accounts. Cursor, Antigravity and Kiro keep one login for the whole device, and Kiro also with a second home. AgentMind only reads Cline. See the [account evidence for all providers](switching.md#accounts-and-conversation-history).
- ²⁰ A choice goes with the next follow-up, and in OpenCode and a Claude Code that AgentMind runs into the running turn too. In ACP the available efforts depend on the active model. [Known failures](switching.md#checks-before-sending) include a lost choice between two OpenCode integrations.
- ²¹ Only in a session that AgentMind runs, except in Copilot. Copilot in a terminal and Antigravity end none of them alone. Kiro ends each command with its turn, and Cursor and Cline do not tell. [More](agents.md#commands-in-the-background)
- ²² They tell it as an answer, which AgentMind [recognizes by its words](agents.md#over-the-agent-client-protocol).
