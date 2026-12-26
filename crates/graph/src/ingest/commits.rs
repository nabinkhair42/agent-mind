//! The commits that an agent's command made, as git knows them.

use super::project::{join, main_folder, tidy};
use super::rows::calls;
use super::{Ingester, Pass, Res};
use crate::cursor;
use crate::error::Error;
use crate::grok;
use crate::store::put_node;
use regex::Regex;
use rusqlite::Transaction;
use serde_json::Value;
use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Commit {
    /// In seconds since 1970.
    at: i64,
    hash: String,
    /// Its first line.
    subject: String,
}

/// A commit that a command made, in the repository `root`.
struct Made {
    root: String,
    hash: String,
    subject: String,
}

/// The commits of one repository since a time, as they were when git was asked.
pub(super) struct Log {
    since: i64,
    asked: i64,
    commits: Vec<Commit>,
}

/// Shorter than others wait for the graph, which is locked while a transcript is read.
const GIT_LIMIT: Duration = Duration::from_secs(20);

const GIT_RETRY: Duration = Duration::from_secs(10 * 60);

/// One command an agent ran. It began at `from`, in seconds since 1970.
pub(crate) struct Run<'a> {
    pub command: &'a str,
    pub cwd: &'a str,
    pub from: i64,
    pub output: &'a str,
}

impl Ingester {
    /// Stores the commits one command made. Agents often commit with -q, which prints nothing, so git is asked too.
    /// Another agent can commit in the same seconds, so a commit counts only when git printed it for this
    /// command, or when its first line is in the command itself.
    pub(super) fn commits(
        &mut self,
        tx: &Transaction,
        pass: &mut Pass,
        row: &[u8],
        id: &str,
        output: &str,
        at: &str,
    ) -> Res<()> {
        let mut row: Value = serde_json::from_str(&String::from_utf8_lossy(row)).unwrap_or_default();
        grok::complete(tx, &mut row)?; // It changes only its own rows and those of Cursor.
        let Some(command) = calls(&row).find(|(call, _)| *call == id).map(|(_, command)| command) else {
            return Ok(());
        };
        let cwd = match row["payload"]["args"]["cwd"].as_str().or(cursor::folder(&row, id)) {
            Some(folder) => join(&pass.src.cwd, folder), // Kiro's and Cursor's.
            None => row["cwd"].as_str().unwrap_or(&pass.src.cwd).to_string(),
        };
        // Kiro writes this row when the command has ended, or without a time. It began after the last message.
        let began = pass.beside.as_ref().map(|beside| beside.said.as_str()).filter(|said| !said.is_empty());
        let from = seconds(tx, began.or(row["timestamp"].as_str()).unwrap_or_default())?;
        self.commits_of(tx, pass, Run { command: &command, cwd: &cwd, from, output }, at)
    }

    /// The commits a command that ended at `at` made, in its own folder or the folders it names.
    pub(crate) fn commits_of(&mut self, tx: &Transaction, pass: &mut Pass, run: Run, at: &str) -> Res<()> {
        let Run { command, cwd, from, output } = run;
        static PRINTED: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?m)^\[[^\[\]\n]+ ([0-9a-f]{7,40})\] (.+)$").expect("a valid pattern"));
        if !can_commit(command) {
            return Ok(());
        }
        let cwd = tidy(cwd);
        let to = seconds(tx, pass.beside.as_ref().and_then(|beside| beside.until.as_deref()).unwrap_or(at))? + 1;

