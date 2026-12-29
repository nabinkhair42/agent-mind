//! The list that floats above the box: the files of the project after `@`, the sessions after `#`, the agent's commands after
//! `/`, and what `+` offers. The cursor stays in the text all the time, so one can go on typing.

mod chips;
mod drawn;
mod find;
mod pictures;
#[cfg(test)]
mod tests;

use chips::token;
pub use chips::with_chips;
pub use drawn::{add_button, with_list};
pub use pictures::{boxed, page, pasted, row as pictures_row};

use super::looks;
use crate::ui::Shared;
use agentmind_desktop::app::{App as Backend, Command, HERE, Reply, hide};
use agentmind_desktop::drafts::{Drafts, Mentioned, Named};
use agentmind_desktop::graph::{Agent, Found, Hit, Session};
use agentmind_desktop::mention::{self, Asks, File, Files};
use agentmind_desktop::pictures::shown;
use agentmind_desktop::task::ALONE;
use agentmind_desktop::words;
use gpui_kit::component::Theme;
use gpui_kit::component::input::{InlineToken, InputContent, InputEvent, TextareaState};
use gpui_kit::*;
use std::collections::HashMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

/// Where the text goes, and so which files and commands there are.
#[derive(Clone, PartialEq)]
pub enum Target {
    Session { id: String, agent: Option<Agent>, project: String, folder: Option<String>, computer: Option<String> },
    Task { agent: Option<Agent>, computer: String, project: String, folder: String },
}

impl Target {
    pub fn session(session: &Session) -> Self {
        Self::Session {
            id: session.id.clone(),
            agent: session.agent,
            project: words::project(&session.project).into(),
            folder: session.folder.as_ref().map(|folder| folder.to_string_lossy().into()),
            computer: session.computer.clone(),
        }
    }

    fn project(&self) -> &str {
        let (Self::Session { project, .. } | Self::Task { project, .. }) = self;
        project
    }

    fn agent(&self) -> Option<Agent> {
        let (Self::Session { agent, .. } | Self::Task { agent, .. }) = self;
        *agent
    }

    fn agent_name(&self) -> &'static str {
        words::agent(self.agent()).unwrap_or("This agent")
    }

    /// Asks the agent.
    fn commands(&self, backend: &Backend) -> Reply<Vec<Command>> {
        match self {
            Self::Session { id, .. } => {
                // AgentMind takes this one itself.
                let wish =
                    Command { name: "wish".into(), about: "Add to the wish list. The agent does not get it.".into() };
                let mut all = backend.commands(id)?;
                all.retain(|command| command.name != wish.name);
                all.push(wish);
                Ok(all)
            }
            Self::Task { agent: Some(agent), computer, folder, .. } if computer == HERE => {
                // The folder that the task gets does not exist yet, so only what the person has everywhere counts.
                let home = || std::env::home_dir().unwrap_or_default().to_string_lossy().into_owned();
                backend.task_commands(*agent, &if folder == ALONE { home() } else { folder.clone() })
            }
            Self::Task { .. } => Ok(Vec::new()),
        }
    }

    /// Asks the disk or another computer.
    fn files(&self, backend: &Backend) -> Reply<Files> {
        let paths = match self {
            // Its folder is made when it starts, and is empty.
            Self::Task { folder, .. } if folder == ALONE => Ok(Vec::new()),
            Self::Task { computer, folder, .. } => backend.files(computer, folder),
            Self::Session { folder: Some(folder), computer: None, .. } => backend.files(HERE, folder),
            Self::Session { computer: None, .. } => Err("The folder of this session is not known.".into()),
            // Only that computer knows the folder of the session, but it says where its projects are.
            Self::Session { project, computer: Some(name), .. } => {
                let (mut same, unknown) = (backend.computers(), || format!("{project} was not found on {name}."));
                same.retain(|computer| computer.name == *name);
                let [computer] = &same[..] else { return Err(unknown()) };
                let folders = backend.folders(&computer.id)?;
                let folder =
                    folders.iter().find(|folder| words::project(&folder.project) == project).ok_or_else(unknown)?;
                backend.files(&computer.id, &folder.path)
            }
        };
        paths.map(Files::new)
    }
}

#[derive(Clone, PartialEq)]
enum Open {
    /// What `+` offers.
    Menu,
    /// What fits these words, which stand in this part of the text behind their sign.
    Fitting(Asks, Range<usize>, String),
}

