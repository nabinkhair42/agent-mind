# Prompt box and New task

The box in which a person writes a follow-up or a task. [The rules](../design.md) hold here too. **The owner calls it the most important component of the app.**

## Box

- It floats over the end of the conversation. **Nothing stands in it but the text, the placeholder and what can be chosen**: no notice, no sentence, no Copy button.
- What the person should know before they write is one line on the tray above it, a few words with the rest on hover and the button that helps: "Needs the add-on" with "Add it", "Out of credit until 14:05" with another account. It is there only for what the person can do something about.
- Why something was not sent is one red line on the tray. One about what stands in the box goes away when that text changes. One about something that failed stays.
- **Enter always works and empties the box at once.** When the message could not be handed over, the text comes back.
- Drafts are kept for each session, also after a restart, with secrets removed.
- The box is closed only when an agent truly cannot take a message. While nobody knows yet, it stays open and the message waits on the tray.
- For a session whose mode nobody knows, "Read only" or "Full access" stands in place of the mode.
- **While the agent works and the box is empty, the send button is Stop**, as in Codex. It says "Stopping" until the provider confirms it, on every page and device. When it works on after 15 seconds, a red line says what else can be done. Where AgentMind cannot stop it, the button is grey and says where: "Stop it in Claude Code on Studio".

## Model, mode and agent