        let mut printed: Vec<(String, String)> =
            PRINTED.captures_iter(output).map(|c| (c[1].to_string(), c[2].trim().to_string())).collect();
        let mut found = Vec::new();
        let squeezed = squeeze(command);
        let mut roots = Vec::new();
        for folder in std::iter::once(cwd.clone()).chain(folders(command).map(|folder| join(&cwd, folder))) {
            if let Some(root) = self.root(&folder)
                && !roots.contains(&root)
            {
                roots.push(root);
            }
        }
        for root in &roots {
            for Commit { hash, subject, .. } in
                self.log(root, from, to)?.iter().filter(|commit| (from..=to).contains(&commit.at))
            {
                let known = printed.iter().position(|(short, _)| hash.starts_with(short));
                let words = squeeze(subject);
                if known.is_some() || (words.len() >= 8 && squeezed.contains(&words)) {
                    known.map(|i| printed.remove(i));
                    found.push(Made { root: root.clone(), hash: hash.clone(), subject: subject.clone() });
                }
            }
        }
        let home = roots.last().unwrap_or(&cwd).clone();
        found.extend(printed.into_iter().map(|(hash, subject)| Made { root: home.clone(), hash, subject })); // Gone from the repository.
        for Made { root, hash, subject } in found {
            let id = format!("commit:{}:{hash}", self.project(tx, &root)?.id);
            put_node(tx, &id, "commit", &format!("{} {subject}", &hash[..7]), "", at)?;
            pass.did(tx, "committed", &id, at)?;
        }
        Ok(())
    }

    /// Every commit git still knows of, including amended ones and those of removed branches.
    fn log(&mut self, root: &str, from: i64, to: i64) -> Res<&[Commit]> {
        let repository = main_folder(root);
        let known = self.logs.get(&repository);
        if known.is_none_or(|log| from < log.since || to > log.asked) {
            let since = known.map_or(from, |log| log.since.min(from)) - 30 * 86400;
            let asked = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            let since_arg = format!("--since=@{since}");
            let out =
                self.git(root, &["log", "--all", "--reflog", "--no-show-signature", "--format=%ct %H %s", &since_arg])?;
            let commit = |line: &str| {
                let mut parts = line.splitn(3, ' ');
                Some(Commit {
                    at: parts.next()?.parse().ok()?,
                    hash: parts.next()?.to_string(),
                    subject: parts.next()?.to_string(),
                })
            };
            let commits = out.unwrap_or_default().lines().filter_map(commit).collect();
            self.logs.insert(repository.clone(), Log { since, asked, commits });
        }
        Ok(&self.logs[&repository].commits)
    }

    /// None when git refuses. An error when it was cut off, so that the transcript is read again later: "no commits"
    /// would otherwise be recorded for good.
    pub(super) fn git(&mut self, root: &str, args: &[&str]) -> Res<Option<String>> {
        if self.stuck.get(root).is_none_or(|at| at.elapsed() > GIT_RETRY) {
            if let Some(answer) = git(root, args, GIT_LIMIT) {
                return Ok(answer);
            }
            self.stuck.insert(root.into(), Instant::now());
        }
        Err(Error::GitSilent)
    }
}

/// Runs a command that must not hold anything up for good. What it writes to standard error is left out.
pub fn output(command: &mut Command, limit: Duration) -> io::Result<Output> {
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut pipe = child.stdout.take().expect("a pipe");
    let (done, read) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = done.send(pipe.read_to_end(&mut out).map(|_| out));
    });
    let read = read.recv_timeout(limit);
    if read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    let stdout = read.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "it did not answer in time"))??;
    Ok(Output { status, stdout, stderr: Vec::new() })
}

/// Runs git in a folder that may belong to anyone: nothing it is configured to start may run.
/// None when it was cut off, and Some(None) when it is missing or refuses.
fn git(folder: &str, args: &[&str], limit: Duration) -> Option<Option<String>> {
    let mut command = Command::new("git");
    // Ctrl+C must not stop git halfway: its commits would then be missing for good.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0800_0000); // No console, and no window for one.
    command
        .args(["--no-optional-locks", "--no-pager", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null"])
        .args(["-c", "log.showSignature=false", "-C", folder])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    match output(&mut command, limit) {
        Err(e) if e.kind() == io::ErrorKind::TimedOut => None,
        // Without a code, something stopped it.
        Ok(out) if out.status.code().is_none() => None,
        out => Some(out.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())),
    }
}

/// Leaves out what a shell needs around a text, so a commit's first line can be found in its command.
fn squeeze(text: &str) -> String {
    text.chars().filter(|c| !c.is_whitespace() && !"\"'`\\".contains(*c)).collect()
}

/// Whether a command can make a commit.
pub(crate) fn can_commit(command: &str) -> bool {
    static COMMITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\bgit\b[^\n;&|]*\b(?:commit|cherry-pick|revert|merge|am)\b").expect("a valid pattern")
    });
    COMMITS.is_match(command)
}

/// The folders that a command goes to. Only in quotes can one have a space.
// shortcut: `my\ shop` is not read, add it when an agent writes paths like that.
pub(super) fn folders(command: &str) -> impl Iterator<Item = &str> {
    static FOLDER: LazyLock<Regex> = LazyLock::new(|| {
        let quoted = r#"\\?"([^"\n]+)"|'([^'\n]+)'"#;
        let plain = r#"\\?["']?((?:[A-Za-z]:(?:\\+[^\s"'\\;&|)$`]+)+|[^\s"'\\;&|)$`]+))"#;
        // A quote right behind `cd` is the end of a text.
        let (goes, workdir) = (r"\b(?:cd|git\s+-C)", r#"\bworkdir\\?["']?\s*:"#);
        Regex::new(&format!(r"(?:{goes}\s+|{workdir}\s*)(?:{quoted})|(?:{goes}|{workdir})\s*{plain}"))
            .expect("a valid pattern")
    });
    // In JSON the quote at the end has a backslash before it.
    FOLDER
        .captures_iter(command)
        .filter_map(|c| c.iter().skip(1).flatten().next())
        .map(|folder| folder.as_str().trim_end_matches('\\'))
}

pub(super) fn seconds(tx: &Transaction, at: &str) -> rusqlite::Result<i64> {
    tx.query_row("SELECT coalesce(unixepoch(?1), 0)", [at], |r| r.get(0))
}
