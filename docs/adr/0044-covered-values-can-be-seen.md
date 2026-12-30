# The person can see the values of a file with keys

> Changed by [decision 0045](0045-one-kind-of-connected-device.md): every connected device sees the names in such a file, and none sees the values.

Files also shows what git ignores, and so `.env`. All text goes through the filter for secrets before it is shown, but whoever opens their own `.env` often wants to read a value.

- **First every value is covered,** also a harmless one, in each file whose name says that it can hold keys (`covered` in `crates/engine/src/files.rs`). The filter knows only some forms of a secret.
- **A click on "Show the values" shows the file without the filter.** It is the only place in the window that does so. The text goes to that view alone: nothing stores it, writes it into a log or sends it.
- **They are covered again once the file is out of sight.**
- **Only on the device that has the file.** The person's other devices see the names and no values, because the click would send secrets over the connection. Teammates see neither the file nor its name ([decision 0024](0024-files-for-teammates.md)).

## Considered options

- **Never show a value:** rejected. The person would open the file in another program, where nothing is covered.
- **Show it at once:** rejected. A picture or a shared screen would then give the keys away.
