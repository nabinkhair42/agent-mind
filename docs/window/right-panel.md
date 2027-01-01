# Right panel

[The rules](../design.md) hold here too. It is closed when a session is first opened, and then remembers the person's choice, its width and its open tabs. At first only Changes is open. Closing a tab ends nothing, also not what runs in a terminal. No shell starts by itself. While the device of a session is offline, what a tab had read stays, with a line that says so. A number that is only the most that is listed has a plus, "500+". In a narrow panel the tabs show only their icons.

## Changes

- All files stand below each other in one scroll. From 680 px on, a list of the changed files stands beside them. It never shows other files of the project.
- The menu has three rows. **All changes** is everything since the branch left the default one, committed or not, and on the default branch what its remote does not have yet. **Uncommitted changes** is what came after the last commit. **Compare against** opens the branches, those here and those of the remote as git knows them, the default one first and then the latest. Nothing is fetched. The choice stays while the session has its tab.
- So two sessions in one folder show the same changes. The tab Commits says what each one committed.
- **When the folder is gone or has no git, there is nothing to compare.** Then the changes of the session itself stand there, from its commits in the main checkout or else from the conversation, and one line says why. The panel never claims that a session changed nothing.
- The size on a card and the line "Worked for 4 min · 3 files" speak of the session alone.
- Long and generated files are closed at first and say so.
- Keys: J and K for files, N and P for changes, T to find a file, X to close one, Shift X to close all, W to wrap, S for side by side.

## Commits, agents and files

- **Each commit says how far it went**, as git knows it without the network: "On GitHub" or "Only on this device", and without a remote on GitHub "Pushed" or "Not pushed". One that git does not find any more says nothing.
- An open commit, agent or file has the same row on top: back, its title, and what is short and matters.
- **Files** is the session's folder as a tree. A person can change what is in it, never an agent ([decision 0053](../adr/0053-files-can-be-changed.md)). What git ignores is dimmed, never `.git`: an ignored folder is read once it is open, and the filter finds such a file only by its whole name. In a file whose name says that it can hold keys, such as `.env`, every value is covered. "Show the values" uncovers them on this device only, until the file is out of sight ([decision 0044](../adr/0044-covered-values-can-be-seen.md)). Markdown shows as in the conversation, but at a named line the source comes first. On another device nothing outside of the folder of the session opens.
- **A right click, the menu key and Ctrl+Enter open the menu of a row.** A file has Open, Add to message, Open in your usual app, Reveal in the file manager, Copy path, Copy relative path, Rename, and in red Move to Trash. A folder and the ground below the tree, which is the session's folder, have New file, New folder, Expand all below and Collapse all instead of Open; that folder itself has no Rename and no Move to Trash. What a program of this device cannot reach, because the session is on another one, is dimmed and says so. The same rows, as far as they fit, stand on a file in Changes and on a path in a text; one that a text only names has no Rename and no Move to Trash, and until it is known where it is, only its name can be copied.
- **A new name is written in the row of the tree itself:** Enter keeps it, Escape leaves it, and a name that is taken or not possible says so below the field at once. In Rename the name is marked without its ending. F2 renames, and Delete or Cmd+Backspace moves to the trash, both on the row that the keyboard is on. A file goes to the trash at once, with a note that says where it went; a folder is asked for first, with how many files go along. Nothing is deleted for good. After every change the tree is right at once, the open page follows a rename, and one of a file that is gone says so. A folder that was just made stays in the tree until something is in it, because git names no folder that holds no file.
- **An open text file can be changed** with "Edit" beside its title, E or a double click, in the kit's editor with the same font, colors, line numbers and place. Markdown shows its source then. Cmd+S or Ctrl+S saves, Escape leaves, and Undo, Tab and the search in the file are the kit's. A blue dot after the title says that something is not saved. Nothing saves by itself, and nothing typed is lost until the window ends: another file, tab or session keeps it, and Escape, closing and quitting ask with Save, Don't Save and Cancel. When the agent changed the file meanwhile, a file without own changes shows its new text, and else a line says "The agent changed this file" with "Show its version", which Undo takes back, and "Save mine". A file with keys, and one in which the filter covered something, is changed only after "Show the values", and never on another device. A large, binary or cut file says in one line why it cannot be changed.
- **A video or a sound file plays there** with the player of the system ([decision 0043](../adr/0043-the-players-of-the-systems.md)), and never by itself. Space plays and pauses, and the left and right arrows go five seconds. It ends when another file, the list in place of the file, another tab or another session is shown. Where it cannot play, one line says why, with "Open in your usual app". One on another device plays only there, and one line says so.
- **Agents** lists those that work on top, with what they do now. Finished ones are one row that opens. One without a recorded end is "unfinished", never "unknown". An agent's instructions stand in a grey box, "From the session", because no person wrote them. It takes no follow-ups.

