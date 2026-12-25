# How AgentMind looks

Calm and almost without color, with Codex as the reference: soft greys, small text, few lines and much space. Blue is the only accent.

This page says how the window should be. What is not built yet stands under "Decided, not built yet", with its issue in `.scratch/first-release/issues/`.

All values live in `crates/desktop/src/theme.rs`. Change them there and nowhere else.

## Rules

- Offer three looks on macOS, Windows and Linux: System, Light and Dark. System is the default and follows the computer while the app is open. Design and check every screen in both light and dark.
- Use blue for the main action, focus, links and the marker of the current selection. Hovered and selected rows are grey.
- Use red only for errors, for a button that removes something for good, and for diffs. Use green only for what worked, a computer that is online, and diffs. The card of a pull request or an issue also has GitHub's colors for its state: green for open, purple for merged and for a closed issue, red for a closed pull request, grey for a draft. Never let color be the only sign of something: a mark has its word beside it or in a tooltip.
- Separate things with space first, then with a slightly different grey. Lines are hardly visible, and only between the sidebar, the page and the side panel, below the header of a session, where its text scrolls away, above and below the sessions in the sidebar while some are scrolled away there, and between the rows of a table. The composer, code blocks and selected rows have no border.
- Keep text small and light, as in the table below. Position and grey show what matters most, not weight.
- Text needs a contrast of at least 4.5 to 1, in light and in dark, also on hovered and selected rows and in placeholders.
- Nothing jumps: a secret's bar, a count or a loading state never changes the height of its row.

## Text

| Where | Size | Weight |
|---|---|---|
| Conversation | 14, with a line height of about 22 | regular |
| Sidebar, board, side panel, Settings | 13 | regular |
| Quiet details | 12 | regular |
| Code | 12 to 12.5 | regular |
| Page titles, card titles, column names | as their surroundings | medium |

## Greys of the dark look

Measured in the owner's Codex screenshots. The light look uses matching light greys, with the same roles.

| Role | Color |
|---|---|
| Page, side panel and changes | `#181818` |
| Sidebar | `#1f2225` |
| Hovered and selected rows | white at 5% and 8%, so they work on every grey |
| Composer | `#343434` |
| Cards, code and chips | `#242424`, and `#2e2e2e` for the surface of a card |
| Lines | `#282828` |
| The person's bubble | `#183e76` |
| Text | `#ededed` |
| Titles in the sidebar | `#d2d6d7` |
| Labels in the sidebar | `#909497` |
| Quiet text everywhere else | `#a3a6a8` |
| Blue for text, marks and focus | `#629fff` |
| Blue behind white text | `#2a64c8` |

## The window

A sidebar on the left, and one page beside it. The board is the first page. Choosing a session, on the board or in the sidebar, opens it as a page of its own, as in Codex.

- **Sidebar:** the same on every page, 256 px wide, with rows of 30 px. From the top: New task, Search, Board; then the pinned sessions, and each project as a folder with its open sessions indented below it; at the bottom the user control. A session shows only its title, and a mark at the right when it is working (a ring), needs the person or is unread (a blue dot), or has failed (a red dot). A finished session has a row only while it is pinned or on screen; the others are on the board. A project without open sessions is a closed folder, and a click on it opens its board. Three or more of them stand at the end behind one quiet row, "14 more projects", which shows and hides them, by click or with Enter. A project with an open session, a pin or the page on screen stays above that row. When nothing is open at all, every project is listed. The row is closed at every start. Shortcuts show on hover. A title that is too long fades out at its end. The name of a project then has a tooltip, beside the row and never over the next one.
- **Card beside a session:** resting on a session in the sidebar opens a card beside its row, level with its top and 300 px wide, as in Codex. It has the whole title on up to three lines and the time of the last activity, then two lines of the last message or what the session needs. Below a line stand the project, the computer and the agent, each with its icon. What is not known has no line. It comes after 0.4 seconds, and from row to row without a new wait. It takes no clicks, and goes when the pointer leaves the row, on a press, on scrolling, and while a menu is open. At the bottom of the window it moves up and stays whole.
- **Pin and Archive:** two small buttons at the right of a session's row, in place of its mark, while the pointer is on the row or the arrow keys are. The right and left arrow keys go to them and back. Only the title gives way, by fading out earlier. A session that works or needs the person has no Archive button.
  - Pinned sessions stand in a group of their own above the projects, under a quiet heading with a pin, the newest pin last. They are not listed a second time below their project, and they stay when they finish. Without pins there is no group.
  - Archive takes a session out of the sidebar, the board and every count, and takes its pin away. It deletes nothing. Search still finds the session and says "Archived". It comes back by itself when something happens in it or when it needs the person. Archiving the session on screen leads to the board.
  - What the person just did shows at once, although rows otherwise keep their places under the pointer.
