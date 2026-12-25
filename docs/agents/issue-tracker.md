# Issue tracker: local Markdown

Issues and specs are Markdown files in `.scratch/`, which git ignores.

- One folder for each piece of work: `.scratch/<slug>/`
- Its spec, if it has one: `.scratch/<slug>/spec.md`
- One file for each issue: `.scratch/<slug>/issues/<NN>-<slug>.md`, numbered from `01`
- A `**Status:**` line near the top: a role from `triage-labels.md`, or `claimed` while someone works on it, or `resolved`
- A `**Blocked by:**` line with the numbers of issues that must be resolved first
- Discussion goes at the end of the file, under `## Comments`

"Publish to the issue tracker" means: create such a file. "Fetch the ticket" means: read it.

To pick work, take the lowest number that is `ready-for-agent` and whose blockers are all `resolved`. Set it to `claimed` before you start.
