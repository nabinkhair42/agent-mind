# The knowledge graph is read from transcripts, without a model

Claude Code and Codex already write each session to files on the computer. AgentMind reads those files in the background and stores messages, commits, edited files and projects in SQLite. No language model takes part, so the graph costs no agent credit, needs no setup from the person, and cannot invent a fact.

## Consequences

- The graph holds what was said and done, not a summary of it. The agent that asks does the summarizing.
- The file formats belong to other companies and can change without notice.
- Transcripts contain secrets, so secrets must be removed before anything is stored.
