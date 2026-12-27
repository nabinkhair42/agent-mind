# A task can run in a worktree that AgentMind makes

Until now AgentMind only read a person's repository. New is that a person can start a task in a new worktree, bring its work into the main checkout, remove the worktree, and restore it with its branch. Only `crates/changes/src/worktrees.rs` writes, and only after the click of the person at that computer.

Several agents in one folder change each other's files, and the person's. Codex and Claude Code both solve that with git worktrees, and the owner wants it as in Codex. Claude Code even moves a background session into a worktree by itself, unless it begins in one.

## What it does

- **Make:** `git worktree add` with a new branch, `agentmind/<words of the task>-<id>`, in `worktrees/<id>/<project>` of AgentMind's own data folder. When it begins at the branch that is checked out, a copy of what is not committed comes along, as in Codex. The names hold only what all three systems and git take.
- **Bring back:** the work since the start becomes changes in the main checkout that are not committed. It is one `git apply`, which checks every file first: it does all of it or nothing, and a file that is different in the same place is never written over. A second time brings only what is new.
- **Remove:** `git worktree remove`, only for worktrees in our own folder and only while no session is open there. The person first reads how many files and commits are nowhere else. `--force` is used only after that sentence named the files that are lost, and not when anything changed since. The branch stays when it has commits that no other branch has.
- **Restore:** `git worktree add` in the same place with the same branch, for a worktree that AgentMind removed, while its branch is there. Never over anything that is in that place. The graph notes the branch when the worktree goes (`meta`, `removed:<folder>`). What was not committed is not there again, because nothing kept it.

## What it never does

- It runs no hook, filter or other program that the repository names, as in the rest of `crates/changes`. So files of Git LFS are their short stand-ins in a new worktree, and no setup script runs.
- It never merges, commits, switches a branch, pushes, or touches the person's index.
- It removes nothing by itself. The one exception is a worktree whose agent did not start, as long as it holds nothing but copies from the main checkout.
- A teammate can do none of this. The team has no request for it, and a teammate's task still begins only in a folder where an agent has worked.

## Considered options

- **The agents' own option, `claude --worktree` and `codex exec --worktree`:** rejected. Neither takes the branch to begin at (looked at in Codex 0.178.0 and in Claude Code's documentation), each has its own place, names and rules for deleting, and AgentMind could not say what is whose. Worktrees that agents made this way are recognised, and their work can be brought back too.
- **A folder inside the repository, as Claude Code does:** rejected, because it needs a line in the person's `.gitignore`, and tools that walk the project find everything twice.
- **Switch the main checkout to the branch, as Codex does when a chat moves back:** rejected for now. It takes the person off their own branch, and does not work while the worktree has the branch. The branch is still there for whoever wants to merge it.
- **Keep the 15 newest and delete the rest, as Codex does:** rejected until there is a copy to restore from. A person's work is worth more than the space.

## Consequences

- Two notes for each worktree are git references that only that worktree has: `refs/worktree/agentmind-start`, the branch that its changes are compared with, and `refs/worktree/agentmind-shared`, the files it had in common with the main checkout last. Git removes them with the worktree.
- What git ignores, such as `.env`, is in a new or restored worktree only when `.worktreeinclude` at the top of the project lists it, by [the rules of Claude Code](https://code.claude.com/docs/en/worktrees): patterns as in `.gitignore`, and out of a folder that is ignored as a whole only when a pattern names that folder. A file is copied from the checkout that the task begins in, never a link, never over a file, and not when the branch of the worktree does not ignore it, because the agent would commit it. With more than 1 GB or 50,000 files the task does not start, and a sentence says why.
- AgentMind remembers which repository a worktree belonged to, so its sessions stay with their project after it is gone.
