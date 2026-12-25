# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

Work is joined in the branch `next` (`../new-feature-next`) first, tested there as a whole and looked at in the window, and then goes into `main`.

- **Joined on 25 December and in `main`:** `window-polish`, `session-menu`, `large-changes`, `linux-buttons`, `search`, `kiro`, `reconnect` (with `many-check`), `prompt-window` (with `prompt-engine` and `models`), `follow-up-errors`, `thinking`, `live`, `claude-sessions` (with `codex-sessions`). All tests and the lint pass on macOS, and every page was looked at in dark, light and narrow with made-up data. Not tried: Linux and Windows.
- **Now:** the owner tested both apps on one network. What they found is in issue 39, split into six branches. `windows-team` stays for building on Windows.

| What | Branch | Next step |
|---|---|---|
| Steps and agents of a session on another computer (issue 39) | none, merged | A running session there shows its steps as they come. Steps have plain names, and a command, search or started agent opens to its result. Both computers need the new AgentMind. Left: try it between the Mac and the PC; steps of OpenCode, Antigravity and Kiro do not open |
| Another model and strength in a session that exists, and the menu with strengths, also on New task | none, merged | Built. Tried with stand-ins only. Left, by hand: one real follow-up with another model for each agent, first of all Codex's experimental request; a screen reader |
| Sessions of Cursor (issue 41) | `cursor` | In work |
| What the reviewers found in the window | none, merged | Finished: commits of a session whose folder is gone; what the agent asks; the first start; Open folder for a task; errors in red; the window comes back where it was. Left, by hand: Windows, two screens, the folder dialog |
| What the reviewers found in the engine | none, merged | Sessions follow their project when it gets a git remote; a new repository is noticed; the words of a delivered follow-up are deleted; a finished Claude Code session without its transcript says so; folders with spaces and Git Bash paths. Left: try Git Bash on Windows; a project pinned under its old name loses the pin |
| Tokens used (issue 40) | none, merged | A ring in the prompt box with a card, and Settings > Usage. Left: compare one real session of each agent; the owner's picture of T3 can still change the card |
| Finding, disconnecting and reconnecting computers (issue 39) | none, merged | Built: AgentMind looks on every network in two ways at once, and one open firewall should be enough. Not proven between the real Mac and PC. When it fails, `finding.log` from both computers says why |
| A running session as it happens, thinking and steps (issue 39) | none, merged | Finished. Every step shows within half a second, also without the add-on. Left, by hand: real agents, the moving star, less motion. The owner decides whether a teammate's session shows its steps too |
| Link cards, files, tables and pictures in a session (issue 39) | none, merged | Finished. Tried with a stand-in for `gh` only. Left: one real pull request, and opening a file in VS Code |
| Buttons, badges, toasts and skeletons (issue 39) | none, merged | Finished. Left, by hand: a toast that closes by itself, less motion, a screen reader, Windows |
| Menu bar, version and updates (issue 39) | none, merged | Finished. Left: every menu by hand, also with the window closed; a new version over a running one; Windows. The owner decides where new versions come from and who keeps the key; until then nothing is looked for |
| Pictures that a person attached to a message (issue 39) | none, merged | Finished for Claude Code, Codex, OpenCode and Copilot. Looked at with a made-up Claude Code session. Left, by hand: real pictures from each agent |
| Pictures and files in the prompt box | none, merged | Finished for this computer, with stand-ins only. Left, by hand: one picture to each agent, pasting and dropping on each system, and Claude Code's question in a session that was opened in a terminal. Not built: pictures for a session on another computer |
| The foot of the sidebar, and pinned projects (issue 39) | none | Finished: a menu of this computer, a button for Settings and one for new versions. Left: the owner says what else the menu should hold; the blue dot of a found version was not looked at |
| The window that installs the Mac app (issue 39) | none, merged | Finished: app at the left, an arrow, Applications at the right. Looked at in Finder in dark; the picture is light in both looks, because Finder writes the names in black |
| Notices out of the prompt box, and worktrees (issue 39) | none, merged | Finished. Left: a real agent in a new worktree, above all whether Codex may write there, and both dialogs by hand. The owner decides whether "Bring work back" stays as uncommitted changes |
| `#` names a session, with a search, and a better list (issue 39) | none, merged | Finished. Left, by hand: a real paste, typing speed with very many messages, Windows. The agent of a teammate's finished session is now sent along, so both computers need 0.2.0 for the right icon |
| Connecting computers nearby (issue 30) | none, merged | Built: "Look for computers" on Settings > Computers, tried between windows on one Mac. A security review found five points, and all are fixed. Since 25 December a typed code replaces comparing digits: it works in the tests, and was not tried between the real computers. Next: the test on the real PC with its firewall, and the cases with many computers once more |
| First invites that worked only on the same network | none, merged | Finished: in ten runs all 40 invites worked, 20 of them from another network. Before, 4 of 20 from another network did |
| Test with many separate computers | none, merged | Finished: all cases pass, also a computer that slept for 20 minutes, a fifth of all packets lost, and the Mac beside the others. How to run them: `crates/engine/tests/many/README.md` |
| Speed of a team of ten | none, merged | Finished. The first reading of 5,000 sessions takes 58 to 71 s, against 74 s before the work on speed |
| Test between a Mac and a Windows PC | none, merged | The whole app now builds for Windows on the Mac, with its window. In Wine it starts, reads sessions, compiles its shaders and creates the window, but Wine on a Mac cannot show it. All 24 trial runs of the command passed with the `.exe` of `5ef08d2`. Next: the owner opens the app on the real PC and does [the test](../../docs/first-team-test.md). One join test failed once under heavy load; `many-check` finds out whether it is a real fault |
| The window on Linux | none, merged | Builds, all tests pass and the pictures look right. The jump of 20 pixels in Sway comes from the UI kit and only with one special rule (issue 09). Left: a real Linux desktop, and a place for window buttons that a desktop puts at the left |
| Prompt box: follow-ups for an offline computer | none, merged | Finished: the box takes a follow-up while the other computer is offline, and says what waits, until when, and why nobody can take it. The next step has its own row |
| Prompt box, engine: files, sessions, commands, order of the queue | none, merged | Finished. Tried between the window and a made-up OpenCode server |
| Prompt box, window, as in drawing A | none, merged | Finished: 17 faults found by a strict reader are corrected. Left: dragging rows and "Open VS Code" were not tried; the last row of a long `@` list is slightly cut |
| Model and effort (issue 31) | none, merged | Finished for New task. In an open session both are only shown |
| What the agent did in a conversation (issue 32) | none, merged | Finished: thoughts and steps open from one quiet line, also in sessions from before. They are read from the agent's transcript when somebody opens the line |
| A package for the owner's Mac | none | Built with everything joined on 25 December, in `.local/builds/` beside the one for Windows. `check.sh` passed: the window shows after 0.3 s |
| Search: each session once, at most three lines for each, and commands such as New task | none, merged | Left: its speed on 180,000 messages, against before |
| Session menu: mark as unread, fork, by keyboard, and Open in with real programs | none, merged | Left: one real try of Open in |
| A card beside a session in the sidebar, as in Codex (issue 36) | none, merged | Finished, with "14 more projects" |
| Sidebar: finished chats show too, "Show more" in a project, and the row of the other projects moves to the end when opened | none, merged | Finished. Asked for by the owner on 25 December, with the add-on's button at the right |
| Prompt box: chips for files and sessions, colors for Markdown and code, a block for pasted code | none, merged | Finished. Asked for by the owner on 25 December |
| Buttons as large as Tallwatch's: 32 px, 28 px in a row, icons 16 px | none, merged | Finished |
| A teammate's large changes load faster | none, merged | Left: measure it between two real computers |
| Every page and state looked at again and corrected | none, merged | Finished, on 260 pictures. Left: two unlike lines in a change are marked word by word, because of the UI kit |
| Window buttons at the left on Linux | none, merged | Left: run its test and look at it on Linux |
| Many computers once more, then two computers that removed each other can connect again on purpose | none, merged | Finished after a security review. One rare gap after a lost answer is described in issue 30 |
| Out of credit (23) | none, merged | The card says "Out of credit until 14:05". The queue goes on by itself one minute after the time the agent named, else after a click. The names of the errors come from public source, not from a real limit |
| Kiro (16) | none, merged | Read only. Built from public facts: check one real session of each kind first |
| Antigravity: new tasks and follow-ups (15) | none | Read only for now |
| Follow-ups to Claude Code after one click, or without the mod where that is possible (issue 34) | none, merged | The button "Add it" is there. Tried with a stand-in for Claude Code only |
| Follow-ups and answers as smooth as in the agent itself: thinking, words as they come, time of a turn, also for sub-agents (issue 35) | none, merged | Built and tried with stand-ins: thinking, the time of a turn, words as they come, and live sub-agents. Left: a real answer in the open window |
| Write to a finished session, and it goes on (issue 37) | none, merged | Built for Claude Code, Codex, OpenCode and Copilot in VS Code, and read for security. Tried with stand-ins and stand-in models only. A teammate's follow-up starts a finished session only in Claude Code, and in Codex with known limited rights: the owner decides whether that stays so |
| What the same session showed better in Codex (issue 38) | none, merged | Finished |
| Follow-ups that an agent accepts and never answers, in Copilot and Codex (issue 33) | none, merged | "Sent" needs the agent's own record. A message whose record can never be read waits for up to 7 days, and only the log says why |

