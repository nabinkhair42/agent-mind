# How AgentMind looks

Almost black and white, in the manner of Vercel and Linear. Blue is the only accent. The colors come from the neutral and blue themes of [shadcn/ui](https://ui.shadcn.com/docs/theming).

All values live in `crates/desktop/src/theme.rs`. Change them there and nowhere else.

## Rules

- Offer three looks on macOS, Windows and Linux: System, Light and Dark. System is the default and follows the computer while the app is open. Design and check every screen in both light and dark.
- Use blue for the main action, focus, links and the marker of the current selection. Hovered and selected rows are grey.
- Use red and green only for errors and diffs. Never let color be the only sign of something.
- Separate things with space and thin lines. The panel below is the only box inside a box, and has the only shadow.
- Use few text sizes. Weight and grey show what matters most.
- Text needs a contrast of at least 4.5 to 1, in light and in dark, also on hovered and selected rows.
- Nothing jumps: a secret's bar, a count or a loading state never changes the height of its row.

## The window

A sidebar on the left, and one page beside it. The board is the first page. Choosing a session, on the board or in the sidebar, opens it as a page of its own, as in Codex.

- **Sidebar:** the same on every page, 256 px wide, after the one in Tallwatch. From the top: New task, Search, Board; then each project with its open sessions; at the bottom the user control. A blue dot means that a session needs the person, a ring that it is working. Finished sessions are one quiet row that opens. The sidebar is always there: it can fold to a strip of icons, 48 px wide, but never disappears.
- **User control:** the row at the bottom of the sidebar. It opens a menu with Settings, the look, Add a computer and the shortcuts. AgentMind has no accounts, so it names this computer, not a user.
- **Settings:** pages of their own. The sidebar changes to the list of settings with "Back to app" at the top, as in Tallwatch. A page is a column of panels, each with one setting in a row: what it is, its present state, and one control. Show only what AgentMind really knows.
- **Page header:** one line, 52 px high, with the name of the page and the number of open sessions. It holds no search, filter or main button: those live in the sidebar.
- **One project:** a click on a project's name in the sidebar shows the board for that project alone. A click on Board shows all again.
- **Session page:** the shape that Codex and similar apps share, because people already know it. The conversation is a column of at most 620 px on the plain page, with the follow-up box at its foot. The person's messages are blue bubbles on the right; the agent's text has no box. What the agent did between two messages is one quiet line, "Worked for 4 min", which opens to the files it edited and its commits. The follow-up box names the agent, and the computer when it is another one.
- **Side panel:** to the right of the conversation, full height, with a thin line instead of a tray. It has two tabs, Changes and Commits, and one button hides it.
- **New task:** a page, not a dialog. One box in the middle, with the computer and the project on a tray above it and the agent inside it. Each is a menu that starts with the last choice.
- **Narrow window:** the sidebar folds to its strip first, then the changes take turns with the conversation.

## The panel

The panel holds one session on the board, and one section elsewhere. It follows the Panel component of Tallwatch, another product of the owner: a grey tray around one raised surface.

- The header, on the tray, says where: agent, project, another computer's name, and time.
- The raised surface says what: the title, and the one thing that matters now.
- The footer, on the tray, says what is next: a question, a waiting follow-up, or the size of the change. Leave it out when there is nothing to say.

Each column shows something else, because each needs something else from the person:

| Column | On the surface | In the footer |
|---|---|---|
| Needs you | What the agent asks | The kind of request, in blue |
| Working | What it is doing now | The next follow-up |
| Ready | Its last message | Files and lines changed |
| Finished | One panel with a plain row for each session | Nothing |

Show only what is known. Never fill a gap with invented text.

## What comes from Tallwatch

The owner's Tallwatch design system is the model for the whole app. It is built for the web in TypeScript, so we rebuild its shapes in Rust with the kit's controls and copy no code. Look there before you design something new: a second look for a solved problem is a mistake.

- **Fonts:** Geist for the interface and for numbers, Paper Mono only for code. Both ship in `crates/desktop/fonts` with their licenses. Numbers that change or line up use equal widths.
- **Agent icons:** one color, in quiet grey, always with the agent's name as tooltip. The files are in `crates/desktop/icons/agents`, from [Lobe Icons](https://github.com/lobehub/lobe-icons) (MIT). A file there does not mean that AgentMind can read that agent; `docs/agents.md` says which it can.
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

Quiet text and the bright blue of the dark look are the ones to watch, because panels put them on a grey tray. In the dark look, blue text on a tray is `#5b9bff`, since the usual `#2b7fff` is too dark there (4.0 to 1). In shadcn and Tallwatch, "accent" means the grey behind a hovered item. In AgentMind it means blue.
