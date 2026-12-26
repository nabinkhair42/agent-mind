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
mod tests {
    use super::*;

    #[test]
    fn without_gh_nothing_else_is_asked() {
        assert_eq!(silent(Error::NoCommand("gh".into())), Refused::All);
        assert_eq!(silent("no answer in time".into()), Refused::This);
    }

    #[test]
    fn only_the_plain_address_of_one_pull_request_or_issue_counts() {
        for good in ["https://github.com/acme/shop/pull/297", "https://github.com/a-c-me/.shop_1.x/issues/1"] {
            assert_eq!(Address::parse(good).unwrap().to_string(), good);
        }
        let long = format!("https://github.com/{}/shop/pull/1", "a".repeat(40));
        for bad in [
            "http://github.com/acme/shop/pull/1",
            "https://github.com.evil.example/acme/shop/pull/1",
            "https://github.com@evil.example/acme/shop/pull/1",
            "https://GitHub.com/acme/shop/pull/1",
            "https://github.com/acme/shop/pull/1/files",
            "https://github.com/acme/shop/pull/1?x=1",
            "https://github.com/acme/shop/pull/1#a",
            "https://github.com/acme/shop/pull/",
            "https://github.com/acme/shop/pull/01",
            "https://github.com/acme/shop/pull/-1",
            "https://github.com/acme/shop/pull/1 --web",
            "https://github.com/acme/shop/pull/99999999999",
            "https://github.com/acme/shop/pulls/1",
            "https://github.com/acme/../pull/1",
            "https://github.com/acme//pull/1",
            "https://github.com/-acme/shop/pull/1",
            "https://github.com/ac_me/shop/pull/1",
            "https://github.com/acme/sh%2fop/pull/1",
            "https://github.com/acme/shöp/pull/1",
            &long,
        ] {
            assert_eq!(Address::parse(bad), None, "{bad}");
        }
        assert!(!is_login("app/dependabot") && !is_login("") && is_login("ana-1"));
    }

    #[test]
    fn only_a_public_site_is_asked_for_its_icon() {
        for good in ["docs.rs", "a-b.docs.example.com", "GitHub.com", "xn--bcher-kva.ch"] {
            assert!(is_public(good), "{good}");
        }
        for bad in [
            "",
            "localhost",
            "router",
            "nas.local",
            "wiki.corp",
            "10.0.0.1",
            "0x7f.1",
            "[::1]",
            "docs.rs:8080",
            "docs.rs.",
            "-a.com",
            "a b.com",
            "bücher.ch",
            "a.com/x",
            "evil.example",
        ] {
            assert!(!is_public(bad), "{bad}");
        }
    }

    /// A stand-in for `gh`. The real one, with somebody's login, is never started here.
    #[cfg(unix)]
    #[test]
    fn a_stand_in_for_gh_answers() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = std::env::temp_dir().join(format!("agentmind-gh-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let gh = folder.join("gh");
        let ask = |url: &str, script: &str| {
            std::fs::write(&gh, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
            ask_with(gh.to_str().unwrap(), &Address::parse(url).unwrap())
        };
        let pull = "https://github.com/acme/shop/pull/7";
        let answer = r#"[ "$GH_PROMPT_DISABLED $1 $2 $3" = "1 pr view https://github.com/acme/shop/pull/7" ] || exit 1
echo '{"additions":59,"author":{"login":"ana"},"changedFiles":5,"createdAt":1798091000,"deletions":1,"isDraft":true,"state":"OPEN","title":"Count in cents"}'"#;
        let mut item = Item {
            title: "Count in cents".into(),
            author: "ana".into(),
            at: 1798091000,
            state: State::Draft,
            changes: Some([59, 1, 5]),
        };
        assert_eq!(ask(pull, answer), Ok(item.clone()));
        (item.state, item.changes) = (State::Closed, None);
        let answer =
            r#"echo '{"author":{"login":"ana"},"createdAt":1798091000,"state":"CLOSED","title":"Count in cents"}'"#;
        assert_eq!(ask("https://github.com/acme/shop/issues/7", answer), Ok(item));
        assert_eq!(ask(pull, "echo 'To get started, please run:  gh auth login' >&2; exit 4"), Err(Refused::All));
        assert_eq!(ask(pull, "echo 'Could not resolve to a Repository' >&2; exit 1"), Err(Refused::This));
        assert_eq!(ask(pull, "echo nothing"), Err(Refused::This));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
