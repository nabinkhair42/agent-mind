# 30: Connect computers nearby

**What to build:** Two people on the same network connect their computers without copying text. Both open "Connect a computer" in Settings, see each other's computer by name, press Connect, and type the code that the other one shows (until 25 December 2026: compared six digits on both). The invite stays for computers far apart.

**Blocked by:** A real Windows PC for the last check

**Status:** claimed

The screens, the messages, the attacks and the tests are in [the design](../nearby-design.md).

- [x] The owner decided when a computer becomes visible: after the button "Look for computers", for ten minutes
- [x] The owner decided whether two existing teams may become one: no, neither nearby nor with an ordinary invite
- [x] A second reader checked the design for safety before anything is built. Six points must change
- [x] The six points are in the design, and the second reader has seen it again. The three further points from that reading are in too
- [x] `join` no longer gives this computer a new key while it is in another team, and refuses to unite two teams
- [ ] Finding was tried on a real Windows computer before the rest is built, because its firewall is the largest risk
- [x] Both computers show the same digits, and nothing is shared before both confirmed (engine)
- [x] The limits of the design hold: ten minutes, 20 rows, one comparison, three attempts (engine)
- [x] The card in Settings has every state of the design. Tried with a stand-in for finding: light, dark, in a narrow window, and with the keyboard
- [x] Where finding fails, the page says what to check and points to the invite
- [ ] Tested by hand as the design lists it

## What is built in the engine

`crates/sync/src/nearby.rs` does everything under "How it works" in the design. The window calls `App::look_nearby()`. The tests of the design are in `crates/sync/src/tests/nearby.rs` and `two_teams.rs`, except number 24, whose sentences belong to the window. Two tests send messages on the real network and run only on demand:

- `cargo test -p agentmind-sync --lib two_find_each_other_by_themselves -- --ignored --nocapture`
- `cargo test -p agentmind-engine --test nearby -- --ignored --nocapture`

`crates/sync/examples/near.rs` tries it between two real computers without a window: `near ana` on one, `near ben call` on the other. It confirms by itself and uses made-up data in a temporary folder.

Seen on 24 December 2026: two programs on one Mac, and two Linux containers on a Docker network, found each other after 0.6 to 0.8 seconds and were in one team within one second. The first start of a new program on the Mac needed 4 to 6 seconds for its first call, later ones 0.05.

The tests with many computers (`crates/engine/tests/many`) let every computer invite others before it had joined itself. With the rule that two teams never become one, that failed in 4 of 4 runs with ten computers, so the script now joins one row of the tree of invites after the other. With that, these cases passed on 24 December 2026: `at-once`, `messages` and `rough` with ten computers, and `one-by-one`, `relay` and the three `remove` cases with five. The other cases were not run again. A person who sends invites before joining the team sees the same refusal.

A security review on 24 December 2026 found five points, and all are fixed:

- The former team of a removed computer could get into its next team. Two teams could even become one by themselves, when each removed a computer and the two changed places. Now a computer that refused this one is not passed on, and gets nothing once somebody new has joined.
- Made-up names filled memory without a limit: 12 seconds of flood took 282 MB, or 731 MB with the largest messages, and nothing was freed. Now every name counts, and after 500 looking starts again. The same floods take nothing that can be measured, and 45 MB.
- Who may join is decided after the computer said who it is, for one at a time.
- Whoever joins with an invite counts as a teammate at once, also when it had refused this computer before.
- Tests were missing for somebody in the middle who passes everything on unchanged, and for four smaller guards.

A computer that was just connected leaves the list until this looking ends. It comes back only while it calls again, for the case that one side did not notice that they are connected.

What stays as it is:

- A removed computer that has not heard of the removal still counts its old team, and tells it to whoever joins it then. The window shows that larger number before the two confirm.
- If a teammate lost its graph and somebody new joins before it has heard of this computer again, the two need an invite between them.
- A changed AgentMind in the former team could refuse the joining computer while the digits are compared, and take it back before it joins. The sizes on the screen would then be too small. Counting again after both confirmed would nearly close this, and needs a sentence for the person.
- If a computer invites somebody and joins another team in the same second, two teams no longer become one: while it joins, it lets nobody in. That also holds when the answer of the other team is lost and this computer gets a team before its next try, a second or days later. One rare gap is left, found by reading: the other computer goes offline just as its answer is lost, comes back, joins a third team, and uses a new invite of this computer before this one has called it again, which takes up to ten minutes. Then the two teams become one.

