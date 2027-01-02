# Sidebar and window

[The rules](../design.md) hold here too. A sidebar on the left and one page beside it. The board is the first page.

## Sidebar

From the top: New task, Search, Board, [Needs you](needs-you.md) with its number while a session asks or while its page is open, the pinned projects, the other projects, and at the bottom the user control. Each project is a folder with its sessions.

- A session shows its title, and a mark only when it works, needs the person, is unread or has failed. A pinned one without a mark has a small, dim pin there. A session in a worktree has a folder with a branch beside it.
- Open sessions, pinned ones and the one on screen always have a row. The latest finished ones fill a project up to five, and "Show more" lists the rest. The same holds below a session that began others.
- **It is always up to date and in order:** who needs the person first, then who works, is ready, is finished, and in each the latest activity. The order waits only while the pointer moves or a button is down, and one second longer, so that no row moves away below a click. A session that has no row yet gets it at once all the same, but never between press and release. Pinned sessions and projects keep the order of their pins.
- **While the first import fills it, no row moves** (issue 97): a new project comes at the end with its newest sessions, an older session of a project higher up waits, and the open session and the one on screen come at once. A quiet line above the device says "Importing your sessions: 55 of 84 files", counted in files as the engine counts. At the end of the import the whole list comes once in its order. The board does not wait yet.
- A click on a project opens its board and folds its sessions, and the next click brings them back. A folded project shows only the mark of the hidden session that matters most: needs the person, failed, unread, working.
- At least five projects are listed, and always those with an open session, a pin or the page on screen. Three or more others stand behind "14 more projects". No project changes its place when it is clicked.
- With the keyboard, right unfolds a row and then goes to its buttons, and left goes back and folds it.
- The buttons of a row stand at its right edge, and only on the row under the pointer or with the keyboard. The plus of a project begins a new task there.
- Resting on a session opens a card: the whole title, the last message or what it needs, project, worktree, device and agent. What is not known has no line.
- Closed, the sidebar is gone completely. Its button never moves, and has a blue dot when a session that the page does not show needs the person. Else it has the dot of the button for updates.
- **The user control has the name of this computer**, because AgentMind has no accounts of its own. Beside it stand Settings and, only while AgentMind or a provider has a newer version, the button for updates (issue 145). A click on that opens [the window for updates](settings.md#the-window-for-updates). It has a ring and the percent while AgentMind's version loads. A blue dot at its upper right stands from when a version is found until the person opened that window, and comes back with the next version of AgentMind or of a provider. This device keeps the newest version seen of each, also over a quit. A red dot, when a version could not be installed, wins. The tooltip says "Update to AgentMind 0.9.3", "Update Codex" when only providers have one, and "Restart to update" when AgentMind's is ready. "Check for updates" is in the menu of the control.

## Sessions that another one began

- That is a session which an agent began through AgentMind, and one which Claude's app or Codex began for another with a tool of its own ([what each provider writes down](../providers/README.md#between-sessions)). Where they disagree, what AgentMind knows counts.
- One of Claude's app stands there from its first turn on, by its title, until the app names its id. When the title fits several sessions, or two sessions began one with that title, it stands alone until then.
- They stand below it, one step to the right, the newest first and each only there, also when they belong to another project. What they began themselves stands at the same step. The board shows their cards as those of all others.
- The arrow in front of the title folds them, and that is remembered. Then the row shows the mark that matters most, its own or one of theirs.
- They have one place in the order together: that of the one that comes first.
- **Below a control room** only those that are open stand, and the finished ones fold into one row: "9 done". A click shows them, and its archive button archives all of them that may go, with an Undo in the toast.
- When the first one is archived, deleted or not known here, each is a normal row again. A pinned one leaves its parent and stands with the pins of its own project, with its own below it.
- A project whose sessions all stand elsewhere keeps its folder, after the others.
- The sessions of another device stand below the one that began them, as that device says, also while it is offline. What this device knows itself counts first. A starter on a third device stands there when that one is connected here; one on this device is known here anyway. From an AgentMind before 0.9.1 they stand alone.

## What a person does with a session

One menu, below its title, on a right click and by keyboard: Rename, Pin, Move to project, Copy, Export and Mark as unread, then Fork, Open in, "Make this the control room" and Archive, and in red Delete. It is the same for a session of every connected device, but "Open in" is dimmed there, because the folder is on the other one. A session in a worktree also has "Bring work back" and "Remove worktree". One that is open elsewhere has [Continue here](prompt-box.md#continue-here), and one that AgentMind runs has "Let go", which asks only when something would end with it.

- **Pinned** sessions come first in their own project, the newest pin last. They stay when they finish, and a folded project hides them like the others.
- **A pinned project** stands with its sessions below the heading "Pinned", the newest pin last. The others then have the heading "Projects". Without a pinned project there is neither.
- **Archive** takes a session out of the sidebar, the board and every count, on every connected device ([decision 0046](../adr/0046-what-belongs-to-a-session.md)), and deletes nothing. It comes back when something happens in it. Search still finds it. A session that works or needs the person cannot be archived. An agent can archive one that it began or leads, with `agentmind archive`, and the activity log says so. A task that another session began goes by itself once its work is over, and so does a session whose folder is gone ([how](../between-sessions.md#a-finished-task-goes-away-by-itself)).
- **Unread** is a session of this computer that finished while the person looked elsewhere. One of another device gets the dot only by hand, or each answer there would call this person. Unread, pins and folding are of the person in front, and stay on this computer.
- **Rename** counts on every connected device. An empty name brings the agent's title back.
- **Copy** has the session ID, the session title and the project ID, such as `github.com/acme/shop`. That is the project of its folder, also when the session was moved.
- **Export** saves the conversation as a Markdown file where the person chooses in the dialog of the system, with the title as its name: who wrote what and when, what the agent did as short lines, code as it is, and only the names of pictures. It goes through the secret filter once more, and also leaves out the values of variables, as in `API_URL=…`, and every home folder. A message is there as far as the graph keeps it, 8,000 characters. When the transcript is gone, or the device of the session is offline or has an older AgentMind, the lines have only what the graph knows: thoughts, files and commits.
- **Move to project** lists the projects of the sidebar by their names there, with the field to find one, and "No project" last. The current one has the check mark, and a moved session has "Back to" its own project first. It counts on every connected device, and only for what is shown: its folder, its agent, the next message, new tasks and forks from it and its wishes stay with its own project. A toast says where it went, with Undo. What it began goes along, and one that another began leaves that one, as a pinned one does. When nobody and no folder here has the chosen project any more, it stands in its own one here. Delete all names the moved ones in its question.
- "Open in" marks the folder in the file manager and does not open it, because a folder on a Mac can be a program.
- "Switch" for the account and "What happened here" stand in the [session panel](session.md#session-panel).
- **The control room** ([decision 0038](../adr/0038-the-control-room.md)) asks first, with two switches that are off: all projects, and modes without checks. Then the row reads "Take back the control room" and asks nothing. A small network sign on the card and beside the title shows it.
- The menu of a project has New task here, Pin, "Reveal in Finder" by the name of the system's file manager, Expand all, Collapse all, Archive all, which leaves out what works or needs the person and can be undone, and in red Delete all. What is revealed is the main folder and never a worktree, and the row is dimmed when this device has none.

## Tabs

- Every session that is opened gets a tab, in the order in which they were opened. Only those of one project stand there. Each keeps its page, the text in its box and its right panel.
- A cross closes the tab, never the session. Cmd+W or Ctrl+W closes what is in front, and on the board the window.
- At most twelve. After Quit, an update or a crash they are there again in their order, and the page that was in front stands in front: a session with the tab in front of its right panel, the board, or New task with its draft. Settings and dialogs do not come back. Kept in `left.json` beside `desktop.json` whenever it changes, by the window that changed last.
- That opens nothing and starts nothing: only the page in front reads its conversation, and the others when they are clicked. A session that is gone, deleted or archived meanwhile has no tab, and the next tab or the board takes the place of the one in front. One of a device that is not connected any more comes back and says so. A click on a notification or a link that started AgentMind wins.
- An archived session loses its tab, also when an agent or another device put it away. The one on screen keeps it until the person leaves it.
- The title of a session is a button with the session menu. Neither provider nor state stand beside it. One that an agent began says "Started by" and the title of that session. Only when an earlier session of the chat still wants something, a quiet button leads to it.

## Search

- Each session stands once: first those whose title matches, then project, device or agent, then those in which something was found, with at most three lines.
- **What AgentMind itself does or opens** (issue 146): New task, Board, Needs you, the pages of Settings and the looks. One stands above the sessions as soon as each typed word begins a word of its name or one meant for it: "usage", "limits" or "tokens" for Usage, "dev" or "computers" for Devices, "accounts" for Providers, "keys" for Keyboard shortcuts, "theme" for General, "dark". At most three stand there, the best fit first, where a word of the name counts more; the others follow the sessions whose title matches. What fits only in the middle of a word is not listed, so "cart" has the sessions first. With an empty field nothing changes.
- The first row is the chosen one, and it stays chosen when what was found comes a moment later.
- Enter opens the session at that message, commit or file.
- New task, the pages of Settings and the looks are found too. "Look for devices" does not start from here, because it shows this computer to the network.
- Cmd+P or Ctrl+P finds a file of the open session's folder.

## Window

- It opens where it was and as large as it was, and all of it can be seen.
- When it gets narrow, the sidebar closes first and then opens over the page. In Settings the list of pages stays.
- **Quit needs Cmd+Q or Ctrl+Q twice within three seconds**, because the agents that AgentMind runs end with it. Quit in a menu quits at once.
- The menus are the menu bar on a Mac, a row beside the mark on Windows, and none on Linux, because each desktop does it in its own way. A name says what a click does: "Hide Sidebar" or "Show Sidebar".
- On Linux the desktop says at which side the window's buttons stand. Where it draws a title bar of its own, the app draws none.

## Status bar

Part of 0.9.2 (issue 131): "Status bar" in Settings, Appearance (until 0.9.2 in General), and "Show Status Bar" or "Hide Status Bar" in the View menu. It is on at first, also for a person who had 0.9.1, and whoever switches it off keeps it off on this device. Off, nothing changes and nothing is gathered for it.

- One row of 28 below sidebar, page and right panel, in the grey of the sidebar with a line above, small text in the grey of the sidebar's labels. Nothing in it is needed to work: each part has a place elsewhere, a click goes there, and its words stand in its tooltip.
- **At the left, what is left**: for each provider that says it, today Claude Code and Codex, its mark and what is left in the window of the account with the least left that is nearest to its end, as Usage says it. Below 20 % amber, and at 0 "until 14:05". The tooltip has every account with when it begins anew, and how old the numbers are from 15 minutes on. A provider that says nothing is not there, never 0 or 100. A click opens Usage.
- **At the right**: "2 need you" with the blue dot, which opens the session when it is one and else the board; "3 working" with our mark, which opens the board; the connected devices online, which open Devices; a cup while AgentMind keeps this computer awake, which opens General; and "Restart to update" while a version is ready, which opens [the window for updates](settings.md#the-window-for-updates).
- Each part stands there only when it has something to say. The row itself is there whenever the bar is on, also without any session, so the page never jumps with a turn; when no part has something to say it holds one quiet line, "Nothing works or waits now". Only the very first start has none while the question about the import is to come or open (until 0.9.3 every start without a session had none). A narrow window drops them from the least important on: first the cup, then devices, working and the limits from the last, so the update and "need you" stay longest.
- **Since 0.9.3 (issue 149) each of three parts can be switched off** in Settings, Appearance, below "Show the status bar": the limits, "need you" and "working" together, and the devices online. The cup and "Restart to update" fit none of the three and stay. No switch stands on with nothing to see: switching the last of the three off switches the bar off, and switching the bar on while all three are off switches all three on. A file of 0.9.2 with all three off and the bar on has no row, as if it were switched off. A part that is on but has nothing, such as no provider that says its limits or no connected device, shows nothing, never a row of zeros.
- The toasts stand above it, with the gap below them that they have to the side, on every page and beside the session panel too.
- It asks nobody and reads no file: it shows what the window read anyway, and the limits that the engine keeps from its last reading. It draws from its own picture, so a number that changes draws nothing else.
