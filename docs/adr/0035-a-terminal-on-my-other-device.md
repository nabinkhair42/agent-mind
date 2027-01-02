# A terminal can run on the person's other device

> Changed by [decision 0045](0045-one-kind-of-connected-device.md): every connected device gets a terminal, not only the person's own.

The tab Terminal of a session on another device of the same person shows a shell that runs there, in the folder of the session. The owner wants every feature on every device, without another question. Whoever controls a device that is called "My device" can have the agents here run anything, so a shell gives it no new power, only a shorter way ([decision 0017](0017-my-other-computer.md)). The question that a person answers with "My device" now says that this device can then run commands here.

## How it behaves

- **Only the device with the shell decides.** It opens one only for a device that its person called theirs, and looks that up at each opening. When the person takes that back, disconnects the device or removes it, its shells end at once, with all that runs in them. A teammate never gets one.
- **It is a normal shell of that device,** started as for its own terminals ([decision 0023](0023-terminal.md)), with its system and its programs. AgentMind sends the keys that the shells of that system know.
- **What it prints comes as it is, and the asking device draws it.** Only that one has the screen and its history, and answers what a program asks of a terminal.
- **A stream of its own.** Each shell has one connection for itself, encrypted as all of them, so nothing else waits for it. Input, output and sizes are numbered or repeated, so after a break both sides go on exactly where they were: nothing is lost or typed twice.
- **At most 256 KB wait** until the other device says that it has them. Then the shell stands still, as behind a slow `ssh`. So `yes` fills no memory, and while the other device is away, a program that prints much waits as well.
- **It ends** with its own `exit`, with the cross of its tab, with AgentMind there, and when the asking device was away for ten minutes. That also happens after AgentMind was quit on the asking device, because its screen is gone then. A device has at most six at once; when it opens one more, one that it left behind makes room.
- **The tab says on whose device it is,** and in one line when that is offline. An older AgentMind, and one that does not call this device its own, is named with what to do about it. Keys do nothing while the device is away.
- **Nothing of it is stored, put into the graph or logged,** and the secret filter does not touch it: that would tear a screen apart. It is the person's own output on the way to the same person. What Run sends to the agent does pass the filter.
- **Run** at a block of code runs there too, while that device is online.

## A held terminal

> Owner, 2 January 2027 (issue 80): "on the shared terminal, just restrict all the things beyond that particular workspace ... you cannot go beyond that project works folder." And later that day: "Under the shared terminal and in the shared workspace you can access all the things that a basic terminal can do." Only the terminal: agents stay as they are.

So the rule has two lines: inside the folder everything works as in the person's own terminal, git's settings and hooks too; files outside of it are closed.

A device that gets only chosen projects on this computer ([decision 0055](0055-share-only-chosen-projects.md)) gets a **held** shell: the system, not AgentMind, keeps it and all that it starts below the folder of the session, also through `..`, links, git, Python or Perl, and a program that goes on after the shell. A device that gets everything here, such as the person's own second computer, and the person at this one get the **free** shell as before. `Start::far` takes `Hold::Held` or `Hold::Free` (`crates/engine/src/shell/held.rs`). `Here::shell` in `team/here.rs` chooses by what the device gets.

- **It reads and writes** the folder, with a worktree also the `.git` of its main checkout, and an empty folder of its own as `HOME` and `TMPDIR`, removed when the terminal closes. All of git works there: `git config`, `git remote add`, hooks and husky.
- **It reads and runs, never writes,** the system, Xcode's tools, and every program that the person's own terminal finds: each folder on the PATH of their login shell (the one that AgentMind already asks for the agents), the installation it belongs to where a `bin` has its `lib` beside it (in the home folder only its `lib`, `lib64`, `libexec` and `include`, because `~/.local` also holds the sessions and logins of agents, keyrings and histories), and where the links in it lead, such as Homebrew's Cellar. `cargo` of rustup works, because `~/.rustup` is read beside `~/.cargo/bin`. No program is named for this. A program that still does not start shows its own error.
- **In those of them below the home folder no login is read:** no file named `.npmrc`, `.netrc`, `_netrc`, `.pypirc`, `.git-credentials`, `credentials`, `credentials.toml`, `credentials.json` or `auth.json` at the top of the folder or in a folder of it whose name begins with a dot, such as `~/.cargo/credentials.toml`. Whole names only: parts of names would hide Python's `tokenize.py` and `secrets.py`, a `cert.pem` or npm's `js-tokens`, and pip, https and npm would stop. The folders of the system, such as `/opt/homebrew`, `/usr/local`, `/nix` and Xcode's, hold no login of the person's and are read as they are, except their `var`: there Homebrew keeps the data of services, such as the person's local databases of all projects. The `var` of every folder of tools and `/usr/local/var` are closed whole. A folder on the PATH never opens the home folder itself, a folder above it, the top of a disk, Documents, Desktop or Downloads, `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.kube`, `~/.docker`, `~/.config`, `~/.agentmind`, `~/.claude`, `~/.codex`, or another project (a folder in the home folder inside a git checkout): such an entry of the PATH is left out.
- **It never reaches** the rest of the home folder, keys, `.env` files outside, other projects, or the keychain. It cannot list or `stat` them, and on macOS not even tell whether a name there exists. Of the person's environment only variables come along that name a folder of those tools: no key in a variable, and no `SSH_AUTH_SOCK`, whose socket it could not reach anyway.
- **Not in the home folder, above it, or at the top of a disk:** there a held terminal would hold nothing, so none opens, with the reason in one line.
- **It starts a fixed shell of the system**, zsh on macOS and bash on Linux, that reads no profile of the person's, with the marks of [decision 0023](0023-terminal.md). Its first line says that it sees only the folder of this session.
- **The network stays open,** also to the services of this computer itself, such as a database or a development server on `localhost`, which a shared project often needs. `npm install` and a public `git clone` work. `git push`, and pulling a private repository, ask for a login of their own: the person's keys, keychain and ssh-agent stay outside.
- **Where the system cannot hold it, no terminal opens** for such a device, with the reason in one line. Never one that only looks closed.

