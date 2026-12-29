//! Asks GitHub about one pull request or issue, with the person's own login in `gh`. An agent wrote the address, so only
//! what parses here may start a program, and it is built again from its parts.

use crate::Error;
use crate::agents::{QUICK, run_with};
use serde_json::Value;
use std::fmt;
use std::process::Command;
use std::time::Duration;

/// Of a person or a site.
const FACE_BYTES: usize = 200_000;
const FACE_TIME: Duration = Duration::from_secs(5);
const FACE_REDIRECTS: u8 = 2;
const ICON_REDIRECTS: u8 = 0;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Address {
    pub owner: String,
    pub repo: String,
    pub pull: bool,
    pub number: u32,
}

impl Address {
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
    /// Added lines, removed lines and files.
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

/// What this means for the other questions.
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

pub fn face(login: &str) -> Option<Vec<u8>> {
    // GitHub sends the request on to where the pictures are.
    is_login(login).then(|| load(&format!("https://github.com/{login}.png?size=64"), FACE_REDIRECTS))?
}

/// The one place where most sites have it. The site learns that somebody asked, and nothing of the address or the
/// conversation. A site that sends the request on gets no icon, because that could lead to a name that `is_public` keeps
/// out.
pub fn icon(site: &str) -> Option<Vec<u8>> {
    is_public(site).then(|| load(&format!("https://{site}/favicon.ico"), ICON_REDIRECTS))?
}

/// No number, no port, and nothing that only a network at home or at work knows.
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

/// With more `redirects` than allowed curl fails, also when none is.
fn curl(url: &str, redirects: u8) -> Command {
    let mut curl = Command::new("curl");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut curl, 0x0800_0000); // No console window.
    // `-q` first: it leaves out what the person's own settings for curl would add.
    curl.args(["-q", "-fsSL", "--proto", "=https", "--proto-redir", "=https", "--max-time", "5"]);
    curl.args(["--max-redirs", &redirects.to_string(), "--max-filesize", &FACE_BYTES.to_string(), url]);
    curl
}

fn load(url: &str, redirects: u8) -> Option<Vec<u8>> {
    let got = agentmind::ingest::output(&mut curl(url, redirects), FACE_TIME).ok()?;
    (got.status.success() && got.stdout.len() <= FACE_BYTES).then_some(got.stdout)
}

#[cfg(test)]
mod tests;
