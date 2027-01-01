# Prompt box and New task

The box in which a person writes a follow-up or a task. [The rules](../design.md) hold here too. **The owner calls it the most important component of the app.**

## Box

- It floats over the end of the conversation. **Nothing stands in it but the text, the placeholder and what can be chosen now.** A box that takes nothing has no placeholder, `+`, mode or send button.
- **One line at a time stands on the tray above it**, a few words with the rest on hover and one button: "Needs the add-on" with "Add it", "Out of credit until 14:05" with another account. It is there only for what the person can do something about. The rest is on hover on the send button.
- Why something was not sent is red and takes the place of that line. One about the text in the box goes away when that changes. One about something that failed stays, and can be closed when it hides another line.
- **Enter always works and empties the box at once.** When the message could not be handed over, the text comes back.
- Drafts are kept for each session, also after a restart, with secrets removed.
- The box takes nothing only when an agent truly cannot get a message. Until that is known, the message waits on the tray.
- Where nobody knows the mode, "Read only" or "Full access" stands in its place.
- **While the agent works and the box is empty, the send button is Stop**, as in Codex. It says "Stopping" until the provider confirms it, on every page and device. When it works on after 15 seconds, a red line says what else can be done. Where AgentMind cannot stop it, the button is grey and says where: "Stop it in Claude Code on Studio".

## Model, mode and agent

