//! Opens a folder outside AgentMind. Its path comes from a transcript, so it is only ever shown, never run.

use gpui_kit::*;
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
            cx.update(|cx| cx.reveal_path(&folder));
        }
    })
    .detach();
}

/// Looks for VS Code. Reads the disk, so not on the window's thread.
pub fn find_code() {
    CODE.get_or_init(|| {
        let from = |name| std::env::var_os(name).map(PathBuf::from);
        let places: Vec<PathBuf> = if cfg!(target_os = "macos") {
            let app = "Applications/Visual Studio Code.app";
            [Some(PathBuf::from("/")), from("HOME")].into_iter().flatten().map(|at| at.join(app)).collect()
        } else if cfg!(windows) {
            // Not `code.cmd`: that would need a shell.
            let app = Path::new("Microsoft VS Code").join("Code.exe");
            [from("LOCALAPPDATA").map(|at| at.join("Programs")), from("ProgramFiles")].into_iter().flatten().map(|at| at.join(&app)).collect()
        } else {
            std::env::var_os("PATH").iter().flat_map(std::env::split_paths).map(|at| at.join("code")).collect()
        };
        places.into_iter().find(|place| place.is_absolute() && place.exists())
    });
}

pub fn has_code() -> bool {
    matches!(CODE.get(), Some(Some(_)))
}

/// Without a shell, and with the folder as one argument.
pub fn open_in_code(folder: PathBuf) {
    let Some(Some(code)) = CODE.get() else { return };
    // A thread of its own, because it waits until the program has ended.
    std::thread::spawn(move || {
        if !is_there(&folder) {
            return;
        }
        let mut command = if cfg!(target_os = "macos") {
            let mut open = Command::new("/usr/bin/open");
            open.arg("-a").arg(code);
            open
        } else {
            Command::new(code)
        };
        if let Err(e) = command.arg(folder).status() {
            eprintln!("agentmind: could not start VS Code: {e}");
        }
    });
}