- **Unread:** a session of this computer that finished its work while it was not on screen or another app was in front, or that the person marked in the session menu. One small blue dot says so, in its row and beside the time on its card, with the word on hover and for screen readers. Opening the session takes it away, and so does new work in it. When it was already on the page, coming back to the window is enough. A session that works or needs the person has its own sign and cannot be marked. A teammate's sessions only get the dot by hand, or every one of their answers would call this person.
- **Session menu:** one menu for a session, below its title on the session page and on a right click on its row or its card. By keyboard it opens on the chosen row or card with Shift+F10, the menu key of a PC, or Control+Enter as on a Mac. It holds Pin (P), Rename (R) and Copy, then Mark as unread (U), Fork, Open in and Archive (A), each in a group of its own, as in Codex. The letters work while it is open. Its rows are as high as those of the sidebar. Mark as unread and Archive are dimmed and say why while the session works or needs the person. Fork and Open in are there only when the folder exists on this computer, and Fork only for an agent that can surely do it. It shows the folder marked in the file manager and does not open it, because a folder on a Mac can be a program. VS Code always gets a window of its own.
- **Rename:** a small dialog with one field. The name is kept on this computer only and stands everywhere in place of the agent's title. An empty name brings that title back.
- **Sidebar button:** at the top left, after the window's buttons where they are at the left, as on a Mac and on a Linux desktop that is set so, and first of all everywhere else. It shows and hides the sidebar, and it never moves: open, it lies over the top row of the sidebar; closed, the sidebar is gone completely and the title of the page follows the button on the same line. The choice is remembered. While the sidebar is closed, a small blue dot on the button says that a session which the page does not show needs the person.
- **Window buttons on Linux:** the desktop says at which side they are, and a change shows at once. At the left they stand in the corner of the window, each 34 px wide, above the sidebar or the page, and do not move when the sidebar opens or closes. Many desktops draw a title bar of their own; then the app draws none.
- **User control:** the row at the bottom of the sidebar, with the name of this computer. One click on it opens Settings on Computers; there is no menu. AgentMind has no accounts, so it names a computer, not a user.
- **Settings:** five pages in three groups, as in ChatGPT: Connections has Computers and Agents, App has General, and Data & privacy has Import and Archived sessions. The sidebar changes to their list, with the name of each group in quiet grey above its pages, with a way back at the top, and Escape goes back too. Without the sidebar, the same list stands at the top of the page. A page is one calm column: its name, one sentence that says what it is for, then panels as on the board. The tray names the group and says below what to know about it; the surface has a setting in each row: what it is, its present state, and one control. Computers is the most important: people connect, name and remove their computers there. A computer is one row: its icon, a laptop for this one and a monitor for every other, its name, when it last synced, a badge with Online, Offline or Connecting, and what is seldom done behind "…". One blue button connects another computer. While there is no team, that comes first, with a small drawing of two computers. First it offers to look for computers on this network, which is the only blue button there, and below that the invite. The name that others will see stands there before the click. A found computer is a row with its name in quotes, because nothing has proved it. The six digits to compare are the largest text in the app, and the comparison takes the place of the list. It shows no name and nothing else from the other side. Neither of its two buttons is blue or has the focus, and "They match" can only be pressed after two seconds, so nobody confirms by habit. How an attempt ended stays readable until the next one. Agents has one panel for each agent that is installed or was used here, and one quiet panel that names the others. A panel has its version, with a blue dot and a word only when it needs something, and then the next step with its command. The look is on General. Import shows what was imported: one line for each agent with its sessions on this computer and when something new last came in, one quiet line for the agents that have none, and one for the files that could not be read, by folder and with the reason in plain words. Import again looks at every file once more. Its icon turns until the import has ended, also when it began by itself or the page was closed in between. Beside it stands how many files were checked, then what was new, so no row moves. The page then says where AgentMind keeps its data and how much room it takes, and shows that folder in the file manager. Archived sessions has a page of its own, the latest first: title, project, when it was archived, and Unarchive; a click on the row opens the session. With more than ten there is a field to filter them. Nothing in Settings deletes data. Show only what AgentMind really knows, and no page for something that does not work yet.
- **Search:** Tallwatch's command palette, with its sizes. A grey tray holds two raised cards, the field (40 px) and the list (320 px), and below them the keys that work. Each result is one line of 32 px. One row is lit, for the pointer and the arrow keys together.
  - Each session stands once: its agent's icon, its title, and at the right its project and when. First come those whose title or project matches, then those in which only something was found. What was found stands below the session in quiet text without an icon, with the words that match in bold, and at the right who said it, or "Commit" or "File". Enter opens the session there.
  - A session shows at most three such lines, the best ones, and then one small line such as "12 more in this session", which opens it. With too many matches to count, that line says "More in this session".
  - Titles show at once and the rest follows. Until then "Searching…" stands between the keys, or in the empty list. The lit row stays lit when more arrives above it.
  - New task, Settings, "Look for computers" and the three looks are there too when their words are typed, below the sessions whose title matches. "Look for computers" opens the page with that button and does not start by itself, because it shows this computer to the network.
