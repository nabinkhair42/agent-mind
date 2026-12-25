# To-do list

One page with everything that is open, for the owner and for whoever leads. The lead updates it with every merge. Details are in `issues/`.

## In work

Work is joined in the branch `next` (`../new-feature-next`) first, tested there as a whole and looked at in the window, and then goes into `main`.

- **Joined on 25 December and in `main`:** `window-polish`, `session-menu`, `large-changes`, `linux-buttons`, `search`, `kiro`, `reconnect` (with `many-check`). All tests and the lint pass on macOS, and every page was looked at in dark, light and narrow with made-up data. Not tried: Linux and Windows.
- **Comes next, in this order:** `prompt-window` (holds `prompt-engine` and `models`), `thinking`, `live`, `follow-up-errors`, `codex-sessions`, `claude-sessions`.

| What | Branch | Next step |
|---|---|---|
| Connecting computers nearby (issue 30) | none, merged | Built: "Look for computers" on Settings > Computers, tried between windows on one Mac. A security review found five points, and all are fixed. Next: the test on the real PC with its firewall, and the cases with many computers once more |
| First invites that worked only on the same network | none, merged | Finished: in ten runs all 40 invites worked, 20 of them from another network. Before, 4 of 20 from another network did |
| Test with many separate computers | none, merged | Finished: all cases pass, also a computer that slept for 20 minutes, a fifth of all packets lost, and the Mac beside the others. How to run them: `crates/engine/tests/many/README.md` |
| Speed of a team of ten | none, merged | Finished. The first reading of 5,000 sessions takes 58 to 71 s, against 74 s before the work on speed |
| Test between a Mac and a Windows PC | none, merged | Both programs are built again from `5ef08d2`, and all 24 trial runs passed with the `.exe` in Wine. Next: the owner does [the test](../../docs/first-team-test.md) on the real PC. One join test failed once under heavy load; `many-check` finds out whether it is a real fault |
| The window on Linux | none, merged | Builds, all tests pass and the pictures look right. The jump of 20 pixels in Sway comes from the UI kit and only with one special rule (issue 09). Left: a real Linux desktop, and a place for window buttons that a desktop puts at the left |
| Prompt box: follow-ups for an offline computer | none, merged | Finished: the box takes a follow-up while the other computer is offline, and says what waits, until when, and why nobody can take it. The next step has its own row |
| Prompt box, engine: files, sessions, commands, order of the queue | `prompt-window` | Written and compiled, tests are being run |
| Prompt box, window, as in drawing A | `prompt-window` | Written. A strict reader found 17 faults, among them lost and doubled words; they are being corrected. Then pictures |
| Model and effort (issue 31) | `prompt-window` | Joined with the prompt box, compiled |
| What the agent did in a conversation (issue 32) | `thinking` | Written and tested. Left: sessions that are already in the graph, then pictures |
| A package for the owner's Mac | none | Built from `d0a7db1`. The next one follows when the follow-ups are joined |
| Search: each session once, at most three lines for each, and commands such as New task | none, merged | Left: its speed on 180,000 messages, against before |
| Session menu: mark as unread, fork, by keyboard, and Open in with real programs | none, merged | Left: one real try of Open in |
| A card beside a session in the sidebar, as in Codex (issue 36) | none, merged | Finished, with "14 more projects" |
| A teammate's large changes load faster | none, merged | Left: measure it between two real computers |
| Every page and state looked at again and corrected | none, merged | Finished, on 260 pictures. Left: two unlike lines in a change are marked word by word, because of the UI kit |
| Window buttons at the left on Linux | none, merged | Left: run its test and look at it on Linux |
| Many computers once more, then two computers that removed each other can connect again on purpose | none, merged | Finished after a security review. One rare gap after a lost answer is described in issue 30 |
| Out of credit (23) | `follow-up-errors` | Written, tests are being run |
| Kiro (16) | none, merged | Read only. Built from public facts: check one real session of each kind first |
| Antigravity: new tasks and follow-ups (15) | none | Read only for now |
| Follow-ups to Claude Code after one click, or without the mod where that is possible (issue 34) | `prompt-window`  | The research is finished: open sessions need the add-on, one click is enough, and no restart. The button is being written |
| Follow-ups and answers as smooth as in the agent itself: thinking, words as they come, time of a turn, also for sub-agents (issue 35) | `thinking`, `live` | The research is finished. Both are written and tested, and are read by somebody else before they join |
| Write to a finished session, and it goes on (issue 37) | `claude-sessions`, `codex-sessions`, `follow-up-errors` | Being written and tested. The wrong check that refused Codex sessions from a terminal is gone (`fbdeb87`) |
| What the same session showed better in Codex (issue 38) | `prompt-window`, `thinking` | Changes after a push and "14 more projects" are merged. Left: the time of a message |
| Follow-ups that an agent accepts and never answers, in Copilot and Codex (issue 33) | `follow-up-errors` | "Sent" now needs the agent's own record (`42bcb28`). Left: Copilot |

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