#[derive(Clone)]
enum Row {
    Add(Add, Option<SharedString>),
    File(File),
    /// With what was said in it, when only that has the words.
    Session(Arc<Session>, Option<Hit>),
    Command(Command),
}

/// The lines of the list have one height, so that it always ends with a whole one.
#[derive(Clone)]
enum Line {
    Heading(SharedString),
    Row(usize),
    /// What was said in the session of this row, below it.
    Said(usize),
    /// In place of the rows, and whether it is an error.
    Note(SharedString, bool),
    /// The place of a row that is still being looked for.
    Soon(usize),
}

/// The rows of `+`.
#[derive(Clone, Copy, PartialEq)]
enum Add {
    Picture,
    File,
    Session,
    Command,
}

impl Add {
    fn name(self) -> &'static str {
        match self {
            Self::Picture => "Picture or file",
            Self::File => "File or folder in the project",
            Self::Session => "Session",
            Self::Command => "Command",
        }
    }
}

impl Row {
    /// It says why it cannot be chosen.
    fn off(&self) -> bool {
        matches!(self, Self::Add(_, Some(_)))
    }

    /// What it stands for, also after the list was read again.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Add(a, _), Self::Add(b, _)) => a == b,
            (Self::File(a), Self::File(b)) => a.path == b.path,
            (Self::Session(a, _), Self::Session(b, _)) => a.id == b.id,
            (Self::Command(a), Self::Command(b)) => a.name == b.name,
            _ => false,
        }
    }
}

pub struct Chooser {
    shared: Shared,
    text: Entity<TextareaState>,
    /// Finds the colors of the text.
    looks: Task<()>,
    target: Option<Target>,
    /// The text goes into a copy of a session, which cannot begin with a command. A skill can be named in it.
    pub copies: bool,
    /// None until they have been read.
    files: Option<Reply<Arc<Files>>>,
    commands: Option<Reply<Vec<Command>>>,
    reading: [Task<()>; 2],
    /// The sessions in which the words were said. The last answer stays until the next one is there.
    said: Reply<Vec<Found>>,
    /// Looks through the messages. A new search drops the one before, so an old answer never comes after it.
    search: Task<()>,
    searching: bool,
    /// Counts to `SLOW`.
    patience: Task<()>,
    slow: bool,
    open: Option<Open>,
    rows: Vec<Row>,
    lines: Vec<Line>,
    selected: usize,
    scroll: UniformListScrollHandle,
    /// Escape closed the list for the word that begins here.
    closed: Option<usize>,
    /// Where the `#` and the `/` stand that were typed just now. Others, such as in a pasted text, open nothing.
    typed: [Option<usize>; 2],
    /// The computer and the folder of a task that the files in its text are from.
    from: Option<(String, String)>,
    /// The box and its buttons, where a click does not close the list.
    around: Bounds<Pixels>,
    pictures: pictures::Pictures,
    _watch: [Subscription; 3],
}