- **Board:** its four columns are as wide as the page allows. Where they do not all fit, it scrolls sideways, and at least 24 px of the next column always show, so that nobody misses it. For that the columns get a little narrower than their usual 232 px, never less than 210. The arrow keys bring the column of the chosen card into view.
- **Page header:** one line, 52 px high, with the name of the page and the number of open sessions. It holds no search, filter or main button: those live in the sidebar.
- **One project:** a click on a project's name in the sidebar shows the board for that project alone. A click on Board shows all again.
- **Title of a session:** a grey button with the corners of a lit row and a small arrow, which opens the session menu. It is as wide as the title, up to 280 px, so a short title leaves no empty space. Its menu is always 280 px wide. The arrow stands at its end. A longer title is cut, and only then the whole title shows on hover, but never over the open menu. In a narrow window the button gets smaller. Beside it stand the agent's icon and a badge with the state; where the title needs the room, only the icon and the mark, and a tooltip names both.
- **Session page:** the shape that Codex and similar apps share, because people already know it. The conversation is one column in the middle, at most about 700 px wide, with 64 px above a person's message and 20 px below it, so that an answer stands closer to its question than to the next one. The person's messages are blue bubbles on the right; the agent's text has no box. The language of a code block and its Copy button lie over its corner while the pointer is on the message or the keyboard is in use, and take no line of their own. They hide nothing of the code while they are not shown. Below each answer, the last thing the agent said before the person's next message, is a quiet Copy button, 8 px below the text. It shows while the pointer is on the answer or the keyboard is in use, and always below the last one. It stands in space that is there anyway, so no line moves. It copies the Markdown as it is shown, with a hidden secret as "[secret removed: …]". What the person wrote has no such button. What the agent did between two messages is one quiet line, closed at first.
  - It reads "Worked for 4 min · 3 files · 1 commit", or "Thought for 3 s" when there was only a thought. It has an arrow only when there is something to open.
  - It opens to thoughts, steps, files and commits in their order, in rows of 28 px, each with an icon, a word such as "Ran", and its time at the right. Files read and searches in a row are one step, "Looked at 6 files and searched twice", and so are changed files; both open to the single ones. A changed file opens in the side panel.
  - A failed step says "Failed" in red, with its last lines below it.
  - A person's message never folds into it.
  - When the transcript is gone or on another computer, one sentence says so, below the files and commits that the graph knows.
  - The time and length of a finished turn stand quietly at the right below its last answer, "14:05 · 4 min". The time of a person's message stands below its bubble, as in Codex. Both stand in free space, the first one on the line of Copy, so nothing moves.
  - **Links** are blue with a thin line below them, as in Codex. When the pointer has rested on one for 0.4 seconds, a card of 360 px opens below its first letter, or above it near the bottom of the window. For a pull request on GitHub it has the title in at most two lines, the repository and number, the author with a picture, the age, added and removed lines, files, and the state with an icon. An issue has the same without lines and files. While GitHub is asked, grey bars stand in a card of the same size. Any other link has a small card with the site and the whole true address, because an agent chose the words of the link. So has one that GitHub does not show to this person.
  - **Files** in the text, such as `src/cart.rs:42` between backticks or a Markdown link to a file, are a chip of 16 px on the grey of code: an icon for the kind, the folder in quiet grey, which is cut first, and the name. A link with words of its own shows those. A click opens a file that the session changed in the side panel, and any other below the session's folder in VS Code at that line, or marks it in Finder or File Explorer without VS Code. The tooltip has the whole path and says what a click does, or that the file is not there or is on another computer; then the chip does not light up. Branches, commits and other code stay code.
  - **Tables** have hairlines between the rows and no box. Cells wrap first, and only then the table scrolls sideways inside itself. Digits are all as wide as each other, and a column stands at the right when the Markdown says so.
  - **Pictures** below the session's folder (PNG, JPEG, GIF and WebP) stand in the text with corners of 9 px, never wider than the text or higher than 360 px. A click shows one larger, over the page. A GIF shows its first picture. A picture from the network is never loaded: it is a chip with its name, as is one that is missing, too large or inside a sentence.
  - The conversation of a sub-agent has all of this too.