- The model and the effort are one quiet button at the left, "Opus 5.5 · High". The mode stands right before the send button. A choice is for what is sent next, and shows on all of the person's devices ([decision 0031](../adr/0031-one-choice-on-all-devices.md)).
- The models have plain names, without "Claude". Older ones and all beyond six stand behind "More models", with a field to find one when they are many. Only the efforts that the agent lists for a model are there.
- A mode has the agent's own name and a short line that says what it allows. The one without checks stands last, in red, asks first, and is never kept for the next task.
- The menus end with when the choice holds: "Holds from your next message on", "Holds from the next step on" or "Holds at once".
- **A choice that cannot be used any more stays, and so does the text.** The line on the tray says "Opus 5.5 is not offered now", with "Keep its model". Until then Enter sends nothing.
- **Another agent or account** stands in the same menu, above the models: the agent of the session, its other accounts, then the other agents. Choosing sends nothing and stays over a restart, but never a mode without checks. Send then says "Go on with Codex" or "Go on with Ana Lee". Below the agent stands [whose login](settings.md#providers-and-accounts) the next message uses.
  - While the old agent works, the text stays in the box, and the tray says "Codex can start when Claude is done", with "Stop". It also says who gets the follow-ups that wait.
  - The message shows at once below "Codex goes on from here". When the agent does not start, the message goes to the tray with the reason.
  - Only installed agents are there. For a session on the person's own other device they are those of that device.
- The ring shows how full the context window is: amber from 70 %, red from 90 %. **Without a known size there is an icon and no ring**, because an empty ring would say that there is room.

## Continue here

One small button with the same words wherever something is only possible in the program that has the session open: on the tray, at a message that was refused for that reason, below the modes and the models, and in the menu of the session. While it waits, the line says "Close it in Claude to go on here", with Cancel ([decision 0034](../adr/0034-continue-here.md)). The menus have all modes then, and the chosen one goes with the next message.

## Queue

- Follow-ups that wait or failed stand on a tray behind the box, each in one line with Edit and Remove. The tray scrolls and never pushes the conversation away.
- A failed one says why, and has "Send again". **"Not delivered" stands there only when that is certain**, else that it may have arrived.
- The first one that waits says what keeps it, when that is more than a working agent: "Waits for your answer", "You stopped Codex".
- Edit is dimmed when a teammate wrote it, when it holds a hidden secret, and once it may have left for another device.
- Rows that surely wait here can change places, by dragging or with Alt and the arrows.
- Where the agent can take it, **Enter sends into the running turn and Cmd or Ctrl+Shift+Enter waits**. From an empty box those keys send the first one that waits. A command, and a text with another mode, always wait. So does one with another model, except where [the running turn takes it](../agents.md#models-and-efforts) ([decision 0007](../adr/0007-send-now.md)). What another session of the person writes goes there by itself, or stands first.
- A message that an agent took and never answered comes back here in red.

## Questions

- A card at the top of the tray says who wants what and where, with the whole command, and Deny, "Allow for this session" and Allow. Above the middle one stands what it allows, in the agent's own rule.
- A question in words shows each choice as a card, and own words last. A click answers a single question at once. After the last of several, "Send answers" sends all, so that there is time to look again. What was chosen stays when the person leaves the session.
- A plan stands with its ways to go on, and own words there mean "Keep planning".
- **Blocked:** when the agent's own check stopped something, a card says "Auto mode blocked this", with the whole command, the reason, "Leave it" and "Allow once". "Allow once" is a message of the person and stands in the conversation. Where all of it could not be shown, or the session is a teammate's, there is only "Leave it".
- "Answer it in …" is there only when the buttons are not.

## Lists, chips and pictures

- `@` opens files and folders, `#` other sessions, `/` the commands and skills that work from here. `+` opens the same lists. Two of our own stand there too and never go to the agent: `/wish` puts the words on the [wish list](right-panel.md#wishes) of this session, and `/btw` asks in the [Side chat](right-panel.md#side-chat).
- **A sign counts only when it was typed just now where a word begins.** `and/or`, `#123`, a color, `C#` and a pasted text open nothing. The list closes when nothing fits, and then Enter sends as always. Escape closes it.
- What was chosen is a chip that counts as one letter. The agent gets plain text.
- Markdown and code have their look while they are written, and the signs stay visible. Pasted code gets fences when it is surely code, and one undo takes them away.
- At most ten pictures of 20 MB. A file for another device can have 50 MB, and a folder cannot go there. When something is not added, a few words say why. No path of a copy is ever shown.

## Earlier messages

- **Up before the first letter brings back what the person wrote before**, the latest first, and Down goes forward to what they were writing. Everywhere else, and while a list is open or an input method composes a word, the arrows do what they always do. Down also works from the end of an earlier message, as in Codex.
- Only their own words count, in this session and those that it goes on with, also from another device or the provider's program. Not those of an agent, a teammate or AgentMind, such as "Continue" and "Allow once", nor a wish that ran by itself. Another device does not say which wishes did, so those of a session there come back too.
- On New task they are the first messages of the latest 100 sessions of the chosen project.
- **Nothing written is lost.** The draft waits while an earlier message stands in the box. Who changes that one or sends it finds the draft with Up, also after a restart.
- Enter sends with what is chosen now, not with the model or the mode of then.
- Files, sessions and pictures come back where they are still there. A message with a hidden secret is left out, as Edit is dimmed for it, and so is one of more than 8000 letters, of which the graph has only the beginning.

## New task

- A page and not a dialog: "What needs doing?", the same box, and the device and the project above it.
- "Default" is the first choice for the model and the mode, and leaves it to the agent. The last choice is kept for each agent.
- **A project that nobody chose is never guessed.** "Open folder…" takes any folder of this computer, and "No project" makes a new one ([decision 0032](../adr/0032-tasks-without-a-project.md)).
- "Start as a new task" on a wish opens it here with its words, and new words go into it. It leaves its list once the new session runs. A new wish is written in a session, not here.
- When sessions work in the chosen project, a quiet line says "2 sessions work in this project now". It forbids nothing.
- With git, "This folder" is chosen at every start, and "New worktree" asks for the branch to begin at.
- While the agent starts, nothing can be sent twice. When it fails, the text stays with the reason. Leaving the page keeps the text.
- It has the right panel, with what needs no session: uncommitted changes, files and a terminal. A shell goes on in the session when the task starts in the same folder.
- "Continue in another agent" fills this page and starts nothing. It is an ordinary task, so everything can be changed.
