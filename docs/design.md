# How AgentMind looks

Calm and almost without color, with Codex as the reference: soft greys, small text, few lines and much space. Blue is the only accent.

This page says how the window should be. What is not built yet stands under "Decided, not built yet", with its issue in `.scratch/first-release/issues/`.

All values live in `crates/desktop/src/theme.rs`. Change them there and nowhere else.

## Rules

- Offer three looks on macOS, Windows and Linux: System, Light and Dark. System is the default and follows the computer while the app is open. Design and check every screen in both light and dark.
- Use blue for the main action, focus, links and the marker of the current selection. Hovered and selected rows are grey.
- Use red only for errors and diffs, and green only for diffs and for a computer that is online. Never let color be the only sign of something: a dot has its word beside it.
- Separate things with space first, then with a slightly different grey. Lines are hardly visible, and only between the sidebar, the page and the side panel, below the header of a session, where its text scrolls away, and between the rows of a table. The composer, code blocks and selected rows have no border.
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
- **Settings:** five pages in three groups, as in ChatGPT: Connections has Computers and Agents, App has General, and Data & privacy has Import and Archived sessions. The sidebar changes to their list, with the name of each group in quiet grey above its pages, with a way back at the top, and Escape goes back too. Without the sidebar, the same list stands at the top of the page. A page is one calm column: its name, one sentence that says what it is for, then panels as on the board. The tray names the group and says below what to know about it; the surface has a setting in each row: what it is, its present state, and one control. Computers is the most important: people connect, name and remove their computers there. A computer is one row: its name, when it last synced, a dot with Online, Offline or Connecting, and what is seldom done behind "…". One blue button connects another computer. While there is no team, that comes first, with a small drawing of two computers. First it offers to look for computers on this network, which is the only blue button there, and below that the invite. The name that others will see stands there before the click. A found computer is a row with its name in quotes, because nothing has proved it. The six digits to compare are the largest text in the app, and the comparison takes the place of the list. It shows no name and nothing else from the other side. Neither of its two buttons is blue or has the focus, and "They match" can only be pressed after two seconds, so nobody confirms by habit. How an attempt ended stays readable until the next one. Agents has one panel for each agent that is installed or was used here, and one quiet panel that names the others. A panel has its version, with a blue dot and a word only when it needs something, and then the next step with its command. The look is on General. Import shows what was imported: one line for each agent with its sessions on this computer and when something new last came in, one quiet line for the agents that have none, and one for the files that could not be read, by folder and with the reason in plain words. Import again looks at every file once more; beside it stands how many files were checked, then what was new, so no row moves. The page then says where AgentMind keeps its data and how much room it takes, and shows that folder in the file manager. Archived sessions has a page of its own, the latest first: title, project, when it was archived, and Unarchive; a click on the row opens the session. With more than ten there is a field to filter them. Nothing in Settings deletes data. Show only what AgentMind really knows, and no page for something that does not work yet.
- **Search:** Tallwatch's command palette, with its sizes. A grey tray holds two raised cards, the field (40 px) and the list (320 px), and below them the keys that work. Each result is one line of 32 px. One row is lit, for the pointer and the arrow keys together.
  - Each session stands once: its agent's icon, its title, and at the right its project and when. First come those whose title or project matches, then those in which only something was found. What was found stands below the session in quiet text without an icon, with the words that match in bold, and at the right who said it, or "Commit" or "File". Enter opens the session there.
  - A session shows at most three such lines, the best ones, and then one small line such as "12 more in this session", which opens it. With too many matches to count, that line says "More in this session".
  - Titles show at once and the rest follows. Until then "Searching…" stands between the keys, or in the empty list. The lit row stays lit when more arrives above it.
  - New task, Settings, "Look for computers" and the three looks are there too when their words are typed, below the sessions whose title matches. "Look for computers" opens the page with that button and does not start by itself, because it shows this computer to the network.
