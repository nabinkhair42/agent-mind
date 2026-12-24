# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Settings > Data controls: Import from every agent | `settings` | The archive is in `main`. Import is written. Its tests, pictures and a speed check are left |
| AgentMind says so when Claude Code is older than 2.1.333, which the mod needs | `mod-version` | Joined with the new engine. Build, tests, then merge |
| Smaller points from the last safety check of the engine (issue 24) | `settings-engine` | Finished, tested and read by a second reader. Merge, then five small follow-ups that are written but not built. Then the large file of the connection is split |
| "Needs you" within about 2 seconds instead of up to 30 | `needs-you` | Written. Comes after `mod-version` |
| Connecting computers nearby (issue 30) | none yet | The design is ready and was checked for safety. Two decisions of the owner, then a test of the Windows firewall, then building |
| Test with many separate computers | `many-computers` | One fault: with a relay but without an address server, some invites do not work. The cause is suspected, not proven. Left: some cases on the new engine, a computer that sleeps, and the Mac beside the others |
| Speed of a team of ten | `team-speed` | Final numbers on the merged engine |
| Test between a Mac and a Windows PC | `windows-team` | One connection test failed on a very busy Mac. Repeat it, then build both programs |
| The window on Linux | `linux-window` | It opens on three desktops. The header above the side panel and the cut-off time in Search are being corrected |
| Prompt box: show follow-ups that wait for an offline computer | none yet | The engine has them. Comes with drawing A or B |

## Waits for the owner

- Connecting nearby: visible only after a button "Look for computers" (recommended), or as soon as the card is shown? May two teams become one this way (recommended: not in the first version)?
- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, when both programs are ready
- A private GitHub repository (issue 08)
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23)
- The interface as a whole. Packages wait for that.

## Later

- A teammate's changes are read one file at a time, so a large change loads slowly there
- One formatting style for all code, in a commit of its own (issue 06)
- Follow-ups from the window to a real session, tried with the owner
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
