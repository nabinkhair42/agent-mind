//! Finds sessions by their names, for an agent whose person speaks of one in their own words. The agent picks the right one.

use super::{Does, NOTHING, Store, how, known, line, when};
use crate::ingest::Agent;
use crate::team::{from_computer, told_agent};
use rusqlite::{OptionalExtension, Result, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// How many sessions one answer lists without words, and when none is clearly meant.
const MOST: usize = 10;
const FEW: usize = 4;
/// The last way to fit, see `fit`, in which every word was found.
const CLEAR: usize = 3;
/// The last way in which words are the name of a session: all of its title or the beginning of a part of it.
const NAMED: usize = 1;
/// For how many seconds a note of the engine counts, which writes one at least each minute.
const FRESH: i64 = 150;

/// What the engine knows of the sessions at this moment. The commands of agents are programs of their own and read it here.
#[derive(Serialize, Deserialize, PartialEq, Default, Clone, Debug)]
#[serde(default)]
pub struct States {
    /// The open sessions of the whole team, by their id here: "Needs you", "Working", "Stopping", "Ready",
    /// "Limit reached" or "Stopped with an error".
    pub open: BTreeMap<String, String>,
    /// The agents that did not answer, by name or as `@2 codex` on another computer, and the computers that are offline, as
    /// `@2`.
    pub silent: BTreeSet<String>,
    /// What those that need their person wait for.
    pub waits: BTreeMap<String, String>,
    /// Why a session takes no follow-up, as a sentence.
    pub blocked: BTreeMap<String, String>,
    /// What the open sessions of other computers do and still have to do. Those here say it in their transcripts.
    pub does: BTreeMap<String, Does>,
}

/// Words that say nothing in the name of a session: people say "the cart session".
pub const FILLERS: [&str; 6] = ["the", "a", "an", "session", "sessions", "chat"];

/// The words of a name in small letters. Dashes, dots and the like only separate them.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(String::from)
        .collect()
}

/// Without the fillers, unless there are no others.
fn telling(mut words: Vec<String>) -> Vec<String> {
    let filler = |word: &String| FILLERS.contains(&word.as_str());
    if !words.iter().all(filler) {
        words.retain(|word| !filler(word));
    }
    words
}

/// Whether there is at most one mistake between two words: a letter too much, missing or wrong, or two that changed places.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().min(b.len()) < 4 {
        return a == b;
    }
    let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[start..], &b[start..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    match (&a[..a.len() - end], &b[..b.len() - end]) {
        ([a, b], [c, d]) => (a, b) == (d, c),
        (a, b) => a.len() <= 1 && b.len() <= 1,
    }
}

/// How well a session fits, the lower the better: its title first, then what else is known about it, then a part of its title.
/// `wanted` is not empty.
fn fit(title: &str, about: &str, wanted: &[String]) -> Option<usize> {
    let (title, about, whole) = (telling(words(title)), words(about), wanted.concat());
    if title.concat() == whole {
        return Some(0);
    }
    if (0..title.len()).any(|ix| title[ix..].concat().starts_with(&whole)) {
        return Some(1);
    }
    // "signin" is "sign-in" too.
    let joined: Vec<String> = title.windows(2).map(<[String]>::concat).collect();
    let has = |all: &[String], word: &String| {
        all.iter().any(|one| {
            one.starts_with(word.as_str()) || !word.is_ascii() && one.contains(word.as_str()) || alike(one, word)
        })
    };
    let missing: Vec<&String> = wanted.iter().filter(|word| !has(&title, word) && !has(&joined, word)).collect();
    match missing.len() {
        0 => Some(2),
        _ if missing.iter().all(|word| has(&about, word)) => Some(3),
        // "in" alone says nothing.
        n if 2 * n <= wanted.len() && wanted.iter().any(|word| word.len() > 2 && !missing.contains(&word)) => {
            Some(3 + n)
        }
        _ => None,
    }
}