- **While the agent works:** one quiet line at the end of the conversation says what it does, and for how long the turn has run: "Counting the apples · 12 s". It has the title of the thought, else "Thinking", else the step ("Running cargo test"), else "Working". When the agent says what it thinks, a click opens that in a box of 160 px that scrolls. The words it is writing stand below the line, as the message will. When the message is there it takes their place, and the line of work takes the place of this one. A message of the person that the agent already has stands above all this, and one that still waits stands below it. The time does not count while the agent needs the person. The page of a sub-agent has the same line. There is no animation in it: a new picture comes at most ten times a second, and without a stream nothing pretends to be one. The page follows the end only for a reader who is there. For anybody else the line at the top of the screen stays where it is, also when the message replaces the words. Below the last answer there is always the space for the time of its turn.
- **Marks:** one short line for each message a person sent, in a column at the left of the page, to go back to what was asked. Measured in Codex: 6 px long, 2 px thick and 10 px apart, 16 px from the edge, in the middle of the page and at most 640 px high. With more of them the column follows the conversation, scrolls under the pointer and fades out over 40 px at each end that goes on. The one in view is darker, also while the pointer is on another; Codex drops that. The one under the pointer is 26 px long and in the color of the text, and its three neighbours on each side are 20, 14 and 10. A card beside it, 320 px wide, has the question on one line and up to three lines of the answer. A click goes there. For the keyboard the column is one stop: the arrows choose, Enter goes. Alt+Page Up and Alt+Page Down go to the question before and after without it. With one question, or less than 52 px beside the text, there are no marks.
- **Composer:** the owner calls it the most important component of the app. One box, as wide as the conversation, that floats over its end. It has no Copy button, nor has its queue. It names the agent, then the model and the effort that the session last used, and the computer when it is another one. They are words and not a button, because they cannot be changed from outside. The header says the state of the session, and the box only what that means for a message, such as "Waits until Claude is done" or until when some wait for an offline computer. A few words stand in one short quiet line at its bottom left; the name of the computer before it is cut first. In a box narrower than 480 px they are a dot with the words on hover, blue when the agent waits for the person. A whole sentence, or one with a button, stands on lines of its own above the text, with the button at its end: "Add it" for the add-on of Claude Code, "Continue", "Open VS Code" or "Open in". The placeholder is always "Write a follow-up". A session that goes on when somebody writes says in which folder and with which rights. Enter always works and empties the box at once; when the message could not be handed over, the text comes back with the reason above it. Drafts are kept for each session, also after a restart, with secrets removed. Where nobody can write, the reason stands in place of the text: for an offline computer, only what was true when it was last online, or that it left the team. Its corners are 22 px, and the send button is a circle of 28 px, 8 px from the edges: blue when there is something to send, else grey, but always visible as a button. The box grows to eight lines and then scrolls.
- **The `@` list:** floats 8 px above the box, as wide as the box, and the cursor stays in the text. `@` opens it where a word begins, with two groups: the files and folders of the project, and the other sessions. A file shows its name first and its folder in quiet grey; a session its agent's icon, its title, and quietly its project and the time. With both groups there are at most 6 files and 5 sessions, and more letters find the others. The arrow keys move the one lit row, Enter, Tab or a click takes it, Escape closes the list and leaves the text. What was chosen is a chip of 20 px in the sentence, which counts as one letter for the cursor, for deleting and for undo. The agent gets plain text: `@` and the path, or for a session `@` and its title, and below the text a few quoted lines from AgentMind that say what that session is. The pointer on the chip shows them before they are sent. `/` as the very first letter opens the same list with the agent's commands, but only when the agent has some that work from here.
- **`+`:** the round grey button at the left end of the line below the text. It opens File or folder, Session and Command in the same list. What is not possible now is dimmed and says why. Pictures are not offered, because no agent can be given one from here yet.
- **Queue:** follow-ups that wait or failed stand on a tray that comes out from behind the top edge of the composer, 14 px narrower on each side and a little darker. It is there only when it has something to show. Each is one line of 32 px that opens on a click: a quiet mark for waiting, being sent or failed, the text, and Edit and Remove, which are always visible in quiet grey. A failed one also says why, in red, on at most two lines until it is opened, and has "Send again". It says "Not delivered" only when that is certain, else that it may have arrived. After about five rows, or a quarter of the window, the tray scrolls, so it never pushes the conversation away. One that is edited is lit in the tray while its text stands in the box, and the draft comes back afterwards. If the agent takes it first, the box says so and keeps the new text. Edit is dimmed, and says why, when a teammate wrote it or it holds a hidden secret. One for another computer can be edited and removed while it waits here. Once it may have left, both are dimmed and say why. Opened, and on hover over its mark, it says where it is. When the session was closed, the quiet line says that they wait until it is open again. Long hover texts wrap. Rows that surely wait here can change places: by dragging, where the row is lifted and the others make room at once, or with Alt and the up or down arrow key. Under the pointer the mark of such a row becomes a handle. The order is saved when the row is let go. A row that may have left keeps its place. Where the agent can take a message into its running turn, each waiting row has "Send now", and Cmd+Shift+Enter, on Windows and Linux Ctrl+Shift+Enter, does it for the text in the box. Enter always lets it wait ([decision 0007](adr/0007-send-now.md)).
- **On its way:** a message is in one place at a time: on the tray until the agent takes it, then at the end of the conversation, a little paler and with a quiet line such as "Codex has it and has not started yet", until the agent's own record shows it. The line keeps its height when it is empty, so nothing jumps. While the agent works, and nothing else is to be said, it reads "Working · 12 s".
- **Side panel:** to the right of the conversation, full height. Where the app draws the window's buttons itself and they are at the right, on Windows and on some Linux desktops, it begins below the page header. It has the tabs Changes and Commits, and Agents for a session that started some. It is closed when a session is first opened, one button opens it, and the person's choice is remembered. A file under "Worked for" opens it at that file. It keeps the width it was dragged to; it and the conversation each keep at least 340 px. A button gives it the whole width, and back.
  - Changes shows all files below each other in one scroll, so nobody has to go back to a list. A file's header is about 40 px high, stays at the top while its lines are read, and shows its state, name, quiet folder and numbers. A click anywhere on it closes or opens the file. Long and generated files are closed at first and say so with one quiet word.
  - From 680 px on, the changed files also stand in a list of 250 px at the right, with a field to filter them. The file that is read is marked in it. A button hides and shows the list. In a narrower panel the same button opens the list as a menu. It never shows other files of the project.
  - The menu that chooses the changes is a grey button with round ends, 28 px high. It opens at the button's left edge, is only as wide as its words, and never leaves the panel. Each line has a check mark right before its name when it is chosen, what it holds in quiet text, and how many files that is. One that is not possible is dimmed and says why. For the whole branch, the names of both branches stand beside it, such as "cents → main". "This session" shows the files it edited, from the state before its first commit when that work is already on the default branch, so others' later work in the same files is part of it and the menu says so. When git finds nothing, the panel never claims that a session changed nothing if AgentMind knows of its edits or commits. It says that no changes were found, and a button leads to the commits.
  - Added and removed lines have a sign, a colored edge of 3 px at the very left, and soft fills over the whole width, and changed words only a weak tint. Unchanged lines are folded and can be opened. Long lines scroll sideways or wrap; side by side they always wrap. A hidden secret is the same soft bar as in the conversation.
  - A commit is two lines: what it says, and below it its id and when it was made. It opens in the same place and in the same way as the changes, with a way back above it.
  - Agents lists the sub-agents, the working ones on top, each in one line of 32 px as in the search: how it is doing, its task, and at the right how many files it edited and the time. A working one says what it does now in place of the files, such as "Running cargo test · 4 min". From 560 px on, its type and commits stand there too. An agent's own agents stand below it, 24 px further in. Finished ones are one quiet row that opens, and so are those without a recorded end: "1 unfinished", never "unknown", with a tooltip that says that no end was recorded. While older agents are still being read, a line below the list says that there may be more. The tab stays in that time even when it has none yet, without a number.
  - An agent opens in the same place, with a way back above it. Its conversation looks like the session's, but its instructions stand in a grey box, "From the session", because no person wrote them. One quiet line at the end says why it takes no follow-ups.
  - Keys while the lines have the focus: J and K for the next and previous file, N and P for the next and previous change, T to find a file by its name, X to close a file, Shift X to close all, W to wrap, S for side by side.
