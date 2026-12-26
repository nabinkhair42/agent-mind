//! One AgentMind at a time, and a newer one takes the place of an older one. A second start asks the first through a file
//! in the data folder, which only this person can open: it holds the version that wants to start.

use crate::agents::Folders;
use crate::app::{App, Reply, text};
use agentmind_sync::internet;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Between two looks of the one that runs, and of the one that waits.
const LOOK: Duration = Duration::from_millis(500);
const WAIT: Duration = Duration::from_millis(50);

/// What became of a start.
pub enum Start {
    Mine(Box<App>),
    /// The one that runs is as new, and shows itself.
    Theirs,
    /// The one that runs has not closed yet.
    Waiting,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.trim().split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// False also when one of the two is no version.
pub fn newer(version: &str, than: &str) -> bool {
    numbers(version).zip(numbers(than)).is_some_and(|(version, than)| version > than)
}

fn asked(folders: &Folders) -> PathBuf {
    folders.data.join("start.version")
}

/// Starts the engine, and asks the one that runs for its place. Waits for it as long as `patience` says, so call it in
/// the background or with little.
pub fn start(folders: &Folders, patience: Duration) -> Reply<Start> {
    start_as(VERSION, folders, patience, |folders| App::try_open_on(folders, internet()))
}

fn start_as(
    version: &str,
    folders: &Folders,
    patience: Duration,
    open: impl Fn(Folders) -> Reply<Option<App>>,
) -> Reply<Start> {
    let begun = Instant::now();
    let ask = asked(folders);
    if let Some(app) = open(folders.clone())? {
        let _ = fs::remove_file(ask); // From a start that gave up.
        return Ok(Start::Mine(app.into()));
    }
    fs::write(&ask, version).map_err(text)?;
    loop {
        if let Some(app) = open(folders.clone())? {
            let _ = fs::remove_file(ask);
            return Ok(Start::Mine(app.into()));
        }
        if !ask.exists() {
            return Ok(Start::Theirs);
        }
        if begun.elapsed() >= patience {
            return Ok(Start::Waiting);
        }
        std::thread::sleep(WAIT);
    }
}

impl App {
    /// Calls `answer` when another AgentMind wants to start: with true for a newer one, which gets the place once this
    /// program has ended, and else with false. Then `answer` says whether this one has shown itself instead.
    pub fn on_start(&self, answer: impl Fn(bool) -> bool + Send + 'static) {
        self.on_start_as(VERSION, answer);
    }

    fn on_start_as(&self, version: &'static str, answer: impl Fn(bool) -> bool + Send + 'static) {
        let (ask, open) = (asked(&self.folders), Arc::downgrade(&self.agents));
        std::thread::spawn(move || {
            while open.strong_count() > 0 {
                std::thread::sleep(LOOK);
                let Some(theirs) = fs::read_to_string(&ask).ok().filter(|theirs| numbers(theirs).is_some()) else {
                    continue;
                };
                if newer(&theirs, version) {
                    answer(true);
                    return;
                }
                if answer(false) {
                    let _ = fs::remove_file(&ask);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn versions_are_compared_by_their_numbers() {
        for (version, than, is) in [
            ("0.10.0", "0.9.9", true),
            ("1.0.0", "0.9.0", true),
            ("0.1.0", "0.1.0", false),
            ("0.1.0", "0.2.0", false),
            ("2", "0.1.0", false),
            ("0.2.0-x", "0.1.0", false),
        ] {
            assert_eq!(newer(version, than), is, "{version} and {than}");
        }
    }

    #[test]
    fn a_newer_one_takes_over_and_any_other_leaves_the_first_alone() {
        let data = std::env::temp_dir().join(format!("agentmind-start-{}", std::process::id()));
        fs::create_dir_all(&data).unwrap();
        let folders = Folders { data: data.clone(), ..Default::default() };
        let open = |folders| App::try_open_on(folders, internet());
        let start = |version, patience| start_as(version, &folders, Duration::from_secs(patience), open).unwrap();

        let Start::Mine(first) = start("0.2.0", 0) else { panic!("nobody else runs") };
        let (tell, told) = channel();
        let shows = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let shown = shows.clone();
        let running = Arc::new(std::sync::Mutex::new(Some(first)));
        let place = running.clone();
        running.lock().unwrap().as_ref().unwrap().on_start_as("0.2.0", move |newer| {
            tell.send(newer).unwrap();
            if newer {
                std::thread::sleep(Duration::from_millis(300)); // It finishes a follow-up.
                place.lock().unwrap().take();
            }
            shown.load(std::sync::atomic::Ordering::SeqCst)
        });
        for version in ["0.1.0", "0.2.0"] {
            assert!(matches!(start(version, 20), Start::Theirs), "{version} does not replace 0.2.0");
            assert!(!told.recv().unwrap());
        }
        shows.store(false, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(start("0.2.0", 0), Start::Waiting), "it has no window to show");
        shows.store(true, std::sync::atomic::Ordering::SeqCst);
        assert!(matches!(start("0.10.0", 20), Start::Mine(_)));
        assert!(told.iter().last().unwrap(), "it was asked to leave");
        assert!(!asked(&folders).exists());
        fs::remove_dir_all(data).unwrap();
    }
}
