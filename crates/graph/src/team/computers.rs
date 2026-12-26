//! Who is in the team: the computers, their names, and those that were removed, left or refused this one.

use crate::store::{Store, put_node};
use rusqlite::{Connection, OptionalExtension, Result, TransactionBehavior};
use std::collections::HashMap;

/// Most computers that are known only because a member named them: so many in the team, and so many removed from it. A
/// member can make them up. One that joins with an invite always gets in, and a known one can always be removed.
pub const MAX_COMPUTERS: i64 = 1000;

pub(super) const UNNAMED: &str = "Unnamed computer";

/// How AgentMind calls the computer it runs on, so nobody else can.
const HERE: [&str; 3] = ["This computer", "This Mac", "This PC"];

/// Another computer in the team.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    /// When everything it had was last received; empty if never.
    pub synced_at: String,
}

/// Who broke the connection to a computer that is still in the team. It comes back without an invite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Apart {
    /// The person here, so only they can connect it again.
    Here,
    /// The person there.
    There,
}

impl Store {
    /// The computer a session came from: its id, its name, and the session's id there without `session:`.
    /// None for a session of this computer.
    pub fn owner(&self, session: &str) -> Result<Option<(String, String, String)>> {
        let Some((n, there)) = session.strip_prefix("session:@").and_then(|s| s.split_once('/')) else {
            return Ok(None);
        };
        let owner =
            n.parse().ok().and_then(|n: i64| self.computers().map(|mut all| all.remove(&n)).transpose()).transpose()?;
        Ok(owner.map(|(id, name)| (id, name, there.into())))
    }

    /// The same for anything that came from another computer, such as a sub-agent or a message: the id of that computer, and
    /// the whole id there.
    pub fn origin(&self, id: &str) -> Result<Option<(String, String)>> {
        let Some((kind, rest)) = id.split_once(":@") else { return Ok(None) };
        Ok(self.owner(&format!("session:@{rest}"))?.map(|(computer, _, there)| (computer, format!("{kind}:{there}"))))
    }

    /// Every computer that is or was in the team, by its number: its id and its name. A name that does not tell a
    /// computer from the others gets the start of its id, which nobody can choose.
    pub fn computers(&self) -> Result<HashMap<i64, (String, String)>> {
        struct Computer {
            n: i64,
            id: String,
            name: String,
            removed: bool,
        }
        let mut all: Vec<Computer> = self
            .conn
            .prepare_cached("SELECT c.n, c.id, coalesce(t.label, (SELECT value FROM meta WHERE key = 'name:' || c.id), ?1), c.removed FROM computer c LEFT JOIN node t ON t.id = 'teammate:@' || c.n")?
            .query_map([UNNAMED], |r| Ok(Computer { n: r.get(0)?, id: r.get(1)?, name: r.get(2)?, removed: r.get(3)? }))?
            .collect::<Result<_>>()?;
        let mut taken: HashMap<String, usize> = HashMap::new();
        for name in all
            .iter()
            .filter(|computer| !computer.removed)
            .map(|computer| alike(&computer.name))
            .chain(self.my_name()?.map(|name| alike(&name)))
            .chain(HERE.map(alike))
        {
            *taken.entry(name).or_default() += 1;
        }
        for Computer { id, name, removed, .. } in &mut all {
            let others = taken.get(&alike(name)).copied().unwrap_or(0) - usize::from(!*removed);
            // Something in brackets could pass for the id of another computer.
            if others > 0 || name.contains(['(', ')', '[', ']', '{', '}', '（', '）', '［', '］']) {
                // 64 bits, so nobody finds a key that begins like another one. In fours, to compare them by eye.
                let start: Vec<char> = id.chars().take(16).collect();
                *name = format!("{name} ({})", start.chunks(4).map(String::from_iter).collect::<Vec<_>>().join(" "));
            }
        }
        Ok(all.into_iter().map(|computer| (computer.n, (computer.id, computer.name))).collect())
    }

    /// The other way round: the id a teammate's session has here.
    pub fn theirs(&self, computer: &str, session: &str) -> Result<String> {
        Ok(format!("session:@{}/{session}", number(&self.conn, computer)?))
    }

    /// The name teammates see for this computer, once its user has picked one.
    pub fn my_name(&self) -> Result<Option<String>> {
        self.meta("name")
    }

    pub fn set_my_name(&self, name: &str) -> Result<()> {
        self.set_meta("name", name).map(drop)
    }

    /// Everyone in the team except this computer.
    pub fn peers(&self) -> Result<Vec<Peer>> {
        let mut names = self.computers()?;
        self.conn
            .prepare_cached("SELECT n, synced_at FROM computer WHERE NOT removed ORDER BY n")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .filter_map(|row| {
                row.map(|(n, synced_at): (i64, _)| names.remove(&n).map(|(id, name)| Peer { id, name, synced_at }))
                    .transpose()
            })
            .collect()
    }