- **New task:** a page, not a dialog, with the heading "What needs doing?". It has the same box as the composer, with the computer and the project on a tray above it, and the same `@` and `+`. One quiet button in the box reads like "Claude Code · Opus · High". Its menu has the agents with their icons, and below them Model and Effort, each with a second level. "Default" is always the first choice there and means that the agent decides. The last choice is kept for each agent; a model that is gone falls back to Default. While the agent decides on the model, only the efforts that every model has are offered. When the models cannot be listed, only the agent is chosen, and one quiet line in the menu says why. Each menu starts with the last choice; a project that nobody chose is never guessed. What stands in the way, such as an offline computer, is the quiet line beside the agent. While the agent starts, that line says so and nothing can be sent twice. Then the session opens. When the person has gone to another page, a toast says that the task starts, and then offers its session. When it fails, the text stays and the reason stands in red above it. Leaving the page keeps the text.
  - Fork opens this page with "Fork of" and the title of the session in place of the two menus, and its agent stands fixed in the box. Nothing is copied or sent before the person sends the first message. A cross at the right, or New task in the sidebar, makes it a plain new task again, and the text stays. Chosen while another task starts, the fork waits: the quiet line says "Your fork comes next", and the page turns into it when that start has ended. The other session is then offered in a toast.
- **Menus:** the lists and menus that AgentMind draws have a hairline, corners of 10 px, 4 px of space, and rows of 30 px with corners of 6 px, so that both corners share one center. The menus of the kit, such as the session menu, keep its corners of 6 px, because that value also rounds every button and field. A row has an icon of 16 px, its words, quiet words after them, and a tick at its end when it is chosen. A menu opens 4 px from its button, away from what the person chose just before, and its icons stand in one line with the icon on the button.
- **Narrow window:** the sidebar closes first. Its button then opens it over the page, until something is chosen, Escape is pressed or the page is clicked. In a still narrower window the changes take turns with the conversation.

