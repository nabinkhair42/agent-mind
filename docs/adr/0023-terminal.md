# The terminal of a session is the person's own shell, drawn by AgentMind

A session's side panel has a tab "Terminal": the person's shell in the folder of the session. The crate `alacritty_terminal` runs the shell and keeps its screen, on every system. AgentMind draws that screen itself, with its own font and colors.

## How it behaves

- **Shells belong to a session**, only on the device that has the folder. The first starts when the tab is opened for the first time, any other with the plus button. All rules here hold for each of them.
- **It goes on** while other pages are open and while the window is closed. It ends with its own `exit`, with the cross of its tab, with "Delete session", before "Remove worktree", and with AgentMind.
- **It stays with the person.** Nothing of it is stored, put into the graph or shared, and no agent and no other device can read it or type into it. AgentMind types nothing by itself.
- **A program in it cannot fill the clipboard**, because the person could paste a command that they never saw. A click with Cmd or Ctrl opens web pages only.
- **On a Mac it is a login shell**, `$SHELL -l`. An app that the Dock starts does not have the folders of the person's programs otherwise.
- **Escape, Tab and Ctrl with a letter go to the shell** while it has the keyboard, although they do something else in the rest of the window. Cmd+J, or Ctrl+J on Windows and Linux, opens and leaves it.

## Considered options

- **Open the system's own terminal app only:** rejected. It leaves the page of the session, and every system has another one.
- **A terminal from the web in a web view:** rejected. The app has no web view.
- **`portable-pty` with a screen of our own:** rejected. The hard part is what the control signs mean, and that part is finished and tested in `alacritty_terminal`.
- **Let agents use it:** rejected. AgentMind is no harness, and the providers have shells of their own.

## Consequences

- What runs in a terminal ends when AgentMind quits.
- Bold text is not thicker, only brighter: the font has one weight.
- Signs that only a patched font has, such as those of some prompts, show as empty boxes.
