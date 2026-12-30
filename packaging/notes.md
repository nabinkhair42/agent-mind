# AgentMind 0.9.0

**Please read this first: a connected computer can now do everything on yours.** There is no "My device" any more. Whoever is connected, by code or by invite, can open a terminal, run agents, switch your accounts and delete sessions, and sees the names, addresses and limits of your accounts. That also counts for computers that are connected already. **If somebody else's computer is among them, remove it under Settings > Devices first.**

**New**
- AgentMind opens where you left it, with your tabs.
- **Every computer is the same:** Fork, Delete, the control room, "Switch account" and everything else work for a session on another computer too.
- **Agents that work together:** work that one session gives another is a task with a clear state: Waits, Works, Needs you, Done or Failed. It is only done when nothing of it runs any more, the whole answer comes back once, and the one that gave it hears when the other needs you. All tasks stand in the session panel, and Settings > General says how many may run at once.
- **Session panel:** agent, account, folder, branch, usage, changes and what runs in the background, as a column at the right or as a card over the conversation. The list button at the top right shows and hides it.
- **Queue:** while the agent works, Enter puts your message in line, and Cmd or Ctrl+Shift+Enter sends it at once. Settings > General can turn the two around. Pictures in the queue can be seen, and a click opens them.
- **Changes:** All changes, Uncommitted changes, or compared with any branch. Commits say whether they are on GitHub.
- **Export** saves a conversation as a Markdown file, with passwords, keys and values of the environment hidden.
- **Move to project:** a session can stand in another project. Its folder stays where it is.
- **Pictures and files** also go into a wish and into the Side chat.
- **Usage** shows every computer and every account, and the numbers add up. Tokens of deleted sessions are kept on all computers.
- **What is new** opens in a window of its own, here and before each update.
- **Reveal in Finder** or in File Explorer is in the menu of a project.

**Changed**
- "Continue in another agent" is gone. Choose another agent in the menu of the prompt box, and it goes on in the same conversation.
- Copy in the menu of a session has the session ID, the title and the project ID.

**Fixed**
- On Linux the packages bring GStreamer along, so videos play without a second step.
- A message reaches a session that is open in another app under another login. It failed with "open somewhere else".
- A file can be dropped right after a key was pressed.

**Not tried by a person yet:** most of this between two real computers. [What was never tried](https://github.com/nabinkhair42/agent-mind/blob/main/docs/product.md) is marked on the product page.
