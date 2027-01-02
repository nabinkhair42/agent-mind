# Session page

[The rules](../design.md) hold here too. It has the shape that Codex and similar apps share, because people know it: one column in the middle, the person's words in blue bubbles on the right, the agent's words without a box.

## Conversation

- **Copy** stands below the last answer of a turn, and shows with the pointer or the keyboard. It copies the Markdown with hidden secrets still hidden. The time and length of the turn stand beside it, in space that is there anyway.
- **What the agent did between two messages is one quiet line**, closed at first: "Worked for 4 min · 3 files · 1 commit". It opens to thoughts, steps, files and commits in their order. Files read and searches in a row are one step. A person's message never folds into it.
- A failed step says "Failed" in red, with its last lines.
- **Run** stands at a block of shell code. It runs the block in the terminal of the session, and the result goes to the agent as a follow-up of the person. The block says "Sent to Claude", or "Waits in the queue" when the agent cannot take it now. "Send output" does that by hand ([decision 0023](../adr/0023-terminal.md#run-and-what-the-agent-hears-of-it)).
- A step opens to the whole command and what came back, the last 200 lines at most. In the turn that runs, one that the agent has not written down yet says so, and its text comes in its place without a click, looked for at most once a second. A changed file opens the right panel instead. **What was in a file that the agent read never opens**, unless it was a picture.
- No step shows the raw name of a tool that we know. Tools of other programs keep their name.
- What an agent does with other sessions reads as that: "Asked **Fix the cart**", "Gave work to", "Answered", "Looked at", "Looked for". A small sign with two arrows opens the exchange in the tab Talks. The name is a link when only one session has it. An id is never shown.
- **A message from another agent session is no bubble**, because no person wrote it: one quiet line, "Message from **Fix the cart**: …", which opens. **It is that line from the first moment,** before its agent has read it, and it never stands on the tray: the tray belongs to the person (issue 118). It does not move and does not change its look when the record has it, and no turn counts from it: it left no box here, and what the agent does says itself when it begins. **The person never loses the way out:** while such a message really waits, because nobody took it within ten seconds, its line says why in the words that the tray uses, with all of it under the pointer, and has Remove. One that failed says so in red, with "Send again" beside it, and the session that sent it hears it as well. There is no "Send now" there: such words go into the turn that runs by themselves. While it is on its way, the line says under the pointer that the agent reads it after this step.
- What a person sent from another device stands there like their own words. Only messages that AgentMind before 0.9.0 sent have "From" with the name.
- A line goes through the conversation where another provider or another model goes on: "Opus 5.5 goes on from here". When something other than AgentMind changed the model, it says "(changed outside AgentMind)".
- Another mode from the control room is one quiet line: "Mode: Auto, by Fix the cart".
- **Tasks that the session suggests** stand in one card below that answer: "2 suggested tasks". The title opens the brief as plain text, and how it would start. Once started, the row says what that session does, with the mark of its agent, and a click opens it. One that nobody can start any more says why, and one that was dismissed is gone ([decision 0042](../adr/0042-suggested-tasks.md)).
- **What a program wrote by itself is no bubble,** such as the news of Claude's app that other sessions ended. Nothing stands in its place.
- The marks at the left edge stand for the person's messages, as in Codex. The arrows choose one and Enter goes there. Alt+Page Up and Alt+Page Down go to the question before and after.

## Session panel

What matters about the session in one place, in this order: Session, Usage, Changes, Runs in the background, Tasks, Wishes and Talks, and below them What happened here. The button with the sign of a list, left of the one for the right panel, shows and hides it. Where there is room, it is there by itself as the column, from the first picture of the page on, also on the page of a task that went out. Room: no right panel open, and a page of 920 px at least, so that the conversation keeps 600 beside it (on a 13 inch Mac with the sidebar it keeps 863). Hidden with the button, it stays hidden in every session and after a restart, until it is shown again. Without room the button opens it as the card, for that moment.

- **While the right panel is closed it is a column** at the right edge, with one line at its left. Opening the right panel puts it away, and closing that brings it back. **Beside an open right panel, and in a narrow window, it is a card** that floats at the top right of the conversation, never over the prompt box. A press anywhere outside closes the card, as a menu closes, and still does what it does there; a press in a menu that the card opened, such as Switch, belongs to the card. Escape or the button closes it too, and going to another page or opening the right panel leaves no card behind. The column stays, because it covers nothing. It is not there on New task, nor while the conversation is out of sight.
- **A section or a row without content is not there.** Only the account says why nobody knows it: one login for the device, not asked yet, removed, or on another device that does not say it, such as one with an older AgentMind ([decision 0029](../adr/0029-several-accounts.md)). More than three rows of a kind end with "Show more", and then with "Show less".
- **Session:** the agent with its model, the account, the device, the project with its folder, and the branch. **A model or an account of the same agent that the person chose stands there from the click on**, as on the button of the prompt box, and taking it back restores the one before at once. While a turn runs that does not have it yet, the row says so quietly: "Opus 5 · from the next step on" where that turn takes it, else "from your next message on", and "Ana Lee · when Claude is done", because a running program keeps its login (issue 128). Another agent stands there only from Enter on, as that of the agent that goes on with the session. "Switch" lists every other account and chooses it for the next message, as the menu of the prompt box does. It sends nothing, and is there only when another account can go on.
- **Usage:** how full the context window is, and what is left of the subscription, in the words of the page Usage.
- **Changes:** the size that the tab Changes has, so it follows the choice there, and the commits that did not go to GitHub yet.
- **Runs in the background:** agents and commands with their time. A command has the button that ends it, where it can be ended alone. An agent has none, because AgentMind cannot end one alone.
- **Tasks**, of a session that gave others work: one row for each other session, what needs the person first, then what works, then what is done, each with its state in the words of Talks (Waits, Works, Needs you, Done, Failed), the other session, its last words and how long ago, and quietly "×3" when it got work three times. The row is that of its first task in this order, so the latest unless an older one still goes on. A click opens that session, where the earlier ones are too. The pointer's text is its whole name, and its sentence of why. Commits, files, time and the buttons for a question of the other session are not there yet.
- **Wishes and Talks:** how many.
- **What happened here** opens the activity of the session in Diagnostics.
- It asks only what the tabs Changes, Commits and Background ask too, in the background, and only while it is seen.

## While the agent works

- One line says what goes on: our mark, a word and how long the turn has run. **Claude Code's own word is shown letter for letter**, and every other agent has "Working". AgentMind invents none.
- Below it stand the steps since the last message, the last eight at first, and then the words that the agent writes at this moment. The finished message takes their place without a jump, also when the agent writes it down seconds after its turn.
- The agent's list of things to do stands above that line.
- The page follows the end only for a reader who is there. For anybody else the line at the top of the screen stays.
- The time does not count while the agent needs the person.
- **Without a stream nothing pretends to be one.** When a teammate's computer cannot tell the steps, one sentence says why.
- A command in the background of a resting session is a quiet line at the end.
- A message is in one place at a time: on the tray while it waits behind a running turn, else at the end of the conversation. **From Enter on it stands there as it will once the agent's own record shows it:** in full colour, with its time and Copy, so nothing changes when the record comes. "Working" begins below it at once and counts from Enter. A slow start does not send it back to the tray. Only after two minutes in which no agent took it does it wait there, where the person can change or remove it.
- **Messages stand in the order in which they went out**, which "Send now" can make another one than that of the queue, and none moves after it stands.
- **Its way is no news.** A message has two looks: on the tray, where it says what it waits for, and in the conversation, in full colour with its time and Copy and nothing else, also after "Send now" however long the present step takes (issue 101). Only where the start of the agent itself hangs, after 30 seconds "This takes longer than usual" stands below it. A failed one goes to the tray with the reason, and its text is never lost.

## Edit and branch

- **Edit** is a pencil below the person's own message. A box takes the place of the bubble and says: "The chat goes on from here in a new session. This one keeps its later messages." What was typed stays until Cancel. It is dimmed for a message with a hidden secret and for one that the graph has only in part.
- **Branch in new chat** is the button beside Copy below an answer, only for an agent whose sessions can be forked. It is dimmed for a session without a folder, and its text says why. For a session of another device Edit and this button are there as well, except with Copilot in VS Code: a message has the same id on both devices, and the copy begins there. With Codex the button comes a moment later, when that device has said where the turns end.
- **Below an answer stand Copy, "Ask in side chat" and Branch, in that order.** "Ask in side chat" puts the answer above the box of the [Side chat](right-panel.md#side-chat), for every agent and also for a session on another device. Where the session cannot answer on the side it is dimmed, and its text says so in the words of the Side chat.
- Fork and branch open New task and send nothing before the person does.

## Links, files and tables

- Resting on a link for 0.4 seconds opens a card. A pull request or an issue on GitHub shows its title, author, size and state. **Any other link shows its whole true address**, because an agent chose the words of the link. The pointer can go onto the card, which then stays, and a click on it goes where the link goes. Scrolling puts it away.
- **A skill has the same card** (issue 147): resting on its chip in a message, or on its name in the step "Used the skill tidy", shows its name, what it does (`description` of the front matter of its `SKILL.md`, at most three lines) and the folder it comes from. It is read in the background, through the secret filter. A click on the card or on the name opens the `SKILL.md` in the right panel, and in a step the rest of the line folds as before. A skill without a file has no card and no click.
- **Nothing looks like a link that does nothing.** A link to a session opens it, and resting on it shows its card. In an answer of Claude's app it has [an id of that app](../providers/claude-code.md#links-to-sessions). One to a session that is not known here, or to a part of another program such as its terminal, is plain text. Only footnotes of the same text stay.
- A file in the text is a chip that opens the right panel at its line. One that can hold keys does not open, and the tab says why. Branches, commits and other code stay code.
- Cells of a table wrap, so nothing of it is out of sight. Only one with more than four columns scrolls sideways inside itself when it has no room.

## Pictures

- **A picture from the network is never loaded.** It is a chip with its name.
- Pictures of a person stand above the bubble, and those of a tool in the opened step. Each has its place while it is read.
- The large view goes through all pictures of the conversation. It is dark in both looks, shows no picture larger than it is, and gives only numbers that are certain.
- One that cannot be read says "Not shown", and one on a teammate's computer "Picture on Ana's Mac" until that computer gave it.
