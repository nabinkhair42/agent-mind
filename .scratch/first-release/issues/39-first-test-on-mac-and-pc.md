# 39: What the owner found in the first test on the Mac and the PC

**What to build:** Everything the owner said on a call and in pictures on 25 December 2026, after the first test of both apps on one network.

**Blocked by:** None (can start immediately)

**Status:** claimed

The list comes from a call, so single words can be misheard. Where a point is unclear, do what Codex does and name the choice in the report.

## Computers (`connections`)

- [ ] "Look for computers" finds the PC on the same network. It found nothing, while the invite worked at once
- [x] The text shown when nothing is found is short
- [x] Two separate actions: "Disconnect" breaks the connection and can be undone with "Reconnect"; "Remove" deletes the computer from the list
- [x] The board and the sidebar follow at once when a computer is disconnected, connected again or removed
- [x] The changes of a session on such a computer say in few words why they cannot be read, and no button there does nothing

**Finding, 25 December 2026.** Why both sides found nothing is not proved. The old code sent only on the one network that the system chose. On a PC with virtual machines or a VPN that can be the wrong one, and then neither side sees the other. A firewall alone does not explain it, because the Mac would still have heard the PC. Now AgentMind looks on every network and in a second way, and one open firewall is enough: [ADR 0004](../../../docs/adr/0004-direct-team-sync.md#computers-on-the-same-network).

To try by hand, with the same new version on both:

1. **Look for computers** on both. Each shows the other within 20 seconds. If Windows Firewall asks, choose **Allow**, and write down whether it asked.
2. **Connect** on the Mac, **Compare** on the PC, compare the digits, **They match** on both.
3. On the Mac: **…** > **Disconnect** beside the PC. Its sessions leave the board and the sidebar on both. Then **Reconnect**: they come back without an invite.
4. Open a session of the PC on the Mac, disconnect the PC in Settings and go back: Changes says why, with **Reconnect**.
5. **…** > **Remove**. The PC leaves the list. Then rows 1 and 2 again, but press **Connect** on the PC.

If row 1 finds nothing: wait 20 seconds, then send `finding.log` from both computers. Settings > Import shows the folder it is in. It names the networks, such as "Wi-Fi", and has no names of computers and no keys. The next look replaces it.

## A running session (`live-session`)

- [ ] A running Claude Code session shows what it does as it happens. The owner saw only "Working · 1 min"
- [ ] While the agent thinks, an animated mark and the changing words stand at the top of the steps, as in Claude
- [ ] The steps learn from the traces of Tallwatch and from Claude, which the owner likes better than those of Codex

## What is written in a session (`rich-text`)

- [ ] A card for a link: for a pull request its title, repository and number, author, age, lines, files and state
- [ ] Files and links in the text are easy to see and can be opened
- [ ] Tables and pictures look clean

## Parts of the window (`parts`)

- [ ] Every button that starts something shows that it runs, that it is done or that it failed. "Import again" shows nothing
- [ ] Buttons, badges and their colors follow Tallwatch
- [ ] Toasts: running, done, failed, and an action where one helps
- [ ] Skeletons where something loads

## The app itself (`app-menu`)

- [ ] The menu bar on a Mac has what a Mac app has: File, Edit, View, Window, as Codex does. It had only Settings and Quit
- [ ] The version can be seen, "Check for updates" exists, and installing a newer version replaces the old one on both systems. Where updates come from waits for the owner (issue 08)

## Prompt box and worktrees (`worktrees`)

- [ ] Notices such as "The AgentMind add-on has not started in this session yet…" do not stand in the prompt box
- [ ] Worktrees: work out from Codex what is missing, then build it

## The title of an open session (`next`)

- [ ] Its box is as wide as the title, up to a largest width. A short title left an empty space in a box of a fixed width

Linux is not tested for now. It must still build.
