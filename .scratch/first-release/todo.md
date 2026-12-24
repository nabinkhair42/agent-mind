# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Engine that connects computers | `settings-engine` | The security fixes are done (7d085ee). In the last check, then merge together with Settings |
| Settings: Computers, Agents, General | `settings` | Joined with the engine, shows all five agents. Merge with it |
| Pin, archive and rename a session, and the menu on its title, as in Codex | `pin-archive` | Being built. Finished sessions leave the sidebar, the board keeps them |
| Settings, page "Data controls": the archived sessions with Unarchive, and where the data is, as in ChatGPT | `settings` | Starts as soon as `pin-archive` can be joined with it |
| Full names of projects on another computer | `settings-engine` | With the next change of the engine |
| Agents that a session starts (issue 20) | `session-agents` | Engine part done, drawings shown. The tab "Agents" is being built |
| Follow-ups that wait for an offline computer, up to 7 days | `settings-engine` | Built. Checked and merged with the engine; then the prompt box shows them |
| Test with many separate computers | `many-computers` | Passed with five. Running again on the fixed engine, then ten computers, then merge the script |
| Connecting computers nearby: they show up by name, both show six digits, the person confirms | research | How others do it, what is safe, and the design. Then built on the merged engine |
| The Claude Code mod needs version 2.1.333, not 2.1.292. AgentMind must say so when Claude Code is older | `mod-version` | Found by reading the code. Being fixed |
| Speed of a team of ten | `team-speed` | Built. A quiet team stays quiet: the bad number came from a sleeping Mac. Final numbers after the engine is merged |
| Test between a Mac and a Windows PC | `windows-team` | Build both programs from the approved engine |

## Waits for the owner

- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, when both programs are ready
- A private GitHub repository (issue 08)
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23)
- The interface as a whole. Packages wait for that.

## Later

- "Needs you" within about 2 seconds instead of up to 30: planned, comes after the engine is merged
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
