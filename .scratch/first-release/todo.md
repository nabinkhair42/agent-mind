# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Split the large file of the connection, `crates/sync/src/lib.rs` | `settings-engine` | Starts now, as the invites are corrected |
| Connecting computers nearby (issue 30) | none yet | The design is ready and was checked for safety. Two decisions of the owner, then a test of the Windows firewall, then building |
| First invites that worked only on the same network | `settings-engine` | Corrected, in `main`. Left: ten more runs with separate computers, and new programs for the Mac and Windows test |
| Test with many separate computers | `many-computers` | The other cases run on the newest `main`: bad network, lost answers, removals, a computer that sleeps, and the Mac beside the others. Then the invites again, with the correction. Then into `main` |
| Speed of a team of ten | `team-speed` | In `main`. The numbers are in issue 05. Left: one measurement of the first reading of 5,000 sessions, on a quiet Mac |
| Test between a Mac and a Windows PC | `windows-team` | In `main`. Both programs are built from `7b3a7a7`, and every step but sleep passed in Wine on the Mac. Next: the owner does [the test](../../docs/first-team-test.md) on the real PC |
| The window on Linux | `linux-window` | Both corrections (header above the side panel, cut-off time in Search) are in `main`, checked on a Mac. Left: build, tests and pictures on Linux with the newest `main`, and a jump of 20 pixels in Sway |
| Prompt box: show follow-ups that wait for an offline computer | none yet | The engine has them. Comes with drawing A or B |

## Waits for the owner

- Connecting nearby: visible only after a button "Look for computers" (recommended), or as soon as the card is shown? May two teams become one this way (recommended: not in the first version)?
- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, about 10 minutes: [first-team-test.md](../../docs/first-team-test.md). Both programs are ready
- A private GitHub repository (issue 08)
- **One real prompt from the window to Claude Code.** Until now only stand-in agents were used. It needs the owner's yes, because it uses credit and reads real sessions on this Mac
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23)
- Search: each session once with its provider's icon, and what was found below it. A trial with pictures is ready
- The interface as a whole. Packages wait for that.

## Later

- A teammate's changes are read one file at a time, so a large change loads slowly there
- One formatting style for all code, in a commit of its own (issue 06)
- Windows and Linux with real screens (issue 09)
- From the Codex menu on a session: mark as unread, and fork, which needs a function of each agent
- Kiro (issue 16), and Antigravity with a real conversation (issue 15)
- The AgentMind icon in the taskbar when the program runs on Windows and Linux, checked on real screens

## How work gets into `main`

1. Each piece of work has one branch and one checkout beside the project folder, and one owner.
2. When it is finished, its owner merges `main` into it and runs all tests and the lint.
3. The lead reads the change, merges it into `main` without committing, runs everything again, looks at the window, and only then commits the merge.
4. The branch and its checkout are removed at once.

With a GitHub repository, step 3 becomes a pull request with the same checks.
