# AgentMind

Your coding agents as one team, on all your computers. Nobody explains the same thing twice.

You lead several agents at once: Claude Code in a terminal, Codex in its app, one more on your other computer. Each new session starts at zero, so you explain the project again and again. AgentMind makes them a team, in one window:

- **One session leads.** Make it the control room: it gives each task to a session of its own, hears the result, and keeps the goals in view.
- **Or start a session for each task, and let them ask each other.** The one that builds the website asks the one that wrote the API how sign-in works, and that one answers.
- **Go on with another account or another agent** in the same conversation.
- **Bring your team.** You see the sessions that the people you connect share with you, and they see the projects that you choose.

![The board, and at the left the sessions that one session leads. All names and texts are made up.](docs/board.png)

- **Agents:** Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity, Kiro, Cursor, Grok Build and Cline. [What works with which, and why not](docs/providers/README.md)
- **Yours stay yours:** AgentMind runs no model and has no accounts. It works with the agents, logins and sessions that you have already, and asks for each agent before it reads its sessions.
- **Team:** computers connect directly and encrypted, with a six-digit code on the same network or an invite from far away. No server of ours is in between.
- **Memory:** what was said, changed and committed goes into a knowledge graph on your computer, which agents can ask.

It is a native app in Rust, free, under the MIT license.

## Install

Take the file for your system from [the newest release](https://github.com/nabinkhair42/agent-mind/releases/latest). `<version>` is its number, such as 0.9.2.

| System | File |
|---|---|
| Mac with an Apple chip | `AgentMind-<version>-arm64.dmg` |
| Windows 10 or 11, 64 bit | `AgentMind-<version>-x64-setup.exe` |
| Debian 12, Ubuntu 22.04 or newer | `agentmind_<version>_amd64.deb`, for ARM `agentmind_<version>_arm64.deb` |
| Fedora, openSUSE | `agentmind-<version>-1.x86_64.rpm`, for ARM `agentmind-<version>-1.aarch64.rpm` |
| Other Linux with glibc 2.35 or newer | `agentmind-<version>-linux-x86_64.tar.gz`, for ARM `agentmind-<version>-linux-aarch64.tar.gz` |

The other files there are for AgentMind itself, when it updates.

- **Mac:** open the image and drag AgentMind onto Applications. The app has no certificate from Apple, so the Mac refuses it the first time. Then open System Settings > Privacy & Security, and choose **Open Anyway** at the bottom.
- **Windows:** when it says "Windows protected your PC", choose More info > Run anyway. You need no administrator.
- **Debian, Ubuntu:** `sudo apt install ./agentmind_<version>_amd64.deb`
- **Fedora:** `sudo dnf install ./agentmind-<version>-1.x86_64.rpm`
- **openSUSE:** `sudo zypper install --allow-unsigned-rpm ./agentmind-<version>-1.x86_64.rpm`
- **Other Linux:** unpack the file and run `./install.sh` in its folder. It needs no root.

On a Mac and on Windows, AgentMind then updates itself, and takes only what is signed with our key. On Linux it says when a new version is out. It looks each hour, with no switch to set. It also asks npm's public registry, at most every six hours, for the newest version of your agents, and sends nothing else. Settings > Providers updates an agent after your click.

## What to expect

**This is an early version.** One person uses it every day on a Mac and a Windows PC. Much of it was tested only with made-up sessions: [the product page](docs/product.md) says so line by line. Linux never ran on a real desktop, nor two computers in different houses.

- **You choose what a connected computer gets**: some projects, or everything. A new one gets nothing until you choose. In what you share, a person can do everything: run agents, answer them, delete sessions. Their terminal stays in the folder of the project, but an agent can read your whole computer, so share only with people you trust. You can take a project away or remove a computer at any time.
- Secrets are taken out before anything is stored, but no filter finds every secret.
- **Not there:** a Mac with an Intel chip, Windows on ARM, phones.

Something is wrong? [How to report it](CONTRIBUTING.md#report-a-fault)

## Build it

You need git and the current [Rust](https://rustup.rs). Ubuntu also needs `gcc g++ pkg-config libfontconfig-dev libxkbcommon-x11-dev`.

```bash
cargo run --release -p agentmind-desktop
```

The app keeps its data in `~/.agentmind`. `AGENTMIND_HOME` names another folder.

There is a command too. `scan` reads your sessions into that folder, `recent` lists them, and `help` shows the rest:

```bash
cargo run --release -p agentmind-cli -- scan
```

[How the packages are made](packaging/README.md)

## Learn more

- [Vision](docs/vision.md) and [what exists today](docs/product.md)
- [How the parts fit together](docs/architecture.md), and [why it is built this way](docs/adr/)
- [How to contribute](CONTRIBUTING.md) and [how to report a security problem](SECURITY.md)

## License

[MIT](LICENSE). The names and logos of the agents belong to their makers, who did not make or endorse AgentMind.
