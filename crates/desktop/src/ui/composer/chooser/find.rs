use super::{Add, Chooser, Line, Open, Row, Target};
use agentmind_desktop::app::Command;
use agentmind_desktop::aside::{BTW, can};
use agentmind_desktop::graph::{Found, Session};
use agentmind_desktop::mention::{self, Asks};
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

/// Typing goes on without searching the messages for every letter.
const PAUSE: Duration = Duration::from_millis(120);
/// An answer that takes longer than this has a place kept for it until it comes.
pub(super) const SLOW: Duration = Duration::from_millis(150);
/// More words than this are a sentence and no search, so then only names keep the list open.
const SEARCHED: usize = 3;

impl Chooser {
    /// Only typing opens the list; moving the cursor can close it.
    pub(super) fn follow(&mut self, typed: bool, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (caret, value) = (text.selected_range(), text.value());
        let asks = if caret.is_empty() { mention::asks(&value, caret.start) } else { None };
        // A chosen file is finished, also when the cursor stands right behind it.
        let asks = asks.filter(|(_, range)| !text.tokens().iter().any(|token| token.range().contains(&range.start)));
        let asks = asks.filter(|(what, range)| {
            let begun = match what {
                Asks::File => return true,
                Asks::Session => &mut self.typed[0],
                Asks::Command => &mut self.typed[1],
            };
            if typed && range.len() == 1 {
                *begun = Some(range.start);
            }
            *begun == Some(range.start) || (*what == Asks::Command && range.start == 0)
        });
        let Some((what, range)) = asks else {
            self.closed = None;
            if typed || self.open != Some(Open::Menu) {
                self.close(cx);
            }
            return;
        };
        let words = value[range.start + 1..range.end].trim_matches('"').to_string();
        let now = Open::Fitting(what, range.clone(), words);
        if self.closed == Some(range.start)
            || self.open.as_ref() == Some(&now)
            || (!typed && !matches!(self.open, Some(Open::Fitting(..))))
        {
            return;
        }
        let new = !matches!(&self.open, Some(Open::Fitting(before, ..)) if *before == what);
        self.open = Some(now);
        if what == Asks::Session {
            self.look(cx);
        } else if new {
            self.read(what, cx);
        }
        self.fill(cx);
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn wait(&mut self, pause: Duration, cx: &mut Context<Self>) {
        self.slow = false;
        self.patience = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(pause + SLOW).await;
            let _ = this.update(cx, |this, cx| {
                this.slow = true;
                if this.waits() {
                    this.fill(cx);
                }
            });
        });
    }

    /// The names of the sessions are found at once, in `fill`.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(Open::Fitting(_, _, words)) = self.open.clone() else { return };
        // The search passes over single letters.
        self.searching = words.split_whitespace().count() <= SEARCHED
            && words.split(|c: char| !c.is_alphanumeric()).any(|word| word.chars().nth(1).is_some());
        if !self.searching {
            (self.search, self.said) = (Task::ready(()), Ok(Vec::new()));
            return;
        }
        self.wait(PAUSE, cx);
        let backend = self.shared.backend.clone();
        self.search = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            let said = cx.background_spawn(async move { backend.search(&words) }).await;
            let _ = this.update(cx, |this, cx| {
                (this.said, this.searching) = (said, false);
                this.fill(cx);
            });
        });
    }

    /// What was read before is there at once.
    pub(super) fn read(&mut self, what: Asks, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else { return };
        self.wait(Duration::ZERO, cx);
        let backend = self.shared.backend.clone();
        self.reading[usize::from(what == Asks::Command)] = cx.spawn(async move |this, cx| {
            let asked = target.clone();
            let (files, commands) = cx
                .background_spawn(async move {
                    match what {
                        Asks::File => (Some(asked.files(&backend).map(Arc::new)), None),
                        _ => (None, Some(asked.commands(&backend))),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.target.as_ref() != Some(&target) {
                    return;
                }
                let files = files.filter(|new| new.is_ok() || !matches!(this.files, Some(Ok(_))));
                let commands = commands.filter(|new| new.is_ok() || !matches!(this.commands, Some(Ok(_))));
                if (files.is_none() || files == this.files) && (commands.is_none() || commands == this.commands) {
                    return;
                }
                this.files = files.or_else(|| this.files.take());
                this.commands = commands.or_else(|| this.commands.take());
                this.fill(cx);
            });
        });
    }

    /// The lit row stays lit, or Enter would take another one than a moment before.
    pub(super) fn fill(&mut self, cx: &mut Context<Self>) {
        let lit = self.rows.get(self.selected).cloned();
        self.rows = match &self.open {
            None => Vec::new(),
            Some(Open::Menu) => {
                let none = self.sessions("").is_empty().then(|| "There is no other one".into());
                vec![
                    Row::Add(Add::Picture, None),
                    Row::Add(Add::File, None),
                    Row::Add(Add::Session, none),
                    Row::Add(Add::Command, self.no_commands()),
                ]
            }
            Some(Open::Fitting(Asks::File, _, words)) => {
                let files = self.files.iter().flatten().next();
                files.map(|files| files.find(words)).unwrap_or_default().into_iter().cloned().map(Row::File).collect()
            }
            Some(Open::Fitting(Asks::Session, _, words)) => self.fitting(words),
            Some(Open::Fitting(Asks::Command, _, words)) => {
                mention::commands(words, self.offered()).into_iter().cloned().map(Row::Command).collect()
            }
        };
        self.selected = lit
            .and_then(|lit| self.rows.iter().position(|row| row.same(&lit)))
            .or_else(|| self.rows.iter().position(|row| !row.off()))
            .unwrap_or(0);
        self.arrange();
        self.show_lit();
        cx.notify();
    }

    /// Within a text the agent's own commands are only words.
    fn offered(&self) -> impl Iterator<Item = &Command> {
        let (skill, codex) = (self.names_skill(), self.codex());
        let refused = self.copies && !codex && !self.inside();
        let own = move |name: &str| name == "compact" || name == "wish" || codex && name == "review";
        // An agent's own one never reaches it from here.
        let (btw, ours) = (self.btw(), !skill);
        let theirs = self.commands.iter().flatten().flatten();
        let theirs = theirs.filter(move |command| !refused && !(skill && own(&command.name)));
        btw.into_iter().chain(theirs.filter(move |command| !(ours && command.name == BTW.name)))
    }

    fn btw(&self) -> Option<&'static Command> {
        let Some(Target::Session { agent, computer, .. }) = &self.target else { return None };
        (!self.names_skill() && can(*agent, computer.is_some())).then_some(&*BTW)
    }

    pub(super) fn sessions(&self, words: &str) -> Vec<Arc<Session>> {
        let here = if let Some(Target::Session { id, .. }) = &self.target { id.as_str() } else { "" };
        let mut found = mention::sessions(words, &self.shared.sessions.borrow());
        found.retain(|session| session.id != here);
        found
    }

    fn fitting(&self, words: &str) -> Vec<Row> {
        let mut rows: Vec<Row> =
            self.sessions(words).into_iter().take(mention::MOST).map(|session| Row::Session(session, None)).collect();
        let (named, all) = (rows.len(), self.shared.sessions.borrow());
        let here = if let Some(Target::Session { id, .. }) = &self.target { id.as_str() } else { "" };
        for Found { session: id, hits, .. } in self.said.iter().flatten().filter(|found| found.session != here) {
            let known = rows[..named].iter().any(|row| matches!(row, Row::Session(session, _) if session.id == *id));
            if let Some(session) = all.iter().find(|session| session.id == *id && !known) {
                let hit = hits.iter().find(|hit| hit.message.is_some()).or(hits.first());
                rows.push(Row::Session(session.clone(), hit.cloned()));
            }
        }
        rows
    }

    fn arrange(&mut self) {
        let (mut lines, mut group) = (Vec::new(), None);
        for (ix, row) in self.rows.iter().enumerate() {
            let heading: Option<SharedString> = match (row, &self.open, &self.target) {
                (Row::File(_), _, Some(target)) => Some(format!("Files in {}", target.project()).into()),
                (Row::Command(_), _, Some(target)) => Some(format!("Commands of {}", target.agent_name()).into()),
                (Row::Session(_, Some(_)), ..) => Some("More sessions".into()),
                (Row::Session(..), Some(Open::Fitting(_, _, words)), _) => {
                    Some(if words.is_empty() { "Latest sessions" } else { "Sessions" }.into())
                }
                _ => None,
            };
            if heading != group {
                lines.extend(heading.clone().map(Line::Heading));
                group = heading;
            }
            lines.push(Line::Row(ix));
            if matches!(row, Row::Session(_, Some(_))) {
                lines.push(Line::Said(ix));
            }
        }
        if lines.is_empty() {
            match self.nothing() {
                Some((words, error)) => lines.push(Line::Note(words, error)),
                None if self.waits() && self.slow => lines.extend((0..3).map(Line::Soon)),
                None => {}
            }
        }
        self.lines = lines;
    }

    pub(super) fn waits(&self) -> bool {
        match &self.open {
            Some(Open::Fitting(Asks::Command, ..)) => self.commands.is_none() && self.target.is_some(),
            // With a space it is only a name when a file has it.
            Some(Open::Fitting(Asks::File, _, words)) => {
                self.files.is_none() && self.target.is_some() && !words.contains(char::is_whitespace)
            }
            Some(Open::Fitting(Asks::Session, ..)) => self.searching,
            Some(Open::Menu) | None => false,
        }
    }

    pub(super) fn no_commands(&self) -> Option<SharedString> {
        match (&self.target, &self.commands) {
            (None, _) => Some("Choose a project first".into()),
            (Some(Target::Task { .. }), _) if self.away() => Some("Only on this device".into()),
            _ if self.copies && !self.codex() => Some("Only inside a text".into()),
            (_, None) => Some("Looking for commands".into()),
            (_, Some(Err(why))) => Some(why.clone().into()),
            (Some(target), Some(Ok(_))) => {
                let none = self.offered().next().is_none();
                none.then(|| format!("{} takes none from here", target.agent_name()).into())
            }
        }
    }

    /// Also says whether it is an error. A `#` or `/` that fits nothing is only a letter, so then there is no list.
    fn nothing(&self) -> Option<(SharedString, bool)> {
        match (&self.open, &self.files) {
            (Some(Open::Fitting(Asks::Session, ..)), _) => {
                self.said.as_ref().err().map(|_| ("The messages could not be searched".into(), true))
            }
            (Some(Open::Fitting(Asks::File, _, words)), files) if !words.contains(char::is_whitespace) => match files {
                None => self.target.is_none().then(|| ("Choose a project to see its files".into(), false)),
                Some(Err(why)) => Some((format!("The files cannot be listed. {why}").into(), true)),
                Some(Ok(_)) => Some(("No file or folder has this name".into(), false)),
            },
            _ => None,
        }
    }
}
