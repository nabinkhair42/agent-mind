# What works with which provider

The goal is one row of "yes" for every feature. "no" means not built yet, "impossible" means that nothing public allows it, with the reason below. How each one works is in [Working with the agents](agents.md), and what was tried with a real program is on the [product page](product.md).

| Feature | Claude Code | Codex | OpenCode | Copilot in VS Code | Copilot in a terminal | Cursor | Antigravity | Kiro |
|---|---|---|---|---|---|---|---|---|
| Show its sessions | yes | yes | yes | yes | yes | yes | yes | yes |
| Follow an answer as it is written | yes | yes | yes | yes | no | no | no | no |
| Start a task | yes | yes | yes | yes | no | no | no | no |
| Another provider's chat goes on in it | yes | yes | yes | yes | no | no | no | no |
| Send a follow-up | yes | yes | yes | yes | no | no | no | no |
| Send now, into the running turn | yes | yes | yes | yes | no | no | no | no |
| Stop | yes | yes | yes | yes | no | no | no | no |
| Choose model and strength | yes | yes | yes | yes | no | no | no | no |
| Choose the mode | yes | yes | yes | yes | no | no | no | no |
| Allow or deny what it asks | yes | [in its shared server](agents.md#answering-a-question) | yes | yes | no | no | no | no |
| Its own `/commands` | yes | no | yes | yes | no | no | no | no |
| Pictures and files | yes | yes | yes | yes | no | no | no | no |
| Fork | yes | yes | yes | no | no | no | no | no |
| Edit a message, branch at an answer | yes | yes | yes | no | no | no | no | no |
| Its steps open | yes | yes | yes | yes | yes | no | no | no |
| Its sub-agents | yes | no | yes | no | no | no | no | no |
| Tokens | yes | yes | yes | yes | yes | no | no | no |
| A copy of the session answers another agent | yes | yes | no | no | no | no | no | no |

Copilot in a terminal, Cursor, Antigravity and Kiro each have a server that speaks the [Agent Client Protocol](https://agentclientprotocol.com). It works for sessions that AgentMind starts and for closed ones. No protocol joins a session that a person has open in the provider's own window.