- **Board:** its four columns are as wide as the page allows. Where they do not all fit, it scrolls sideways, and at least 24 px of the next column always show, so that nobody misses it. For that the columns get a little narrower than their usual 232 px, never less than 210. The arrow keys bring the column of the chosen card into view.
- **Page header:** one line, 52 px high, with the name of the page and the number of open sessions. It holds no search, filter or main button: those live in the sidebar.
- **One project:** a click on a project's name in the sidebar shows the board for that project alone. A click on Board shows all again.
- **Title of a session:** a grey button with the corners of a lit row and a small arrow, which opens the session menu. It is 280 px wide for every session, and so is its menu, so nothing jumps from one session to the next. The arrow stands at its end. A longer title is cut, and only then the whole title shows on hover, but never over the open menu. In a narrow window the button gets smaller.
- **Session page:** the shape that Codex and similar apps share, because people already know it. The conversation is one column in the middle, at most about 700 px wide, with 64 px above a person's message and 20 px below it, so that an answer stands closer to its question than to the next one. The person's messages are blue bubbles on the right; the agent's text has no box. The language of a code block and its Copy button lie over its corner while the pointer is on the message or the keyboard is in use, and take no line of their own. They hide nothing of the code while they are not shown. Below each answer, the last thing the agent said before the person's next message, is a quiet Copy button, 8 px below the text. It shows while the pointer is on the answer or the keyboard is in use, and always below the last one. It stands in space that is there anyway, so no line moves. It copies the Markdown as it is shown, with a hidden secret as "[secret removed: …]". What the person wrote has no such button. What the agent did between two messages is one quiet line, closed at first.
  - It reads "Worked for 4 min · 3 files · 1 commit", or "Thought for 3 s" when there was only a thought. It has an arrow only when there is something to open.
  - It opens to thoughts, steps, files and commits in their order, in rows of 28 px, each with an icon, a word such as "Ran", and its time at the right. Files read and searches in a row are one step, "Looked at 6 files and searched twice", and so are changed files; both open to the single ones. A changed file opens in the side panel.
  - A failed step says "Failed" in red, with its last lines below it.
  - A person's message never folds into it.
  - When the transcript is gone or on another computer, one sentence says so, below the files and commits that the graph knows.
  - The time and length of a finished turn stand quietly at the right below its last answer, "14:05 · 4 min". The time of a person's message shows below its bubble, on hover and while the keyboard is in use. Both stand in free space, the first one on the line of Copy, so nothing moves.
  - The conversation of a sub-agent has all of this too.
