# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Engine that connects computers | `settings-engine` | Last security check, then merge together with Settings |
| Settings: Computers, Agents, General | `settings` | Joined with the engine, shows all five agents. Merge with it |
| Right sidebar, step two: file column, full width | `side-panel` | Its helper finishes two files, then test and merge |
| Marks along the conversation | `conversation-marks` | Works and looks right. Very long sessions, keyboard and tests are left |
| Full names of projects on another computer | `settings-engine` | With the next change of the engine |
| Agents that a session starts (issue 20) | `session-agents` | Join with `main`, drawings for the owner |
| Follow-ups that wait for an offline computer, up to 7 days | `settings-engine` | After the merge of the engine |
| Test with many separate computers | `many-computers` | Passes with five. Ten computers are next, then merge the script |
| Speed of a team of ten | `team-speed` | Built. Needs 30 minutes without other builds for its numbers |
| Test between a Mac and a Windows PC | `windows-team` | Build both programs from the approved engine |

## Waits for the owner

- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, when both programs are ready
- A private GitHub repository (issue 08)
- Installing the mod in Claude Code, which changes its settings (issue 07)
- When a session gets credit again: send waiting follow-ups by themselves, or after a click (issue 23)
- Finding computers on the same network without internet: it would show everybody there that AgentMind runs
- The interface as a whole. Packages wait for that.

## Later

- One formatting style for all code, in a commit of its own (issue 06)
- Follow-ups from the window to a real session, tried with the owner
- Windows and Linux with real screens (issue 09)
- Kiro (issue 16), and Antigravity with a real conversation (issue 15)
- The AgentMind mark inside the window

## How work gets into `main`

1. Each piece of work has one branch and one checkout beside the project folder, and one owner.
2. When it is finished, its owner merges `main` into it and runs all tests and the lint.
3. The lead reads the change, merges it into `main` without committing, runs everything again, looks at the window, and only then commits the merge.
4. The branch and its checkout are removed at once.

With a GitHub repository, step 3 becomes a pull request with the same checks.
