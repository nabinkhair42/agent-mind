# 05: Share with a team

**What to build:** Two computers join with an invite, share the knowledge graph, and see and send to each other's sessions.

**Blocked by:** None (can start immediately)

**Status:** claimed

- [x] An invite works once
- [ ] Changes made while a computer slept arrive when it wakes
- [x] No text leaves the computer without passing the secret filter
- [x] The engine runs it and carries out what teammates ask for
- [ ] Tried between two real computers, also through a relay

## Comments

Tested with several computers simulated on one Mac. On Windows and Linux it was only type-checked.

The engine's test joins two engines over local connections: a session of the second appears on the first, takes a follow-up and a new task there with the sender named, and shows its changes. What the first did while the second engine was closed arrives when it opens again. A container that was paused for 20 minutes was in step again afterwards. A laptop with a closed lid has not been tried.

`agentmind invite` and `agentmind join` were also tried as two programs on one Mac with the real network settings: a session arrived about 3 seconds after joining, and a used invite was refused. Both programs were on the same computer, so this says nothing about relays.

The first invite of a computer was often written before its relay was found, and then failed on every other network. iroh waits 3 seconds for an answer over UDP before it takes a relay, and AgentMind waited just as long. It now waits up to 10 seconds, goes on as soon as the relay is there, and says when an invite only works on the same network. `connect.rs` has a relay that is silent over UDP: with the old wait it failed 8 times of 8. The numbers are below.

**When the computer that made the invite cannot answer directly**, for example behind a firewall that only lets in, joining failed every time (seen 6 of 6 times on 25 December 2026), although the relay was there. iroh sends the first packet to all addresses at once, the other computer answers only where that packet came first, and it ignores what comes through the relay until the two are connected. Now an invite that names a relay is tried through the relay alone for 3 seconds, and then with all addresses. The direct way is found after that, as before. Left is: when the relay needs longer than 3 seconds, it can still fail. Then the person tries again, or makes the invite on the other computer. A test with a one-way path passes.

Known limits of the connected engine:

- Without internet, each invite takes 10 seconds, because iroh does not say sooner that no relay will come. `agentmind invite` only listens to Ctrl+C after that.

- A follow-up for another computer that waited there for 6 days without an end shows as failed, and can still arrive.
- What a teammate's sessions do arrives when that computer calls. When a call is lost, it is up to 30 seconds old. A computer that falls asleep shows as offline after 15 to 30 seconds.
- When no lookup server can be reached, two computers that both moved while closed find each other only through a third one. ADR 0004 says what works without the servers.

`crates/engine/tests/connect.rs` runs whole engines on made-up data: joining, a first sync of 20,000 messages, a restart at another port, a new name, a removal, two computers that reach each other only through a relay inside the test, one of them moving to another relay, and a program that is stopped for half a minute like a computer that sleeps. Real networks, iroh's public relays, Windows and Linux were not tried.

Speed, measured on 24 December 2026 with `crates/engine/examples/team_cost.rs`: whole engines of a release build, all on one Mac, each in a program and folder of its own, over the Mac's own network, with stand-in agents. Each computer has 1,000 made-up sessions with 100,000 messages. So real networks, relays and other computers are not in these numbers.

| What | Team of 2 | 5 | 10 | Before, for 2 / 5 / 10 |
|---|---|---|---|---|
| A new computer has everything | 3.6 s | 14.3 s | 34.9 s | 6.6 / 26.3 / 103 s |
| A new message shows on another computer, middle | 1.0 s | 0.9 s | 1.1 s | 7.1 s / not measured |
| The same, longest of 20 messages; the target is 2 s | 1.9 s | 1.6 s | 1.7 s | 9.3 s / not measured |
| A computer is back, with 5,000 new messages on each side | 1.1 s | 1.7 s | 3.7 s | 3.0 / 7.0 / 15.1 s |
| A follow-up is in the other computer's queue, middle | 3 ms | not measured | 4 ms | not comparable |

- The new version ran on a quiet Mac, 95 to 98 % idle except once at 86 %. A person used the Mac during some of the runs of the version before, so those numbers can be too high. That version is commit 825aac8.
- While a new computer gets everything from nine others, it needs at most 113 MB, and its board answers within 14 ms.
- **A quiet team of ten**, measured for five minutes, costs each computer about 0.6 % of one processor core, 13 wake-ups and 2 kB sent a second, and 41 MB. An engine without a team needs 0.4 to 0.5 %. Nearly all of that is looking every 1.5 seconds whether a transcript changed, so it grows with the number of transcripts. In another run, while the Mac's screen was off, the same work took 1.1 %. The likely reason is that the processor ran slower: at low priority the same work takes 1.15 %.
- **The first reading of 5,000 sessions** by one engine without a team takes 58 and 71 seconds in two runs, against 74 before the work on speed, with a quiet Mac. So the faster indexes cost nothing there.
- Not measured: a real laptop on battery, and a quiet computer with many thousand transcripts.

**The first invite of a computer and its relay**, measured on 24 December 2026 with `crates/engine/tests/many`. Two networks had only a relay between them, and four computers joined at the same moment, two of them from the other network. Each row is ten runs:

| | Invites that name the relay | Joined from the other network | Joined in the same network |
|---|---|---|---|
| Before the correction, commit 4cde838 | 4 of the 20 used from the other network | 4 of 20 | 20 of 20 |
| After it, commit d4a7b87 | 40 of 40 | 20 of 20 | 20 of 20 |

- An invite took 3.2 to 3.3 seconds after the correction, because it goes on as soon as the relay is there.
- With iroh's public relay, the real program in a container with internet named it in 0 of 5 first invites before, and in 5 of 5 after, within 3.9 to 4.1 seconds. On the Mac itself it was there after 2.1 to 2.8 seconds. Windows was not measured.
- With a fifth of all packets lost, one computer of four once could not join within 10 seconds, before the correction. It says so, and the same invite can be used again. In three runs after it, all 12 joined, and all 600 follow-ups arrived once and in order.

Known limits of what a stranger or a wrong clock can do:

- Someone who knows a computer's address can take the 32 places for unknown connections with handshakes that never end, each for up to 10 seconds, which delays teammates. Those who finish the handshake and then say nothing only take the 8 places for joining, which delays new computers.
- When a clock is more than a day ahead, its later messages get the time they arrive, and the earlier ones keep the wrong time. Until the clocks agree, such a conversation is out of order.
- Names that only look alike, such as with a Cyrillic letter, count as different names.