impl Chooser {
    pub fn new(shared: Shared, text: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = [
            cx.subscribe_in(text, window, |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    this.looks = looks::color(&this.text, cx);
                    let typed = this.pictures.untyped == 0;
                    this.pictures.untyped = this.pictures.untyped.saturating_sub(1);
                    let command = matches!(this.open, Some(Open::Fitting(Asks::Command, ..)));
                    this.follow(typed, cx);
                    // A whole name that was typed stands out like one that was chosen.
                    if command && this.open.is_none() {
                        cx.defer_in(window, |this, window, cx| this.put_chips(window, cx));
                    }
                }
                InputEvent::Blur => drop(this.close(cx)),
                _ => {}
            }),
            // The cursor can leave the word without a change.
            cx.observe(text, |this, _, cx| this.follow(false, cx)),
            cx.observe_global::<Theme>(|this, cx| this.looks = looks::color(&this.text, cx)),
        ];
        Self {
            shared,
            looks: looks::color(text, cx),
            text: text.clone(),
            target: None,
            copies: false,
            files: None,
            commands: None,
            reading: [Task::ready(()), Task::ready(())],
            said: Ok(Vec::new()),
            search: Task::ready(()),
            searching: false,
            patience: Task::ready(()),
            slow: false,
            open: None,
            rows: Vec::new(),
            lines: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            closed: None,
            typed: [None; 2],
            from: None,
            around: Bounds::default(),
            pictures: Default::default(),
            _watch: watch,
        }
    }

    pub fn aim(&mut self, target: Option<Target>, window: &mut Window, cx: &mut Context<Self>) {
        if self.target == target {
            return;
        }
        self.target = target;
        self.files = None;
        self.commands = None;
        self.close(cx);
        let Some(Target::Task { computer, folder, .. }) = &self.target else { return };
        let from = Some((computer.clone(), folder.clone()));
        if self.from.is_some() && self.from != from {
            let moved = self.from.as_ref().map(|(computer, _)| computer) != from.as_ref().map(|(computer, _)| computer);
            // Later, because this is called while the page is drawn.
            cx.defer_in(window, move |this, window, cx| this.forget_files(moved, window, cx));
        }
        self.from = from;
    }

    /// Another project does not have the files that were chosen, so they are only words again. Those from elsewhere on this
    /// computer stay until it is `moved` to another one, and copies of ours go along there.
    fn forget_files(&mut self, moved: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (words, caret) = (text.value().to_string(), text.selected_range());
        let names: Vec<String> = text.tokens().iter().map(|token| token.token().id().to_string()).collect();
        let before = names.len();
        let files = {
            let mut drafts = self.shared.drafts();
            names.into_iter().filter(|name| matches!(drafts.named.get(name), Some(Named::File(path)) if shown(path).is_none() && (moved || !Path::new(path).is_absolute())) && drafts.named.remove(name).is_some()).count()
        };
        if before == 0 || files == 0 {
            return;
        }
        let content = self.content(words);
        self.text.update(cx, |text, cx| {
            text.set_value(content, window, cx);
            text.set_selected_range(caret, cx);
        });
    }

    /// The field would put a skill in the title of a session in place of the whole title.
    fn chips(&self, text: &str) -> Vec<(Range<usize>, InlineToken)> {
        let (drafts, known) = (self.shared.drafts(), self.shared.backend.skills());
        let named = mention::mentions(text, &drafts.named);
        let mut skills = mention::skills(text, &known);
        skills.retain(|(skill, _)| named.iter().all(|(name, _)| name.end <= skill.start || skill.end <= name.start));
        let chip = |(range, name)| (range, token(name, drafts.named.get(name)));
        named.into_iter().chain(skills).map(chip).collect()
    }

    fn content(&self, text: String) -> InputContent {
        let chips = self.chips(&text);
        chips.into_iter().fold(InputContent::new(text), |content, (range, token)| {
            content.clone().with_token(range, token).unwrap_or(content)
        })
    }

    /// A pasted text, such as a copied message, can name sessions and files. They become chips as if they had been chosen.
    pub fn recognize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self.text.read(cx).value().to_string();
        let names = mention::names(&words);
        if names.is_empty() {
            return self.put_chips(window, cx);
        }
        let known: Vec<_> = {
            // Once for each session: the filter is slow. Of two with one name the first counts.
            let sessions = self.shared.sessions.borrow();
            let titled: HashMap<_, _> = sessions.iter().rev().map(|s| (hide(&mention::title(&s.title)), s)).collect();
            names.iter().filter_map(|name| titled.get(*name).copied().cloned()).collect()
        };
        for session in known {
            self.name_session(&session, cx);
        }
        self.put_chips(window, cx);
        let folder = match &self.target {
            Some(Target::Session { folder: Some(folder), computer: None, .. }) => folder.clone(),
            Some(Target::Task { folder, computer, .. }) if computer == HERE => folder.clone(),
            _ => return,
        };
        let names: Vec<String> = names.into_iter().filter(|name| !name.contains("..")).map(String::from).collect();
        let there = move |name: &String| Path::new(name).is_relative() && Path::new(&folder).join(name).exists();
        let found = cx.background_spawn(async move { names.into_iter().filter(there).collect::<Vec<_>>() });
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            let _ = this.update_in(cx, |this, window, cx| {
                for path in found {
                    this.shared.drafts().named.entry(mention::mention(&path)).or_insert(Named::File(path));
                }
                this.put_chips(window, cx);
            });
        })
        .detach();
    }

    fn put_chips(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (words, caret) = (text.value().to_string(), text.selected_range());
        let chips: Vec<_> = text.tokens().iter().map(|token| token.range()).collect();
        let mut new = self.chips(&words);
        new.retain(|(range, _)| chips.iter().all(|chip| chip.end <= range.start || range.end <= chip.start));
        if new.is_empty() {
            return;
        }
        self.text.update(cx, |text, cx| {
            // The words of a chip are as long as before, so every place stays.
            for (range, token) in new {
                let _ = text.replace_range_with_token(range, token, window, cx);
            }
            text.set_selected_range(caret, cx);
        });
    }

    pub fn named(&self, cx: &App) -> Vec<Mentioned> {
        let (mut found, drafts) = (Vec::<Mentioned>::new(), self.shared.drafts());
        for token in self.text.read(cx).tokens() {
            let name = token.token().id();
            if let Some(Named::Session { id, about }) = drafts.named.get(name.as_ref())
                && !found.iter().any(|known| known.id == *id)
            {
                found.push(Mentioned { name: name.to_string(), id: id.clone(), about: self.told(&drafts, id, about) });
            }
        }
        found
    }

    /// What is sent about a session that the text names. The one that a task goes on with has more to say than `about`.
    fn told(&self, drafts: &Drafts, id: &str, about: &Option<String>) -> Option<String> {
        let handed = drafts
            .handed
            .as_ref()
            .filter(|handed| handed.id == id && !matches!(self.target, Some(Target::Session { .. })));
        handed.map_or(about, |handed| &handed.about).clone()
    }

    /// Remembers the session that the next task goes on with, and reads all that its agent needs. Returns how the text names it.
    pub fn hand_over(&mut self, session: &Session, cx: &mut Context<Self>) -> String {
        let (name, id) = (self.name_session(session, cx), session.id.clone());
        self.shared.drafts().handed = Some(Mentioned { name: name.clone(), id: id.clone(), about: None });
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            // Without an answer it is asked again when the task starts, and an error is told there.
            let Ok(says) = cx.background_spawn(async move { backend.hand_over(&asked, 0) }).await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(handed) = this.shared.drafts().handed.as_mut().filter(|handed| handed.id == id) {
                    handed.about = Some(says);
                    cx.notify();
                }
            });
        })
        .detach();
        name
    }

    /// Remembers a session under its title, and reads what is sent about it, so that the person can see it before.
    fn name_session(&mut self, session: &Session, cx: &mut Context<Self>) -> String {
        let title = hide(&mention::title(&session.title));
        let mut drafts = self.shared.drafts();
        let taken = |name: &String| match drafts.named.get(name) {
            Some(Named::Session { id, .. }) => *id != session.id,
            other => other.is_some(),
        };
        // Two sessions can have one title.
        let mut names = std::iter::once(title.clone())
            .chain((2..).map(|n| format!("{title} {n}")))
            .map(|title| mention::mention(&title));
        let name = names.find(|name| !taken(name)).unwrap_or_default();
        drafts.named.insert(name.clone(), Named::Session { id: session.id.clone(), about: None });
        drop(drafts);
        let backend = self.shared.backend.clone();
        let id = session.id.clone();
        let key = name.clone();
        let here = !self.away();
        cx.spawn(async move |this, cx| {
            // Without an answer it is asked again when the text is sent, and an error is told there.
            let Ok(says) = cx.background_spawn(async move { backend.mention(&id, here) }).await else { return };
            let _ = this.update(cx, |this, cx| {
                if let Some(Named::Session { about, .. }) = this.shared.drafts().named.get_mut(&key) {
                    *about = Some(says);
                    cx.notify();
                }
            });
        })
        .detach();
        name
    }

    fn close(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.open.take().is_some();
        self.search = Task::ready(());
        self.searching = false;
        self.said = Ok(Vec::new());
        (self.rows, self.lines) = (Vec::new(), Vec::new());
        if was {
            cx.notify();
        }
        was
    }

    fn shown(&self) -> bool {
        self.open.is_some() && !self.lines.is_empty()
    }

    /// One step up or down, around the ends. The keys do this only while there is something to choose.
    fn move_by(&mut self, step: isize, cx: &mut Context<Self>) -> bool {
        let count = self.rows.len();
        if !self.shown() || count == 0 {
            return false;
        }
        for _ in 0..count {
            self.selected = self.selected.saturating_add(count).saturating_add_signed(step) % count;
            if !self.rows[self.selected].off() {
                break;
            }
        }
        self.show_lit();
        cx.notify();
        true
    }

    fn show_lit(&self) {
        let place = |wanted: usize| self.lines.iter().position(|line| matches!(line, Line::Row(ix) if *ix == wanted));
        let Some(line) = place(self.selected) else { return };
        // With the heading above the first row, and the line below a session.
        if matches!(self.lines.get(line + 1), Some(Line::Said(_))) {
            self.scroll.scroll_to_item(line + 1, ScrollStrategy::Nearest);
        }
        self.scroll.scroll_to_item(if self.selected == 0 { 0 } else { line }, ScrollStrategy::Nearest);
    }

    /// A `/` within a text can be an ordinary letter. At the very start it always means a command.
    fn inside(&self) -> bool {
        matches!(&self.open, Some(Open::Fitting(Asks::Command, range, _)) if range.start > 0)
    }

    /// Whether the text only names a skill, which its agent then uses by itself. A new task has nothing yet for a command.
    fn names_skill(&self) -> bool {
        self.inside() || self.copies || matches!(self.target, Some(Target::Task { .. }))
    }

    fn codex(&self) -> bool {
        self.target.as_ref().and_then(Target::agent) == Some(Agent::Codex)
    }

    /// Takes the lit row. True also while that is still being looked for: Enter must not send half a name.
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.clone() else { return false };
        let Some(row) = self.rows.get(self.selected).cloned() else { return self.waits() && !self.inside() };
        // Its words can be those from a letter ago.
        if matches!(row, Row::Session(_, Some(_))) && self.searching {
            return true;
        }
        if row.off() {
            return true;
        }
        // Codex begins a skill that a text names with `$`.
        let sign = if self.names_skill() && self.codex() { '$' } else { '/' };
        self.close(cx);
        if matches!(row, Row::Add(Add::Picture, _)) {
            self.browse(window, cx);
            return true;
        }
        let token = match &row {
            Row::File(file) => {
                let (name, what) = (mention::mention(&file.path), Named::File(file.path.clone()));
                let token = token(&name, Some(&what));
                self.shared.drafts().named.insert(name, what);
                Some(token)
            }
            Row::Session(session, _) => Some(token(&self.name_session(session, cx), None)),
            Row::Command(command) => Some(token(&format!("{sign}{}", command.name), None)),
            _ => None,
        };
        // Later, because the text tells this list about every change.
        let text = self.text.clone();
        window.defer(cx, move |window, cx| {
            text.update(cx, |text, cx| {
                match (row, open) {
                    (Row::File(_) | Row::Session(..) | Row::Command(_), Open::Fitting(_, mut range, _)) => {
                        // The cursor can stand within the whole name, which must not be left behind the chip.
                        if let Some(name) = token.as_ref().map(|token| token.id().to_string())
                            && text.value()[range.start..].starts_with(&name)
                        {
                            range.end = range.start + name.len();
                        }
                        let spaced =
                            text.value().get(range.end..).is_some_and(|rest| rest.starts_with(char::is_whitespace));
                        let done =
                            token.is_some_and(|token| text.replace_range_with_token(range, token, window, cx).is_ok());
                        if done && !spaced {
                            text.replace(" ", window, cx);
                        }
                    }
                    (Row::Add(what @ (Add::File | Add::Session), _), _) => {
                        let glued = text.value()[..text.selected_range().start].ends_with(|c: char| !c.is_whitespace());
                        let begin = if what == Add::Session { "#" } else { "@" };
                        text.replace(format!("{}{begin}", if glued { " " } else { "" }), window, cx);
                    }
                    (Row::Add(Add::Command, _), _) => {
                        // A command stands at the very start, and what was written becomes what it is told.
                        text.set_selected_range(0..0, cx);
                        text.replace(if text.value().is_empty() { "/" } else { "/ " }, window, cx);
                        text.set_selected_range(1..1, cx);
                    }
                    _ => {}
                }
                text.focus(window, cx);
            });
        });
        true
    }

    fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.shown() {
            return false;
        }
        if let Some(Open::Fitting(_, range, _)) = &self.open {
            self.closed = Some(range.start);
        }
        self.close(cx)
    }
}
