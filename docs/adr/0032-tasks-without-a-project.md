# A task without a project gets a folder of its own

Every agent works in a folder. A task that belongs to no project gets a new one, `Documents/AgentMind/<date>-<number>`, as the Codex app does it. The person finds it there like any other document. It is made when the task is sent, and removed again when the start failed and nothing is in it.

Its sessions all stand under one project, "No project". The graph knows such a folder by its name alone: a date and a number below a folder called `AgentMind`. So a session read again after a restart, or after its folder is gone, still belongs there. A repository with a remote in such a folder is a project of its own.

The click on "No project" is a yes for that folder, because AgentMind has just made it and it is empty. AgentMind keeps this in its own data and changes no setting of an agent. The yes stays for later follow-ups.

## Considered options

- **The home folder, or a folder of AgentMind's data:** rejected. In the first an agent sees everything, and in the second nobody finds what it made.
- **A list of these folders for the graph:** rejected. The name says it already, and a list can be lost.

## Consequences

- macOS can ask once whether AgentMind may use the folder Documents.
- Only for this device. Another one is not asked to make folders.
- On Windows a Documents folder at an unusual place is not found, and the home folder is taken.
