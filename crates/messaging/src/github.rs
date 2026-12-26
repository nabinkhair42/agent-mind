//! Asks GitHub about one pull request or issue, with the person's own login in `gh`. An agent wrote the address, so only
//! what parses here may start a program, and it is built again from its parts.

use crate::Error;
use crate::agents::{QUICK, run_with};
use serde_json::Value;
use std::fmt;
use std::process::Command;
use std::time::Duration;

/// The largest picture of a person or a site that is taken.
const FACE_BYTES: usize = 200_000;
const FACE_TIME: Duration = Duration::from_secs(5);

/// A pull request or an issue on github.com.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Address {
    pub owner: String,
    pub repo: String,
    pub pull: bool,
    pub number: u32,
}

impl Address {
    /// None for everything else, also for a page below a pull request.
    pub fn parse(url: &str) -> Option<Self> {
        let parts: Vec<&str> = url.strip_prefix("https://github.com/")?.split('/').collect();
        let [owner, repo, kind @ ("pull" | "issues"), number] = parts[..] else { return None };
        let named = repo.len() <= 100
            && repo.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !matches!(repo, "" | "." | "..");
        let counted = !number.starts_with('0') && number.bytes().all(|b| b.is_ascii_digit());
        (is_login(owner) && named && counted).then_some(())?;
        Some(Self { owner: owner.into(), repo: repo.into(), pull: kind == "pull", number: number.parse().ok()? })
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let Self { owner, repo, pull, number } = self;
        write!(f, "https://github.com/{owner}/{repo}/{}/{number}", if *pull { "pull" } else { "issues" })
    }
}

/// Whether GitHub allows this name for an account.
fn is_login(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    pub title: String,
    pub author: String,
    /// In seconds since 1970.
    pub at: i64,
    pub state: State,
    /// Added lines, removed lines and files, which only a pull request has.
    pub changes: Option<[u64; 3]>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// It is not there, or this login may not see it.
    This,
    /// `gh` is not on this computer, or nobody is logged in there.
    All,
}

pub fn ask(address: &Address) -> Result<Item, Refused> {
    ask_with("gh", address)
}

/// What it means for the other questions that `gh` gave no answer to one.
fn silent(e: Error) -> Refused {
    if matches!(e, Error::NoCommand(_)) { Refused::All } else { Refused::This }
}

fn ask_with(gh: &str, address: &Address) -> Result<Item, Refused> {
    let (kind, fields) = if address.pull {
        ("pr", "title,author,createdAt,state,additions,deletions,changedFiles,isDraft")
    } else {
        ("issue", "title,author,createdAt,state")
    };
    let args = [kind, "view", &address.to_string(), "--json", fields, "--jq", ".createdAt |= fromdate"];
    // Not in the folder of a project, whose settings for Git are nobody's here.
    let env = [("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1")];
    let said = run_with(gh, &args, Some(&std::env::temp_dir()), &env, QUICK).map_err(silent)?;
    if !said.ok {
        return Err(if said.err.contains("gh auth login") { Refused::All } else { Refused::This });
    }
    item(&said.out).ok_or(Refused::This)
}

fn item(json: &str) -> Option<Item> {
    let row: Value = serde_json::from_str(json).ok()?;
    let state = match row["state"].as_str()? {
        "MERGED" => State::Merged,
        "CLOSED" => State::Closed,
        "OPEN" if row["isDraft"] == true => State::Draft,
        "OPEN" => State::Open,
        _ => return None,
    };
    let [added, removed, files] = ["additions", "deletions", "changedFiles"].map(|name| row[name].as_u64());
    let changes = added.zip(removed).zip(files).map(|((added, removed), files)| [added, removed, files]);
    Some(Item {
        title: row["title"].as_str()?.into(),
        author: row["author"]["login"].as_str().unwrap_or_default().into(),
        at: row["createdAt"].as_i64()?,
        state,
        changes,
    })
}

/// The picture of an account, as GitHub gives it to anyone.
pub fn face(login: &str) -> Option<Vec<u8>> {
    is_login(login).then(|| load(&format!("https://github.com/{login}.png?size=64")))?
}

/// The icon of a site, from the one place where most have it. The site learns that somebody asked, and nothing of the
/// address or the conversation.
pub fn icon(site: &str) -> Option<Vec<u8>> {
    is_public(site).then(|| load(&format!("https://{site}/favicon.ico")))?
}

/// Whether it is a plain name on the internet: no number, no port, and nothing that only a network at home or at work knows.
fn is_public(site: &str) -> bool {
    let parts: Vec<&str> = site.split('.').collect();
    let plain = |part: &&str| {
        (1..=63).contains(&part.len())
            && !part.starts_with('-')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let last = parts.last().unwrap_or(&"").to_ascii_lowercase();
    let own = [
        "local",
        "localhost",
        "internal",
        "intranet",
        "lan",
        "home",
        "corp",
        "private",
        "arpa",
        "test",
        "example",
        "invalid",
        "onion",
    ];
    parts.len() > 1
        && site.len() <= 253
        && parts.iter().all(plain)
        && !last.bytes().all(|b| b.is_ascii_digit())
        && !own.contains(&last.as_str())
}

fn load(url: &str) -> Option<Vec<u8>> {
    let mut curl = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut curl, 0x0800_0000); // No console window.
    // `-q` first: it leaves out what the person's own settings for curl would add.
    curl.args(["-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "2", "--max-time", "5"]);
    curl.args(["--max-filesize", &FACE_BYTES.to_string(), url]);
    let got = agentmind::ingest::output(&mut curl, FACE_TIME).ok()?;
    (got.status.success() && got.stdout.len() <= FACE_BYTES).then_some(got.stdout)
}

#[cfg(test)]
mod tests;