## Decided, not built yet

When a point is built, move it to its place above and take it away here.

- **What the agent does right now (issues 32 and 35):** while it works, the quiet line stands at the end and names the thought or the step with a running time: "Checking the cart · 12 s". At the real end of the turn it becomes "Worked for 4 min · 3 files · 1 commit" in the same place.

## The shared parts

They live in `crates/desktop/src/ui/parts.rs`. Use them on every page, and do not style the kit's button again. Sizes, paddings, corners and states are Tallwatch's, the colors are ours.

**Buttons.** 28 px high with 10 px beside the words, or 24 px with 8 px in a row, a sentence or a toast. The icon is 14 px. A pressed button moves down by 1 px, the focus ring is blue, and a disabled one is half as strong.

| Button | For |
|---|---|
| `main`, blue | The one thing a page is for. At most one can be seen at a time |
| `normal`, grey | Every other action |
| `quiet`, only words until the pointer is on it | A way to another page, such as "Commits" back to the list |
| `icon` | An action with only an icon. Its name is the tooltip and what a screen reader says |
| Danger, red on a soft red | The last click before something is removed for good, only in a dialog |

- A button that starts something goes through `starts`. While that runs, a ring turns in place of its icon, its width stays, and it cannot be pressed again. When several stand together, only the pressed one turns; the others are disabled.
- The result shows where the person looks: the row changes, or the reason stands beside the button. Only when neither can be seen, a toast says it.
- Some buttons are shapes of their own: the round send button and `+`, the title of a session, the icons in a row, and the menus above a prompt box.