/// A session that words can mean.
#[derive(Clone)]
struct One {
    fits: Option<usize>,
    id: String,
    title: String,
    /// The other name that fits better than the title.
    name: Option<String>,
    at: String,
    project: String,
    agent: Option<Agent>,
    /// The place in it that has the words, when no name does.
    says: Option<String>,
}

enum Found {
    One(One),
    /// They fit equally well, those of the project of the session that looks first.
    Several(Vec<One>),
    /// None has every word in a name. Can be empty.
    Close(Vec<One>),
    Newest(Vec<One>),
}

impl Store {
    /// Notes what the engine knows now.
    pub fn note_states(&self, states: &States) -> Result<()> {
        let text = serde_json::to_string(states).unwrap_or_default();
        self.conn.execute("INSERT OR REPLACE INTO meta VALUES ('states', unixepoch() || ' ' || ?1)", [text]).map(drop)
    }

    /// Notes why finished sessions cannot go on. There can be thousands, so it is written only when it changes.
    pub fn note_blocked(&self, blocked: &BTreeMap<String, Vec<&str>>) -> Result<()> {
        let text = serde_json::to_string(blocked).unwrap_or_default();
        // Only a look waits for nobody who writes.
        if self.meta("blocked")?.as_deref() == Some(&text) { Ok(()) } else { self.set_meta("blocked", &text).map(drop) }
    }

    /// None when no engine runs that could know.
    pub(super) fn states(&self) -> Result<Option<States>> {
        let note = self.meta("states")?;
        let Some((at, states)) = note.as_deref().and_then(|note| note.split_once(' ')) else { return Ok(None) };
        let age: i64 =
            self.conn.query_row("SELECT unixepoch() - ?1", [at.parse::<i64>().unwrap_or_default()], |r| r.get(0))?;
        let Some(mut states) = serde_json::from_str::<States>(states).ok().filter(|_| (-FRESH..FRESH).contains(&age))
        else {
            return Ok(None);
        };
        let finished = self
            .meta("blocked")?
            .and_then(|note| serde_json::from_str::<BTreeMap<String, Vec<String>>>(&note).ok())
            .unwrap_or_default();
        for (why, sessions) in finished {
            for session in sessions.into_iter().filter(|session| !states.open.contains_key(session)) {
                states.blocked.insert(session, why.clone());
            }
        }
        Ok(Some(states))
    }

    /// The answer to an agent whose person speaks of a session in these words. Without words these are the newest. `me` is
    /// the agent's own id of the session that looks, which is left out. `program` is how that agent runs the `agentmind`
    /// command in its shell.
    pub fn find(&self, text: &str, me: &str, program: &str) -> Result<String> {
        let (says, found) = match self.look(text, me)? {
            Found::One(one) => return self.look_at(&one.id, one.name.as_deref(), None, me, program),
            Found::Several(all) => ("Several sessions fit. Ask the person which one is meant.\n\n", all),
            Found::Close(all) if all.is_empty() => return Ok(NOTHING.into()),
            Found::Close(all) => {
                ("No session has that name. These come closest. Ask the person if none is clearly meant.\n\n", all)
            }
            Found::Newest(all) => ("The newest sessions.\n\n", all),
        };
        let most = if text.trim().is_empty() { MOST } else { FEW };
        Ok(format!(
            "{says}{}\nFor all that is known about one, free: `{program} read <session>`. If that is not enough, {}",
            self.list(found, most)?,
            how("<session>", program)
        ))
    }

    fn list(&self, mut found: Vec<One>, most: usize) -> Result<String> {
        let more = found.len().saturating_sub(most);
        found.truncate(most);
        let states = self.states()?;
        let mut out = String::new();
        for one in found {
            let state = states
                .as_ref()
                .map_or("not known, AgentMind does not run".into(), |states| states.of(&one.id, one.agent));
            let mut about = one.name.map_or(String::new(), |name| format!("also called: {}\n", line(&name, 120)));
            about += &format!(
                "provider: {}\nstate: {state}\nlast active: {}\n",
                one.agent.map_or("unknown", provider),
                when(&one.at)
            );
            if let Some(says) = one.says {
                about += &format!("found in it: {}\n", line(&says, 300));
            }
            out += &self.record(&one.id, &one.title, &one.project, &about)?;
        }
        if more > 0 {
            out += &format!("{more} more fit. One more word, such as the project, leaves fewer.\n");
        }
        Ok(out)
    }

