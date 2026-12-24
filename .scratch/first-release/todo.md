# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

| What | Branch | Next step |
|---|---|---|
| Connecting computers nearby (issue 30) | none, merged | Built: "Look for computers" on Settings > Computers, tried between windows on one Mac. A security review found five points, and all are fixed. Next: the test on the real PC with its firewall, and the cases with many computers once more |
| First invites that worked only on the same network | none, merged | Finished: in ten runs all 40 invites worked, 20 of them from another network. Before, 4 of 20 from another network did |
| Test with many separate computers | none, merged | Finished: all cases pass, also a computer that slept for 20 minutes, a fifth of all packets lost, and the Mac beside the others. How to run them: `crates/engine/tests/many/README.md` |
| Speed of a team of ten | none, merged | Finished. The first reading of 5,000 sessions takes 58 to 71 s, against 74 s before the work on speed |
| Test between a Mac and a Windows PC | `windows-team` | Both programs are built from `c7790a1` with the corrected invites, and every step but sleep passed in Wine on the Mac. Next: the owner does [the test](../../docs/first-team-test.md) on the real PC |
| The window on Linux | none, merged | Builds, all tests pass and the pictures look right. The jump of 20 pixels in Sway comes from the UI kit and only with one special rule (issue 09). Left: a real Linux desktop, and a place for window buttons that a desktop puts at the left |
| Prompt box: follow-ups for an offline computer | none, merged | Finished: the box takes a follow-up while the other computer is offline, and says what waits, until when, and why nobody can take it. Drawing A or B comes after the owner's choice |

## Waits for the owner

- Prompt box: drawing A or B, and what comes first (`@` files, order of the queue, `/` commands, pictures)
- The first test between the Mac and the Windows PC, about 10 minutes: [first-team-test.md](../../docs/first-team-test.md). The new programs are ready in `.local/first-team-test/`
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