**Marks and badges.** One meaning has one color, everywhere. `Tone` in `parts.rs` holds this table. A mark is a dot of 7 px or a ring of 12 px. A badge is a mark and its word on a soft tint of the same color, 20 px high.

| Meaning | Mark | Said for |
|---|---|---|
| It waits for you, or there is something new for you | Blue dot | Needs you, unread, an add-on that is missing, a computer that left the team and needs a new invite |
| It goes on by itself | Grey ring that turns | Working, Connecting, Removing, Looking, a follow-up that is being sent |
| It worked, or it can be reached | Green dot | Online, a toast that says something is done |
| It failed | Red dot | Failed, a toast with a reason |
| Nothing happens, and nothing has to be done | Grey dot | Ready, Finished, Offline, Out of credit |

Only the ring moves: one calm turn after the other. It stands still when the system asks for less motion.

**Toasts.** For a result that the page does not show, and for nothing else. They lie at the bottom right, 356 px wide and 16 px from the edges, and above a prompt box that they would cover. At most three can be seen, in a pile that opens under the pointer.

- A toast that runs turns into "done" or "failed" in its place. It has a title, one quiet line, at most one action such as Undo, Open or Show, and a cross. Only a reason may take more lines.
- "Done" goes away after five seconds. It waits while the pointer or the keyboard is on it, and while another app is in front. "Failed" stays until it is closed.
- The action is a small grey button, not a blue one as in Tallwatch, because blue belongs to the page.
- Archive has one with Undo, a new task has one while its page is not on screen, and so have a folder or VS Code that did not open, and something in Settings that failed after its page was left.

**Loading.** What takes longer than 150 ms shows its shape: columns and cards on the board, a question and an answer in a session, lines in the changes, commits, Settings and Search. A shorter wait shows nothing. The shapes fade in and out quietly, and stand still when the system asks for less motion. They never move what is there already.

## The panel

The panel holds one session on the board, and one group of settings in Settings. It follows the Panel component of Tallwatch, another product of the owner: a grey tray around one raised surface.

- The tray and the surface are told apart by their greys, not by two borders. Their corners share one center: the outer radius is the inner one plus the space between them.
- The header, on the tray, says where: agent, project, another computer's name, and time.
- The raised surface says what: the title, and the one thing that matters now.
- The footer, on the tray, says what is next: a question, a waiting follow-up, or the size of the change. Leave it out when there is nothing to say.

Each column shows something else, because each needs something else from the person:

