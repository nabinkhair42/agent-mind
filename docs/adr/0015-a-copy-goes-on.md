# A branch and an edit go on in a copy, and the old session stays

A person can go on from any answer of a session ("Branch in new chat"), and can change something they wrote ("Edit"). Both start with a copy of the session that its own agent makes and that ends at that message. The new words go into the copy through the same queue as every follow-up. After an edit the window opens the copy. The session itself keeps every message, for all agents that can do this: Claude Code, Codex, OpenCode and Copilot in VS Code.

An edit takes messages away from the chat only. Files that the agent changed after that message stay as they are.

## Considered options

- **Cutting the session itself:** rejected for now. Codex (`thread/revert`) and OpenCode (`revert`) have a way, Claude Code only behind a key in its terminal. In Codex it works only with threads of the newer form, and only while a server has the thread open. The messages after the cut would be gone from every list the person knows, so an edit by mistake could not be taken back in AgentMind. One way for all three is also easier to explain than two.
- **Writing the shortened transcript ourselves:** rejected. The files are not documented, and AgentMind only reads them.
- **Cutting Claude Code with `--bg`:** not possible. It takes `--resume-session-at` without a word and copies everything. So the copy is made by a run without a window that asks no model, and then goes on in the background as any finished session does.
- **Copying everything and telling the agent to forget the rest:** rejected. It would still know it, and it would cost credit.

## Consequences

- After an edit there are two sessions with the same beginning, on the board and in the agent's own list. The person can archive the old one. A follow-up that waits in the old one still goes there.
- An agent that does not know the place of the cut would copy everything. So AgentMind looks into the copy before anything goes on in it, and says that the agent has to be updated. OpenCode names the message in its answer when it does not know it, and its copy is not looked at.
- Copilot's copy has no name before its first answer. So the new words do not wait in the queue: AgentMind gives them to the copy itself, as it does with a new task in VS Code. The copy has the mode of the old chat, but never the one without checks (ADR 0016).
- Codex and VS Code cut only between two turns. A branch begins after the last answer of a turn, and a message that joined a running turn cannot be changed alone.
- A copy has the rights that the session had last, never those without any check. When the first message of a Claude Code session is changed there is nothing to copy, so an ordinary new session begins, with the rights of one.
- A fork of Codex holds only its new rows and names the file with the others. The reader joins the two, so that the page of a copy shows what was said before it.
