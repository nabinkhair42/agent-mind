# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

Since 25 December, on the owner's word: finish the source of every branch first, and build when the Mac has power. Nothing gets into `main` before one round of builds, tests and pictures has run.

Finished source is joined in the branch `next` (`../new-feature-next`), so that one round is enough for all. State:

| Joined in `next` | Being finished | Joins last |
|---|---|---|
| `window-polish`, `session-menu`, `large-changes`, `linux-buttons`, `search`, `kiro` | `prompt-window` (holds `prompt-engine` and `models`), `follow-up-errors`, `claude-sessions`, `codex-sessions`, `thinking`, `live` | `reconnect` (holds `many-check`), after its security review |

| What | Branch | Next step |
|---|---|---|
| Connecting computers nearby (issue 30) | none, merged | Built: "Look for computers" on Settings > Computers, tried between windows on one Mac. A security review found five points, and all are fixed. Next: the test on the real PC with its firewall, and the cases with many computers once more |
| First invites that worked only on the same network | none, merged | Finished: in ten runs all 40 invites worked, 20 of them from another network. Before, 4 of 20 from another network did |
| Test with many separate computers | none, merged | Finished: all cases pass, also a computer that slept for 20 minutes, a fifth of all packets lost, and the Mac beside the others. How to run them: `crates/engine/tests/many/README.md` |
| Speed of a team of ten | none, merged | Finished. The first reading of 5,000 sessions takes 58 to 71 s, against 74 s before the work on speed |
| Test between a Mac and a Windows PC | none, merged | Both programs are built again from `5ef08d2`, and all 24 trial runs passed with the `.exe` in Wine. Next: the owner does [the test](../../docs/first-team-test.md) on the real PC. One join test failed once under heavy load; `many-check` finds out whether it is a real fault |
| The window on Linux | none, merged | Builds, all tests pass and the pictures look right. The jump of 20 pixels in Sway comes from the UI kit and only with one special rule (issue 09). Left: a real Linux desktop, and a place for window buttons that a desktop puts at the left |
| Prompt box: follow-ups for an offline computer | none, merged | Finished: the box takes a follow-up while the other computer is offline, and says what waits, until when, and why nobody can take it. The next step has its own row |
| Prompt box, engine: files, sessions, commands, order of the queue | `prompt-engine` | Written and committed. It compiles; its tests have not run |
| Prompt box, window, as in drawing A | `prompt-window` | Icons in the lists, `@`, and agent, model and effort are written, not compiled. Then `+`, the order of the queue, `/` |
| Model and effort (issue 31) | `models` | Written and committed. Not compiled, no tests yet |
| What the agent did in a conversation (issue 32) | `thinking` | Decided: one line, as in Codex. Being written |
| A package for the owner's Mac | none | Built from `d0a7db1` and checked with made-up data. It is the version before the new prompt box. The next one follows when that is merged |
| Search: each session once, at most three lines for each, and commands such as New task | `search` | Source finished (`24a5422`), not compiled. Open: its speed on 180,000 messages, against before |
| Session menu: mark as unread, fork, by keyboard, and Open in with real programs | `session-menu` | Written and committed, also the correction that VS Code always opens a folder in a window of its own (`0fcfadf`, not compiled). Tests of the first part passed; pictures and the one real try of Open in are missing |
| A card beside a session in the sidebar, as in Codex (issue 36) | `session-menu` | Source finished (`2485eca`), with "14 more projects" (`ee6cfdb`) and the sidebar that could stay empty after launch (issue 25, `129701f`). Not compiled. First picture: the card at the lowest row and in a narrow window |
| A teammate's large changes load faster | `large-changes` | The cause is found: the list of all changed files was made again for every single file. The correction is written, and will be measured against two other versions |
| Every page and state looked at again and corrected | `window-polish` | Source finished and committed on 25 December: eight faults corrected, Copy below answers, agent icons, menus. Not compiled. Next: tests, pictures of all pages, above all Copy and code with a hidden secret |
| Window buttons at the left on Linux | `linux-buttons` | Source finished (`82baeee`). An earlier build of nearly the same code looked right on Linux. The new test and the comparison on the Mac are open |
| Many computers once more, then two computers that removed each other can connect again on purpose | `many-check`, `reconnect` | All 20 cases with separate computers passed on `5ef08d2`, with up to ten of them; not run: 20 minutes of sleep, and lost packets. Two faults corrected in `9375a3f`: a computer removed during its first sync took its old team along, and one that called too early after an invite stayed out. Written, not compiled: the three findings from the PC programs. `reconnect` is a draft, and gets a security review by reading |
| Out of credit (23) | `follow-up-errors` | Being written |
| Kiro (16) | `kiro` | Source finished (`15cdd76`), read only, not compiled. Built from public facts: check one real session of each kind first |
| Antigravity: new tasks and follow-ups (15) | none | Read only for now |
| Follow-ups to Claude Code after one click, or without the mod where that is possible (issue 34) | `prompt-window`  | The research is finished: open sessions need the add-on, one click is enough, and no restart. The button is being written |
| Follow-ups and answers as smooth as in the agent itself: thinking, words as they come, time of a turn, also for sub-agents (issue 35) | `thinking`, `live` | The first real follow-ups, to Copilot in VS Code, worked but did not feel smooth. Six helpers do the research for every agent; then a plan for the owner |
| Write to a finished session, and it goes on (issue 37) | `claude-sessions`, `codex-sessions`, `follow-up-errors` | The research is finished and shows that it works for Claude Code, Codex, OpenCode and Copilot in VS Code. Being written. Codex sessions from a terminal are refused today through a wrong check; that goes too |
| What the same session showed better in Codex: changes after a push, empty projects in the sidebar, time of a message (issue 38) | `large-changes`, `session-menu`, `prompt-window`, `thinking` | Found on two pictures of the owner. The changes after a push (`6e5cfb9`) and the row "14 more projects" (`ee6cfdb`) are written, not compiled. The time of a message is being written |
| Follow-ups that an agent accepts and never answers, in Copilot and Codex (issue 33) | `follow-up-errors` | Found by reading, not seen yet. Being written |

**Why so much is written and not tested:** on 25 December the Mac was short of memory and power. All builds are on hold; the next one is a single round on `next`. The scripts and the rules for the helpers are kept in `.local/lead/round/` on the owner's Mac.

**A branch goes into `main` when its work is finished:** all tests and the lint pass, and somebody has looked at the window. The owner asked for exactly that on 25 December.

## Waits for the owner

- The first test between the Mac and the Windows PC, about 20 minutes: [first-team-test.md](../../docs/first-team-test.md). The programs are in `.local/first-team-test/`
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