    /// The session that an agent means to ask or to give work: by its id, or by a name that only this one has. Otherwise
    /// why not, with those that it can mean, because nothing may reach another session than the one that is meant.
    pub fn meant(&self, session: &str, me: &str) -> Result<std::result::Result<String, String>> {
        let id = match self.about(&format!("session:{}", session.trim().trim_start_matches("session:")))? {
            Some((id, ..)) => Ok(id),
            None => match self.look(session, me)? {
                Found::One(one) if one.fits.is_some_and(|fits| fits <= NAMED) => Ok(one.id),
                Found::One(one) => Err(("No session has exactly that name. This one comes closest.", vec![one])),
                Found::Several(all) => Err(("Several sessions fit.", all)),
                Found::Close(all) if !all.is_empty() => Err(("No such session. These come closest.", all)),
                Found::Close(_) | Found::Newest(_) => return Ok(Err("No such session. Nothing was sent. Look for it by its name or by words from it with: sessions \"<words>\"".into())),
            },
        };
        Ok(match id {
            Ok(id) if id == format!("session:{me}") => Err("This is the session itself. Nothing was sent.".into()),
            Ok(id) => Ok(id),
            Err((why, all)) => Err(format!(
                "{why} Nothing was sent. Name the one that is meant by its id, and ask your person when that is not clear. {}\n\n{}",
                crate::mcp::QUOTES,
                self.list(all, FEW)?
            )),
        })
    }

    /// The one session that these words mean, if that is clear.
    pub(super) fn clear(&self, text: &str, me: &str) -> Result<Option<String>> {
        Ok(match self.look(text, me)? {
            Found::One(one) => Some(one.id),
            _ => None,
        })
    }

