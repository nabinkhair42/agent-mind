# AgentMind

See every coding agent session on your team's computers, read what changed, and send the next instruction. Agents can ask what other sessions already did.

**AgentMind is not ready to use.** The knowledge graph, follow-ups, team sync and the window run on a Mac, but only made-up sessions have been tried in the window. Windows and Linux are not finished, and there is nothing to install yet. The secret filter cannot recognize every secret, so share a graph only with people you trust. [The product page](docs/product.md) lists what is built, in progress and planned.

## Try the command line

You need [Rust](https://rustup.rs) and git.

```bash
cargo run --release -p agentmind-cli -- scan
```

This reads your Claude Code, Codex, OpenCode, GitHub Copilot, Antigravity and Kiro sessions into `~/.agentmind`. Nothing leaves your computer. Then:

```bash
cargo run --release -p agentmind-cli -- recent
```

Run it with `help` for the other commands. Set `AGENTMIND_HOME` to keep the graph somewhere else.

## Learn more

- [Product and features](docs/product.md)
- [Glossary](GLOSSARY.md)
- [How it is built](docs/architecture.md) and [why](docs/adr/)
- [Continue this project](docs/continue.md)

## License

[MIT](LICENSE)
