# AgentMind updates itself, from a list and packages that we sign

A running AgentMind looks for a newer version, downloads it in the background and puts it in its own place when it ends. It trusts one ed25519 key, whose public half is in the program. The list of versions and every package are signed with it, so whoever controls the server or the network cannot hand out a program. The list has one address, a constant in `crates/desktop/src/update.rs`: a file of the newest release on GitHub, where the owner decided on 27 December 2026 to publish. The owner made the key on 30 December 2026. Until the first public release GitHub answers "not found": by itself the app says nothing about it, and after a click it says that there is no public release yet. An app that was built for a test never asks that address.

Codex for the Mac uses Sparkle, with the same kind of key. Its behavior is the model: look now and then, download quietly, install at a restart that the person chooses.

A newer version can also come as a package, while the old one runs. Then the newer one writes its version into `start.version` in the private data folder, where only this person can write. The one that runs looks there twice a second. When the other is newer, it ends as with Quit, and the newer one goes on. When it is not newer, the one that runs only comes to the front.

## Considered options

- **Sparkle**: only for a Mac, and a framework in Objective-C that has to be put into the app and signed with it. Windows would need a second way.
- **Velopack**: covers all three systems from Rust, but wants its own installer and its own program beside ours. Its pages speak of a check of size and hash, not of a signature by the maker.
- **As in Zed**, which loads its disk image or installer over https and checks no signature in its own code: not enough here. This app runs agents with a person's rights.
- **A signal over a socket between two starts**: needs a port or a pipe for each system. A file works the same on all of them.

## Consequences

- Nothing is installed without a valid signature, when it is not newer, when it does not start on this computer, or when it says another version than the list. A folder that cannot be changed is found out before the download.
- The swap renames folders on one disk. It works while the old version still runs, also on Windows, and a swap that fails is taken back.
- It is installed only after the engine stopped cleanly. If a follow-up is being sent and does not end in time, the old version stays, says so at its next start, and downloads the new one again. The same goes for a swap that fails.
- The list also has `notes`, what is new in that version. AgentMind up to 0.8.9 does not look at it. A version that is out has to read the lists of all later ones, so a new field may only be added, and one that is there stays.
- `curl` writes to AgentMind and not to a file, so a download ends when AgentMind does. After 30 seconds without a byte the connection counts as lost.
- A package that somebody installs by hand meanwhile stays, whatever was downloaded.
- Whoever has the private key can put a program on every computer. Whoever loses it can never send an update again: people then need a new package. A second key would need a version that knows both.
- On Linux the system's package manager owns the files, so the window only says that a version is out.
- The graph has to open in an older and a newer version. So a change to it only adds: a table, or a column with a default. Text that an older version read is cleaned with the older version's secret rules, and stays so until the rules change again.

## Note, 3 January 2027

The switch "Update automatically" is gone. With it off (issue 148) AgentMind never looked, so after 0.9.2 nobody saw a button and nothing said why. AgentMind now always looks, 20 seconds after the start and then every hour (the list is 2 KB), so the button is there soon after a release; the agents are asked of npm every six hours. A `desktop.json` that still says `"updates": false` opens, and the value counts for nothing. A look that fails, for example without internet, is quiet and is tried again with the next one.