- **Marks:** one short line for each message a person sent, in a column at the left of the page, to go back to what was asked. Measured in Codex: 6 px long, 2 px thick and 10 px apart, 16 px from the edge, in the middle of the page and at most 640 px high. With more of them the column follows the conversation, scrolls under the pointer and fades out over 40 px at each end that goes on. The one in view is darker, also while the pointer is on another; Codex drops that. The one under the pointer is 26 px long and in the color of the text, and its three neighbours on each side are 20, 14 and 10. A card beside it, 320 px wide, has the question on one line and up to three lines of the answer. A click goes there. For the keyboard the column is one stop: the arrows choose, Enter goes. Alt+Page Up and Alt+Page Down go to the question before and after without it. With one question, or less than 52 px beside the text, there are no marks.
- **Composer:** one box, as wide as the conversation, that floats over its end. It names the agent, then the model and the effort that the session last used, and the computer when it is another one. They are words and not a button, because they cannot be changed from outside. What the person should know, such as that the agent waits for them, that follow-ups were not delivered, or until when some wait for an offline computer, is one short quiet line at its bottom left. The name of the computer before it is cut first. While that computer is offline the box stays open, and its placeholder says that the follow-up waits until the computer is online. Where nobody can write, the reason stands in place of the text: for an offline computer, only what was true when it was last online, or that it left the team. Its corners are 22 px, and the send button is a circle of 28 px, 8 px from the edges: blue when there is something to send, else grey, but always visible as a button. The box grows to eight lines and then scrolls.
- **The `@` list:** floats 8 px above the box, as wide as the box, and the cursor stays in the text. `@` opens it where a word begins, with two groups: the files and folders of the project, and the other sessions. A file shows its name first and its folder in quiet grey; a session its agent's icon, its title, and quietly its project and the time. With both groups there are at most 6 files and 5 sessions, and more letters find the others. The arrow keys move the one lit row, Enter, Tab or a click takes it, Escape closes the list and leaves the text. What was chosen is a chip of 20 px in the sentence, which counts as one letter for the cursor, for deleting and for undo. The agent gets plain text: `@` and the path, or for a session `@` and its title, and below the text a few quoted lines from AgentMind that say what that session is. The pointer on the chip shows them before they are sent. `/` as the very first letter opens the same list with the agent's commands, but only when the agent has some that work from here.
- **`+`:** the round grey button at the left end of the line below the text. It opens File or folder, Session and Command in the same list. What is not possible now is dimmed and says why. Pictures are not offered, because no agent can be given one from here yet.
- **Queue:** follow-ups that wait or failed stand on a tray that comes out from behind the top edge of the composer, 14 px narrower on each side and a little darker. It is there only when it has something to show. Each is one line of 32 px that opens on a click: a quiet mark for waiting, being sent or failed, the text, and Edit and Remove, which are always visible in quiet grey. A failed one also says why, in red, on at most two lines until it is opened, and has "Send again". It says "Not delivered" only when that is certain, else that it may have arrived. After about five rows, or a quarter of the window, the tray scrolls, so it never pushes the conversation away. One that is edited is lit in the tray while its text stands in the box, and the draft comes back afterwards. If the agent takes it first, the box says so and keeps the new text. Edit is dimmed, and says why, when a teammate wrote it or it holds a hidden secret. One for another computer can be edited and removed while it waits here. Once it may have left, both are dimmed and say why. Opened, and on hover over its mark, it says where it is. When the session was closed, the quiet line says that they wait until it is open again. Long hover texts wrap. Rows that surely wait here can change places: by dragging, where the row is lifted and the others make room at once, or with Alt and the up or down arrow key. Under the pointer the mark of such a row becomes a handle. The order is saved when the row is let go. A row that may have left keeps its place.
- **Side panel:** to the right of the conversation, full height. Where the app draws the window's buttons itself and they are at the right, on Windows and on some Linux desktops, it begins below the page header. It has the tabs Changes and Commits, and Agents for a session that started some. It is closed when a session is first opened, one button opens it, and the person's choice is remembered. A file under "Worked for" opens it at that file. It keeps the width it was dragged to; it and the conversation each keep at least 340 px. A button gives it the whole width, and back.
  - Changes shows all files below each other in one scroll, so nobody has to go back to a list. A file's header is about 40 px high, stays at the top while its lines are read, and shows its state, name, quiet folder and numbers. A click anywhere on it closes or opens the file. Long and generated files are closed at first and say so with one quiet word.
  - From 680 px on, the changed files also stand in a list of 250 px at the right, with a field to filter them. The file that is read is marked in it. A button hides and shows the list. In a narrower panel the same button opens the list as a menu. It never shows other files of the project.
  - The menu that chooses the changes is a grey button with round ends, 28 px high. It opens at the button's left edge, is only as wide as its words, and never leaves the panel. Each line has a check mark right before its name when it is chosen, what it holds in quiet text, and how many files that is. One that is not possible is dimmed and says why. For the whole branch, the names of both branches stand beside it, such as "cents → main". "This session" shows the files it edited, from the state before its first commit when that work is already on the default branch, so others' later work in the same files is part of it and the menu says so. When git finds nothing, the panel never claims that a session changed nothing if AgentMind knows of its edits or commits. It says that no changes were found, and a button leads to the commits.
  - Added and removed lines have a sign, a colored edge of 3 px at the very left, and soft fills over the whole width, and changed words only a weak tint. Unchanged lines are folded and can be opened. Long lines scroll sideways or wrap; side by side they always wrap. A hidden secret is the same soft bar as in the conversation.
  - A commit is two lines: what it says, and below it its id and when it was made. It opens in the same place and in the same way as the changes, with a way back above it.
  - Agents lists the sub-agents, the working ones on top, each in one line of 32 px as in the search: how it is doing, its task, and at the right how many files it edited and the time. From 560 px on, its type and commits stand there too. An agent's own agents stand below it, 24 px further in. Finished ones are one quiet row that opens, and so are those without a recorded end: "1 unfinished", never "unknown", with a tooltip that says that no end was recorded. While older agents are still being read, a line below the list says that there may be more. The tab stays in that time even when it has none yet, without a number.
  - An agent opens in the same place, with a way back above it. Its conversation looks like the session's, but its instructions stand in a grey box, "From the session", because no person wrote them. One quiet line at the end says why it takes no follow-ups.
  - Keys while the lines have the focus: J and K for the next and previous file, N and P for the next and previous change, T to find a file by its name, X to close a file, Shift X to close all, W to wrap, S for side by side.
- **New task:** a page, not a dialog, with the heading "What needs doing?". It has the same box as the composer, with the computer and the project on a tray above it, and the same `@` and `+`. One quiet button in the box reads like "Claude Code · Opus · High". Its menu has the agents with their icons, and below them Model and Effort, each with a second level. "Default" is always the first choice there and means that the agent decides. The last choice is kept for each agent; a model that is gone falls back to Default. While the agent decides on the model, only the efforts that every model has are offered. When the models cannot be listed, only the agent is chosen, and one quiet line in the menu says why. Each menu starts with the last choice; a project that nobody chose is never guessed. What stands in the way, such as an offline computer, is the quiet line beside the agent. While the agent starts, that line says so and nothing can be sent twice. Then the session opens, or a notice offers it when the person has gone to another page. When it fails, the text stays and the reason stands in red above it. Leaving the page keeps the text.
  - Fork opens this page with "Fork of" and the title of the session in place of the two menus, and its agent stands fixed in the box. Nothing is copied or sent before the person sends the first message. A cross at the right, or New task in the sidebar, makes it a plain new task again, and the text stays. Chosen while another task starts, the fork waits: the quiet line says "Your fork comes next", and the page turns into it when that start has ended. The other session is then offered in a notice.
