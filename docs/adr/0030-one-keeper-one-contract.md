# One keeper decides what a session does, and every provider keeps one contract

In December 2026 the owner met a stop that did nothing, messages that were "sent" and never answered, and sessions that stood still without a word. Each had another cause and the same root: what a session does was put together in several places from its transcript, the provider's list, the add-on and the time that went by, and an action counted as done when it was handed over. The code asked in about 560 places which provider it dealt with, so a repair for one helped no other.

## The decision

- **One keeper for all sessions.** It takes in facts, each with its source and its time, and is the only one that says what a session does: Starting, Working, Needs you, Ready, Limit reached, Stopping, Failed, Closed or Unknown. A fact from our own program counts more than one from the provider's server or the add-on, that more than the provider's list, and a transcript counts least. Without a fact that is new enough it is Unknown, and the window says so. Only an open page reads a transcript while it grows, so what it finds there is given back to the keeper, and the list, the board, Stop and Enter say what the page says.
- **One contract for every program that AgentMind runs** (`crates/messaging/src/line.rs`): follow, stop, answer, close, and take what was said into the graph. Only the module of a provider knows more.
- **An action ends with what the provider confirms.** Send, stop and answer are asked, handed over and confirmed. Without that in time comes the stronger way, or the person hears of it. A stop and an answer need no table: they belong to a program that ends with AgentMind.
- **A session says what can be done with it.** The window shows a button only for that. Where something is only possible elsewhere, it says where.
- **Real programs are the measure.** `crates/messaging/tests/real` has what Claude Code and Codex really said, without anything private. A provider moves to the contract when AgentMind understands its recordings and the check with the real program passes (`examples/real_claude.rs`).

## Considered options

- **To begin again:** rejected. The graph, the queue, the window and the sharing work.
- **The Agent2Agent protocol:** rejected. It would put a server before each program and leave open what the program does.
- **To keep every event and build the state from them, as T3 Code does:** rejected for now. The provider's own transcript is already the record of a session, and the activity log has what AgentMind did.
- **The engine as a program of its own, so that turns go on after the app was quit:** later. Decision 0005 gives the reasons against it, and the lines of our own are a new reason for it.

## Consequences

- Providers move one after the other: Claude Code, Codex, then the five over the Agent Client Protocol, OpenCode and Copilot in VS Code. Until then the old way stands beside the new one.
- No new feature comes before Claude Code and Codex are through.
- With each new version of a provider the recordings are made again. That costs a little credit, so only a person starts it.
