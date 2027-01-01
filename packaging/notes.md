# AgentMind 0.9.1

**New**
- AgentMind asks before it imports your sessions, for each agent. If you have it already, it asks you once too.
- Settings > Import has a switch for each agent, and a red Remove that takes its sessions out of AgentMind. The agent keeps its own files.
- "Trust folder": when Claude Code does not trust a folder yet, you can say yes in AgentMind and send again.
- Name a session with @ in a message, and your agent may give it work, also when that session works without checks.
- **Change files in AgentMind:** open a file in the Files tab and press Edit. When the agent changed it meanwhile, you can look at its version first. Text that you did not save comes back after a normal end.
- **Right click on a file or folder:** Edit, New file, New folder, Rename, Add to message, Copy path and Move to Trash. AgentMind asks before a folder goes, or a file with unsaved text.
- Choose your own key for "Send now" in Settings > Keyboard shortcuts.

**Changed**
- Messages between agents no longer stand in your queue. They are one quiet line in the conversation.
- A message looks sent the moment you press Enter, in a session and in New task. It is either in the queue or in the chat, nothing in between.
- Cmd+Enter (Ctrl+Enter on Windows and Linux) sends at once while the agent works. From an empty box it sends the first message that waits.
- On every connected computer, sessions stand below the one that began them.
- A session keeps its mode when you change its account or its provider.
- Changing the provider is smooth: nothing jumps, and the box, the ring and the panel show the agent that gets your message. When it is not signed in, AgentMind says so before you send.
- Claude Code answers sooner: its program starts while you still write.
- The / list shows all skills, and an added Claude Code account has your own skills too.
- "Branch in new chat" is a button beside Copy.
- The pointer can move onto the card of a link, and a click on it opens the link.
- The session panel is there by itself when the window has room. The button at the top right hides it for good. As a card, a click outside closes it.
- "Open in" shows the real icon of VS Code.
- "What is new" is less high.

**Fixed**
- A message of another agent that fails no longer stops your own queue.
- A message always goes out with the mode that you see. Right after a change to Full access and back, the next one could still run with Full access.
- "Send now" stands only where it works. A message that changes the mode says what it starts with.
- A message no longer shows twice, vanishes or jumps while it is on its way. Messages stand in the order in which they went out.
- When another agent starts slowly, your message and the text in the box stay where they are.
- A message that arrived no longer turns red, and the queue goes on behind it.
- The sidebar, the board and the page agree on whether an agent works.
- The steps of a turn stay until the finished answer has them.
- The sidebar stands still while your sessions are imported the first time.
- Sessions without checks get the answers of agents they asked. No more red "Not delivered" rows.
- A new session opens at once, also while a long import still runs or git does not answer.
- "Show more" in the session panel can be closed again with "Show less".
- The archive button of a "done" row stands in its row.
- The end of a task brings the final answer, not an earlier line.
- A task no longer says that it is over when you or another agent write into it while it works.
- A step that you open while the agent works shows its text as soon as it is there. It said that the transcript was gone.

**Not tried by a person yet:** the Trash on Windows and Linux, and changing files of another computer. [What was never tried](https://github.com/nabinkhair42/agent-mind/blob/main/docs/product.md) is marked on the product page.
