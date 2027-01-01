//! The paths come from a transcript, so they are only ever shown, never run.

use super::parts::{Toast, Tone};
use gpui_kit::*;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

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

/// Where a file that the person saves goes first. Reads the disk too.
pub fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    Some(home.join("Downloads")).filter(|folder| folder.is_dir()).unwrap_or(home)
}

/// A name without its ending that every system takes, or `usual` when nothing is left of it.
pub fn plain_name(name: &str, usual: &str) -> String {
    let fits = |c: char| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c };
    let plain: String = name.chars().map(fits).take(80).collect();
    let plain = plain.trim_matches([' ', '.']);
    if plain.is_empty() { usual } else { plain }.into()
}

/// Marks it and does not open it: on a Mac a folder can be a program, which would start.
pub fn show(folder: PathBuf, window: &Window, cx: &App) {
    window
        .spawn(cx, async move |cx| {
            let asked = folder.clone();
            if !cx.background_spawn(async move { is_there(&asked) }).await {
                failed("The folder cannot be opened", GONE.into(), cx);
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

/// Marks a file in the file manager, and never opens it.
pub fn reveal(file: PathBuf, window: &Window, cx: &App) {
    with_system(file, false, window, cx);
}

/// Opens a file with the program that the system gives its kind. Only after a click of the person on a file below the
/// folder of their session (ADR 0053): the system runs a program or a script that has such a name.
pub fn open_usual(file: PathBuf, window: &Window, cx: &App) {
    with_system(file, true, window, cx);
}

fn with_system(file: PathBuf, opens: bool, window: &Window, cx: &App) {
    window
        .spawn(cx, async move |cx| {
            let asked = file.clone();
            // The link itself, which may lead nowhere: the system says so then.
            let there = cx.background_spawn(async move { asked.symlink_metadata().is_ok() }).await;
            if !there {
                let title = if opens { "The file cannot be opened" } else { "The file cannot be found" };
                return failed(title, MOVED.into(), cx);
            }
            // Windows finds nothing by a path with `/` in it.
            let file: PathBuf = file.components().collect();
            let _ = cx.update(|_, cx| if opens { cx.open_with_system(&file) } else { cx.reveal_path(&file) });
        })
        .detach();
}

const GONE: &str = "The folder was moved or deleted.";
const MOVED: &str = "It was moved or deleted.";

fn failed(title: &'static str, why: String, cx: &mut AsyncWindowContext) {
    let _ = cx.update(|window, cx| Toast::new("folder", Tone::Bad, title).about(why).show(window, cx));
}

/// Reads the disk, so not on the window's thread.
pub fn find_code() {
    CODE.get_or_init(|| {
        let from = |name| std::env::var_os(name).map(PathBuf::from);
        let places: Vec<PathBuf> = if cfg!(target_os = "macos") {
            let app = "Applications/Visual Studio Code.app/Contents/Resources/app/bin/code";
            [Some(PathBuf::from("/")), from("HOME")].into_iter().flatten().map(|at| at.join(app)).collect()
        } else if cfg!(windows) {
            // Not `code.cmd`: that would need a shell.
            let app = Path::new("Microsoft VS Code").join("Code.exe");
            [from("LOCALAPPDATA").map(|at| at.join("Programs")), from("ProgramFiles")]
                .into_iter()
                .flatten()
                .map(|at| at.join(&app))
                .collect()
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

/// With the folder as one argument, and in a window of its own: a setting of VS Code can make a folder replace the last
/// one.
pub fn open_in_code(folder: PathBuf, window: &Window, cx: &App) {
    start_code(move || is_there(&folder).then(|| ["--new-window".into(), folder.into()]), window, cx);
}

/// Opens a file in VS Code at a line, or marks it in the file manager. Never with the program it belongs to, which
/// could run it. Whether it may be opened was decided before.
pub fn open_file(file: PathBuf, line: Option<u32>, window: &Window, cx: &App) {
    // Windows wants its own separators.
    let file: PathBuf = file.components().collect();
    if !has_code() {
        return cx.reveal_path(&file);
    }
    let mut place = file.into_os_string();
    place.push(format!(":{}", line.unwrap_or(1)));
    start_code(move || Some(["--goto".into(), place]), window, cx);
}

fn start_code(with: impl FnOnce() -> Option<[OsString; 2]> + Send + 'static, window: &Window, cx: &App) {
    let Some(Some(code)) = CODE.get() else { return };
    let (tell, told) = async_channel::bounded(1);
    // A thread of its own, because it waits until the program has ended.
    std::thread::spawn(move || {
        let why = match with() {
            // Set by a VS Code that started AgentMind, it makes the next one run what it is given as a program.
            Some(with) => {
                Command::new(code).args(with).env_remove("ELECTRON_RUN_AS_NODE").status().err().map(|e| e.to_string())
            }
            None => Some(GONE.into()),
        };
        why.map(|why| tell.send_blocking(why))
    });
    window
        .spawn(cx, async move |cx| {
            if let Ok(why) = told.recv().await {
                failed("VS Code did not open", why, cx);
            }
        })
        .detach();
}