- **Menus:** all look the same: a hairline, corners of 10 px, 4 px of space, and rows of 30 px with corners of 6 px, so that both corners share one center. A row has an icon of 16 px, its words, quiet words after them, and a tick at its end when it is chosen. A menu opens 4 px from its button, away from what the person chose just before, and its icons stand in one line with the icon on the button.
- **Narrow window:** the sidebar closes first. Its button then opens it over the page, until something is chosen, Escape is pressed or the page is clicked. In a still narrower window the changes take turns with the conversation.

## Decided, not built yet

The owner calls the prompt box the most important component of the app. When a point is built, move it to its place above and take it away here.

- **Prompt box (issues 26 and 31):** the form of drawing A, which is closest to Codex. A quiet `+` at the bottom left opens a small menu. What an agent cannot take is dimmed there and says why.
- **`@` names files and sessions.** A list floats above the box, in two groups. A session's row has its agent's icon, its title, and quietly its project and time. What was chosen stands in the sentence, set apart from the words around it.
- **Model and effort:** one quiet button in the box names the agent, the model and the effort, and opens one list for all three. "Default" comes first and leaves the choice to the agent. For a session that already exists, the box only names them. Never show a model that the agent did not name.
- **Order of the queue:** waiting follow-ups change place by dragging and by keyboard. Those that may have left stay where they are.
- **No Copy in the prompt box** or its queue.
- **Menus are one family:** the same row height, padding, tick and corners, where the outer radius is the inner one plus the padding. A menu opens a small, even distance from its button and does not cover what the person has just chosen.
- **What the agent does right now (issues 32 and 35):** while it works, the quiet line stands at the end and names the thought or the step with a running time: "Checking the cart · 12 s". At the real end of the turn it becomes "Worked for 4 min · 3 files · 1 commit" in the same place.
- **Send now:** a waiting follow-up can go into the running turn, where the agent supports it. The button stands on its row in the queue; Cmd+Shift+Enter, on Windows and Linux Ctrl+Shift+Enter, does it for the text in the box. Enter always lets it wait ([decision 0007](adr/0007-send-now.md)).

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

A session that waits while its agents still work stands in Working, because nobody has to do anything yet. The ring on its card stands beside "2 agents working", and it still takes a follow-up. When it asks the person something, it stands in Needs you, with the same line.

Show only what is known. Never fill a gap with invented text.

## What comes from Tallwatch

Codex is the reference for the window as a whole. The owner's Tallwatch design system is the model for the parts in it, such as cards, buttons and states. Where the two differ, follow Codex. Tallwatch is built for the web in TypeScript, so we rebuild its shapes in Rust with the kit's controls and copy no code. Look there before you design something new: a second look for a solved problem is a mistake.

- **Fonts:** Geist for the interface and for numbers, Paper Mono only for code. Both ship in `crates/desktop/fonts` with their licenses. Numbers that change or line up use equal widths.
- **Weight on a Mac:** the app switches off font smoothing for itself, because a Mac draws light text on dark about a tenth thicker. Whoever has set it for the whole computer keeps their choice.
- **The mark of AgentMind:** `crates/desktop/icons/agentmind.svg`, in the color of the text. It stands beside the name at the top of the sidebar (16 px), and above the question on the New task page (36 px). The app icon for the Dock, taskbar and installers is in `packaging/icon`.
- **Agent icons:** one color, in quiet grey, always with the agent's name as tooltip. They are 12 px, 8 px before the words, or as large as the other icons in the same list, as in Search. They stand wherever an agent is named or chosen: on the board, in the badge beside a session's title, in the composer, in Search, in Settings and in every row of a menu that lists agents. Not in the rows of the sidebar; the card beside a session has one with the name written out. The files are in `crates/desktop/icons/agents`, from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT). A file there does not mean that AgentMind can read that agent; `docs/agents.md` says which it can.
- **Panel:** a header has one height and names one thing. Never put a tray in a tray.
- **Buttons:** one main button in blue. On a tray, buttons are flat and grey.
- **Status:** a small badge beside the title, with a word in it. Nothing pulses.
- **States:** build loading, empty, no matches, failed and very long text together with the screen. A loading state has the shape of the loaded one. A failure never looks like an empty list.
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
