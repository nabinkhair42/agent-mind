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

## Where we differ from shadcn

- Quiet text is darker in the light look, because shadcn's grey is hard to read on a hovered row.
- The dark look has two blues: a brighter one for links and focus, and a deeper one behind white button text.
- In shadcn, "accent" means the grey behind a hovered item. In AgentMind it means blue.
