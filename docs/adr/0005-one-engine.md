# One engine on each computer, inside the app

Reading transcripts, delivering follow-ups and team sync run in one engine, a library without any window code. The app starts it and keeps it running when its window is closed. `agentmind run` starts the same engine on a computer without a screen. A separate background service with the window as its client would survive a crash of the window, but it needs a protocol between the two, its own installer on each system and matching versions of both, for the same result.

## Consequences

- A lock file lets only one engine run for each data folder. A second start of the window brings the first one to the front, or takes its place when it is newer ([decision 0009](0009-updates.md)). A second `agentmind run` says that AgentMind is already running.
- Quitting the app stops the engine. Follow-ups wait in the queue, and the graph catches up at the next start.
- Agents and the command line read the graph file directly, so they work without the engine.
- The window calls the engine and nothing below it.
