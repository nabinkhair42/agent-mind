# What the person keeps for themselves goes along to every account

An added account of Claude Code is a folder of its own ([decision 0029](0029-several-accounts.md)), and so it had none of the person's own skills, commands, agents, output styles, rules and `CLAUDE.md`. The owner had more than a hundred skills in the usual folder and none after "Switch account" (31 December 2026, issue 98).

- **A link for each entry**, made before every program of the account starts (`share` in `crates/messaging/src/accounts.rs`): in `skills`, `commands`, `agents`, `output-styles` and `rules`, and `CLAUDE.md`. On Windows a folder is a junction and a file a symbolic link, which needs a right that few have: then that file is left out without an error.
- **What stands there wins.** An entry of the account itself is never replaced, and `skills/synced`, which Claude Code fills from claude.ai, is not touched.
- **A link of ours whose entry is gone goes,** and only one that leads into the usual folder.
- **Nothing in the usual folder is written.**

## Considered options

- **One folder for both, by links:** rejected in 0029, because a program replaces such links with files, and the login would go along.
- **A documented setting:** none was found. `CLAUDE_CONFIG_DIR` moves everything, `--add-dir` reads only `.claude/` below a project, and `CLAUDE_CODE_PLUGIN_DIRS` loads plugins only.
- **The plugins of the usual account**, through `CLAUDE_CODE_PLUGIN_DIRS`: not built. A plugin can keep options of the person, some of them secret, in the settings and the keychain of its account, and its servers could start with those. Nothing documented says that none go along.

## Consequences

- A skill that the person removes in the usual folder is gone in the others at the next start. One that the person adds to an added account stays only there.
- Taking this back leaves the links behind, which then lead to entries that may still be there.