## Terminal

The person's own shell and nothing else ([decision 0023](../adr/0023-terminal.md)). The 16 colors have a set for each look, all readable. Bold is brighter, not thicker. After the last `exit` the panel goes back to Changes. A shell that cannot start says so with "Try again". Run types into the terminal in front when its prompt is empty, and else opens one more. For a session on another device a line says "On" with its name ([decision 0035](../adr/0035-a-terminal-on-my-other-device.md)).

## Talks

The exchanges of a session with other sessions, on the page of both ([decision 0036](../adr/0036-two-sessions-talk.md)). Only a session that has any has the tab. What goes on comes first. An open one shows all messages, those of this session at the right. **None is blue, because no person wrote them.** Finished work ends with the last answer, the commits and the files. A person writes nothing there. They can remove a message that waits, or end the exchange, and both ask first.

## Side chat

A person asks something about the session, also while it works, and a copy of it answers. The session does not hear of it. One question runs at a time, and Stop ends it. "Add to message" puts the answer as a quote into the prompt box and sends nothing. The empty tab says once that each question costs credit. **Its box takes what the [prompt box](prompt-box.md#lists-chips-and-pictures) takes**, but no commands, because a copy has no tools. So a picture goes to it as a picture, and a text file as its words. Any other file is refused with the reason. Pictures stand small above the question. `/btw` takes them along too. For an agent that cannot answer on the side, one line says so and what works.

## Wishes

What the session does next, by itself, once it is done ([decision 0041](../adr/0041-wishes-of-a-session.md)). It is on the page of every session, also on another device, and not on New task.

- The top line says in one sentence what happens next, or what the list waits for. Beside it are a pause, which is remembered, and the plus. Where nothing can be sent, the line has the reason of the prompt box.
- "Next" stands on the row that goes next. A click edits a row in its place, and Escape leaves it as it was. While the next one is edited, the list waits. Rows move by dragging, or with Alt and the arrows. A right click has "Start as a new task" and in red Delete, which has Undo.
- The field for a new wish stands below the last one, and at the bottom of the tab when the list is long: the wishes scroll above it. After Add or Enter it stays open and empty for the next one, and Escape closes it.
- **The field takes what the [prompt box](prompt-box.md#lists-chips-and-pictures) takes**, with its limits: the `+`, paste, drop, `@` for files and `#` for sessions. `/` lists the agent's commands, but not `/wish` and `/btw`, which only the prompt box takes. Editing shows the pictures of a wish, which can be taken out, and its files and sessions as chips. A wish can be only a picture. Add and Save wait while something is still being copied, and what is copied after the person left goes into the draft of that wish, never into the prompt box. The draft of a new wish keeps its pictures and files, and so do its copies when old ones are cleaned up.
- "Start now" is there only while the session rests.
- **A row of an agent has "Allow".** Before that click it is passed over and never starts.
- Below "From the project" stand wishes from version 0.8.7. They never start. "Add to this session" takes one in.

## Background and Context

- **Background** has what the agent runs beside its work: "Running" with a button that ends a command, and "Finished" with what each printed. One that cannot be ended alone has no button, and says why. For an agent that does not tell, one sentence stands in place of the list. It is there for sessions of other devices too.
- **Context** shows how full the window is, a map of its parts, and what each answer added. It is the one place with a color for each kind, because nine greys cannot be told apart. The colors are tested for people who do not see every color, a name stands with each, and red is not among them, because it means an error. One sentence says that the total is the agent's and the parts are worked out.
