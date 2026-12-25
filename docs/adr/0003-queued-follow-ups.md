# Follow-ups wait and use only the agents' supported routes

A follow-up waits until its session is free, then goes in through a route the agent's maker supports: the `codex queue` command for Codex, and a Claude Code mod for Claude Code. An interruption can leave work half done, and the undocumented routes can break with any update.

## Considered options

- **Writing to Claude Code's inbox socket**: rejected because its message format is not documented.
- **Claude Code channels**: rejected because they are a research preview that needs a start-up flag, and are off by default for Team and Enterprise plans.

## Consequences

The person has to install the Claude Code mod once on each computer. A Codex session opened in the Codex app cannot receive follow-ups.

[Decision 0007](0007-send-now.md) adds one exception to the waiting.
