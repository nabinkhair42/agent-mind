# AgentMind

One board for all your coding agents, on any platform.

AgentMind is a native app, written in Rust, that shows every coding agent session on your team's computers. Open one to read what the agent did and what it changed, and send the next instruction from your own computer. Agents can ask what other sessions already did.

- **Agents:** Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity, Kiro, Cursor, Grok Build and Cline. [What works with which](docs/providers/README.md)
- **Team:** computers connect directly and encrypted, with a six-digit code on the same network or an invite from far away. There is no account and no server of ours.
- **Private:** everything stays on your team's computers, and secrets are taken out before anything is stored.

**This is an early version.** It runs on macOS and Windows and has mostly been tried with made-up sessions. It builds on Linux, where nobody has used it yet. The secret filter cannot recognize every secret, so connect only with people you trust. [What exists and what does not](docs/product.md)

## Build the app

You need [Rust](https://rustup.rs) and git.

```bash
cargo run --release -p agentmind-desktop
```

## Try the command line

```bash
cargo run --release -p agentmind-cli -- scan
cargo run --release -p agentmind-cli -- recent
```

The first one reads your sessions into `~/.agentmind`. Nothing leaves your computer. `help` lists the other commands, and `AGENTMIND_HOME` keeps the graph somewhere else.

## Learn more

- [Vision](docs/vision.md)
- [Where to look for what](docs/README.md)
- [Glossary](GLOSSARY.md)
- [Why it is built this way](docs/adr/)

## License

[MIT](LICENSE)
