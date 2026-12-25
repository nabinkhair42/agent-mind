# 39: What the owner found in the first test on the Mac and the PC

**What to build:** Everything the owner said on a call and in pictures on 25 December 2026, after the first test of both apps on one network.

**Blocked by:** None (can start immediately)

**Status:** claimed

The list comes from a call, so single words can be misheard. Where a point is unclear, do what Codex does and name the choice in the report.

## Computers (`connections`)

- [x] "Look for computers" finds the PC on the same network. It found nothing, while the invite worked at once. With 0.2.0 the owner sees the other computer
- [x] The words for connecting say what to do. "Compare" and "They match" were not understood. Now one computer shows a code, and it is typed on the other
- [x] The text shown when nothing is found is short
- [x] Two separate actions: "Disconnect" breaks the connection and can be undone with "Reconnect"; "Remove" deletes the computer from the list
- [x] The board and the sidebar follow at once when a computer is disconnected, connected again or removed
- [x] The changes of a session on such a computer say in few words why they cannot be read, and no button there does nothing

**Finding, 25 December 2026.** Why both sides found nothing is not proved. The old code sent only on the one network that the system chose. On a PC with virtual machines or a VPN that can be the wrong one, and then neither side sees the other. A firewall alone does not explain it, because the Mac would still have heard the PC. Now AgentMind looks on every network and in a second way, and one open firewall is enough: [ADR 0004](../../../docs/adr/0004-direct-team-sync.md#computers-on-the-same-network).

To try by hand, with the same new version on both:

1. **Look for computers** on both. Each shows the other within 20 seconds. If Windows Firewall asks, choose **Allow**, and write down whether it asked.
2. **Connect** on the Mac, then type the code that the PC shows.
3. On the Mac: **…** > **Disconnect** beside the PC. Its sessions leave the board and the sidebar on both. Then **Reconnect**: they come back without an invite.
4. Open a session of the PC on the Mac, disconnect the PC in Settings and go back: Changes says why, with **Reconnect**.
5. **…** > **Remove**. The PC leaves the list. Then rows 1 and 2 again, but press **Connect** on the PC.

If row 1 finds nothing: wait 20 seconds, then send `finding.log` from both computers. Settings > Import shows the folder it is in. It names the networks, such as "Wi-Fi", and has no names of computers and no keys. The next look replaces it.

## A running session (`live-session`)

- [x] A running Claude Code session shows what it does as it happens. The owner saw only "Working · 1 min"
- [x] While the agent thinks, an animated mark and the changing words stand at the top of the steps, as in Claude
- [x] A session on another computer of the team shows its steps too, live and later, and so do its sub-agents
- [x] The steps learn from the traces of Tallwatch and from Claude, which the owner likes better than those of Codex

Tried with made-up transcripts and stand-in agents on macOS only. That the mark moves was read in the code and not seen on a screen.

## What is written in a session (`rich-text`)

- [x] A card for a link: for a pull request its title, repository and number, author, age, lines, files and state
- [x] Files and links in the text are easy to see and can be opened
- [x] Tables and pictures look clean
- [x] Pictures that a person sent with a message are shown, also when the message is only a picture (`message-pictures`)

## Parts of the window (`parts`)

- [x] Every button that starts something shows that it runs, that it is done or that it failed. "Import again" showed nothing
- [x] Buttons, badges and their colors follow Tallwatch
- [x] Toasts: running, done, failed, and an action where one helps
- [x] Skeletons where something loads

## The app itself (`app-menu`)

- [x] The menu bar on a Mac has what a Mac app has: File, Edit, View, Window, as Codex does. It had only Settings and Quit
- [x] The version can be seen, "Check for updates" exists, and installing a newer version replaces the old one. Tried on a Mac; not on a real PC. Where updates come from waits for the owner (issue 08)

**The owner decides:**

- **The public address** of the list and the packages, for example the releases of a public repository. It is one constant, `LIST` in `crates/desktop/src/update.rs`.
- **Who makes and keeps the private key**, and where its copy lies. Whoever has it can put a program on every computer, and without it no update can be sent. `packaging/README.md` has the steps. No real key was made.
- **Certificates.** Updates work without them, but the first install then shows a warning, and a Mac may ask for its permissions again after each update. `packaging/README.md` has the prices.
- **An icon beside the clock.** Issue 18 proposes it, and it was not decided. It needs the crate `tray-icon` with "Open AgentMind" and "Quit AgentMind", and the rule that the app goes on without a window only while the icon shows.

## Installing on a Mac (`next`)

- [x] The opened disk image shows how to install: the app, an arrow and the Applications folder

## Pictures in a person's message (`message-pictures`)

- [x] A picture that a person attached to a message is shown with it. Only the text was shown, and a message with only a picture was missing
- [x] The foot of the sidebar: a menu with the name of the computer, and beside it a button for Settings and one for new versions, as in ChatGPT
- [x] A project can be pinned in the sidebar

## Prompt box and worktrees (`worktrees`)

- [x] Notices such as "The AgentMind add-on has not started in this session yet…" do not stand in the prompt box
- [x] Worktrees: work out from Codex what is missing, then build it. Left out: copying what `.worktreeinclude` lists, setup scripts, a mark on teammates' sessions

## Naming a session in the prompt box (`tagging`)

- [x] `#` names a session, as `@` names a file or folder. `@` no longer lists sessions
- [x] The list of `#` searches all sessions, not only the latest
- [x] The list learns from the command list in Tallwatch's `packages/ui`. No row is cut at its end, and no tooltip lies over the box
- [x] The agent of a teammate's finished session is known, so its icon is not a terminal. It was never sent. Both computers need the new AgentMind

## The title of an open session (`next`)

- [x] Its box is as wide as the title, up to a largest width. A short title left an empty space in a box of a fixed width

## Second test, with 0.2.0

- [x] The tabs Commits and Agents did not open on the PC. On Windows every button in a title bar was affected, because a press there moved the window
- [ ] Tokens that a session used, and a page with totals (`usage`). The owner likes how T3 shows them
- [x] The menu of this computer says less: its name, the version and three commands
- [x] General always has "Check for updates". Until there is a public release it says that there is none
- [ ] A session whose folder is gone shows its commits instead of an error
- [x] Finished sessions stand in the sidebar too, the row of the other projects moves to the end when opened, and the add-on's button stands at the right
- [x] Files and sessions are chips in the prompt box and in the sent message, formats have their look, and pasted code becomes a block
- [x] Buttons have the sizes of Tallwatch
- [ ] Pictures and files can be put into the prompt box (`attachments`)
- [ ] The model and its strength can be changed in an open session, with a second level in the menu (`models`)
- [x] Steps have plain names and open to their command and result

Linux is not tested for now. It must still build.