| Column | On the surface | In the footer |
|---|---|---|
| Needs you | What the agent asks | The kind of request, in blue |
| Working | What it is doing now, and how many of its agents work | The next follow-up |
| Ready | Its last message | Files and lines changed |
| Finished | One panel for all of them, with a row for each session and a thin line between two rows. A row shows its commits, or how many follow-ups wait | Nothing |

A session that is out of credit says so in the footer, in quiet grey, with the time if its agent named one: "Out of credit until 14:05". Beside it stands how many follow-ups wait.

A session that waits while its agents still work stands in Working, because nobody has to do anything yet. The ring on its card stands beside "2 agents working", and it still takes a follow-up. When it asks the person something, it stands in Needs you, with the same line.

Show only what is known. Never fill a gap with invented text.

## What comes from Tallwatch

Codex is the reference for the window as a whole. The owner's Tallwatch design system is the model for the parts in it, such as cards, buttons and states. Where the two differ, follow Codex. Tallwatch is built for the web in TypeScript, so we rebuild its shapes in Rust with the kit's controls and copy no code. Look there before you design something new: a second look for a solved problem is a mistake.

- **Fonts:** Geist for the interface and for numbers, Paper Mono only for code. Both ship in `crates/desktop/fonts` with their licenses. Numbers that change or line up use equal widths.
- **Weight on a Mac:** the app switches off font smoothing for itself, because a Mac draws light text on dark about a tenth thicker. Whoever has set it for the whole computer keeps their choice.
- **The mark of AgentMind:** `crates/desktop/icons/agentmind.svg`, in the color of the text. It stands beside the name at the top of the sidebar (16 px), and above the question on the New task page (36 px). The app icon for the Dock, taskbar and installers is in `packaging/icon`.
- **Agent icons:** one color, in quiet grey, always with the agent's name as tooltip. They are 12 px, 8 px before the words, or as large as the other icons in the same list, as in Search. They stand wherever an agent is named or chosen: on the board, beside a session's title, in the composer, in Search, in Settings and in every row of a menu that lists agents. Not in the rows of the sidebar; the card beside a session has one with the name written out. The files are in `crates/desktop/icons/agents`, from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT). A file there does not mean that AgentMind can read that agent; `docs/agents.md` says which it can.
- **Panel:** a header has one height and names one thing. Never put a tray in a tray.
- **Buttons, badges, toasts and loading shapes:** see [the shared parts](#the-shared-parts).
- **States:** build loading, empty, no matches, failed and very long text together with the screen. A failure never looks like an empty list.
- **Live data:** update it in place. When a refresh fails, keep what is already there.
- **Rows:** a row that opens something can be clicked anywhere, and also works from the keyboard.
- **Motion:** 120 ms for hover, press and closing, 180 ms for opening and switching. None when the system asks for less motion.
- **Words:** an action keeps its verb from the button to the result. Say "1 file", "3 files", never "file(s)".

### From Tailwind to Rust

GPUI names its styles much like Tailwind, so most of a component reads the same. The React part becomes a Rust type that draws itself.

| Tallwatch | AgentMind |
|---|---|
| `flex flex-col gap-1 p-1` | `div().flex().flex_col().gap_1().p_1()` |
| `min-w-0 flex-1 truncate` | `.min_w_0().flex_1().truncate()` |
| `bg-card`, `text-muted-foreground` | `.bg(cx.theme().background)`, `.text_color(cx.theme().muted_foreground)` |
| `hover:bg-accent` | `.hover(\|s\| s.bg(cx.theme().list_hover))` |
| `PanelHeader` as a child | a method that takes the header, such as `.header(...)` |
| `group-data-[size=sm]/panel:px-3` | a value chosen in Rust when the panel is drawn |

## Contrast

Quiet text and the bright blue of the dark look are the ones to watch, because cards and the composer put them on a lighter grey. The test `text_can_be_read_wherever_it_stands` in `theme.rs` computes every pair, also on hovered and selected rows and on the fills of a diff, so add new pairs there. Two colors differ from Codex because of it: quiet text outside the sidebar is `#a3a6a8`, and placeholders are as light as that. In shadcn and Tallwatch, "accent" means the grey behind a hovered item. In AgentMind it means blue.
