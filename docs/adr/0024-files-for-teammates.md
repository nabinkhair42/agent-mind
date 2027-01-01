# A teammate may open the files of a project

> Replaced by [decision 0045](0045-one-kind-of-connected-device.md): every connected device opens all files below the folder of a session, with the values of those that can hold keys covered.

Until now a teammate's computer got only the files that a session changed, and all others only on the person's own devices. The owner decided on 27 December 2026 that teammates may see any file of a project. So the tab Files and the files that a conversation names now open for them too. They were to read only until [decision 0053](0053-files-can-be-changed.md).

## What a teammate gets

Every file below the folder of a session that git tracks or would track, as the list of names and one by one, with the same limits in size as before. Text goes through the filter for secrets.

## What a teammate never gets

- What git ignores. It is not part of the project as it is shared, and often holds secrets.
- A file whose name says that it can hold keys, such as `.env` or `*.pem`, also when git tracks it. The list leaves it out.
- Anything of `.git`, and anything outside of the session's folder, by `..`, by a whole path or through a link. The place where the file really is has to pass every check, so a link to an ignored file does not open either.
- Anything where git should say what is ignored and cannot, such as a repository of another user.
- In a folder without git, anything hidden. Nothing at all when the session works in the person's whole home, or without a repository of its own in a hidden folder, in `Library` or in `AppData`.

One sentence names all of these reasons together, so it does not tell whether a file is there.

The computer that has the files decides, in `crates/engine/src/files.rs`, and never the one that asks. Its person's own devices keep what [decision 0017](0017-my-other-computer.md) gives them.

## Considered options

- **Only the projects that a person shares by a setting:** rejected. A team already sees all conversations of all sessions, and the owner wants no further question.
- **Everything below the folder, as for the own devices:** rejected. Ignored files are where local passwords stand, and the filter cannot know every form of a secret.

## Consequences

- Nothing in the protocol changed. An older AgentMind still answers a teammate that files open only on the person's own devices, and the window then says that only the changed files open.
- Whoever is in the team can read the source of every project in which an agent worked, as long as that computer is on.
