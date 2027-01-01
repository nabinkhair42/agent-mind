//! The control room: a session that the person made one with a click, and what it may do with their other sessions
//! (ADR 0038). The device with that session keeps the role, and tells the connected ones. Each device looks here
//! for the sessions that it has itself.

use super::Store;
use crate::ingest::Agent;
use crate::models::is_id;
use crate::team::told_agent;
use rusqlite::{OptionalExtension, Result, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Another device never gets this row.
const KEY: &str = "leads";

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Lead {
    /// The agent's own id of the session.
    pub session: String,
    /// The id of the only project in which it leads. None: all.
    #[serde(default)]
    pub project: Option<String>,
    /// The person allowed it to turn on a mode without checks.
    #[serde(default)]
    pub frees: bool,
    /// When it got the role, in seconds since 1970.
    #[serde(default)]
    pub at: i64,
}

/// What a control room does with a session beside giving it work.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub enum Act {
    /// By its id or its name.
    Mode(String),
    /// By its id or its name, and the effort. An empty name keeps the model when only the effort changes.
    Model(String, Option<String>),
    Stop,
    /// The device of the control room marks it, also for a session of another device, which then hears it.
    Archive,
}

impl Store {
    /// Those of this device.
    pub fn own_leads(&self) -> Result<Vec<Lead>> {
        self.leads_in(KEY)
    }

    fn leads_in(&self, key: &str) -> Result<Vec<Lead>> {
        Ok(self.meta(key)?.and_then(|kept| serde_json::from_str(&kept).ok()).unwrap_or_default())
    }

    fn keep_leads(&self, key: &str, all: &[Lead]) -> Result<bool> {
        if all.is_empty() {
            // Only a look locks nobody out.
            if self.meta(key)?.is_none() {
                return Ok(false);
            }
            return Ok(self.conn.execute("DELETE FROM meta WHERE key = ?1", [key])? > 0);
        }
        self.set_meta(key, &serde_json::to_string(all).unwrap_or_default())
    }

    fn project_of(&self, node: &str) -> Result<Option<String>> {
        let sql = "SELECT dst FROM edge WHERE src = ?1 AND rel = 'in' LIMIT 1";
        self.conn.prepare_cached(sql)?.query_row([node], |r| r.get(0)).optional()
    }

    /// The id of the project in whose folder an agent worked last.
    pub fn project_in(&self, folder: &str) -> Result<Option<String>> {
        let sql = "SELECT e.dst FROM source s JOIN edge e ON e.src = 'session:' || s.session AND e.rel = 'in'
                   WHERE s.cwd = ?1 ORDER BY s.modified DESC LIMIT 1";
        self.conn.prepare_cached(sql)?.query_row([folder], |r| r.get(0)).optional()
    }

    /// Only after a click of the person. It takes the place of the one before it, for the same project or for all.
    /// `session` is one of this device, without `session:`. False when it has no project and is not to lead in all.
    pub fn make_lead(&self, session: &str, all: bool, frees: bool) -> Result<bool> {
        let project = if all { None } else { self.project_of(&format!("session:{session}"))? };
        if !all && project.is_none() {
            return Ok(false);
        }
        let mut leads = self.own_leads()?;
        leads.retain(|lead| lead.session != session && lead.project != project);
        leads.push(Lead { session: session.into(), project, frees, at: crate::live::now() });
        self.keep_leads(KEY, &leads).map(|_| true)
    }

    pub fn end_lead(&self, session: &str) -> Result<()> {
        let mut leads = self.own_leads()?;
        leads.retain(|lead| lead.session != session);
        self.keep_leads(KEY, &leads).map(drop)
    }

    /// What another device says of its sessions. It counts until that device is removed. The newest
    /// control room of a project is the only one. Returns whether something changed.
    pub fn hear_leads(&self, computer: &str, theirs: &[Lead]) -> Result<bool> {
        let theirs: Vec<Lead> = theirs.iter().filter(|lead| is_id(&lead.session)).take(100).cloned().collect();
        let mut own = self.own_leads()?;
        let before = own.len();
        own.retain(|lead| !theirs.iter().any(|other| other.project == lead.project && other.at > lead.at));
        let gone = own.len() != before && self.keep_leads(KEY, &own)?;
        Ok(self.keep_leads(&format!("{KEY}:{computer}"), &theirs)? || gone)
    }

