//! Opens a folder outside AgentMind. Its path comes from a transcript, so it is only ever shown, never run.

use super::parts::{Toast, Tone};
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
pub fn show(folder: PathBuf, window: &Window, cx: &App) {
    window.spawn(cx, async move |cx| {
        let asked = folder.clone();
        if !cx.background_spawn(async move { is_there(&asked) }).await {
            failed(GONE.into(), cx);
        } else {
            // Windows finds nothing by a path with `/` in it.
            let folder: PathBuf = folder.components().collect();
            let _ = cx.update(|_, cx| match folder.parent() {
                Some(_) => cx.reveal_path(&folder),
                // The top of a drive or a network share lies in no folder to mark it in, and is never a program.
                None => cx.open_with_system(&folder),
            });
        }
    })
    .detach();
}

const GONE: &str = "It was moved or deleted.";

fn failed(why: String, cx: &mut AsyncWindowContext) {
    let _ = cx.update(|window, cx| Toast::new("folder", Tone::Bad, "The folder cannot be opened").about(why).show(window, cx));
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
pub fn open_in_code(folder: PathBuf, window: &Window, cx: &App) {
    let Some(Some(code)) = CODE.get() else { return };
    let (tell, told) = async_channel::bounded(1);
    // A thread of its own, because it waits until the program has ended.
    std::thread::spawn(move || {
        // Set by a VS Code that started AgentMind, it makes the next one run the folder as a program.
        let run = || Command::new(code).arg("--new-window").arg(&folder).env_remove("ELECTRON_RUN_AS_NODE").status();
        let why = if is_there(&folder) { run().err().map(|e| format!("VS Code did not start: {e}")) } else { Some(GONE.into()) };
        why.map(|why| tell.send_blocking(why))
    });
    window
        .spawn(cx, async move |cx| {
            if let Ok(why) = told.recv().await {
                failed(why, cx);
            }
        })
        .detach();
}
