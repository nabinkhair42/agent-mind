# The Agent Client Protocol

What holds for Copilot in the terminal, Cursor, Antigravity, Kiro and Grok Build alike. AgentMind runs one program for each session ([decision 0022](../adr/0022-agent-client-protocol.md)). What differs is one table, `crates/messaging/src/acp/provider.rs`.

**Little was tried with real programs.** Seen without a login: the first messages of Cursor 2026.11.22, of Kiro 3.14.0 and of Grok Build 2.0.25. The rest comes from the [protocol](https://agentclientprotocol.com/protocol/schema), public source and recorded rows, and was run with stand-ins.

- **Nothing joins a session that is open in the provider's own window.** Which closed ones go on is on the page of each provider.
- **`session/load` tells the whole conversation again.** That is no news and is left out.
- **An agent can begin a turn by itself**, when a command in the background or a helper has ended: Copilot, Antigravity and Grok Build (seen on 28 December 2026). It can ask for permission then. The protocol names no end for it. So it is over after 12 seconds without a sign, or after ten minutes while a tool runs.
- **A failed turn can look good.** Antigravity (`⚠ agent executor error:`), Cursor (`Error: [invalid_argument]`) and Copilot (`Error: 400`, `402`) tell an error of the model as the last words of the agent, with `end_turn`. AgentMind takes such a turn for failed, so the queue waits. That Cursor says `[resource_exhausted]` for a used-up limit is a guess from its error codes.
- **Silence:** the protocol has no sign that a server still works. After ten minutes without a word, a tool or a question AgentMind ends the program, also when a model only thinks for that long.
- **These agents take no id with a message**, so words could arrive twice. After an error in the middle of a turn "Continue" waits for the person, and does not go by itself.
- "Not signed in" is the error `-32000`. AgentMind names the command that signs in, and never begins a login.
- A turn has no name. After `session/cancel` a turn that still runs after six seconds ends with its program.
- "Always" is never sent: [the agent owns remembered decisions](https://agentclientprotocol.com/protocol/tool-calls), and nobody says how long they last.
- A question in words comes as a [form](https://agentclientprotocol.com/protocol/v1/elicitation) from Copilot and Antigravity, as `cursor/ask_question` from Cursor and Grok Build, and as `_kiro/userInput` from Kiro. Kiro's is from its public source and was never seen. A question that is only text is answered with a message. The protocol has no request for a plan. Cursor's own, `cursor/create_plan`, is answered with `cancelled` at once, because without an answer the turn could hang.
- The protocol has no word for commands in the background. Each agent tells them in its own way, or not at all.
- `/commands` come in `available_commands_update`. Those that change what the agent may do, such as `/yolo`, are left out.
- Pictures go as a part `image` where the server takes them, else as a path.
- **Every agent has to take an [MCP server over stdio](https://agentclientprotocol.com/protocol/session-setup)**, so each session gets ours.

## Models and modes

- The server names its models, efforts and modes when a session opens. A new task and a finished session get what the last session named, for a week. Else AgentMind opens an empty session and deletes it.
- **A server can answer with success and keep the old model** (seen with a stand-in). So after all changes the model, the effort and the mode that it reports must be the chosen ones, or nothing is sent.
- The efforts can change with the model. A category is only a hint ([protocol](https://agentclientprotocol.com/protocol/v1/session-config-options)).
- The category can be missing, and the protocol gives the id of an option no meaning. So without a category only a list with the id `model` counts as the model, and only where the server does not name its models in the older form. Any other is not found, and a message with a chosen model is held back. A mode or an effort without a category is never guessed.
- A mode counts at once, [also while a turn runs](https://agentclientprotocol.com/protocol/session-modes). Into and out of the mode without checks it comes with the next message. A mode whose name says that it asks nothing, such as "yolo", is left out.
- A finished session does not say its mode. Without a choice it goes on as the server opens it.
- `session/options` for agents with `sessionCapabilities.options` is not used yet.

A fork is offered where the server said `sessionCapabilities.fork` when it ran last. Cutting at a message is [a draft](https://agentclientprotocol.com/protocol/v1/draft/session-fork.md#the-fork-point) of the protocol. Kiro cuts with its own `_meta.kiro.messageId`, see [its page](kiro.md#sessions).
