# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Connecting computers nearby (issue 30) | none, merged | Built: "Look for computers" on Settings > Computers, tried between windows on one Mac. A security review found five points, and all are fixed. Next: the test on the real PC with its firewall, and the cases with many computers once more |
| First invites that worked only on the same network | none, merged | Finished: in ten runs all 40 invites worked, 20 of them from another network. Before, 4 of 20 from another network did |
| Test with many separate computers | none, merged | Finished: all cases pass, also a computer that slept for 20 minutes, a fifth of all packets lost, and the Mac beside the others. How to run them: `crates/engine/tests/many/README.md` |
| Speed of a team of ten | none, merged | Finished. The first reading of 5,000 sessions takes 58 to 71 s, against 74 s before the work on speed |
| Test between a Mac and a Windows PC | `windows-team` | The programs are being built again, because joining changed and the old pair does not fit the new app. Then the owner does [the test](../../docs/first-team-test.md) on the real PC |
| The window on Linux | none, merged | Builds, all tests pass and the pictures look right. The jump of 20 pixels in Sway comes from the UI kit and only with one special rule (issue 09). Left: a real Linux desktop, and a place for window buttons that a desktop puts at the left |
| Prompt box: follow-ups for an offline computer | none, merged | Finished: the box takes a follow-up while the other computer is offline, and says what waits, until when, and why nobody can take it. The next step has its own row |
| Prompt box: `@` files, `/` commands, `+`, order of the queue, as in drawing A | `prompt-engine`, `prompt-window` | Started on 25 December. Drawing A, because it is closest to Codex and the owner asked to go ahead with everything |
| Prompt box: model and effort, and sessions named with `@` (issue 31) | `models`, `prompt-engine`, `prompt-window` | Started. The owner calls the prompt box the most important component, so it goes first |
| What the agent did in a conversation (issue 32), and Copy below each answer | `window-polish` | Started. Two proposals come to the owner first |
| A package for the owner's Mac | none | Built from `d0a7db1` and checked with made-up data. It is the version before the new prompt box. The next one follows when that is merged |
| Search: each session once, a limit of lines for each, close to Tallwatch's command component | `search` | Started. The owner sees it in the next window |
| Session menu: mark as unread, fork, and Open in with real programs | `session-menu` | Started |
| A teammate's large changes load faster | `large-changes` | Started |
| Every page and state looked at again and corrected, also in a narrow window | `window-polish` | Started |
| Window buttons at the left on Linux | `linux-buttons` | Started. With a recommendation for what closing the window does on Windows and Linux |
| Many computers once more, then two computers that removed each other can connect again on purpose | `many-check`, `reconnect` | Started. A security review follows |
| Out of credit (issue 23), Kiro (16) and Antigravity (15) | none | The facts are there. Building starts when the queue work of `prompt-engine` is merged |
| Follow-ups that an agent accepts and never answers, in Copilot and Codex (issue 33) | none | Found by reading, not seen yet. Comes right after `prompt-engine` |

## Waits for the owner

- The first test between the Mac and the Windows PC, about 10 minutes: [first-team-test.md](../../docs/first-team-test.md). New programs are being built
- A private GitHub repository (issue 08)
- **One real prompt from the window to Claude Code.** Until now only stand-in agents were used. It needs the owner's yes, because it uses credit and reads real sessions on this Mac
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23). Recommended: by themselves when the agent named the time
- The interface as a whole. Packages for others wait for that; the owner gets one for their own Mac now

## Later

- One formatting style for all code, in a commit of its own (issue 06)
- Windows and Linux with real screens (issue 09)
- Kiro (issue 16), and Antigravity with a real conversation (issue 15)
- The AgentMind icon in the taskbar when the program runs on Windows and Linux, checked on real screens

## How work gets into `main`

1. Each piece of work has one branch and one checkout beside the project folder, and one owner.
2. When it is finished, its owner merges `main` into it and runs all tests and the lint.
3. The lead reads the change, merges it into `main` without committing, runs everything again, looks at the window, and only then commits the merge.
4. The branch and its checkout are removed at once.

With a GitHub repository, step 3 becomes a pull request with the same checks.