- The model and the effort are one quiet button at the left, "Opus 5.5 · High". The mode stands right before the send button. A choice is for what is sent next, and shows on all of the person's devices ([decision 0031](../adr/0031-one-choice-on-all-devices.md)).
- The models have plain names, without "Claude". Older ones and all beyond six stand behind "More models", with a field to find one when they are many. Only the efforts that the agent lists for a model are there.
- A mode has the agent's own name and a short line that says what it allows. The one without checks is last, red, asks first, and is never kept for the next task.
- While the agent works, the menus end with when a choice holds: "Holds from your next message on", "Holds from the next step on" or "Holds at once". At rest nothing stands there. For a mode it says too when only the one without checks has to wait, and when it holds only for this turn.
- **While the running turn is in another mode than the chosen one, the button names both**, "Manual, then Bypass permissions", with the sign and the color of the one that counts now. One quiet line says why, also below a question: "Another session's message began this turn, so it stays in Manual", "This turn stays in Workspace", or the reason of the agent when a change failed. The menu then marks the mode of the turn, so that the chosen one can be chosen for the turn too, with its question before it.
- **A choice that cannot be used any more stays, and so does the text.** The line on the tray says "Opus 5.5 is not offered now", with "Keep its model". Until then Enter sends nothing.
- **Another agent or account** stands in the same menu, above the models: the agent of the session, then the other agents, one row each. **An agent with several accounts has them beside its row, as a model has its efforts** (issue 128): the arrow at the right, and beside it each account with a check at the one that is used and "Full until 14:05" where that is known. Its row says quietly which account it takes, and a click on the row takes that agent with the account that the session has, or for another agent the one that it used last. The accounts of every agent stand there, also of those that the session does not use now. One with one account has no arrow. Who comes back to one in the same menu finds the model, the effort and the mode that they chose for it. Choosing sends nothing and stays over a restart, but a waiting choice without checks does not. From then on all that speaks of the next message speaks of the chosen one, [the receiver](../../GLOSSARY.md): the button of the model says which model goes out, or "Claude Code · Default model" when the agent decides that, and the ring is empty when it starts fresh. The mode button shows the mode that goes out: [the one that the session has](../agents.md#modes), also without checks and in red, until the person chooses another. Send then says "Go on with Codex" or "Go on with Ana Lee". The line below the agents says [whose login](settings.md#providers-and-accounts) the next message uses. While the menu is open, the agents stay where they are: what stands below them keeps the height that it had at opening, at least four rows, and scrolls inside. The "+" keeps its place and is dim when the session takes nothing, so the buttons beside it do not move either. When this menu or the one of the modes closes, the keyboard is in the box.
  - While the old agent works, the text stays in the box, and the tray says "Codex can start when Claude is done", with "Stop". It also says who gets the follow-ups that wait.
  - **When it cannot start, the tray says why before Enter.** It is not installed, nobody is signed in, or the device is offline: then Enter sends nothing and the text stays. Any other reason, such as no answer in time, is a guess: the tray says it, and Enter goes through. "Sign in" opens Providers in Settings, and "Try again" asks again. That also happens by itself when the menu opens and when the window gets the keyboard back, because the person can have signed in in a terminal.
  - From Enter on the page is that of the next agent, in the box and in the session panel, and its own session takes that over. Every list says "Working" from Enter until that turn ends, also while the program starts or has only just opened the session. "Working" counts from Enter, however long the start takes. What was said before can no longer be edited or branched from, because it is of another session. While it starts, the menus say that it does. When it does not start, it is still the chosen one, with the same mode.
  - The message shows at once below "Codex goes on from here". When the agent does not start, the message goes to the tray with the reason. However long it takes, the page, the message and what is in the box stay as they are until its session is there. Another account of the same agent has no such line.
  - Only agents that are installed on the device of the session are there.
- The ring shows how full the context window is: amber from 70 %, red from 90 %. **Without a known size there is an icon and no ring**, because an empty ring would say that there is room. Only an agent that starts fresh has an empty one, until the first usage of its session is known.

## Continue here

One small button with the same words wherever only the program that has the session open can do something: on the tray, at a message that was refused for that, below the modes and the models, and in the menu of the session. While it waits, the line says "Close it in Claude to go on here", with "Send it there" when a message waits, and else with Cancel ([decision 0034](../adr/0034-continue-here.md)). The menus have all modes then, and the chosen one goes with the next message.

## Queue

- Follow-ups that wait or failed stand on a tray behind the box, each in one line with Edit and Remove.
- **The tray is the person's.** Nothing that an agent session or AgentMind itself wrote stands on it, counts in the queue here, sends the person's own words to the tray or stops them, and the key for Send now from an empty box never takes one. It stands in the conversation instead ([session](session.md)). In the other direction a stop by the person keeps the words of agents back, as before (issue 118).
- A failed one says why, and has "Send again", or the button that helps. **"Not delivered" stands there only when that is certain**, else that it may have arrived.
- **One that failed because Claude Code does not trust its folder has "Trust folder"** in place of "Send again", and so has New task. It asks first, with the path and that Claude Code can then run the project's hooks, servers and commands: "Trust and send" or "Trust and start", and Cancel. The yes counts as one in Claude Code, but stays in AgentMind's data. For a folder on another device the words say to trust it there, because only a click at that device says the yes. No agent can.
- One that another program kept out says "Open in Claude's app on this Mac", with "Send it there" and "Continue here". The first is there only where that program takes words. All that fail for this reason fail alike, and none waits behind another. A message is for one account only when the person chose the account with it ([decision 0033](../adr/0033-the-same-session-under-another-account.md)), and then its name stands there.
- **The first one that waits says what keeps it**, when nothing else on the tray does: "Waits until Claude and its 2 agents are done", or "You stopped Codex" with "Continue".
- The pictures of a message stand small in its row, also in a failed one and in one for another device. A click opens them large, with the arrows of the viewer for all of that message. From the fifth on, the last tile says how many more there are.
- Edit is dimmed when it came from another device, when it holds a hidden secret, and once it may have left for another device.
- Rows that surely wait here can change places, by dragging or with Alt and the arrows.
- **While the agent works, Enter puts the message into the queue, and Cmd+Enter, or Ctrl+Enter, sends it into the running turn**, where the agent can take it. Settings > General can turn the two around. Settings > Keyboard shortcuts can choose another key, which then does all that these do: in a running turn, as Enter where nothing can go into one and while a follow-up is edited, and the answer in the field of a question. Cmd+Enter, when it is no longer that key, sends as Enter. From an empty box the key sends the first one that waits, and each row has "Send now". It is the same for a session on another device. A command, and a text with another mode than that of the running turn, always wait. So does one with another model, except where [the running turn takes it](../agents.md#models-and-efforts) ([decision 0007](../adr/0007-send-now.md)). Such a row has no "Send now" and says "Starts with Read only" in place of whose work it waits for. **No button stands there that would be refused.** What another session of the person writes goes there by itself, or stands first.
- A message that an agent took and never answered comes back here in red.

## Questions

- A card at the top of the tray says who wants what and where, with the whole command, and Deny, "Allow for this session" and Allow. Above the middle one stands what it allows, in the agent's own rule.
- A question in words shows each choice as a card, and own words last. A click answers a single question at once. Several are sent together with "Send answers". What was chosen stays when the person leaves the session.
- A plan stands with its ways to go on, and own words there mean "Keep planning".
- **Blocked:** when the agent's own check stopped something, a card says "Auto mode blocked this", with the whole command, the reason, "Leave it" and "Allow once". "Allow once" is a message of the person and stands in the conversation. Where not all was shown, there is only "Leave it".
- "Answer it in …" is there only when the buttons are not.

## Lists, chips and pictures

- `@` opens files and folders, `#` other sessions, `/` the commands and skills that work from here, the person's own first and those of the account that the session or the task has. `+` opens the same lists. **They have only rows**: no heading, and beside a name only what tells two apart. Two of our own stand there too and never go to the agent: `/wish` puts the words on the [wish list](right-panel.md#wishes) of this session, and `/btw` asks in the [Side chat](right-panel.md#side-chat).
- **A sign counts only when it was typed just now where a word begins.** `and/or`, `#123`, a color, `C#` and a pasted text open nothing. The list closes when nothing fits, and then Enter sends as always. Escape closes it.
- What was chosen is a chip that counts as one letter. The agent gets plain text.
- **Every agent that takes messages offers skills**, also in New task and in a finished session: those that it lists itself, then those that [AgentMind finds in the folders](../providers/README.md#skills) of it and of the others. A row says from which folder only beside one with a name alike. A chip stays when the provider changes, and goes out the way of the new agent ([decision 0054](../adr/0054-a-skill-goes-with-a-note.md)). The person never sees the note that goes with it.
- **A click on a skill opens its `SKILL.md`** in the [right panel](right-panel.md#commits-agents-and-files), from the chip in the box and from the name in a sent message. Only one that our list found a file for has the pointer. In New task the panel opens beside the page, or in its place where there is no room.
- Where nothing can be chosen, the `+` says "No commands or skills here".
- Markdown and code have their look while they are written, and the signs stay visible. Pasted code gets fences when it is surely code, and one undo takes them away.
- **A picture or a file can be dropped on the page, on New task, on the field of a wish and on the Side chat.** The window library hands over only what is a file on the disk: from the file manager, and the thumbnail of a new screenshot as far as macOS gives a file for it. A picture that is dragged out of a browser is none, so nothing takes it. It can be copied there and pasted.
- At most ten pictures of 20 MB. A file for another device can have 50 MB, and a folder cannot go there. When something is not added, a few words say why. No path of a copy is ever shown.

## Earlier messages

- **Up before the first letter brings back what the person wrote before**, the latest first, and Down goes forward to what they were writing. Everywhere else, and while a list is open or an input method composes a word, the arrows do what they always do. Down also works from the end of an earlier message, as in Codex.
- Only their own words count, in this session and those that it goes on with, also from another device or the provider's program. Not those of an agent or AgentMind, such as "Continue" and "Allow once", nor a wish that ran by itself. Another device does not say which wishes did, so those of a session there come back too.
- On New task they are the first messages of the latest 100 sessions of the chosen project.
- **Nothing written is lost.** The draft waits while an earlier message stands in the box. Who changes that one or sends it finds the draft with Up, also after a restart.
- Enter sends with what is chosen now, not with the model or the mode of then.
- Files, sessions and pictures come back where they are still there. A message with a hidden secret is left out, as Edit is dimmed for it, and so is one of more than 8000 letters, of which the graph has only the beginning.

## New task

- A page and not a dialog: "What needs doing?", the same box, and the project above it, with the device where there are several.
- The menu of the agent has the accounts beside each agent, as in a session, and no menu of its own: the row of an agent with several says which one it takes, and the one chosen last for that device is taken again.
- The first choice leaves it to the agent. It says "Default" for the model and names who decides for the mode, because some agents have a mode called Default. The last choice is kept for each agent. The [mode](../agents.md#modes) stays for this task across accounts and agents, without checks only on the same device. Where the next agent has none like it, it gets one with fewer rights, and a quiet line below the box and the tooltip of the button say so: "Copilot has no mode like Accept edits, so it gets Interactive". In a session the tooltip and the menu say it. When a menu closes, the keyboard is in the box, as in a session.
- **A project that nobody chose is never guessed.** "Open folder…" takes any folder of this computer, and "No project" makes a new one ([decision 0032](../adr/0032-tasks-without-a-project.md)).
- **An agent that the chosen device cannot start** stays chosen when the device changes, dimmed in the menu with the reason, such as "Kiro is not installed on Studio". The line below the box says it before Enter, nothing is sent, and the text with its files stays. The others that cannot start there are not in the menu.
- "Start as a new task" on a wish opens it here with its words, and new words go into it. It leaves its list once the new session runs.
- A quiet line says "2 sessions work in this project now", except for a new worktree. It forbids nothing.
- With git, "This folder" is chosen at every start, and "New worktree" asks for the branch to begin at.
- **While the agent starts, the page is already the conversation:** the message as on the page of a session, "Working" below it, and an empty box that takes nothing, each where the page of the new session will have it. Then that page opens, and nothing moves. No words say that it starts. After 30 seconds the page is New task again with the text and "This takes longer than usual", and when the start fails, with the reason. Leaving the page keeps the text.
- Its right panel has what needs no session: uncommitted changes, files and a terminal. A shell goes on in the session when the task starts in the same folder.