    /// Which sessions of the whole team these words mean, by all the names they ever had. A chat that went on in another
    /// session counts as its newest one.
    fn look(&self, text: &str, me: &str) -> Result<Found> {
        let wanted = telling(words(text));
        let computers = self.computers()?;
        let mut apart = HashSet::new();
        for (n, (id, _)) in &computers {
            if self.apart(id)?.is_some() {
                apart.insert(*n);
            }
        }
        let own = format!("session:{me}");
        let mut names = if wanted.is_empty() { HashMap::new() } else { self.other_names()? };
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.id, s.label, {at}, s.body,
               coalesce((SELECT group_concat(p.label, ', ') FROM edge e JOIN node p ON p.id = e.dst WHERE e.src = s.id AND e.rel = 'in'), 'unknown'),
               (SELECT path FROM source WHERE session = substr(s.id, 9) LIMIT 1)
             FROM node s WHERE s.kind = 'session' ORDER BY {at} DESC, s.id",
            at = known("s.at")
        ))?;
        let mut all = Vec::new();
        let mut here = String::new();
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let (id, title, at, body, project, path): (String, String, String, String, String, Option<String>) =
                (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
            let there = from_computer(&id);
            if id == own {
                here = project;
                continue;
            }
            if there.is_some_and(|n| apart.contains(&n)) {
                continue;
            }
            let agent = path.as_deref().map(Agent::of_source).or_else(|| told_agent(&body));
            let (mut fits, mut name) = (None, None);
            if !wanted.is_empty() {
                let computer = there.and_then(|n| computers.get(&n)).map_or("", |(_, name)| name);
                let about = format!("{project} {} {computer}", agent.map_or("", provider));
                fits = fit(&title, &about, &wanted);
                for other in names.remove(&id).into_iter().flatten() {
                    if let Some(better) =
                        fit(&other, &about, &wanted).filter(|better| fits.is_none_or(|fits| *better < fits))
                    {
                        (fits, name) = (Some(better), Some(other));
                    }
                }
            }
            all.push(One { fits, id, title, name, at, project, agent, says: None });
        }
        drop(rows);
        if wanted.is_empty() {
            all.truncate(MOST);
            return Ok(Found::Newest(all));
        }
        let best = all.iter().filter_map(|one| one.fits).min();
        let clear = best.filter(|best| *best <= CLEAR);
        let (mut fitting, rest): (Vec<One>, Vec<One>) =
            all.into_iter().partition(|one| one.fits.is_some() && clear.is_none_or(|clear| one.fits == Some(clear)));
        fitting.sort_by_key(|one| (one.fits, one.project != here)); // It keeps the order of equal ones: the newest first.
        if clear.is_none() {
            fitting.truncate(FEW);
            let mut among: HashMap<String, One> = rest.into_iter().map(|one| (one.id.clone(), one)).collect();
            let ids: HashSet<String> = among.keys().cloned().collect();
            for (id, says) in self.saying(&wanted, &ids, FEW - fitting.len())? {
                fitting.extend(among.remove(&id).map(|one| One { says: Some(says), ..one }));
            }
            return Ok(Found::Close(fitting));
        }
        let mut chats: Vec<One> = Vec::new();
        let ids: HashSet<String> = fitting.iter().map(|one| one.id.clone()).collect();
        for (n, one) in fitting.into_iter().enumerate() {
            // shortcut: a name that more than fifty sessions have says little, and each one takes a search.
            let newest = if n < 50 { self.newest(&one.id)? } else { one.id.clone() };
            // One that fits by itself comes by itself.
            if newest == own
                || newest != one.id && ids.contains(&newest)
                || chats.iter().any(|known| known.id == newest)
            {
                continue;
            }
            let now = if newest == one.id { None } else { rest.iter().find(|other| other.id == newest) };
            chats.push(match now {
                Some(now) => One {
                    fits: one.fits,
                    name: one.name.or(Some(one.title)).filter(|name| *name != now.title),
                    says: None,
                    ..now.clone()
                },
                None => one,
            });
        }
        Ok(match chats.len() {
            0 => Found::Close(chats),
            1 => Found::One(chats.remove(0)),
            _ => Found::Several(chats),
        })
    }

    /// Those of the sessions `among` in which one message, commit or file has all the words, the newest first, with the place.
    fn saying(&self, wanted: &[String], among: &HashSet<String>, most: usize) -> Result<Vec<(String, String)>> {
        let terms: String = wanted.iter().map(|word| format!("\"{word}\"* ")).collect();
        let mut stmt = self.conn.prepare(
            "SELECT CASE e.rel WHEN 'said_in' THEN e.dst ELSE e.src END, f.rowid FROM node_fts f JOIN node n ON n.rowid = f.rowid
             JOIN edge e ON (e.src = n.id AND e.rel = 'said_in') OR (e.dst = n.id AND e.rel IN ('committed', 'edited'))
             WHERE node_fts MATCH ?1 ORDER BY e.at DESC, f.rowid DESC",
        )?;
        let (mut rows, mut found) = (stmt.query([&terms])?, Vec::<(String, String)>::new());
        while let Some(r) = rows.next()?.filter(|_| found.len() < most) {
            let (id, row): (String, i64) = (r.get(0)?, r.get(1)?);
            if found.iter().any(|(known, _)| *known == id) || !among.contains(&id) {
                continue;
            }
            let place =
                "SELECT snippet(node_fts, -1, '', '', '…', 24) FROM node_fts WHERE node_fts MATCH ?1 AND rowid = ?2";
            let says = self.conn.prepare_cached(place)?.query_row(params![terms, row], |r| r.get(0)).optional()?;
            found.push((id, says.unwrap_or_default()));
        }
        Ok(found)
    }
}

/// As people call it.
pub(super) fn provider(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "Claude Code",
        Agent::Codex => "Codex",
        Agent::OpenCode => "OpenCode",
        Agent::Copilot => "GitHub Copilot",
        Agent::Antigravity => "Antigravity",
        Agent::Kiro => "Kiro",
        Agent::Cursor => "Cursor",
        Agent::Grok => "Grok Build",
        Agent::Cline => "Cline",
    }
}
