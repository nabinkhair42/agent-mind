# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Pin, archive and rename a session, and the menu on its title, as in Codex | `pin-archive` | Built, pictures are good. Last tests, then merge. Finished sessions leave the sidebar, the board keeps them |
| Smaller points from the last safety check of the engine (issue 24) | `settings-engine` | Being built. Then the large file of the connection is split |
| Settings, page "Data controls": Import from every agent, the archived sessions with Unarchive, and where the data is | `settings` | The archive and the data folder are built. Import is being built |
| Test with many separate computers | `many-computers` | Ten computers, lost messages, cut lines and restarts all pass. Left: a computer that sleeps, and the Mac beside the others |
| Connecting computers nearby (issue 30) | none yet | The design is ready. Waits for two decisions of the owner and a safety check |
| The Claude Code mod needs version 2.1.333, not 2.1.292. AgentMind must say so when Claude Code is older | `mod-version` | Checked. To be joined with the new engine, then merge |
| Speed of a team of ten | `team-speed` | A quiet team stays quiet. Final numbers on the merged engine |
| Test between a Mac and a Windows PC | `windows-team` | The engine is merged, so both programs can be built |
| Prompt box: show follow-ups that wait for an offline computer | none yet | The engine has them. Comes with drawing A or B |

## Waits for the owner

- Connecting nearby: is a computer visible as soon as the card is shown, or after one more button? May two teams become one this way?
- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, when both programs are ready
- A private GitHub repository (issue 08)
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23)
- The interface as a whole. Packages wait for that.

## Later

- "Needs you" within about 2 seconds instead of up to 30: planned, comes after `mod-version`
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