    /// By the id of the session here, with `session:`.
    pub fn leads(&self) -> Result<HashMap<String, Lead>> {
        let own = self.own_leads()?.into_iter().map(|lead| (format!("session:{}", lead.session), lead));
        let mut all: HashMap<_, _> = own.collect();
        for (n, (computer, _)) in self.computers()? {
            if self.is_connected(&computer)? {
                let theirs = self.leads_in(&format!("{KEY}:{computer}"))?.into_iter();
                all.extend(theirs.map(|lead| (format!("session:@{n}/{}", lead.session), lead)));
            }
        }
        Ok(all)
    }

    /// The role with which one session may lead the other one. Both ids are those of the graph here, with `session:`.
    /// None for a session of a device that was removed, on either side.
    pub fn lead_of(&self, leader: &str, student: &str) -> Result<Option<Lead>> {
        if leader == student || !self.is_own(student)? {
            return Ok(None);
        }
        let Some(lead) = self.leads()?.remove(leader) else { return Ok(None) };
        let fits = lead.project.is_none() || lead.project == self.project_of(student)?;
        Ok(fits.then_some(lead))
    }

    /// Whether a session is on this device or on one that is connected.
    pub fn is_own(&self, node: &str) -> Result<bool> {
        match self.owner(node)? {
            Some((computer, ..)) => self.is_connected(&computer),
            None => Ok(node.starts_with("session:") && !node.starts_with("session:@")),
        }
    }

    /// For the conversation of the session, which is one of this device: `words` say which mode, and who chose it.
    /// `at` is in seconds since 1970.
    pub fn note_mode(&self, session: &str, words: &str, at: i64) -> Result<()> {
        let sql = "INSERT OR REPLACE INTO mode_by VALUES ('session:' || ?1, strftime('%Y-%m-%dT%H:%M:%fZ', ?3, 'unixepoch'), ?2)";
        self.conn.prepare_cached(sql)?.execute(params![session, words, at]).map(drop)
    }

    /// Of a session of another device, as that one said it.
    pub fn agent_of(&self, node: &str) -> Result<Option<Agent>> {
        let sql = "SELECT body FROM node WHERE id = ?1";
        let body: Option<String> = self.conn.prepare_cached(sql)?.query_row([node], |r| r.get(0)).optional()?;
        Ok(body.as_deref().and_then(told_agent))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{put_edge, put_node};

    #[test]
    fn a_control_room_leads_the_sessions_of_its_person_until_they_take_it_back() {
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.update_team(&["mac".into(), "sam".into()], &[]).unwrap();
        let tx = store.conn.transaction().unwrap();
        for (id, project) in
            [("a", "shop"), ("b", "shop"), ("c", "blog"), ("@1/m", "shop"), ("@2/s", "shop"), ("z", "")]
        {
            let (node, project) = (format!("session:{id}"), format!("project:host/{project}"));
            put_node(&tx, &node, "session", id, "", "2026-01-01T00:00:00Z").unwrap();
            if id != "z" {
                put_edge(&tx, &node, "in", &project, "2026-01-01T00:00:00Z").unwrap();
            }
        }
        tx.commit().unwrap();
        let leads = |leader: &str, student: &str| {
            store.lead_of(&format!("session:{leader}"), &format!("session:{student}")).unwrap().is_some()
        };
        assert!(!leads("a", "b") && !store.make_lead("z", false, false).unwrap(), "it has no project");
        assert!(store.make_lead("a", false, false).unwrap());
        assert_eq!(["b", "@1/m", "c", "@2/s", "a"].map(|to| leads("a", to)), [true, true, false, true, false]);
        assert!(!leads("b", "a"), "only one way");
        store.make_lead("b", false, true).unwrap();
        assert!(!leads("a", "b") && leads("b", "a"), "one for each project");
        store.make_lead("a", true, false).unwrap();
        assert!(leads("a", "c") && leads("b", "a") && leads("a", "@2/s"));
        store.end_lead("a").unwrap();
        assert!(!leads("a", "c"));

        // What a device says counts until it is removed, and the newest one wins.
        let there = |session: &str, at| {
            [Lead { session: session.into(), project: Some("project:host/shop".into()), frees: false, at }]
        };
        for (computer, session) in [("mac", "m"), ("sam", "s")] {
            store.hear_leads(computer, &there(session, 5)).unwrap();
        }
        assert!(leads("@1/m", "b") && leads("@2/s", "b") && leads("b", "a"));
        store.conn.execute("UPDATE computer SET removed = 1 WHERE id = 'sam'", []).unwrap();
        assert!(!leads("@2/s", "b") && !leads("@1/m", "@2/s"));
        assert!(store.hear_leads("mac", &there("m", crate::live::now() + 5)).unwrap());
        assert!(!leads("b", "a"));
        store.hear_leads("mac", &[]).unwrap();
        assert!(!leads("@1/m", "b"));
    }
}
