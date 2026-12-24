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

The engine's test joins two engines over local connections: a session of the second appears on the first, takes a follow-up and a new task there with the sender named, and shows its changes. What the first did while the second engine was closed arrives when it opens again. A computer that really slept has not been tried.

`agentmind invite` and `agentmind join` were also tried as two programs on one Mac with the real network settings: a session arrived about 3 seconds after joining, and a used invite was refused. Both programs were on the same computer, so this says nothing about relays.

Known limits of the connected engine:

- A follow-up for another computer that waited there for 6 days without an end shows as failed, and can still arrive.
- What a teammate's sessions do arrives when that computer calls. When a call is lost, it is up to 30 seconds old. A computer that falls asleep shows as offline after 15 to 30 seconds.
- When no lookup server can be reached, two computers that both moved while closed find each other only through a third one. ADR 0004 says what works without the servers.

`crates/engine/tests/connect.rs` runs whole engines on made-up data: joining, a first sync of 20,000 messages, a restart at another port, a new name, a removal, two computers that reach each other only through a relay inside the test, one of them moving to another relay, and a program that is stopped for half a minute like a computer that sleeps. Real networks, iroh's public relays, Windows and Linux were not tried.

Known limits of what a stranger or a wrong clock can do:

- Someone who knows a computer's address can take the 32 places for unknown connections with handshakes that never end, each for up to 10 seconds, which delays teammates. Those who finish the handshake and then say nothing only take the 8 places for joining, which delays new computers.
- When a clock is more than a day ahead, its later messages get the time they arrive, and the earlier ones keep the wrong time. Until the clocks agree, such a conversation is out of order.
- Names that only look alike, such as with a Cyrillic letter, count as different names.