Where it differs from the design:

- `cancel()` was added to the handle, for the Cancel buttons and to put away how an attempt ended.
- Why looking ended is apart from how the attempt ended, so the advice after "They don't match" stays on the screen.
- Closing the card stops nothing as soon as both have confirmed, not only once the invite was sent. The moment between is up to 10 seconds without internet.
- The mark for "has not heard of this computer" is a third value of the note about refusals, not a note of its own.
- It uses the crate `swarm-discovery` itself, which `iroh-mdns-address-lookup` only wraps. The wrapper hides names that are no key, so they could not be counted.
- Between Compare and the digits, the list stays as it is. That is a moment, or up to 10 seconds when the other computer says nothing.

## What the window was tried with

On 24 December 2026, real windows on one Mac, each with a made-up home and data of its own, found each other within 1.5 seconds. These were seen on both sides, with the sentences of the design:

- Connect, Compare, the same six digits, "They match" on both: one team, and each board shows the sessions of the other. Also with a computer that has a team already.
- "They don't match", on either side, and Cancel after confirming alone: nobody joins. After three such attempts looking ends.
- Cancel and Stop while calling, the page closed and the program quit while comparing or after confirming alone: nobody joins, and the other side says so.
- Two different teams, in both directions: refused, and both keep their team.
- The page closed right after both confirmed: they still join, and the page now says so. Joining took less than 0.2 seconds, so nothing could be interrupted in the middle by hand.
- Looking ended by itself after 600 seconds, and the page offers to look again.

Once connected, the same computer stays in the list with "Connect" and "Your team already has a computer with this name", because the list knows only its throwaway key.

Not tried: the packaged app, and the question of macOS about the local network. Finding worked in a program started from a terminal, which macOS may treat otherwise, and the test could not see whether macOS asked. Closing only the window of the Mac app was not tried either.

Two computers that **both** removed each other can connect again, nearby and with an invite. This was written on 25 December 2026. [Decision 0004](../../../docs/adr/0004-direct-team-sync.md#two-that-removed-each-other) has the rules. If the first try says to press Connect on the other computer, do that. It passes the sync tests. Nobody tried it in two windows.

## To do on a real Windows PC

[The first test](../../../docs/first-team-test.md) already tries a team with the firewall closed and on a Public network, with the `agentmind` command. That command cannot look for computers, so all rows below are still to do.

The first try on 25 December 2026 found nothing on either side. [Issue 39](39-first-test-on-mac-and-pc.md) has what changed and a shorter list to try first. The table needs the packaged app of the same version on a PC and on a Mac, both on one Wi-Fi, and best without a team on either. Use made-up sessions as in [the first test](../../../docs/first-team-test.md), because connected computers share everything.

| | Where | Do this | You should see |
|---|---|---|---|
| 1 | PC | Windows Settings > Network & internet > the properties of the Wi-Fi: write down whether it is Private or Public, and set it to **Private** | |
| 2 | PC | AgentMind > Settings > Computers > **Look for computers** | perhaps a question of Windows Firewall. Write down whether it came, and choose **Allow** |
| 3 | Mac | the same button | perhaps the question about the local network. Choose **Allow** |
| 4 | both | wait 15 seconds | each one shows the name of the other. Write down which side sees nothing |
| 5 | Mac | **Connect** beside the PC | the PC shows a code of six digits. If the Mac says that the computer does not answer, write that down: the firewall let nothing in |
| 6 | Mac | type the code that the PC shows | "Connected" on both within a minute |
| 7 | Mac, then PC | remove the PC in the list on the Mac, and nothing on the PC. Then rows 2 to 6 again, but press **Connect on the PC** and type the code of the Mac | the same |
| 8 | PC | Windows Security > Firewall & network protection > Allow an app through firewall: take away both ticks of AgentMind. Rows 2 to 5 again, once with Connect on the Mac and once on the PC | write down what the page says after 15 seconds, and which direction works |
| 9 | PC | give the ticks back and set the network to **Public**. Rows 2 to 5 again | as in row 8 |
| 10 | PC | on a PC where AgentMind never ran, as a user who is not an administrator: rows 1 to 6 | write down whether the firewall question comes, and whether it connects |

Also still by hand: the packaged Mac app with the permission refused, Linux with ufw, and a guest network.
