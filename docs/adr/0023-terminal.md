# The terminal of a session is the person's own shell, drawn by AgentMind

A session's side panel has a tab "Terminal": the person's shell in the folder of the session. The crate `alacritty_terminal` runs the shell and keeps its screen, on every system. AgentMind draws that screen itself, with its own font and colors.

## How it behaves

- **Shells belong to a session**, and run on the device that has the folder. The person's other device can show one: [decision 0035](0035-a-terminal-on-my-other-device.md). The first starts when the tab is opened for the first time, any other with the plus button. All rules here hold for each of them.
- **It goes on** while other pages are open and while the window is closed. It ends with its own `exit`, with the cross of its tab, with "Delete session", before "Remove worktree", and with AgentMind.
- **It stays with the person.** Nothing of it is stored, put into the graph or shared, and no agent and no teammate can read it or type into it. The one exception is the output of a command that the person ran with Run, below.
- **AgentMind types a command only after a click of the person**: "Run" at a block of code, "Answer in the terminal", and "Sign in". What runs is what stands in the block.
- **A program in it cannot fill the clipboard**, because the person could paste a command that they never saw. A click with Cmd or Ctrl opens web pages only.
- **On a Mac it is a login shell**, `$SHELL -l`. An app that the Dock starts does not have the folders of the person's programs otherwise.
- **Escape, Tab and Ctrl with a letter go to the shell** while it has the keyboard, although they do something else in the rest of the window. Cmd+J, or Ctrl+J on Windows and Linux, opens and leaves it.

## Run, and what the agent hears of it

The button Run stands at each block that is marked as a shell of the device it would run on. The text comes from an agent and is not trusted, so a block has no button when it holds a control sign, a character that nobody sees or a removed secret, when it was cut or is still being written, and when it shows what a command printed. A `$ ` or `> ` at the beginning is taken off.

- **One line runs at once, several wait for Enter.** They are pasted between the marks that a shell asks for (bracketed paste). A shell that asks for none would run the first line at once, so there the block says that it takes only one.
- **It goes behind an empty prompt only.** When a program runs in the open terminal or the person has typed something there, it gets a terminal of its own.
- **When it has ended, its result goes to the session as a follow-up of the person**, as in Claude's app: the command, the exit code and what it printed, marked as output and not as instructions. It holds at most the last 200 lines or 16 KB, passes the secret filter, and has no colors. Settings can switch that off. Then, and while a command goes on, "Send output" does it after a click.
- **Only that output leaves the terminal**, from where the command began to where the next prompt stands. What the person typed at a password prompt is not echoed, so it is not in it. A command that they typed themselves, or changed before Enter, is never told.
- **The shell itself says where that is.** AgentMind starts zsh, bash, fish and PowerShell with a few lines of its own beside the person's files, which it never changes (`crates/engine/src/shell/`). They print a sign that no terminal shows before a command and before each prompt, with the exit code. In it stands a random word that is taken out of the environment at once, so no file that is printed and no program that does not go looking for it can pretend that the command ended. For zsh `ZDOTDIR` leads to these lines first and back to the person's own files at once; bash reads them as `--init-file` and then what a login shell reads, without being one: `logout` does not work and `~/.bash_logout` is not read.
- **Any other shell says nothing**, and neither does one whose files start another shell. There nothing is sent by itself, "Send output" stands at the block from the start, and the output counts until the person's next Enter.

## Considered options

- **Open the system's own terminal app only:** rejected. It leaves the page of the session, and every system has another one.
- **A terminal from the web in a web view:** rejected. The app has no web view.
- **`portable-pty` with a screen of our own:** rejected. The hard part is what the control signs mean, and that part is finished and tested in `alacritty_terminal`.
- **Let agents use it:** rejected. AgentMind is no harness, and the providers have shells of their own. That a person hands one output to their session is something else.
- **The marks OSC 133, which some shells print anyway:** rejected. Any program can print them, also a shell on another computer behind `ssh`.
- **To ask the system which program has the terminal:** rejected. It says neither the exit code nor where the output begins.
- **Words behind the command, such as `; echo $?`:** rejected. The person would see and keep in their history what they never wrote.

## Consequences

- What runs in a terminal ends when AgentMind quits.
- Bold text is not thicker, only brighter: the font has one weight.
- Signs that only a patched font has, such as those of some prompts, show as empty boxes.
