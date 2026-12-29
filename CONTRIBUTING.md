# Contributing

## Report a fault

Open an issue with these:

1. What you did, what you expected, and what happened.
2. Your system, the agent with its version, and the version of AgentMind. It stands in Settings > General.
3. The report: Settings > Diagnostics > **Copy report**. It has no words of a conversation, no titles, folders or names. Read it before you send it all the same.

**Never send a transcript**, the folder `~/.agentmind`, or a picture with a real conversation. They hold your code, and maybe a password. If a fault shows only with a certain text, write a made-up one that shows it too.

A security problem does not belong into an issue: [SECURITY.md](SECURITY.md).

## Change something

Talk about a larger change in an issue first. [The vision](docs/vision.md) says what AgentMind wants to be, and what it must not be.

[AGENTS.md](AGENTS.md) has the layout and the rules, for people and for agents alike, and [docs/README.md](docs/README.md) names the page for your task. The most important ones:

- Write Rust, and the least that fully works. It has to run on macOS, Windows and Linux.
- Tests use made-up data and stand-in agents, never a real session.
- A fault gets a test that failed before.
- When a page in `docs/` becomes wrong through your change, correct it in the same pull request.

Before you open it:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

What you send is under the [MIT license](LICENSE) of the project.
