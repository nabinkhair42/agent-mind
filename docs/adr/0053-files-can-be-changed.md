# A person can change a file in their own folder

Until now AgentMind only read a person's repository. The one exception was `crates/changes/src/worktrees.rs`, after a click of that person ([decision 0008](0008-worktrees.md)). The owner wants a second one (1 January 2027): the Files tab gets a menu for files and folders, and the right panel an editor, so that a person can fix a line without leaving the session.

Writing stays in one place, `crates/engine/src/files/change.rs`, and every way into it is a click or a key of a person.

## What it does

- **`make_file`, `make_folder`:** never over anything, also where the file system is blind to upper and lower case. The folders on the way are made.
- **`move_file`:** rename and move, files and folders. A rename writes over what is in the way without a word, so it is asked for first; only a change of upper and lower case alone, where both names are the same file, is let through.
- **`copy_file`:** a file or a folder into another folder, under the first name that is free: its own, then `name copy.ext`, `name copy 2.ext`. A folder goes with what git ignores as well, up to 10,000 files and 1 GB. It is made beside its place under a name of its own and then renamed, so it is there whole or not at all. Refused with a sentence: one with git's own folder in it, one with a link that leads nowhere or out of the folder of the session, and one with something that is neither a file nor a folder. A link that the person copies alone gives the file it leads to. Who may read a folder stays as it was.
- **`trash_file`:** into the trash of the system, never deleted for good. Where a system has none for that place, it says so and the file stays. On a Mac it goes through `NSFileManager`, not through Finder: the crate's own way asks Finder with `osascript`, for which macOS would ask the person for the right to control Finder. In Finder "Put Back" can be missing for a file that went this way, which is a fault of macOS itself, so the window says where the file lies and never that it can be put back.
- **`edit_file`:** the true text, without the filter for secrets, for the editor of that window alone. Nothing stores it, logs it or sends it anywhere else. No binary file, and 1 MB at most; a file of another device travels in one question, so there it is 256 KB. The sentence that refuses names the limit.
- **`count_files`:** everything below a folder, what git ignores as well, so that the question before a folder goes to the trash says a true number. It stops at 10,000 as "more than", so a `node_modules` costs nothing.
- **`save_file`:** whole or not at all, with the stamp that `edit_file` gave. `Saved::Changed` says that the file is no longer the one that was opened and that nothing was written; a second call with the stamp of now is the person's "Save mine".

## What it never does

- **Nothing by itself, and nothing because of a text.** No MCP tool, no command of the `agentmind` program and no request of an agent reaches these seven. What an agent writes is read, never obeyed.
- **Nothing outside of the folder of the session.** `place` beside `below` in `crates/engine/src/files.rs` is the border for writing, as `reach` is for reading from another device ([decision 0045](0045-one-kind-of-connected-device.md)). A folder on the way that is a link is followed only while it stays below the folder.
- **Never `.git`,** neither itself nor anything in it, in any spelling that a file system takes for the same: upper and lower case, and the dots and spaces that Windows drops at the end of a name.
- **It runs no hook, no git and no shell,** as the rest of the reading does.
- **It writes no covered value over a true one.** On the device that has the file, a file that can hold keys is edited after "Show the values" ([decision 0044](0044-covered-values-can-be-seen.md)); on another device never, because the click would send the secrets over the connection. Only an empty one opens without that click, because there is nothing in it to cover, and on another device not even that one. `save_file` also refuses a text that carries the filter's own mark where the file does not, so that a wiring mistake in the window cannot destroy a key.

## Considered options

- **Open the file in the person's usual editor instead:** rejected by the owner. The menu offers it, and the editor in the panel is what was asked for.
- **Write the file in place:** rejected. A crash in the middle would leave half a file. A file beside it and then a rename is whole or not at all, and keeps the rights of the file that was there and a link that stays below the folder.
- **A hash of the file instead of its time and size, to see a change of an agent:** put off. `Opened::stamp` already travels between devices as a time and a size, and reading a file twice to hash it costs more than it saves. Two stamps that are the same are no promise, which is why a save is whole or not at all.
- **Writing the trash of the three systems ourselves:** rejected by the owner (1 January 2027). Each system needs a call that Rust has no safe name for — `NSFileManager` on macOS, `IFileOperation` on Windows, [the freedesktop spec](https://specifications.freedesktop.org/trash-spec/latest/) on Linux — so it would be a few hundred lines of `unsafe` in a place where a mistake deletes a person's file for good. The crate [`trash`](https://crates.io/crates/trash) 5.4.2 has all three and is what everybody uses, and **crates.io marks it unmaintained**: it gets no fixes unless somebody takes it over or we fork it. Its MIT licence and those of its own dependencies are in what `packaging/licenses.sh` collects, on all four targets.

## Consequences

- **The rule in `AGENTS.md` now names two exceptions.** Whoever adds a third should ask first.
- **The text of a file that can hold keys is in memory uncovered while a person edits it.** It was already so for reading after "Show the values".
- **A file of a connected device that is open in the editor is 256 KB at most**, because one question carries the whole text in one piece (`MAX_ASK`). A larger one needs the text sent in pieces, as pictures are. On the device that has the file nothing travels, so there it is 1 MB.
- **The trash is never called in a test,** because it would put a made-up file into the person's own Trash: no made-up `HOME` moves it, the system asks the volume. Every other border and rule is tested, on one computer and between two made-up ones. Somebody has to try the trash by hand on each system.
- **A connected device says `changes_files` in `Live`.** One without it is dimmed with "Needs the new AgentMind there". `writes_files` answers that without asking the device, so a menu can dim its rows before it is drawn. Copying came later and has its own word, `copies_files`.
- **A link below the folder keeps its place when the file it names is saved,** and is never renamed over that file. A link that leads to git's own folder under a name of its own is refused, and so is a folder really called `git~1`, which is what Windows calls `.git` in short.