**A branch goes into `main` when its work is finished:** all tests and the lint pass, and somebody has looked at the window. The owner asked for exactly that on 25 December.

## Waits for the owner

- The first test between the Mac and the Windows PC, about 20 minutes: [first-team-test.md](../../docs/first-team-test.md). Both apps are in `.local/builds/`
- A private GitHub repository (issue 08)
- **One real prompt from the window to Claude Code.** Until now only stand-in agents were used. It needs the owner's yes, because it uses credit and reads real sessions on this Mac
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23). Recommended: by themselves when the agent named the time
- The interface as a whole. Packages for others wait for that; the owner gets one for their own Mac now

## Later

- One formatting style for all code, in a commit of its own (issue 06)
- On Windows and Linux AgentMind goes on in the tray when its window is closed, as Codex does on Windows, and quits where no tray icon shows. It needs the crate `tray-icon` (issue 18)
- Windows and Linux with real screens (issue 09)
- Kiro (issue 16) and Antigravity (issue 15) with real conversations
- The AgentMind icon in the taskbar when the program runs on Windows and Linux, checked on real screens

## How work gets into `main`

1. Each piece of work has one branch and one checkout beside the project folder, and one owner.
2. When it is finished, its owner merges `main` into it and runs all tests and the lint.
3. The lead reads the change, merges it into `main` without committing, runs everything again, looks at the window, and only then commits the merge.
4. The branch and its checkout are removed at once.

With a GitHub repository, step 3 becomes a pull request with the same checks.