| System | What holds it | Tried |
|---|---|---|
| macOS | `sandbox-exec` with a profile that denies everything not allowed. Apple marks the command as deprecated, but ships it and uses the same sandbox itself. | Tests with real zsh, git, make, Python and Perl on made-up folders |
| Linux | `bwrap` (bubblewrap) where it is installed: a namespace in which only the system, the folders of the tools (read-only), the folder and its `HOME` exist. It hides those names only at the top of a tool's folder and one folder with a dot below it, by laying an empty file over each, and lays an empty folder over each `var`; deeper names stay readable. Without it, no terminal for such a device. Landlock would need no program, but must be turned on between the start of a process and the shell, which the terminal library does not allow; it would take a small helper that AgentMind starts instead. | The tests are written; nobody ran them |
| Windows | Nothing yet, so no terminal for such a device. | A test that it says why compiles; nobody ran it |

**What it cannot hold:**

- **What somebody writes into a shared project can run later when its person works there:** a `Makefile`, a script in `package.json`, git's settings and hooks, in the main checkout's `.git` of a worktree too. That is what a basic terminal in the project means.
- The folders of the tools can hold more than programs, under other names: a login that a program keeps under a name of its own in its folder can be read.
- On macOS, names outside of the home folders and the temporary folders can be tested for existence (not read), because the system resolves a host that way in a place that nobody has found yet. The top of the disk, `/`, can be listed.
- On Linux the programs that the shell started end with it, also those started with `nohup`.
- A program that needs more than its folder and installation, such as a settings file in `~/.config`, stops with its own error. So do the shims of pyenv, which look up the chosen version in `~/.pyenv` beside `libexec`; a Python of pyenv whose own `bin` is on the PATH runs.

**Windows, what it would take.** Codex holds commands there with a write-restricted token and ACLs: that limits what a command writes, not what it reads, so it would not keep the home folder closed ([OpenAI, Building the Codex Windows sandbox](https://openai.com/index/building-codex-windows-sandbox/), [Codex on Windows](https://developers.openai.com/codex/windows.md)). An AppContainer keeps a process from the person's files unless it is granted access ([Microsoft, AppContainer isolation](https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation), [Implementing an AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer)), and starts without administrator rights through `SECURITY_CAPABILITIES` ([Microsoft](https://learn.microsoft.com/windows/win32/api/winnt/ns-winnt-security_capabilities)). It would need an ACL entry for the AppContainer on the folder of the session, which changes the person's repository and needs the owner's word (AGENTS.md), and a way to start the shell in it, which the terminal library does not have. Nobody has tried either. The claims here come from these pages, as read on 2 January 2027, not from a test.

## Considered options

- **`ssh`:** rejected. It needs an account, an open port and a setup on each device, and Windows has none by default.
- **Send the finished screen instead of the output:** rejected. It loses the history and the selection, and the other device would have to know the colors and the size of the window.
- **Drop output while the other device is away:** rejected. The screen would be wrong after that, and nobody would know.
- **A question for each device or each terminal:** rejected by the owner.

- **Only hold the folder where the shell begins:** rejected. `cd ..` leaves it.
- **Keep git's settings and hooks from being written, and a list of tools by name:** built and dropped by the owner the same day. A basic terminal does both, and the rules grew with every way around them.
- **Hold it with rules of AgentMind's own, such as a list of commands:** rejected. A child process, a link or a script gets past any such list; only the system holds it.

## Consequences

- Devices that were called "My device" before this version get it as well.
- `Live::system` says that a device can do it. An older AgentMind says nothing, and nothing else changes for it.
- A build that prints more than 256 KB while the laptop that shows it sleeps goes on when it wakes up, or ends after ten minutes.
