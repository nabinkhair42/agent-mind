//! What the status bar says (issue 131). It is drawn in `ui/status_bar.rs`.

use crate::app::{Allowance, Span};
use crate::graph::Agent;
use crate::words;
use std::cmp::Reverse;

/// Less left than this, in percent, stands out.
pub const LOW: i64 = 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Left {
    pub agent: Agent,
    /// In percent: the account with the least left, in its window that is nearest to its end.
    pub left: i64,
    /// "until 14:05", only when nothing is left.
    pub until: Option<String>,
    /// For the pointer: the agent, then a line for each account.
    pub about: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Facts {
    pub left: Vec<Left>,
    /// The id and title of each session that needs the person.
    pub need: Vec<(String, String)>,
    pub working: usize,
    /// The connected devices, and whether each is online. Empty without one.
    pub devices: Vec<(String, bool)>,
    pub awake: bool,
    /// The version that is ready.
    pub update: Option<String>,
    /// The bar stays away: at the very first start while the question about the import is to come or open, and with its
    /// three parts off.
    pub away: bool,
}

/// The place of the limit of an agent in `Facts::left`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Update,
    Need,
    Left(usize),
    Working,
    Devices,
    Awake,
}

impl Facts {
    /// What has something to say, the most important first: a narrow window drops them from the end.
    pub fn parts(&self) -> Vec<Part> {
        let first = [(Part::Update, self.update.is_some()), (Part::Need, !self.need.is_empty())];
        let last =
            [(Part::Working, self.working > 0), (Part::Devices, !self.devices.is_empty()), (Part::Awake, self.awake)];
        let left = (0..self.left.len()).map(|ix| (Part::Left(ix), true));
        first.into_iter().chain(left).chain(last).filter_map(|(part, says)| says.then_some(part)).collect()
    }

    /// Without the parts that the person switched off (Settings, Appearance). Update and the cup fit none of the three and
    /// stay, but a bar whose three are all off, as in a file of 0.9.2, is as if switched off, so it has no row.
    pub fn shown(self, limits: bool, sessions: bool, devices: bool) -> Self {
        let none = !(limits || sessions || devices);
        Self {
            left: if limits { self.left } else { Vec::new() },
            need: if sessions { self.need } else { Vec::new() },
            working: if sessions { self.working } else { 0 },
            devices: if devices { self.devices } else { Vec::new() },
            away: self.away || none,
            ..self
        }
    }

    /// The row is there while it is switched on, also when nothing has something to say now: if it came and went with
    /// what is said, the page would jump by its height with each turn.
    pub fn says(&self) -> bool {
        !self.away
    }

    /// The one line of a bar in which no part has something to say.
    pub fn quiet(&self) -> Option<&'static str> {
        self.parts().is_empty().then_some("Nothing works or waits now")
    }

    /// Beside its sign.
    pub fn words(&self, part: Part) -> String {
        match part {
            Part::Update => "Restart to update".into(),
            Part::Need => {
                format!("{} {}", self.need.len(), if self.need.len() == 1 { "needs you" } else { "need you" })
            }
            Part::Left(ix) => self.left[ix].until.clone().unwrap_or_else(|| format!("{}%", self.left[ix].left)),
            Part::Working => format!("{} working", self.working),
            Part::Devices => format!("{} online", self.devices.iter().filter(|(_, online)| *online).count()),
            Part::Awake => String::new(),
        }
    }

    /// For the pointer and for screen readers.
    pub fn about(&self, part: Part) -> String {
        match part {
            Part::Update => format!(
                "AgentMind {} is ready. It starts when AgentMind starts again.",
                self.update.as_deref().unwrap_or_default()
            ),
            Part::Need if self.need.len() == 1 => format!("{} needs you", self.need[0].1),
            Part::Need => format!("{} sessions need you", self.need.len()),
            Part::Left(ix) => self.left[ix].about.clone(),
            Part::Working => words::count(self.working, "session") + " working",
            Part::Devices => {
                let names = |online: bool| {
                    let names: Vec<_> =
                        self.devices.iter().filter(|(_, is)| *is == online).map(|(name, _)| &**name).collect();
                    (!names.is_empty())
                        .then(|| format!("{}: {}", if online { "Online" } else { "Offline" }, names.join(", ")))
                };
                [names(true), names(false)].into_iter().flatten().collect::<Vec<_>>().join("\n")
            }
            Part::Awake => "AgentMind keeps this device awake while an agent works".into(),
        }
    }
}

