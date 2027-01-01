## 0.9.1

1 January 2027

### New
- AgentMind asks before it imports your sessions, for each agent. If you have it already, it asks you once too.
- Settings > Import has a switch for each agent, and a red Remove that takes its sessions out of AgentMind. The agent keeps its own files.
- "Trust folder": when Claude Code does not trust a folder yet, you can say yes in AgentMind and send again.
- Name a session with @ in a message, and your agent may give it work, also when that session works without checks.
- **Change files in AgentMind:** open a file in the Files tab and press Edit. When the agent changed it meanwhile, you can look at its version first. Text that you did not save comes back after a normal end.
- **Right click on a file or folder:** Edit, New file, New folder, Rename, Add to message, Copy path and Move to Trash. AgentMind asks before a folder goes, or a file with unsaved text.
- Choose your own key for "Send now" in Settings > Keyboard shortcuts.

### Changed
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

### Fixed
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

## 0.9.0

30 December 2026

**Please read this first: a connected computer can now do everything on yours.** There is no "My device" any more. Whoever is connected, by code or by invite, can open a terminal, run agents, switch your accounts and delete sessions, and sees the names, addresses and limits of your accounts. That also counts for computers that are connected already. **If somebody else's computer is among them, remove it under Settings > Devices first.**

### New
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

### Changed
- "Continue in another agent" is gone. Choose another agent in the menu of the prompt box, and it goes on in the same conversation.
- Copy in the menu of a session has the session ID, the title and the project ID.

### Fixed
- On Linux the packages bring GStreamer along, so videos play without a second step.
- A message reaches a session that is open in another app under another login. It failed with "open somewhere else".
- A file can be dropped right after a key was pressed.

**Not tried by a person yet:** most of this between two real computers. [What was never tried](https://github.com/nabinkhair42/agent-mind/blob/main/docs/product.md) is marked on the product page.

## 0.8.9

30 December 2026

- Sessions stand below the one that began them in the sidebar.
- Pin sessions and projects.
- Play videos and sound, and see hidden files, in the Files tab.
- Fixes for the queue and for connecting a computer again.

## 0.8.8

30 December 2026

The first public version of AgentMind: your coding agents as one team, on all your computers.

- See the sessions of nine coding agents in one window.
- Sessions ask each other and hand over work.
- Go on with another account or agent when credit ends.
- Everything stays on your computers.
