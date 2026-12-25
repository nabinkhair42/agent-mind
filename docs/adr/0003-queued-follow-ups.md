# Follow-ups wait and use only the agents' supported routes

A follow-up waits until its session is free, then goes in through a route the agent's maker supports: the `codex queue` command for Codex, and a Claude Code mod for Claude Code. An interruption can leave work half done, and the undocumented routes can break with any update.

## Considered options

- **Writing to Claude Code's inbox socket**: rejected because Claude is told that such a message comes from another session and was not typed by the person, so it follows a person's own words less. Its address is documented by now, its message format is not (looked up again and tried on 25 December 2026).
- **Claude Code channels**: rejected because they are a research preview that needs a start-up flag, and are off by default for Team and Enterprise plans.

## Consequences

The person has to install the Claude Code mod once on each computer. Only sessions that are open need it: a finished one goes on through `claude --resume` in the background. A Codex session that is open in the Codex app takes follow-ups through the same queue, up to ten seconds later.

[Decision 0007](0007-send-now.md) adds one exception to the waiting.