/// `parts` with their widths, the most important first. Those that fit into `room`: the first that does not ends them, so
/// that a less important one never stands where a more important one is missing.
pub fn fitting(parts: &[(Part, f32)], room: f32) -> Vec<Part> {
    let mut taken = 0.;
    parts
        .iter()
        .take_while(|(_, width)| {
            taken += width;
            taken <= room
        })
        .map(|(part, _)| *part)
        .collect()
}

/// For each agent that says what is left, in the order of `Agent::ALL`. Asks nobody: `all` is what is known.
pub fn left(all: &[Allowance], now: i64) -> Vec<Left> {
    // One login that two devices tell is one, with the newer numbers.
    let login = |left: &Allowance| {
        left.account
            .as_ref()
            .map(|account| if account.who.email.is_empty() { account.name.clone() } else { account.who.email.clone() })
    };
    let mut known: Vec<&Allowance> = Vec::new();
    for one in all {
        match known.iter_mut().find(|seen| seen.agent == one.agent && login(seen) == login(one)) {
            Some(seen) if one.at > seen.at => *seen = one,
            Some(_) => {}
            None => known.push(one),
        }
    }
    fn nearest(left: &Allowance, now: i64) -> Option<&Span> {
        let runs = |span: &&Span| span.used.is_some() && span.until.as_ref().is_none_or(|(until, _)| *until > now);
        let ends = |span: &Span| span.until.as_ref().map_or(i64::MAX, |(until, _)| *until);
        left.windows.iter().filter(runs).min_by_key(|span| (Reverse(span.used), ends(span)))
    }
    Agent::ALL
        .into_iter()
        .filter_map(|agent| {
            let mut accounts: Vec<_> = known
                .iter()
                .filter(|left| left.agent == agent)
                .filter_map(|left| Some((*left, nearest(left, now)?)))
                .collect();
            accounts.sort_by_key(|(_, span)| Reverse(span.used));
            let (_, least) = accounts.first()?;
            let left = (100 - least.used?).max(0);
            let until = least.until.as_ref().filter(|_| left == 0).map(|until| words::until(until, now));
            let lines = accounts.iter().map(|(allowance, span)| {
                let who = allowance.account.as_ref().map(|account| format!("{}: ", account.name)).unwrap_or_default();
                let old = words::told(allowance, now).map(|told| format!(" · {told}")).unwrap_or_default();
                format!("{who}{}{old}", words::left_in(span, now).unwrap_or_default())
            });
            let about = std::iter::once(agent.title().to_string()).chain(lines).collect::<Vec<_>>().join("\n");
            Some(Left { agent, left, until, about })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{Login, Who};

    const NOW: i64 = 1_000_000;

    /// `at` is the local time of `until`.
    fn span(minutes: i64, used: Option<i64>, until: i64, at: &str) -> Span {
        Span { minutes, used, until: Some((NOW + until, at.into())) }
    }

    fn of(agent: Agent, name: Option<&str>, at: i64, windows: Vec<Span>) -> Allowance {
        let account = name.map(|name| Login {
            id: Some(name.into()),
            name: name.into(),
            who: Who::default(),
            ..Login::default()
        });
        Allowance { agent, account, at, windows }
    }

    #[test]
    fn the_account_with_the_least_left_stands_there_and_a_silent_agent_not_at_all() {
        let all = [
            of(
                Agent::Claude,
                Some("Max"),
                NOW,
                vec![
                    span(300, Some(40), 3600, "2027-01-02 14:05"),
                    span(10_080, Some(70), 86_400 * 2, "2027-01-04 09:00"),
                ],
            ),
            of(Agent::Claude, Some("Pro"), NOW - 3 * 3600, vec![span(300, Some(20), 7200, "2027-01-02 15:05")]),
            // Began anew: nobody knows what is used.
            of(Agent::Codex, None, NOW, vec![span(300, None, 60, "2027-01-02 13:06")]),
            of(Agent::Copilot, None, 0, Vec::new()),
        ];
        let left = left(&all, NOW);
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!((left[0].agent, left[0].left, left[0].until.as_deref()), (Agent::Claude, 30, None));
        assert_eq!(
            left[0].about.lines().collect::<Vec<_>>(),
            ["Claude Code", "Max: 30% left, new on Monday", "Pro: 80% left, new at 15:05 · 3 h ago"]
        );
    }

    #[test]
    fn nothing_left_says_until_when() {
        let all = [of(Agent::Codex, None, NOW, vec![span(300, Some(100), 3600, "2027-01-02 14:05")])];
        assert_eq!(left(&all, NOW)[0].until.as_deref(), Some("until 14:05"));
        let facts = Facts { left: left(&all, NOW), ..Facts::default() };
        assert_eq!(facts.words(Part::Left(0)), "until 14:05");
    }

    #[test]
    fn the_row_is_there_also_without_a_session_and_says_so_when_nothing_works_or_waits() {
        assert!(Facts::default().says());
        assert_eq!(Facts::default().quiet(), Some("Nothing works or waits now"));
        assert_eq!(Facts { working: 1, ..Facts::default() }.quiet(), None);
        assert!(!Facts { away: true, ..Facts::default() }.says(), "the question about the import at the first start");
    }

    #[test]
    fn a_part_that_is_off_is_gone_and_a_bar_with_all_three_off_has_no_row() {
        let facts = Facts {
            left: left(&[of(Agent::Claude, None, NOW, vec![span(300, Some(10), 60, "2027-01-02 13:01")])], NOW),
            need: vec![("s1".into(), "Fix the cart".into())],
            working: 3,
            devices: vec![("PC".into(), true)],
            awake: true,
            update: Some("0.9.3".into()),
            away: false,
        };
        assert_eq!(facts.clone().shown(true, true, true), facts);
        assert_eq!(
            facts.clone().shown(false, true, true).parts(),
            [Part::Update, Part::Need, Part::Working, Part::Devices, Part::Awake]
        );
        assert_eq!(facts.clone().shown(true, false, false).parts(), [Part::Update, Part::Left(0), Part::Awake]);
        let off = facts.shown(false, false, false);
        assert!(!off.says());
    }

    #[test]
    fn a_narrow_window_drops_the_least_important_first() {
        let facts = Facts {
            left: left(&[of(Agent::Claude, None, NOW, vec![span(300, Some(10), 60, "2027-01-02 13:01")])], NOW),
            need: vec![("s1".into(), "Fix the cart".into())],
            working: 3,
            devices: vec![("PC".into(), true)],
            awake: true,
            update: Some("0.9.3".into()),
            away: false,
        };
        let parts = facts.parts();
        assert_eq!(parts, [Part::Update, Part::Need, Part::Left(0), Part::Working, Part::Devices, Part::Awake]);
        let wide: Vec<_> = parts.iter().map(|part| (*part, 100.)).collect();
        assert_eq!(fitting(&wide, 600.), parts);
        assert_eq!(fitting(&wide, 250.), [Part::Update, Part::Need]);
        assert_eq!(fitting(&wide, 50.), []);
        assert_eq!(
            Facts { update: None, awake: false, ..facts }.parts(),
            [Part::Need, Part::Left(0), Part::Working, Part::Devices]
        );
    }
}
