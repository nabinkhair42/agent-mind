# How AgentMind looks

Rules for every part of the window. **What each part is for and does is in `docs/window/`; read the page of the part you touch:**

| Page | Parts |
|---|---|
| [Sidebar and window](window/sidebar.md) | sidebar, session menu, control room, unread, tabs, search, menus of the app, window buttons, status bar |
| [Board](window/board.md) | columns, cards, what a card says |
| [Session page](window/session.md) | conversation, session panel, steps, running turn, links, files, pictures, edit and branch |
| [Prompt box and New task](window/prompt-box.md) | box, model, mode, account, Continue here, stop, queue, questions, lists for `@`, `#` and `/` |
| [Right panel](window/right-panel.md) | changes, commits, files, terminal, agents, talks, wishes, background, context, side chat |
| [Settings](window/settings.md) | all pages, accounts, devices, usage, diagnostics |

**Codex is the reference for the window as a whole**, and a design system for the web, which the owner has and which is not public, for the parts in it. Where the two differ, follow Codex.

Sizes, greys and colors stand in `crates/desktop/src/theme/` and nowhere else. The greys of the dark look were measured in the owner's Codex screenshots.

## What the window has to make easy

The [four main uses](vision.md#the-answer-agents-as-a-team) decide what is near and what is far away. Each has its place:

| Use | Where it happens |
|---|---|
| Control room | the menu of a session, Tasks in the session panel, the sessions it started below it in the sidebar |
| Agents ask each other | `#` and `@` in the prompt box, the tab Talks, the Side chat |
| Accounts and providers | the button of the model in the prompt box, "Switch" in the session panel, Providers in Settings |
| The whole team | the sidebar and the board, which show every device alike, and Devices in Settings |

A person who leads from one session and a person who starts many get the same window. Nothing asks them which of the two they are. Before a new part is drawn, ask: does it save the person from explaining, looking for or carrying something?

## Rules

- **Three looks** on every system: System, Light and Dark. System is the default and follows the computer. Check every screen in light and dark.
- **Blue is the accent**: the main action, focus, links and the current choice. The person can choose violet, pink, orange, teal or graphite instead. Red and green are not offered, because they mean something. Hovered and selected rows are grey.
- **Red** is for errors, for what removes something for good or turns all checks off, and for diffs. **Green** is for what worked, a device that is online, and diffs. A card of a pull request or an issue also has GitHub's colors.
- **Color is never the only sign.** A mark has its word beside it or in a tooltip.
- Separate with space first, then with a slightly different grey. Lines stand only between sidebar, page and right panel, below a session's header, and between the rows of a table. The prompt box, code and selected rows have no border.
- What is scrolled away fades at the edge of its list. Not in code, a diff or a terminal, where every line has to be readable.
- Text is small and light. Position and grey show what matters, not weight.
- Text has a contrast of at least 4.5 to 1 everywhere, also on hovered rows and in placeholders. The test `text_can_be_read_wherever_it_stands` checks each pair, so add new pairs there. Quiet text is lighter than in Codex because of it.
- **Nothing jumps.** A count, a hidden secret or a loading state never changes the height of its row. Live data changes in place, and a failed refresh keeps what is there.
- **Show only what is known.** Never fill a gap with invented text, and never show unknown as zero or as empty.
- Build loading, empty, no matches, failed and very long text together with the screen. A failure never looks like an empty list, and says why, with "Try again".
- **A button is there only when it works.** What is not possible now is dimmed and says why.
- A row that opens something can be clicked anywhere.
- Everything that a click opens can be reached with Tab or the arrow keys, with a blue ring. When what has the keyboard goes away, the page gets it.
- Motion: 120 ms for hover, press and closing, 180 ms for opening and switching. None when the system asks for less.
- **Words:** plain and short. An action keeps its verb from the button to the result. "1 file", "3 files", never "file(s)". The window says "device" for a computer and "Providers" for the agents' page. No sentence stands where a tooltip does.

## Shared parts

They are in `crates/desktop/src/ui/parts/` and `ui/popup/`. Use them on every page, and do not style the kit's button again.

**A look becomes a part the second time it is needed.** The page "All parts" (`ui/all_parts.rs`) shows each shared part once, and a switch on it changes between light and dark, because the theme is global. It is for us and exists only in a build with the feature `driver`: start it with `AGENTMIND_ALL_PARTS=1` (and a made-up `HOME`), and take pictures through the driver.

**Buttons.** At most one blue button can be seen at a time: the one thing that a page is for. Every other action is grey. Quiet words lead to another page. An icon button has its name as the tooltip and for screen readers. **What takes something away is `danger`: red words on a light red ground, everywhere the same, also in a dialog, and a red icon alone in a small button (`takes_away`).** Stop takes nothing away.

- What starts something goes through `starts`: a ring turns in place of the icon, the width stays, and nobody can press again.
- The result shows where the person looks: the row changes, or the reason stands beside the button. Only when neither can be seen, a toast says it.
- On Windows a press in a title bar moves the window. So buttons there go through `in_bar`, or their click never comes.

**Marks.** One meaning has one color (`Tone` in `parts/mod.rs`):

| Meaning | Mark |
|---|---|
| It waits for you, or there is something new for you | blue dot |
| It goes on by itself | our mark in grey, in which a light goes from tile to tile |
| It worked, or it can be reached | green dot |
| It failed | red dot |
| Nothing happens, and nothing has to be done | grey dot |

Only our mark moves. A ring turns only in a button or a toast, for a wait of seconds.

**Keys.** A shortcut is one small cap for each key, taken from the shortcut itself and never written twice, because a person can change it.

**Menus.** Every menu, select and right-click menu is the same part: a raised card on a grey tray, and one light for the pointer and the arrows. A second quiet line only where the name does not say enough. A row that loses something for good is red, and so is every Delete, also one with Undo. A long menu beside another one, with more than eight rows, has a field above them that takes the keyboard at once: typing leaves the rows that fit, and Enter takes the first. One that a right click opens shows all its rows, as long as the window has room, and the others scroll from 420 on. Two menus are the system's or the kit's: the menu bar on a Mac and on Windows.

**Dialogs.** There are two, in `ui/parts/dialog.rs`, and nothing else opens one except the search and the picture viewer. `Content` is for something to read, such as what is new: a cross, Escape and a click outside close it, its head and buttons stand still, and the middle scrolls. It is at most 560 high (`DIALOG_HIGH`), and in a low window the window less 16 on each side. A question (`asking`, `asking_to_lose`, `ask_for_name`) has no cross, and a click outside does nothing. Both stand in the middle over 10 % black and fade in 100 ms. GPUI cannot scale a surface or balance the lines of a title, so they do neither.

**Questions.** The title asks with the verb and the object ("Delete this session?"), one line says what is lost and whether it can come back, and the button says the same ("Delete session"). The keyboard begins on Cancel. While the action runs its button has a ring and nothing closes the dialog. When it fails the reason stands in the dialog, in red. When it worked the dialog closes, and a toast says so only where the page does not show it. It comes before everything that is gone for good, before a mode without checks, and for what an agent wants and only the person can allow, such as a new session. What can be undone does not ask: Disconnect has Reconnect, Archive has Undo. **One that comes by itself leaves the keyboard in the field where the person writes, and Enter answers it only on a button that they went to.**

**Toasts** are for a result that the page does not show, and for nothing else. "Done" goes after five seconds, or ten when it has a button, but waits under the pointer, under the keyboard and while another app is in front. "Failed" stays until it is closed. The button is grey, because blue belongs to the page. It stands below the words and begins where the title does. A line of 2 px along the bottom edge, in the accent, shows the time that is left and stands still while the toast waits. One that has a button or stays has no line, and nobody has one who asks the system for less motion. In a pile those behind the newest show only their title, until the pointer or the keyboard opens it.

**Notifications of the system** name the session, what happened and the project. **Never what the agent said or wants to run**, because a locked screen shows it too. One comes when a session stayed that way for two seconds. Sessions of connected devices have them too. None comes for a sub-agent, a turn that the person stopped, or what was so before AgentMind saw it. "Needs you" comes only while another app is in front. The system is asked for its permission with the first one, not at the start.

**Loading.** After 150 ms a page shows its shape. A shorter wait shows nothing.

**Panel.** A grey tray around one raised surface, on the board and in Settings. The header on the tray says where, the surface says what, and the footer says what is next. Their corners share one center. Never put a tray in a tray.

**Icons.** The mark of an agent is quiet grey and stands wherever an agent is named or chosen, with the name as tooltip. Not in the rows of the sidebar. The files are from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT). The mark of VS Code, drawn the same way where VS Code is opened, is from [Devicon](https://github.com/devicons/devicon) (MIT). A file there does not mean that AgentMind can read that agent.

**Fonts.** Geist, and Paper Mono for code. Numbers that change or line up have equal widths. On a Mac the app switches off font smoothing for itself, because it draws light text on dark about a tenth thicker.

## From the web to Rust

GPUI names its styles much like Tailwind: `flex flex-col gap-1 p-1` is `div().flex().flex_col().gap_1().p_1()`. A React part becomes a Rust type that draws itself, and a child such as `PanelHeader` a method. **"Accent" means the grey behind a hovered item in shadcn, and blue in AgentMind.**
