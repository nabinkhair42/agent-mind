# AgentMind product

AgentMind puts every coding agent session of a team on one board, whichever computer it runs on. People can open a session, read its changes and send the next instruction. Agents can ask what other sessions already did. AgentMind is no harness: it runs no model and no agent of its own, and only organizes the sessions of the agents that people already use. The words used here are defined in the [glossary](../GLOSSARY.md).

## Problem

People run several agents at once, on several computers. They lose track of which one is waiting for them. Teammates cannot see each other's sessions, so two agents can solve the same problem, and what one session learned is gone when it ends.

## Who it is for

- **A developer with several sessions** who wants to see which one needs them.
- **A small team** that wants to know what was done today without asking around.
- **An agent** that should know what other sessions decided before it starts.

## Features

"Built" means it runs and has passing tests. "Built on macOS" means it was also tried in the window on a Mac, with made-up sessions, and not on Windows. What was tried on Linux is under Platforms. "Planned" means nothing exists yet. The owner uses each version on a Mac, in a team with a Windows PC, and says what goes wrong; the rest was tried only with tests and made-up sessions.

### Board

| Feature | Status |
|---|---|
| One card for each session, in the columns Needs you, Working, Ready and Finished | Built on macOS |
| Cards move by themselves when the session's state changes; they cannot be dragged | Built on macOS |
| [Wishes](adr/0037-wishes.md): ideas for later by project, in a column of their own, from the board, New task, `/wish` in a session, or an agent. The same on each "My device"; teammates do not see them | Built, tested with made-up data; not yet looked at in the window |
| Finished shows the last 7 days | Built on macOS |
| The first start says how far the reading of old sessions is, and the board fills meanwhile | Built; looked at on macOS |
| Cards grouped by project, with a project filter | Built on macOS |
| Commands that go on in the background of a resting session, on its card and its page: Claude Code, and Codex, Grok Build and Antigravity in sessions that AgentMind runs | Built; tried with the real Claude Code, also in a terminal. Grok Build by what the real one told, Codex and Antigravity with made-up answers only. OpenCode and Copilot show them in the tab Background, not on the card |
| Light, dark and system looks, and an accent color of six | Built on macOS |
| A sidebar on every page, with each project and its open sessions | Built on macOS |
| Several sessions open at once, each with a tab at the top; a plus on a project in the sidebar begins a new task there | Built; tried on macOS with the test driver and made-up sessions |
| The sidebar and the right panel keep the width they were dragged to, and two clicks on the edge give them their first one | Built; tried on macOS with the test driver |
| Projects without an open session behind one row at the end of the sidebar | Built |
| Pin a project, so it stays first in the sidebar | Built; looked at on macOS |
| A menu of this computer at the foot of the sidebar, with buttons for Settings and new versions beside it | Built; looked at on macOS. The one for new versions shows only while there is one |
| A card beside a session in the sidebar while the pointer rests on it: whole title, last message or what it needs, project, computer and agent | Built |
| Pin a session to the top of the sidebar, and archive one until something happens in it; both on this computer only | Built on macOS |
| Sessions in worktrees, also those that Claude Code and Codex make, stand under their project with a mark and the branch, also when the worktree is gone. The mark and the branch of sessions on other computers too, as they were when that computer was last online; it needs this version as well | Built; tested with made-up computers |
| Give a session a name of its own, on this computer only | Built on macOS |
| Menus of the app: the menu bar of a Mac, and File, Edit, View and Help in the top row on Windows | Built |
| The version, in About, Settings and beside a connected computer that has an older one | Built on macOS |
| A newer AgentMind takes the place of the one that runs | Built; tried on macOS. Version 0.1.0 from before 25 December 2026 does not know this and has to be quit by hand |
| Finds, downloads and installs new versions by itself, signed | Built and tried on macOS with a local server and a key made for the test, not yet on a Windows PC. New versions come from the releases of the project on GitHub. Switched off until the owner has made the key and the repository is public |
| One menu for a session, from its title, its row and its card: pin, rename, copy, mark as unread, fork, show its folder or open it in VS Code, archive | Built on macOS; fork was tried with stand-in agents only |
| One look for every menu, select and right-click menu: a card on a tray, and a light that slides from row to row | Built; looked at on macOS |
| A blue dot on a session that finished while the person looked elsewhere, until it is opened; on this computer only | Built |
| Fork a session of this computer: a new one goes on from it. [With which agents](providers.md) | Built; tried with stand-in agents, and in VS Code with its real agent host and a stand-in model |
| Branch from one answer, and edit something the person wrote: both go on in a new session that ends there, for Claude Code, Codex, OpenCode and Copilot in VS Code, on this computer only | The engine is built; tried on macOS with the real programs, invented sessions and a stand-in for the model. Not tried on Windows. The window is built and was looked at on macOS with made-up sessions. In it, only an edit of the first message was sent, with a stand-in for Claude Code |
| Continue in another agent: a new task in the same folder, with the conversation as far as it fits, the edited files and the commits of the session. From the session menu, and from a card that is out of credit | Built; looked at on macOS with made-up sessions, tried with stand-in agents only |
| [One chat](adr/0020-one-chat.md): a conversation that goes on with another provider in the prompt box stays one row in every list, with the whole conversation on its page | Built; looked at on macOS with made-up sessions, tried with stand-in agents only |
| Whose login each provider has, on its card in Settings > Providers and, for the chosen one, in the menu of the providers on New task | Built. [What each program says](switching.md#whose-login-it-is) was tried signed out with OpenCode, Cursor and Grok Build in a made-up home; how a real login looks comes from documentation and source |
| [Several accounts](adr/0029-several-accounts.md) of Claude Code, Codex, GitHub Copilot in a terminal and Grok Build on one device: Settings > Providers adds one, signs in with the provider's own program, shows the person's name and address, renames it and forgets it. A new task chooses the account, a session shows it, and Usage has the tokens of each, and the limits for Claude Code and Codex. The other providers have one account at a time, and Settings and the menu of a session say so. "Switch account" in the menu of a session, or the menu of the prompt box, chooses the account for the next message. "Continue with <account>" where it is out of credit goes on at once, after a question | Built for local sessions. [Changing accounts](switching.md#accounts-and-conversation-history) goes on in the same session, with its model, effort and mode, for [Claude Code](adr/0033-the-same-session-under-another-account.md) and for [Codex, Copilot in a terminal and Grok Build](adr/0040-the-same-session-for-every-provider.md). A Copilot session of VS Code goes on as a new task with a quote. Tried on macOS with stand-ins, and with the real programs in made-up homes without a real login. Two real logins, Windows and Linux remain untested |
| [Delete a session](adr/0021-delete-a-session.md) from AgentMind, here and for the team. The provider keeps its transcript | Built; looked at on macOS with made-up sessions |
| Change the agent inside the prompt box of a session of this device, or of another one that the person called theirs while it is online: the next message goes to another provider that can start a task there, the page goes on with it, and the old conversation stands above. The message stands there from the click on, and comes back with "Send again" when the agent does not start | Built with [known gaps](switching.md#what-happens-on-send). It begins with the account chosen last for new tasks and the mode chosen in the box, waits until the earlier agent is done, and stays chosen over a restart. Tried on macOS with stand-ins |
| Show the agents a session started: their task, state, conversation and edited files | Built for all but Antigravity; looked at on macOS for Claude Code and OpenCode. [Which ones were tried](providers.md) |
| Search sessions, messages, commits and files from every page | Built: each session once with its three best lines, and commands such as New task |
| A session that stopped with an error says so in red on its card and on its page | Built; looked at on macOS |
| A calmer look, with Codex as the reference | Built on macOS; the owner still judges the details |
| The window opens where it was and as large as it was, also when its screen is gone | Built; tried on macOS with one screen. On Linux with Wayland the desktop chooses the place |
| Settings: the team's computers, the agents, the look, what was imported, and where the data is | Built |
| Keyboard shortcuts in Settings: other keys for the 16 main features, or none, on this device only; they work at once, in the menus and hints too. The right panel has one for the whole width, Cmd or Ctrl+Shift+M | Built; tried on macOS with the test driver, not on Windows or Linux |
| Usage in Settings: the tokens of the past 24 hours, 7, 30 and 90 days, as a chart by hour or day, by type, agent and model, for one agent or one device of the team, or what they would cost at API prices | Built. Looked at on macOS with made-up numbers |
| What is left of a subscription, in Settings > Usage and in the card of the ring | Built for Claude Code, through the add-on, and for Codex, from its transcripts. The add-on was tested with the real Claude Code and a stand-in for its server, Codex with made-up transcripts. With several accounts the page asks the agents' own programs for each of them; tried with a real login of each on 28 December 2026 |

### Session view

| Feature | Status |
|---|---|
| The conversation, with the composer over its end and the queue on a tray behind it | Built on macOS |
| Files and sessions are blue chips in the box and chips in the sent message; Markdown and code have their colors while they are written, and pasted code becomes a block of code | Built and seen in the window with made-up sessions |
| A mark for every question at the left of the conversation, with a card, a click and shortcuts to go there | Built on macOS |
| Between two messages, how long the agent worked, which files it edited and what it committed | Built on macOS |
| That line opens to thoughts, commands, files read, searches, started agents, files and commits in their order, with failed steps in red; also for a sub-agent | Built. Tested with made-up transcripts of Claude Code, Codex, OpenCode, Copilot, Antigravity, Kiro, Cursor, Grok Build and Cline, and seen in the window with made-up sessions of Claude Code and Codex |
| A step opens to the whole command and the last lines of what came back, also while the agent goes on, and for a teammate's session. It is read from the agent's transcript at that moment and never stored | Built for Claude Code, Codex, OpenCode, Copilot and Cline; tested with made-up transcripts. So do steps of Grok Build 1, and of Cursor sessions that AgentMind runs. Those of Antigravity and Kiro open once the turn is over. Those of Grok Build 2 and of Cursor's own windows do not open |
| The list of things to do that an agent keeps stands as a card above the line of the running turn: what is done, what it does now, what is open. In a finished turn one line, "Updated the plan", opens to the same card | Built for Claude Code, its desktop app, Codex, Copilot, Cursor, Grok Build and OpenCode; tested with made-up transcripts, and seen in the window with a made-up session of the Claude desktop app |
| The commands that a session runs in the background, in the tab Background: what runs, with a button that ends it, what is over, and what each printed | Built for all that tell of them; where one cannot, the tab says why ([the table](providers.md)). Ending one was tried with the real Claude Code and a stand-in for its server, for the others with stand-ins only. Also for a session on another device that calls this one "My device", tested with two engines on one Mac; both need the version after 0.8.6 |
| The agents that a session started, with their task, state, conversation and steps, in the tab Agents; those that work are counted on the card | Built for all but Antigravity. Codex was read from transcripts that the real program wrote with a stand-in model, and seen in the window; GitHub Copilot was seen there with a made-up session. Kiro, Cursor and Grok Build only with made-up transcripts. A chat that went on in another session lists the agents of all its sessions |
| The time and length of each finished turn, and the time of a person's message | Built and seen in the window with made-up sessions |
| While the agent works: its thought or step, the time, and its unfinished answer at the end of the conversation; also for an open sub-agent, and the step in the list of agents | Built. Seen in the window: a session with a stand-in for OpenCode, and a sub-agent of a made-up Claude Code session. Word by word only for OpenCode and for Copilot in VS Code; the others write whole blocks. A teammate's session and its sub-agents show the same, read on the computer where the agent runs; tested with two engines on one Mac, not yet between two computers |
| Open the thoughts and steps of a teammate's finished message. They are asked from that computer at that moment and never stored here. When it is offline or has an AgentMind up to 0.2.0, one sentence says so | Built; tested with two engines on one Mac |
| Copy an answer of the agent with a button below it | Built |
| A ring in the prompt box that fills with the context window, and a card with the tokens of the session | Built for Claude Code, Codex, OpenCode and GitHub Copilot. Codex writes down how large the window is, and an open Claude Code session tells it through the add-on of AgentMind 0.3.3. OpenCode and VS Code are asked for it while a session is open; where nobody tells it, an icon stands in place of the ring and the card has the number alone. The sizes were read from the real OpenCode and VS Code with a stand-in model, the rest was tested with made-up transcripts |
| A click on that ring opens the tab Context: what fills the window, such as files, commands, thinking, messages and skills, and how it grew with each answer; also for a session on another device | Built. Seen in the window on macOS with a made-up Claude Code session. Codex, OpenCode and GitHub Copilot only with made-up rows. Between two devices a test has it. The device that asks needs the version after 0.8.6 |
| A card for a link: a pull request or an issue on GitHub with its title, author, age, size and state, through the person's own `gh`; for any other link the icon of its site and its true address | Built. Seen in the window with a stand-in for `gh`, never tried with GitHub itself |
| Files that an agent names open in the right panel at the line: a changed one under Changes, any other under Files, also outside of the project when they cannot hold keys | Built. Seen in the window with made-up sessions, Windows paths only in tests |
| All files of the session's folder as a tree, and each one to read, with line numbers and colors, Markdown and pictures; up to 4 MB and 20,000 lines. Also for a session on another computer: a teammate gets what git does not ignore and what cannot hold keys, and a computer that says "My device" gives the rest too. An older AgentMind there gives a teammate only the changed files | Built. Seen in the window on macOS with made-up files; not tried on Windows and Linux |
| Find a file of the open session's folder, or of the project chosen on New task, by its name, with Cmd+P or Ctrl+P | Built. Seen in the window on macOS with made-up sessions |
| [A terminal](adr/0023-terminal.md): the person's own shell in the folder of a session on this device, as a tab of the right panel, with Cmd+J or Ctrl+J. On the page New task it is one in the folder of the chosen project, beside its files and its uncommitted changes, and it goes on in the session that the task becomes. It goes on while other pages are open. More than one for a session, each with a tab; a scrollbar, and Clear | Built. Seen in the window on macOS with zsh and vim; on Windows it only compiles, and it was not tried on Linux |
| [Run](adr/0023-terminal.md#run-and-what-the-agent-hears-of-it) at a block of shell code in an answer: it runs in the terminal of the session, and when it has ended the agent gets the command, the exit code and the output, and goes on. "Send output" where the end cannot be known, and a switch in Settings under General | Built. Tried with the real zsh and bash 3.2 of macOS, and seen in the window; the lines for fish, PowerShell and newer versions of bash were not run yet |
| [A terminal on the person's other device](adr/0035-a-terminal-on-my-other-device.md), in the folder of the session there, also for Run. It goes on after a break of the connection | Built. Tested with two made-up computers on one Mac and a real `sh`; not yet between two real devices, and not on Windows |
| Pictures from the session's folder, and tables that scroll inside themselves | Built and seen in the window with made-up sessions |
| Pictures that a person sent with a message, for Claude Code, Codex, OpenCode and Copilot, also in a session on another computer | Built. Seen in the window with a made-up Claude Code session, the others and those on another computer only in tests |
| [Pictures that a tool returned](adr/0025-pictures-of-tools.md), such as a screenshot, in the opened step, for Claude Code, Codex and OpenCode, also in a session on another computer | Built. Seen in the window with a made-up Claude Code session, the others and those on another computer only in tests |
- [Questions, plans and a yes for the session are answered in AgentMind](adr/0026-more-answers.md)
| Photos of an iPhone: HEIC shows and can be attached, and a photo stands as it was held | HEIC built for macOS only: elsewhere a sentence says so. Tried with made-up photos |
| A large view that goes through all pictures of a conversation with the arrow keys, also of a session on another computer | Built. Seen in the window on macOS with a made-up Claude Code session; those of another computer only in tests, a swipe on a real trackpad, Windows and Linux were not tried |
| A menu on every picture: copy, save, show in the file manager | Built. Seen in the window on macOS; copying is only tested with a stand-in clipboard, and Windows and Linux were not tried |
| All changed files with their lines in one scroll, in a right panel that can take the whole width; a list of the files, side by side, and wrapped lines. While the agent works they are read again every two seconds at most | Built on macOS |
| A choice of changes: this session's files (also after a push or a merge), everything uncommitted, or the whole branch | Built |
| The session's commits with their times; one opens in the same place and in the same way | Built on macOS |
| Changes and commits of a session whose worktree was removed, read from the main checkout; without one, or when git finds nothing, its edits from the conversation (Claude Code, Codex and Copilot) | Built; the reading is tested, and the page without a folder was looked at on macOS |
| The project's other sessions, and a way back to the board | Built on macOS |
| Changes for a session on another computer | Built in the engine, not tried in the window |

The session view is for reading. It does not edit, stage or undo changes; the person can do that in the terminal. Only "Bring work back" in the session menu changes files of a project.

### Follow-ups and tasks

| Feature | Status |
|---|---|
| A follow-up waits until the session is free, and never interrupts it | Built |
| Follow-ups keep their order, and each is sent at most once | Built |
| A follow-up that fails keeps its reason and is only sent again when the person asks | Built |
| Change or remove a follow-up until it is sent; a click on it opens it in the prompt box. One from a teammate, or one with a hidden secret, can only be removed | Built on macOS |
| Send to an open Codex session, from a terminal, the Codex app or an editor | Built |
| A task for Codex, and a follow-up for a finished session, here or on a teammate's computer, run in [a program of AgentMind](agents.md#the-direct-line-to-codex): it says what it does piece by piece, asks here what the person has to allow, is stopped for sure, says why nothing comes without a connection, and goes on after AgentMind was quit. A session keeps the rights it had. Needs Codex 0.174.0 | Built; tested against what the real Codex 0.180.0 said, and with a stand-in. Not yet run with the real one |
| A teammate's follow-up starts a finished session only where AgentMind knows that it then has no full access: in Claude Code, and in Codex when its rights are known. In OpenCode and Copilot never. The teammate's window says so before they write. A computer that the person called "My device" has none of these limits, and its prompts reach the agent as if typed there | Built; tested with stand-in agents |
| AgentMind [runs Claude Code itself](adr/0028-a-direct-line-to-claude.md) for a task that it starts and a finished session that a follow-up goes on with, here or on a teammate's computer: in the mode it had last, and without any check only where the person chose that here. A teammate's goes on in the mode that asks, where it asked less. A turn ends when AgentMind quits, and goes on by itself at the next start, three times at most without an answer | Built; tried with Claude Code 2.1.358, no login and a stand-in for its server on macOS. Not tried with a real account or on Windows |
| A Claude Code session that began with another account asks before it goes on with the one that is signed in, once or for all of them. Only the person here or on their own other device can say yes; Settings > Providers takes "for all" back | Built; tested with a stand-in only, because it needs two real accounts |
| A turn of Claude Code that AgentMind runs fails with a sentence when nothing came for ten minutes, and a stop is checked: after ten seconds its program is ended | Built; tested with a stand-in, and tried with the real program and a server that says nothing |
| See what auto mode of Claude Code blocked, with the reason, and allow exactly that once, here and on the person's own other device. That is a message in the words that Claude Code documents; it checks again and can still say no. What the review of Codex denied is shown too, without that button | Built; the block and the message tried with the real 2.1.358 and a stand-in for its server, the card with stand-ins. Not tried while Claude's own card is open, and Codex with a made-up message only |
| [Continue here](adr/0034-continue-here.md): a session that is open in another program goes on in AgentMind, as the same session, once the person has closed it there. What was written and chosen waits, over a restart too, and "Cancel" ends that. It stands in the menus of the session, the mode and the model, at a question that only the other program takes, and at a message, a stop or another account that failed for that reason. "Let go" is the way back, for Claude Code with a click to its app. Claude Code, Codex, Copilot in a terminal, Kiro 3, Antigravity's `agy` and Grok Build 1, here and on the person's other devices | Built; tested with stand-ins for each of them and two engines. Not tried with a real app or on Windows |
| An open Codex session says whether it works | Built in the engine |
| Send to an open Claude Code session, through an add-on that one click above the box or in Settings adds, and one in Settings removes | Built; the click was tried with a stand-in only |
| Send to an OpenCode session, also a finished one: its background server is started when none runs. An error of its model comes back with its words and "Send again" | Built. Start, follow-up, stop, answers, errors and no connection tried on macOS with the real 2.6.7, a made-up home and a stand-in model |
| Send to a GitHub Copilot session of VS Code, also a finished one, while VS Code runs. Else the follow-up waits for it, and the tray above the box offers to open VS Code | Built |
| One follow-up at a time. It counts as sent only when the agent's own transcript shows it | Built |
| After a stop, an error or used-up credit the follow-ups wait, until the person lets them go on or the agent has credit again. Signed in to another account with the agent's own program, the person clicks Continue and the same session goes on | Built; tested with made-up sessions, not with two real accounts |
| Sessions that ran out of credit go on by themselves, a minute after the time that the agent named, when the person turns that on in Settings > General. AgentMind sends "Continue", or the follow-ups that wait. When no answer comes within five minutes it sends "Continue" again, and after three messages without an answer it says so on the session. Not for sessions that the person stopped, archived or continued elsewhere, and not for Copilot, which names no time. The computer has to be awake, and AgentMind has to run | Built; tested with made-up sessions, not with a real limit |
| A session whose agent took a message and gave no answer for five minutes says so in red on its card and its page, with Send again. A session that works, waits for the person, was stopped or was closed by its person does not | Built; tested with made-up sessions, looked at on macOS |
| Send one waiting follow-up into the running turn, for Claude Code, OpenCode, Copilot in VS Code, and Codex in its shared server or run by AgentMind, with its button or with Cmd or Ctrl+Shift+Enter from an empty box. What the person writes on their own other device goes there by itself, and so does [what another of their sessions tells](adr/0012-ask-a-session.md) | Built; tried with stand-in models on macOS, from another device only with two engines on one Mac |
| Show within a moment what happens to a waiting follow-up, also when another program takes it, and read transcripts twice a second while an agent works | Built |
| The board is there with the first picture of the window, after a start and when it opens again | Built; about 0.2 s after a start on macOS with 950 made-up sessions in 260 MB, before that 0.9 to 1.6 s |
| Open a session at once, also one with a very long transcript. Thoughts and steps that an older version did not note follow a moment later | Built; 13 ms at most for 60 large sessions on macOS, without the drawing |
| Stop the turn that runs, here and on another computer, with the button of the empty prompt box: Claude Code with the add-on or run by AgentMind, Codex in its shared server or run by AgentMind, OpenCode, Copilot in VS Code, and sessions of Cursor, Antigravity, Kiro, Grok Build and Copilot in a terminal that AgentMind runs. Elsewhere the button is grey and says where to stop it. The queue then waits. An offline computer never gets it later | Built; tried with stand-in models, for Claude Code in a terminal also with the real 2.1.358, where a stop ends the running command too |
| See what a session of Claude Code, Codex (in its shared server or run by AgentMind), OpenCode or Copilot in VS Code asks, and allow or deny it, here and on the person's own other computer ([decision 0019](adr/0019-answer-a-question.md)). Claude Code, Codex and Copilot in VS Code also take a yes for the rest of the session ([decision 0026](adr/0026-more-answers.md)). Questions in words are answered here for all of these and over the Agent Client Protocol, and plans for Claude Code and VS Code; what cannot be answered here says where | Built; allow and deny tried with each of them and a stand-in model on macOS, the rest with Claude Code and OpenCode, and with stand-ins for the others |
| The question with which the Claude desktop app ends a turn stands as text below the last words of the agent | Built; tested with made-up rows, not tried with the app |
| "Answer in the terminal" for a Claude Code session in the background that waits in a dialog that only a terminal shows | Built. Seen on macOS with made-up data, not yet with a real dialog |
| Say that nobody knows what a session does while its agent does not answer, or was not asked yet after a start, here and on another device | Built. Another device needs this version too |
| [One keeper](adr/0030-one-keeper-one-contract.md) says for the whole app what a session does and what can be done with it. A button is there only when it works, a stop shows as Stopping on every page and device until the provider confirms it, and two sources that contradict each other are noted in the activity log | Built; tested with stand-in agents and made-up sessions, not with real ones |
| Show each step of a running Claude Code session within half a second of the transcript having it, also without the add-on. Claude Code writes an answer down only when it is complete, so a long thought shows late | Built; tried with made-up transcripts on macOS |
| Follow what a Claude Code session with the add-on thinks, writes and does at this moment, piece by piece, with the word that Claude Code itself shows meanwhile, also when a follow-up started it again. So does a Codex session that AgentMind runs | Built; tried with Claude Code 2.1.352 and a stand-in model on macOS. The word only in the add-on's own tests |
| Give a waiting follow-up another place in the queue, also when it waits for or on another computer | Built, by dragging or with the keyboard |
| Send a `/command` to a Claude Code, Codex, OpenCode or Copilot session on this computer, or to one that AgentMind runs over the Agent Client Protocol, from the list its agent offers. Skills, also those of plugins, can stand anywhere in a text. For Claude Code and Codex the list is there for finished sessions and new tasks too. [What Codex offers](providers.md) | Built. The list for finished sessions and new tasks was tried with stand-ins. Codex's skills, `/compact` and `/review` tried with a real Codex and a stand-in model |
| Name files and folders of the project with `@`, here and on another computer | Built |
| Name another session with `#` in a follow-up or a task, with a search in all titles, projects, computers, agents and messages: the agent gets what `agentmind read` knows at that moment, shorter, as a quote | Built |
| Ask such a session: the agent runs `agentmind ask <session> "<question>"`, and [a copy of that session answers](adr/0012-ask-a-session.md), which can change nothing and is saved nowhere. For Claude Code, Codex and OpenCode, here and on another computer of the team. Out of credit, without an answer in time or for another agent, the graph answers and says why | Built; tried with stand-in agents, and on macOS with Claude Code 2.1.352, Codex 0.178.0, OpenCode 2.6.4 and a stand-in model |
| Ask a session something on the side, also while it works: the tab "Side chat" of the right panel, or `/btw <question>` in the prompt box. [A copy answers](adr/0012-ask-a-session.md), knows the questions before it, and the session hears nothing. An answer can be added to the message as a quote. For Claude Code, Codex and OpenCode, here, on the person's other devices and on those of the team. The questions are gone when AgentMind quits | Built; tried with stand-in agents, and looked at on macOS with made-up sessions |
| Find a session by what a person calls it: the agent runs `agentmind sessions "<words>"`, or `find_session` through MCP. Every name counts that the session ever had, also the one given in AgentMind. When one fits clearly, only that one comes; otherwise at most four. A Claude Code session with the add-on knows of it by itself, and so does a session that AgentMind runs with Codex, Copilot in a terminal, Cursor, Antigravity, Kiro or Grok Build. [Every other one](providers.md) needs the MCP server or a `#` | Built; tested with made-up sessions, not yet with a real agent |
| Look at a session for free: `agentmind read <session>`, by its id or its name, or `read_session` through MCP. In about 40 lines it says what the session does or waits for, what its person asked last and how it answered, what it committed and changed since, what it still has to do, and which follow-ups wait. A number behind it adds the last messages. | Built; tested with made-up sessions |
| The conversation shows what sessions say to each other: whom the agent asked, told, looked at or looked for, by the name that was used and with a click to that session, and a message from another agent as one line that opens | Built; looked at on macOS with made-up sessions |
| Give such a session work: the agent runs `agentmind tell <session> "<text>"`. From a session of the same person it goes into the running turn after the present step, or stands first in the queue where the agent takes nothing into a turn. A teammate's waits like a follow-up. It says which session it is from, and a person can remove it while it waits. The command answers with a number, and `agentmind read tell:42` says [how far it is and what came of it](../GLOSSARY.md). One session can do that ten times in an hour | Built; tried with stand-in agents only |
| Make one session the control room of a project or of all, with a click in its menu: it gives the person's other sessions work in every mode, also on their other devices, stops them, and changes their model and mode with `agentmind tell --mode`, `mode`, `model` and `stop`, or the tools `change_session` and `stop_session`. Only the program of that session can use the role; one that AgentMind did not start is asked for first ([decision 0038](adr/0038-the-control-room.md)) | Built; tested with made-up sessions and two engines on one Mac, not tried with a real agent |
| An agent begins a new session, after the person saw the task and said yes: `agentmind start "<task>"` with the provider, account, model, mode, folder, worktree and device, or the tool `start_session`. The control room does it without a question ([decision 0039](adr/0039-an-agent-starts-a-session.md)) | Built; tested with a stand-in of Codex and two engines on one Mac, not tried with a real agent |
| Two sessions talk: an open session answers a question itself, also late, while the one that asked goes on with the answer of a copy. Both can ask back, answer and say how far work is, with `agentmind reply ask:57 "<words>"`, also between devices of the team. The same as tools of our MCP server: `ask_session`, `tell_session`, `reply` and `read_exchange` ([decision 0036](adr/0036-two-sessions-talk.md)) | Built; tested with made-up sessions of two providers and two made-up devices, not tried with a real agent |
| The tab Talks shows the exchanges of a session with others, on both sides: who began, the state, all messages, and the commits and files of finished work. A person can remove a message that waits and end an exchange. The conversation leads there, and a card says for whom a session waits | Built; tested with made-up data, not tried with a real agent or a second real device |
| Hear by itself what came of such work, here or on another computer: `agentmind tell` does that unless it is told `--quiet`. [One message](adr/0012-ask-a-session.md) with the state, the last words, the commits and the files, while the session that asked is open, also in the middle of its turn. For sessions of Claude Code, Codex, OpenCode and Cursor, whose commands say which session they are from, and for those of Copilot, Antigravity, Kiro and Grok Build that AgentMind runs; the work can go to any agent that takes follow-ups | Built; tested with made-up sessions, not tried with a real agent |
| Send pictures and files, with a follow-up or a new task | Built. [OpenCode, Copilot, Cursor, Antigravity, Kiro, Grok Build and a Claude Code that AgentMind runs get a picture itself, Codex and an open Claude Code its path](agents.md#pictures). Tried only with stand-ins |
| Send pictures and files to a session or a new task on another computer. They wait with the message while it is offline | Built. [Tested between two made-up computers](adr/0013-files-between-computers.md), not yet between a Mac and a Windows PC |
| Start tasks with Cursor, Antigravity, Kiro, Grok Build and Copilot's command line, send follow-ups to those sessions, also finished ones, follow the answer, stop it, and allow or deny what they ask. [Which sessions go on](providers.md) | Built [over the Agent Client Protocol](adr/0022-agent-client-protocol.md); tested with stand-ins. Only the first messages of `cursor-agent` were tried with the real program, without a login |
| Send to a GitHub Copilot session that is open in a terminal | Planned, once Copilot's extensions are no longer experimental |
| Say why a session cannot receive follow-ups, and what it waits for | Built |
| Choose the model and the effort of a new task, and see what a session last used | Built, also for teammates' sessions; tried with stand-in agents |
| Choose another model and effort for what is sent next to a session that exists, also on a teammate's computer: a Claude Code session, open with the add-on or finished; a Codex session that is finished, run by AgentMind or open in Codex's shared server; an OpenCode session; Copilot in VS Code; and the sessions that go on over the Agent Client Protocol | Built with [known failures](switching.md#checks-before-sending). A choice goes with the next follow-up. A running turn of OpenCode, or of a Claude Code that AgentMind runs, takes it from its next step on. One that cannot be used any more holds it back, and the box says why. Reproduced on macOS with made-up sessions and stand-ins |
| Choose the [mode](modes.md) of a new task, and of what is sent next to a session, also on a person's own other device: the same sessions of Claude Code and Codex as for a model, though one that is open in a window of Claude Code only goes into Plan, OpenCode, Copilot in VS Code, and those over the Agent Client Protocol. The mode without any check stands last, in red, and asks first; teammates and `agentmind tell` cannot write to a session that works in it. In a Claude Code session that AgentMind runs, another mode counts at once, also for what it asks already. In one over the Agent Client Protocol it is set at once too, but the mode without checks comes with the next message, and an open question stays | Built. The change during the work was tried with a stand-in agent only. Codex was tried with 0.178.0 and a stand-in model on macOS, the others with stand-in agents only |
| Show the model and the mode that are chosen for the next message on all devices of the same person, also for a finished session and after a device was offline | Built; tested with two engines on one Mac |
| Keep what was typed for each session and for a new task, also after a restart | Built |
| Show a message from Enter until the agent's own record has it | Built |
| Start a task in any folder of this computer, chosen in the folder dialog of the system | Built; the start is tested with a stand-in for Codex, the dialog was not opened yet |
| Start a task on this computer in a new worktree with a branch of its own, from a branch that the person chooses. What is not committed on the current branch comes along, and so do ignored files such as `.env` that the project lists in `.worktreeinclude`, as in Claude Code | Built; tested with real git and stand-in agents on macOS |
| Bring the work of a worktree into the main checkout, all of it or nothing, and remove a worktree that AgentMind made after saying what would be lost | Built; tested with real git on macOS |
| Restore a worktree that AgentMind removed, from the page of its session, while its branch is there. Without the branch the page says that both are gone | Built; tested with real git on macOS. Worktrees removed with an older version are not offered |
| Start a task without a project, in a new folder of its own below the person's documents ([ADR 0032](adr/0032-tasks-without-a-project.md)) | Built for this device; tried on macOS with stand-in agents only. An agent that asks whether a folder is trusted was not tried with its real program |
| Start a new task on a chosen computer, on a page of its own that opens the new session | Built on macOS; tried with stand-in agents on this computer and on a second engine of the same Mac |

Sending was tested with stand-in agents, and with the real Claude Code, OpenCode and VS Code programs connected to a stand-in model. The owner sends follow-ups to real sessions of Claude Code by hand; no test does.

### Knowledge graph

| Feature | Status |
|---|---|
| Reads the sessions of every agent below, and picks up only what is new; Claude Code and Codex were the first | Built |
| Stores messages, commits, edited files and the project of each session | Built |
| A secret filter that everything passes through before it is stored, and that marks what it removed | Built |
| Cleans an older graph again when the filter improves | Built |
| Reads Codex sessions that Codex has compressed | Built |
| Says how much was imported from each agent and which files could not be read, and looks at all of them again when asked | Built |
| Shows a removed secret as a grey bar in conversations and diffs; the real value is not kept in the graph and cannot be revealed | Built on macOS |
| Agents ask it questions through MCP: recent work, finding a session, search, and reading one session | Built |
| Updates by itself while the app runs | Built |
| Keeps working on a computer without a screen, with `agentmind run` | Built, tried on macOS and Linux, not on a real Windows computer |
| Keeps working when the window is closed, until the person quits | Built on macOS and on Windows, there with an icon beside the clock that nobody has tried yet. On Linux built with an icon in the tray, which was only checked by the compiler; where no tray shows it, closing the window quits |
| Keeps the computer awake while an agent works on it, for a minute after, and for the last five hours before a session goes on by itself, when the person turns that on in Settings > General. The screen can turn off. Closing the lid still puts it to sleep, and Windows on battery can too. `agentmind run` without a window does not do it | Built; tested on macOS, only compiled for Windows, not tried on Linux, where it needs systemd |
| A notification of the system when a session finished, stopped with an error or without credit, or needs the person, on this device and on those marked "My device"; a click opens the session, also when the window was closed. Settings > General says when they come. Codex does not say that it waits for a permission, so nothing can tell that | Built; tested with a stand-in for the system, and the settings were looked at on macOS. No real notification was seen yet on macOS, Windows or Linux. On Linux they also come from the tray; where no tray shows, closing the window quits |
| Diagnostics: what AgentMind did for each session in the last 14 days and what came of it, the problems first, in Settings, from the menu of a session with "What happened here", and with `agentmind log [session]`. It never holds words of a conversation, a command or a file. "Copy report" copies the last hour without titles, folders and names | Built; looked at on macOS |
| Reads OpenCode sessions, versions 1 and 2 | Built |
| Reads GitHub Copilot sessions, from the terminal and VS Code | Built |
| Reads Antigravity sessions | Built, not tried on a real conversation |
| Reads Kiro sessions, from its editor and the command line | Built, not tried with a real Kiro |
| Reads Cursor sessions, from its editor and the command line | Built, not tried with a real Cursor. New chats of the app, which is called Grok Build now, may be missing |
| Reads Grok Build sessions of the command line, versions 1 and 2, with their tokens | Built, not tried with a real Grok Build. [What is not confirmed](agents.md#over-the-agent-client-protocol) |
| Reads Cline sessions, from its command line, its app and the new code of its extension, with their tokens, steps and sub-agents | Built from its public source, tested with made-up files, not tried with a real Cline. [Nothing can be sent to it](agents.md#why-nothing-is-sent-to-cline), and older tasks of the extension are not read |

### Team

| Feature | Status |
|---|---|
| Computers in a team share the knowledge graph directly, encrypted between them, and find each other again after a restart, sleep or another network | Built, and used between a Mac and a Windows PC on one network. Through a relay it was tried only between two engines on one computer |
| A computer joins with an invite that works once | Built, in Settings and for the command line |
| Two computers on the same network find each other in two ways at once, and connect once a person typed the code of one on the other. It is enough when the firewall of one of them is open | Built, in Settings. Between a Mac and a PC the first version found nothing. This one connected once between Linux containers without a window: with multicast and broadcast blocked, with either firewall closed, with both closed, and with a second network. Since then a Mac and a PC share a team; which of the two ways found them was not written down |
| List the computers of the team, and remove one | Built, in Settings and for the command line |
| Disconnect a computer and reconnect it without an invite. Its sessions leave the board, the sidebar and the search on both sides, and come back | Built, in Settings; tried between engines on one computer, and the window with made-up data on macOS |
| See, and send to, sessions on another computer | Built, and used between a Mac and a Windows PC |
| Start a task on another computer | Built, tried only between two engines on one computer |
| Learn that a follow-up failed later on another computer | Built; tried between two engines on one computer, and the window with made-up data on macOS |
| Write follow-ups for a computer that is closed or asleep | Built in the engine: they wait for 7 days at most, and go out by themselves when it is back. The window takes new ones meanwhile, shows what waits and until when, and can change and remove it, on macOS. If the session was closed in that time, they start it again there, wait until it is open, or fail with the reason, depending on its agent and its rights. Tried between two engines on one computer |

## Website

`site/` holds one page for early access and a privacy page. They are plain files. The form posts to `https://api.hitchai.chat/api/early-access` of the project Hitch AI, which keeps the addresses and sends no emails. Online since 29 December 2026 at `am.hitchai.chat`.

## Platforms

The app is for macOS, Windows and Linux. On Linux, everything builds and all tests pass on Ubuntu 24.04. The window opens on X11 and Wayland, shows the board and a session in all three looks, and follows the desktop's setting. That was on virtual screens without a graphics card, on an ARM processor and with made-up sessions; no real Linux desktop has run it yet. For Windows, everything except the window compiles, and its tests pass in Wine, a stand-in for Windows. There, the command line also shared a team with a Mac program on the same computer. The owner runs the app on a Windows PC. iPhone and Android are on hold.

`packaging/macos/build.sh` makes a disk image with an app that opens from Finder, without a real signature. `packaging/windows/on-mac.sh` makes the installer for Windows, without a signature: it puts AgentMind into its own folder, the Start menu and Windows' list of apps, and was tried in Wine only. The Linux package is drafted and has not been built; `packaging/README.md` has the details.

## Limits we accept

- **The graph can miss files that an agent changed through shell commands**, and commits whose message is not in the command.
- **The secret filter cannot recognize every secret.** A password written in an ordinary sentence can get through.
- **Everyone in a team sees everything the team shares.** There are no roles or private sessions. Members also learn the last network addresses of each other's computers, also while a computer is closed.
- **A sleeping computer cannot act.** Its follow-ups wait until it is awake, for 7 days at most. New tasks do not wait.
- **Two teams never become one**, neither nearby nor with an invite. To move to the other team, a computer first removes the computers of its own team, and AgentMind says so. One rare gap after a lost answer is described in issue 30.
- **A computer that was removed comes back only as a new one.** Its earlier sessions then show twice. Two computers that removed each other can connect again too, when one makes an invite and the other uses it, or when the code of one is typed on the other. If one of them has a team, another computer of that team first has to remove it, and take it in again once the whole team has heard of that. Tested on made-up data, not tried in the window.
- **An invite made without internet only works for a computer on the same network.** AgentMind first tries for up to 10 seconds, and then says so beside the invite.
- **Without internet, a team works on one network, with one gap.** When two computers both got a new network address while they were closed, they find each other only through a third one that is on, or with a new invite.
- **Two computers that are never on at the same time never get each other's sessions.** Each computer sends only its own, and no third computer passes them on, however many are in the team.
- **Copilot sessions in a terminal, and Antigravity, Kiro, Cursor and Grok Build sessions, show as Finished while they are open in a window of their own.** Nothing goes into them there. Cursor's own sessions, those of Antigravity's App and editor, those of Kiro 2, those of Grok Build 2 from a terminal and all of Cline are read only.
- **A Cline session shows only while it works.** Then it is Working, also while it waits for a permission, and otherwise Finished, open or not.
- **Quitting AgentMind ends the turns that it runs** for Cursor, Antigravity, Kiro, Grok Build and Copilot's command line. The sessions stay, and go on with the next follow-up.
- **An OpenCode or VS Code session counts as open for a day** after it last changed, because those programs never close one.
- **A sub-agent that never wrote how it ended shows as "unfinished".** Older versions of Claude Code did not write it.
- **AgentMind does not know that a session in a terminal of Copilot, Cursor, Kiro or Grok Build is open,** so a sub-agent of one shows as "unfinished" while it still works there.
- **A new worktree has what git keeps, and the ignored files that `.worktreeinclude` lists.** At most 1 GB and 50,000 of them, and no links. No setup script runs, and files of Git LFS are their short stand-ins.
- **A new task for Copilot needs its program `copilot`, or a VS Code that runs.**
- **Costs are API prices, not a bill.** The table of prices is part of the program, so a new model has no price until an update. A teammate's tokens have none until that computer has this version too.
- **What is left is as old as the last answer** on this device. Use on another device or in the browser shows only after the next answer here.
- **Tokens are only what the agents write down.** Antigravity, Kiro and Cursor show none, and nothing is estimated. Only the tab Context shares a true total among its parts by the length of their texts. A teammate's session tells the hours of its last day and before that whole days, at most 200 lines. [Working with the agents](agents.md#tokens) has the rest.
- **A task or session that AgentMind runs with Claude Code waits at a permission question** until someone answers it in AgentMind.
- **Quitting AgentMind ends the turns of Claude Code that it runs.** Closing the window does not.
- **A Claude Code task works in the folder that was chosen.** Claude Code's own background moved into a worktree of its own before the first change; choose a new worktree on the page New task for that.

## Quality targets

| Measure | Target |
|---|---|
| First screen after opening the app | Under 1 second |
| Opening another session | Under 100 ms |
| Drawing one frame | Under 8.3 ms, which allows 120 frames a second |

The window meets them. Measured on one Mac on 28 December 2026 with version 0.8.6, with 1,800 sessions in 40 projects, two conversations of 2,000 messages, and a window of 1728 × 1117 points:

| What | Typical | First time |
|---|---|---|
| First screen, from opening the engine's data | 17 ms | 139 ms |
| Another session, until its messages are there | 3.4 ms | 17 ms |
| The whole board drawn again | 1.1 ms | 1.5 ms |
| A new board of 1,800 sessions, with its frame | 3.3 ms | 7.8 ms, with every column new |
| A long conversation drawn again | 1.1 ms | 1.3 ms |
| One step of scrolling in it | 1.6 ms, at most 4.1 ms | 3.3 ms |
| A step of an answer that grows to 8,000 letters | 0.9 ms | 1.1 ms |
| A session with 3,000 changed lines, its longest piece | 2.0 ms | 1.8 ms |
| One step of scrolling in those lines | 3.1 ms | 3.0 ms |

The numbers have real fonts, layout, painting and handing the frame to the graphics card. They leave out what the card does then, the start of the program, the system's own window, and the search for running agents. While other programs were busy, single frames took up to 31 ms. Windows and Linux were not measured.

Code gets its colors a moment after its text when its language comes up for the first time: preparing a language takes up to 110 ms, so that happens in the background. To measure again, run the example `window_speed` in `crates/desktop`.

A new message should show on every computer of a team within 2 seconds. With ten engines on one Mac the longest took 1.7 seconds, and with two 1.9. Real networks were not measured. Issue 05 has all numbers.

The engine meets these targets with 9,000 sessions and 900,000 messages from five computers, measured on one Mac:

| Measure | Target |
|---|---|
| Reading the whole board again | Under 50 ms |
| Reading a session's page, or its commits and files | Under 30 ms |
| Looking for new transcript text when there is none | Under 100 ms |

Search has no target yet. With 1,800 sessions and 180,000 messages from five computers, on one Mac, the best of three:

| Search | Before 27 December 2026 | Now |
|---|---|---|
| A word in 3,000 messages | 12 ms | 12 ms |
| A word in 86,000 messages | 86 ms | 22 ms |
| The beginning of a word in 141,000 messages | 266 ms | 101 ms |
| Two such words, both in 16,000 messages | 211 ms | 94 ms |

Of a word in more than 5,000 messages the newest ones show, not the best ones. A letter typed meanwhile ends the search before it. To measure again, run the example `big_history` in `crates/engine` with the scale 5.

Settings > Providers asks the program of each agent, which takes a moment. With four accounts of Claude Code, on one Mac, with stand-ins that need 0.87 s to list the add-ons of an account. The real program needed 0.04 s in an empty folder without a login, so the gain can be smaller:

| Opening Settings > Providers | Before 28 December 2026 | Now |
|---|---|---|
| The first time, until Claude Code's panel is complete | 3.7 s | 1.0 s |
| Again, with what was known the last time | 3.7 s | 0.06 s |

## Out of scope

- Running a language model, or using a person's agent credit to build the knowledge graph.
- Storing logins or passwords for any agent.
- A server that the team or the project has to run.
- Editing code. The agent does that, or the person's editor.

## Decisions

- [Everything is written in Rust, with a native window](adr/0001-rust-and-gpui.md)
- [The knowledge graph is read from transcripts, without a model](adr/0002-graph-from-transcripts.md)
- [Follow-ups wait and use only the agents' supported routes](adr/0003-queued-follow-ups.md)
- [Computers in a team connect directly](adr/0004-direct-team-sync.md)
- [One engine on each computer, inside the app](adr/0005-one-engine.md)
- [Sub-agents are kinds of their own in the graph](adr/0006-sub-agents-in-the-graph.md)
- [A waiting follow-up can be sent now, into the running turn](adr/0007-send-now.md)
- [What is chosen for the next message is the same on all of a person's devices](adr/0031-one-choice-on-all-devices.md)
- [A task can run in a worktree that AgentMind makes](adr/0008-worktrees.md)
- [AgentMind updates itself, from a list and packages that we sign](adr/0009-updates.md)
- [The graph knows of a picture, but does not have it](adr/0010-pictures-of-a-person.md)
- [A picture for an agent is copied, and the text names the copy](adr/0011-pictures-for-an-agent.md)
- [A copy of a session answers another agent, and the graph when no copy can](adr/0012-ask-a-session.md)
- [Pictures and files go to the one computer that a message is for](adr/0013-files-between-computers.md)
- [A stop names one turn, and nobody keeps it for later](adr/0014-stop-one-turn.md)
- [A branch and an edit go on in a copy, and the old session stays](adr/0015-a-copy-goes-on.md)
- [Only the person of a computer chooses the mode of an agent](adr/0016-modes.md)
- [A person says which other computers are theirs](adr/0017-my-other-computer.md)
- [Another agent goes on in a new session that shows the old one above it](adr/0018-another-agent-goes-on.md)
- [The person answers what an agent asks from AgentMind](adr/0019-answer-a-question.md)
- [A conversation that went on with another agent is one chat](adr/0020-one-chat.md)
- [Delete takes a session out of AgentMind and not from its agent](adr/0021-delete-a-session.md)
- [A teammate may open the files of a project](adr/0024-files-for-teammates.md)
- [Pictures that a tool returned show like those of a person](adr/0025-pictures-of-tools.md)
- [Another agent goes on with a session on the person's other device, there](adr/0027-another-agent-on-my-other-device.md)
- [AgentMind runs Claude Code itself for what it starts and goes on with](adr/0028-a-direct-line-to-claude.md)
- [An account of a provider is a folder of its own](adr/0029-several-accounts.md)
- [The same session goes on under another account](adr/0033-the-same-session-under-another-account.md)
- [A session that is open elsewhere goes on here after the person closed it there](adr/0034-continue-here.md)
- [The same session goes on under another account with every provider that can](adr/0040-the-same-session-for-every-provider.md)
