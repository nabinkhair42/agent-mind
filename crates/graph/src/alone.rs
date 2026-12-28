//! Tasks without a project. Each works in a new folder of its own, `<Documents>/AgentMind/2026-01-31-1`, and all of them
//! stand under one project.

use std::path::Path;

/// The folder that holds theirs.
pub const HOME: &str = "AgentMind";

/// The name of that project, as the graph has it. It is `local/`, because it means nothing to other computers.
pub const PROJECT: &str = "local/No project";

/// Under which name `local_id` keeps its id. No folder has this one.
pub(crate) const KEY: &str = "no project";

/// The folder of such a task, when `folder` is one or lies in one. It is known by its name alone, so it stays one after a
/// restart, and also when it is gone.
pub fn of(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|at| {
        at.parent().is_some_and(|parent| parent.ends_with(HOME))
            && at.file_name().and_then(|name| name.to_str()).is_some_and(dated)
    })
}

/// `2026-01-31-1`
fn dated(name: &str) -> bool {
    let parts: Vec<_> = name.split('-').collect();
    matches!(parts[..], [year, month, day, count] if [year.len(), month.len(), day.len()] == [4, 2, 2] && !count.is_empty())
        && parts.iter().all(|part| part.bytes().all(|b| b.is_ascii_digit()))
}
