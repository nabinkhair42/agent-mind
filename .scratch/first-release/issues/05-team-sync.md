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

- A follow-up that a teammate accepted and could not deliver later is shown only on that computer.
- What a teammate's sessions do is up to 10 seconds old, and a computer that comes back is noticed after up to 20 seconds.

Known limit: someone who knows a computer's address can take the 32 places for unknown connections for up to 10 seconds at a time, which delays teammates.
