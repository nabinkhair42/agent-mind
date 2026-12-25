//! Opens a folder outside AgentMind. Its path comes from a transcript, so it is only ever shown, never run.

use gpui_kit::*;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// What this system calls its file manager.
pub const FILES: &str = if cfg!(target_os = "macos") {
    "Finder"
} else if cfg!(windows) {
    "File Explorer"
} else {
    "Files"
};

static CODE: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Reads the disk, so not on the window's thread.
pub fn is_there(folder: &Path) -> bool {
    folder.is_absolute() && folder.is_dir()
}

/// Marks a folder in the file manager. On a Mac a folder can be a program, which opening it would start.
pub fn show(folder: PathBuf, cx: &App) {
    cx.spawn(async move |cx| {
        let asked = folder.clone();
        if cx.background_spawn(async move { is_there(&asked) }).await {
            // Windows finds nothing by a path with `/` in it.
            let folder: PathBuf = folder.components().collect();
            cx.update(|cx| match folder.parent() {
                Some(_) => cx.reveal_path(&folder),
                // The top of a drive or a network share lies in no folder to mark it in, and is never a program.
                None => cx.open_with_system(&folder),
            });
        }
    })
    .detach();
}

/// Looks for VS Code. Reads the disk, so not on the window's thread.
pub fn find_code() {
    CODE.get_or_init(|| {
        let from = |name| std::env::var_os(name).map(PathBuf::from);
        let places: Vec<PathBuf> = if cfg!(target_os = "macos") {
            let app = "Applications/Visual Studio Code.app/Contents/Resources/app/bin/code";
            [Some(PathBuf::from("/")), from("HOME")].into_iter().flatten().map(|at| at.join(app)).collect()
        } else if cfg!(windows) {
            // Not `code.cmd`: that would need a shell.
            let app = Path::new("Microsoft VS Code").join("Code.exe");
            [from("LOCALAPPDATA").map(|at| at.join("Programs")), from("ProgramFiles")].into_iter().flatten().map(|at| at.join(&app)).collect()
        } else {
            std::env::var_os("PATH").iter().flat_map(std::env::split_paths).map(|at| at.join("code")).collect()
        };
        // A folder named `code` can lie in PATH.
        places.into_iter().find(|place| place.is_absolute() && place.is_file())
    });
}

pub fn has_code() -> bool {
    matches!(CODE.get(), Some(Some(_)))
}

/// With the folder as one argument, and in a window of its own: a setting of VS Code can make a folder replace the last one.
pub fn open_in_code(folder: PathBuf) {
    start_code(move || is_there(&folder).then(|| ["--new-window".into(), folder.into()]));
}

/// Opens a file in VS Code at a line, or marks it in the file manager. Never with the program it belongs to, which could
/// run it. Whether it may be opened was decided before.
pub fn open_file(file: PathBuf, line: Option<u32>, cx: &App) {
    // Windows wants its own separators.
    let file: PathBuf = file.components().collect();
    if !has_code() {
        return cx.reveal_path(&file);
    }
    let mut place = file.into_os_string();
    place.push(format!(":{}", line.unwrap_or(1)));
    start_code(move || Some(["--goto".into(), place]));
}

/// `with` can read the disk.
fn start_code(with: impl FnOnce() -> Option<[OsString; 2]> + Send + 'static) {
    let Some(Some(code)) = CODE.get() else { return };
    // A thread of its own, because it waits until the program has ended.
    std::thread::spawn(move || {
        let Some(with) = with() else { return };
        // Set by a VS Code that started AgentMind, it makes the next one run what it is given as a program.
        if let Err(e) = Command::new(code).args(with).env_remove("ELECTRON_RUN_AS_NODE").status() {
            eprintln!("agentmind: could not start VS Code: {e}");
        }
    });
}