    pub fn removed(&self) -> Result<Vec<String>> {
        self.conn
            .prepare_cached("SELECT id FROM computer WHERE removed ORDER BY n")?
            .query_map([], |r| r.get(0))?
            .collect()
    }

    /// Changes who is in the team. A computer that was ever removed stays out, whatever arrives in whatever
    /// order, so `removed` may also name one we have not heard of yet. Returns those that were still in it.
    pub fn update_team(&mut self, added: &[String], removed: &[String]) -> Result<Vec<String>> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let count = "SELECT count(*) FILTER (WHERE NOT removed), count(*) FILTER (WHERE removed) FROM computer";
        let (mut members, mut gone): (i64, i64) = tx.query_row(count, [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let add = |id: &String| {
            tx.prepare_cached("INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING")?.execute([id])
        };
        for id in added {
            // It may be called before it hears of the new key.
            tx.prepare_cached("UPDATE meta SET value = 'unheard' WHERE key = 'refused:' || ?1 AND value = 'old key'")?
                .execute([id])?;
            // Also all together, or naming and then removing them would make room for more.
            if members < MAX_COMPUTERS && members + gone < 2 * MAX_COMPUTERS {
                members += add(id)? as i64;
            }
        }
        let mut dropped = Vec::new();
        for id in removed {
            if gone < MAX_COMPUTERS {
                add(id)?;
            }
            if tx.prepare_cached("UPDATE computer SET removed = 1 WHERE id = ?1 AND NOT removed")?.execute([id])? > 0 {
                gone += 1;
                dropped.push(id.clone());
            }
        }
        tx.commit()?;
        Ok(dropped)
    }

    /// Takes in a computer that joined with an invite, which a person made. Whatever it refused before is over. If it is
    /// called before it has stored this one too, it refuses once more, and that must not count.
    pub fn admit(&self, id: &str) -> Result<()> {
        if !self.team()?.iter().any(|peer| peer.id == id) {
            let now = "INSERT INTO meta VALUES ('joined', strftime('%Y-%m-%dT%H:%M:%fZ', 'now')) ON CONFLICT(key) DO UPDATE SET value = excluded.value";
            self.conn.execute(now, [])?;
        }
        self.conn.execute("INSERT INTO computer(id) VALUES (?1) ON CONFLICT DO NOTHING", [id])?;
        self.reconnect(id)?;
        // One that knew this computer until now is left as it is, because its next refusal would be a real one.
        self.conn.execute("DELETE FROM meta WHERE key = 'refused:' || ?1 AND value <> '0' AND EXISTS (SELECT 1 FROM computer WHERE id = ?1 AND synced_at = '')", [id])?;
        self.conn
            .execute("UPDATE meta SET value = 'unheard' WHERE key = 'refused:' || ?1 AND value <> '0'", [id])
            .map(drop)
    }

    /// Breaks the connection to a computer until `reconnect`. What it sent stays.
    pub fn disconnect(&self, peer: &str) -> Result<()> {
        self.set_meta(&format!("apart:{peer}"), "here").map(drop)
    }

    pub fn reconnect(&self, peer: &str) -> Result<()> {
        self.conn.execute("DELETE FROM meta WHERE key = 'apart:' || ?1", [peer]).map(drop)
    }

    /// Notes whether a computer says that the person there broke the connection. What the person here did stays.
    pub fn note_apart(&self, peer: &str, there: bool) -> Result<()> {
        let sql = if there {
            "INSERT OR IGNORE INTO meta VALUES ('apart:' || ?1, 'there')"
        } else {
            "DELETE FROM meta WHERE key = 'apart:' || ?1 AND value = 'there'"
        };
        self.conn.execute(sql, [peer]).map(drop)
    }

    pub fn apart(&self, peer: &str) -> Result<Option<Apart>> {
        Ok(self.meta(&format!("apart:{peer}"))?.map(|who| if who == "here" { Apart::Here } else { Apart::There }))
    }

    /// Notes that the person here says another computer is theirs too. What it sends then counts as typed here. Only this
    /// computer knows that, and nothing that arrives can change it.
    pub fn set_mine(&self, peer: &str, mine: bool) -> Result<()> {
        if mine {
            return self.set_meta(&format!("mine:{peer}"), "1").map(drop);
        }
        self.conn.execute("DELETE FROM meta WHERE key = 'mine:' || ?1", [peer]).map(drop)
    }

    pub fn is_mine(&self, peer: &str) -> Result<bool> {
        Ok(self.meta(&format!("mine:{peer}"))?.is_some())
    }

    pub fn name_peer(&mut self, peer: &str, name: &str) -> Result<()> {
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        put_node(&tx, &format!("teammate:@{}", number(&tx, peer)?), "teammate", name, "", "")?;
        tx.commit()
    }

    /// What a computer calls itself. None until the two have met.
    pub fn given_name(&self, peer: &str) -> Result<Option<String>> {
        let sql = "SELECT t.label FROM computer c JOIN node t ON t.id = 'teammate:@' || c.n WHERE c.id = ?1";
        self.conn.prepare_cached(sql)?.query_row([peer], |r| r.get(0)).optional()
    }

    /// What another computer calls it. Nobody has confirmed this name, so it only shows until the computer gives its own.
    pub fn hint_name(&self, peer: &str, name: &str) -> Result<()> {
        self.set_meta(&format!("name:{peer}"), name).map(drop)
    }

    /// Notes whether a computer still knows this one. Returns whether that is another answer than before.
    pub fn note_refusal(&self, peer: &str, refused: bool) -> Result<bool> {
        let key = format!("refused:{peer}");
        let first = self.meta(&key)?.is_none();
        Ok(self.set_meta(&key, if refused { "1" } else { "0" })? && (refused || !first))
    }

    /// Notes that this computer has a new key, so that nobody has refused it yet. Those that refused the old one stay out
    /// until somebody in the team names them.
    pub fn note_new_key(&self) -> Result<()> {
        self.conn.execute("UPDATE meta SET value = 'old key' WHERE key GLOB 'refused:*' AND value = '1'", []).map(drop)
    }

    /// Notes that a computer does not know this one. It has only not heard of it yet, if the two never talked, or not since
    /// this one has a new key. The next `note_refusal` ends that.
    pub fn note_unknown(&self, peer: &str) -> Result<()> {
        let key = format!("refused:{peer}");
        let unheard = match self.meta(&key)? {
            Some(note) => note == "unheard",
            None => !self.peers()?.iter().any(|other| other.id == peer && !other.synced_at.is_empty()),
        };
        self.set_meta(&key, if unheard { "unheard" } else { "1" }).map(drop)
    }

    /// Those of `peers` that are in one team with this computer: they are counted, and the others hear of them. Not those
    /// that refused this one, nor those that it only heard of and that answered that they do not know it. Both stay on the
    /// list of a computer that was removed, and must not come along into its next team.
    pub fn team(&self) -> Result<Vec<Peer>> {
        let mut team = self.peers()?;
        let mut notes =
            self.conn.prepare_cached("SELECT substr(key, 9), value FROM meta WHERE key GLOB 'refused:*'")?;
        let notes: HashMap<String, String> =
            notes.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_>>()?;
        team.retain(|peer| match notes.get(&peer.id).map(String::as_str) {
            Some("1" | "old key") => false,
            Some("unheard") => !peer.synced_at.is_empty(),
            _ => true,
        });
        Ok(team)
    }

    /// How many computers are in this one's `team`, without itself and `except`.
    pub fn teammates(&self, except: &str) -> Result<usize> {
        Ok(self.team()?.iter().filter(|peer| peer.id != except).count())
    }

    /// Those that refused this computer, while somebody new has joined it since they last synced. They get nothing any
    /// more, or a removed computer would show its former team what it does with the next one. An invite ends that.
    pub fn former(&self) -> Result<Vec<String>> {
        let sql = "SELECT id FROM computer c JOIN meta m ON m.key = 'refused:' || c.id
                   WHERE NOT removed AND (m.value = 'old key' OR m.value = '1' AND c.synced_at <= (SELECT value FROM meta WHERE key = 'joined'))";
        self.conn.prepare_cached(sql)?.query_map([], |r| r.get(0))?.collect()
    }

    /// The number of `teammates` when the team of the computer `inviter` is another one, and 0 when this one is in it.
    pub fn other_team(&self, inviter: &str) -> Result<usize> {
        let met = self.peers()?.iter().any(|peer| peer.id == inviter && !peer.synced_at.is_empty());
        if met && !self.refused_by(inviter)? { Ok(0) } else { self.teammates(inviter) }
    }

    /// Whether this computer can only connect again with a new key: one that it removed shuts out the present key too, as
    /// far as this one knows. Never while somebody in its team counts on that key.
    pub fn needs_new_key(&self) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM computer c JOIN meta m ON m.key = 'refused:' || c.id WHERE c.removed AND m.value = '1')";
        Ok(self.teammates("")? == 0 && self.conn.query_row(sql, [], |r| r.get(0))?)
    }

    /// Whether a computer removed this one from the team, as far as this one knows.
    pub fn refused_by(&self, peer: &str) -> Result<bool> {
        Ok(matches!(self.meta(&format!("refused:{peer}"))?.as_deref(), Some("1" | "old key")))
    }
}

/// The number of the computer a session came from, for `Store::computers`. None for a session of this computer.
pub fn from_computer(session: &str) -> Option<i64> {
    session.strip_prefix("session:@")?.split_once('/')?.0.parse().ok()
}

/// The number of a computer that is in the team.
pub(super) fn number(tx: &Connection, peer: &str) -> Result<i64> {
    tx.query_row("SELECT n FROM computer WHERE id = ?1 AND NOT removed", [peer], |r| r.get(0))
}

/// What makes two names look the same.
fn alike(name: &str) -> String {
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    if letters.is_empty() { name.into() } else { letters }
}
