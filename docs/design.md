# How AgentMind looks

Almost black and white, in the manner of Vercel and Linear. Blue is the only accent. The colors come from the neutral and blue themes of [shadcn/ui](https://ui.shadcn.com/docs/theming).

All values live in `crates/desktop/src/theme.rs`. Change them there and nowhere else.

## Rules

- Offer three looks on macOS, Windows and Linux: System, Light and Dark. System is the default and follows the computer while the app is open. Design and check every screen in both light and dark.
- Use blue for the main action, focus, links and the marker of the current selection. Hovered and selected rows are grey.
- Use red and green only for errors and diffs. Never let color be the only sign of something.
- Separate things with space and thin lines. No shadows, no boxes inside boxes.
- Use few text sizes. Weight and grey show what matters most.
- Text needs a contrast of at least 4.5 to 1, in light and in dark, also on hovered and selected rows.
- Nothing jumps: a secret's bar, a count or a loading state never changes the height of its row.

## Where we differ from shadcn

- Quiet text is darker in the light look, because shadcn's grey is hard to read on a hovered row.
- The dark look has two blues: a brighter one for links and focus, and a deeper one behind white button text.
- In shadcn, "accent" means the grey behind a hovered item. In AgentMind it means blue.
