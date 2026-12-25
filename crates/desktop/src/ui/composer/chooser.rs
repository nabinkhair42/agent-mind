//! The list that floats above the box: the files of the project after `@`, the sessions after `#`, the agent's commands after
//! `/`, and what `+` offers. The cursor stays in the text all the time, so one can go on typing.

mod pictures;

pub use pictures::{boxed, page, pasted, row as pictures_row};

use super::{looks, outside, tipped};
use crate::theme;
use crate::ui::{Shared, command, icons, panel, parts::Tone, preview::on_rest};
use agentmind_desktop::app::{App as Backend, Command, HERE, Reply, clip, hide};
use agentmind_desktop::drafts::{Drafts, Handed, Named, Sessions};
use agentmind_desktop::graph::{Found, Hit, Session};
use agentmind_desktop::mention::{self, Asks, File, Files};
use agentmind_desktop::pictures::shown;
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Enter, Escape, IndentInline, InlineToken, InputContent, InputEvent, InputToken, MoveDown, MoveUp, Textarea, TextareaState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{ActiveTheme as _, Theme, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Where the text goes, and so which files and commands there are.
#[derive(Clone, PartialEq)]
pub enum Target {
    Session { id: String, agent: &'static str, project: String, folder: Option<String>, computer: Option<String> },
    Task { computer: String, project: String, folder: String },
}

impl Target {
    pub fn session(session: &Session) -> Self {
        Self::Session {
            id: session.id.clone(),
            agent: words::agent(session.agent).unwrap_or("This agent"),
            project: words::project(&session.project).into(),
            folder: session.folder.as_ref().map(|folder| folder.to_string_lossy().into()),
            computer: session.computer.clone(),
        }
    }

    fn project(&self) -> &str {
        let (Self::Session { project, .. } | Self::Task { project, .. }) = self;
        project
    }

    /// Asks the disk or another computer.
    fn files(&self, backend: &Backend) -> Reply<Files> {
        let paths = match self {
            Self::Task { computer, folder, .. } => backend.files(computer, folder),
            Self::Session { folder: Some(folder), computer: None, .. } => backend.files(HERE, folder),
            Self::Session { computer: None, .. } => Err("The folder of this session is not known.".into()),
            // Only that computer knows the folder of the session, but it says where its projects are.
            Self::Session { project, computer: Some(name), .. } => {
                let (mut same, unknown) = (backend.computers(), || format!("{project} was not found on {name}."));
                same.retain(|computer| computer.name == *name);
                let [computer] = &same[..] else { return Err(unknown()) };
                let folders = backend.folders(&computer.id)?;
                let folder = folders.iter().find(|folder| words::project(&folder.project) == project).ok_or_else(unknown)?;
                backend.files(&computer.id, &folder.path)
            }
        };
        paths.map(Files::new)
    }
}

/// Typing goes on without searching the messages for every letter.
const PAUSE: Duration = Duration::from_millis(120);
/// An answer that takes longer than this has a place kept for it until it comes.
const SLOW: Duration = Duration::from_millis(150);
/// More words than this are a sentence and no search, so then only names keep the list open.
const SEARCHED: usize = 3;

/// What the list shows.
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
    /// Where the `#` stands that was typed just now. Another one, such as in a pasted text, opens nothing.
    typed: Option<usize>,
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
            cx.subscribe_in(text, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => {
                    this.looks = looks::color(&this.text, cx);
                    let typed = this.pictures.untyped == 0;
                    this.pictures.untyped = this.pictures.untyped.saturating_sub(1);
                    this.follow(typed, cx)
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
            typed: None,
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
        (self.target, self.files, self.commands) = (target, None, None);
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

    /// A text with its files and sessions as they were chosen.
    fn content(&self, text: String) -> InputContent {
        let plain = InputContent::new(text.clone());
        let drafts = self.shared.drafts();
        let named = mention::mentions(&text, &drafts.named).into_iter();
        named.fold(plain, |content, (range, name)| content.clone().with_token(range, token(name, drafts.named.get(name))).unwrap_or(content))
    }

    /// The sessions that the text names now, each once.
    pub fn named(&self, cx: &App) -> Sessions {
        let (mut found, drafts) = (Sessions::new(), self.shared.drafts());
        for token in self.text.read(cx).tokens() {
            let name = token.token().id();
            if let Some(Named::Session { id, about }) = drafts.named.get(name.as_ref())
                && !found.iter().any(|(_, known, _)| known == id)
            {
                found.push((name.to_string(), id.clone(), self.told(&drafts, id, about)));
            }
        }
        found
    }

    /// What is sent about a session that the text names. The one that a task goes on with has more to say than `about`.
    fn told(&self, drafts: &Drafts, id: &str, about: &Option<String>) -> Option<String> {
        let handed = drafts.handed.as_ref().filter(|handed| handed.id == id && !matches!(self.target, Some(Target::Session { .. })));
        handed.map_or(about, |handed| &handed.about).clone()
    }

    /// Remembers the session that the next task goes on with, and reads all that its agent needs. Returns how the text names it.
    pub fn hand_over(&mut self, session: &Session, cx: &mut Context<Self>) -> String {
        let (name, id) = (self.name_session(session, cx), session.id.clone());
        self.shared.drafts().handed = Some(Handed { name: name.clone(), id: id.clone(), about: None });
        let backend = self.shared.backend.clone();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            // Without an answer it is asked again when the task starts, and an error is told there.
            let Ok(says) = cx.background_spawn(async move { backend.hand_over(&asked) }).await else { return };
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
        let mut names = std::iter::once(title.clone()).chain((2..).map(|n| format!("{title} {n}"))).map(|title| mention::mention(&title));
        let name = names.find(|name| !taken(name)).unwrap_or_default();
        drafts.named.insert(name.clone(), Named::Session { id: session.id.clone(), about: None });
        drop(drafts);
        let (backend, id, key, here) = (self.shared.backend.clone(), session.id.clone(), name.clone(), !self.away());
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
        (self.search, self.searching, self.said) = (Task::ready(()), false, Ok(Vec::new()));
        (self.rows, self.lines) = (Vec::new(), Vec::new());
        if was {
            cx.notify();
        }
        was
    }

    /// Looks at the words before the cursor. Only typing opens the list; moving the cursor can close it.
    fn follow(&mut self, typed: bool, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (caret, value) = (text.selected_range(), text.value());
        let asks = if caret.is_empty() { mention::asks(&value, caret.start) } else { None };
        // A chosen file is finished, also when the cursor stands right behind it.
        let asks = asks.filter(|(_, range)| !text.tokens().iter().any(|token| token.range().contains(&range.start)));
        if let Some((Asks::Session, range)) = &asks
            && typed
            && range.len() == 1
        {
            self.typed = Some(range.start);
        }
        let asks = asks.filter(|(what, range)| *what != Asks::Session || self.typed == Some(range.start));
        let Some((what, range)) = asks else {
            self.closed = None;
            if typed || self.open != Some(Open::Menu) {
                self.close(cx);
            }
            return;
        };
        let words = value[range.start + 1..range.end].trim_matches('"').to_string();
        let now = Open::Fitting(what, range.clone(), words);
        if self.closed == Some(range.start) || self.open.as_ref() == Some(&now) || (!typed && !matches!(self.open, Some(Open::Fitting(..)))) {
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

    /// Keeps the place of an answer that does not come soon.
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

    /// Looks for the words in what was said. The names of the sessions are found at once, in `fill`.
    fn look(&mut self, cx: &mut Context<Self>) {
        let Some(Open::Fitting(_, _, words)) = self.open.clone() else { return };
        // The search passes over single letters.
        self.searching = words.split_whitespace().count() <= SEARCHED && words.split(|c: char| !c.is_alphanumeric()).any(|word| word.chars().nth(1).is_some());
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

    /// Reads the files or the commands again, each time the list opens. What was read before is there at once.
    fn read(&mut self, what: Asks, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else { return };
        self.wait(Duration::ZERO, cx);
        let backend = self.shared.backend.clone();
        self.reading[usize::from(what == Asks::Command)] = cx.spawn(async move |this, cx| {
            let asked = target.clone();
            let (files, commands) = cx
                .background_spawn(async move {
                    match (what, &asked) {
                        (Asks::File, _) => (Some(asked.files(&backend).map(Arc::new)), None),
                        (Asks::Command, Target::Session { id, .. }) => (None, Some(backend.commands(id))),
                        _ => (None, Some(Ok(Vec::new()))),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.target.as_ref() != Some(&target) {
                    return;
                }
                if (files.is_none() || files == this.files) && (commands.is_none() || commands == this.commands) {
                    return;
                }
                this.files = files.or_else(|| this.files.take());
                this.commands = commands.or_else(|| this.commands.take());
                this.fill(cx);
            });
        });
    }

    /// The rows and lines as they are now. The lit row stays lit, or Enter would take another one than a moment before.
    fn fill(&mut self, cx: &mut Context<Self>) {
        let lit = self.rows.get(self.selected).cloned();
        self.rows = match &self.open {
            None => Vec::new(),
            Some(Open::Menu) => {
                let none = self.sessions("").is_empty().then(|| "There is no other one".into());
                vec![Row::Add(Add::Picture, None), Row::Add(Add::File, None), Row::Add(Add::Session, none), Row::Add(Add::Command, self.no_commands())]
            }
            Some(Open::Fitting(Asks::File, _, words)) => {
                let files = self.files.iter().flatten().next();
                files.map(|files| files.find(words)).unwrap_or_default().into_iter().cloned().map(Row::File).collect()
            }
            Some(Open::Fitting(Asks::Session, _, words)) => self.fitting(words),
            Some(Open::Fitting(Asks::Command, _, words)) => {
                let all = self.commands.as_ref().and_then(|all| all.as_ref().ok()).into_iter().flatten();
                let words = words.to_lowercase();
                let (begin, hold): (Vec<_>, Vec<_>) = all.filter(|c| c.name.to_lowercase().contains(&words)).cloned().partition(|c| c.name.to_lowercase().starts_with(&words));
                begin.into_iter().chain(hold).map(Row::Command).collect()
            }
        };
        self.selected = lit.and_then(|lit| self.rows.iter().position(|row| row.same(&lit))).or_else(|| self.rows.iter().position(|row| !row.off())).unwrap_or(0);
        self.arrange();
        self.show_lit();
        cx.notify();
    }

    /// Everything that can be named except the session on the page.
    fn sessions(&self, words: &str) -> Vec<Arc<Session>> {
        let here = if let Some(Target::Session { id, .. }) = &self.target { id.as_str() } else { "" };
        let mut found = mention::sessions(words, &self.shared.sessions.borrow());
        found.retain(|session| session.id != here);
        found
    }

    /// The sessions with the words in their name, and below them those in which the words were said.
    fn fitting(&self, words: &str) -> Vec<Row> {
        let mut rows: Vec<Row> = self.sessions(words).into_iter().take(mention::MOST).map(|session| Row::Session(session, None)).collect();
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
                (Row::Command(_), _, Some(Target::Session { agent, .. })) => Some(format!("Commands of {agent}").into()),
                (Row::Session(_, Some(_)), ..) => Some("More sessions".into()),
                (Row::Session(..), Some(Open::Fitting(_, _, words)), _) => Some(if words.is_empty() { "Latest sessions" } else { "Sessions" }.into()),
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

    /// What was asked for is still being looked for.
    fn waits(&self) -> bool {
        match &self.open {
            Some(Open::Fitting(Asks::Command, ..)) => self.commands.is_none() && matches!(self.target, Some(Target::Session { .. })),
            // With a space it is only a name when a file has it.
            Some(Open::Fitting(Asks::File, _, words)) => self.files.is_none() && self.target.is_some() && !words.contains(char::is_whitespace),
            Some(Open::Fitting(Asks::Session, ..)) => self.searching,
            Some(Open::Menu) | None => false,
        }
    }

    /// Why there is no command to choose.
    fn no_commands(&self) -> Option<SharedString> {
        match (&self.commands, &self.target) {
            (_, Some(Target::Task { .. }) | None) => Some("Only in an open session".into()),
            (None, _) => Some("Looking for commands".into()),
            (Some(Err(why)), _) => Some(why.clone().into()),
            (Some(Ok(all)), Some(Target::Session { agent, .. })) => all.is_empty().then(|| format!("{agent} takes none from here").into()),
        }
    }

    /// What stands in the list in place of rows, and whether that is an error. A `#` that fits nothing is only a letter, and
    /// so is a `/`, so then there is no list.
    fn nothing(&self) -> Option<(SharedString, bool)> {
        match (&self.open, &self.files) {
            (Some(Open::Fitting(Asks::Session, ..)), _) => self.said.as_ref().err().map(|_| ("The messages could not be searched".into(), true)),
            (Some(Open::Fitting(Asks::File, _, words)), files) if !words.contains(char::is_whitespace) => match files {
                None => self.target.is_none().then(|| ("Choose a project to see its files".into(), false)),
                Some(Err(why)) => Some((format!("The files cannot be listed. {why}").into(), true)),
                Some(Ok(_)) => Some(("No file or folder has this name".into(), false)),
            },
            _ => None,
        }
    }

    /// Whether the list is on the screen.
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

    /// Takes the lit row. True also while that is still being looked for: Enter must not send half a name.
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.clone() else { return false };
        let Some(row) = self.rows.get(self.selected).cloned() else { return self.waits() };
        // Its words can be those from a letter ago.
        if matches!(row, Row::Session(_, Some(_))) && self.searching {
            return true;
        }
        if row.off() {
            return true;
        }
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
            _ => None,
        };
        // Later, because the text tells this list about every change.
        let text = self.text.clone();
        window.defer(cx, move |window, cx| {
            text.update(cx, |text, cx| {
                match (row, open) {
                    (Row::File(_) | Row::Session(..), Open::Fitting(_, range, _)) => {
                        let spaced = text.value().get(range.end..).is_some_and(|rest| rest.starts_with(char::is_whitespace));
                        let done = token.is_some_and(|token| text.replace_range_with_token(range, token, window, cx).is_ok());
                        if done && !spaced {
                            text.replace(" ", window, cx);
                        }
                    }
                    (Row::Command(command), Open::Fitting(_, range, _)) => {
                        text.set_selected_range(range, cx);
                        text.replace(format!("/{} ", command.name), window, cx);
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

    fn line(&self, at: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let quiet = theme.muted_foreground;
        let bar = |width: f32| div().h(theme::SECRET_HEIGHT).w(relative(width)).rounded(theme::SMALL_RADIUS).bg(theme.sidebar_accent);
        match self.lines.get(at) {
            None => div().into_any_element(),
            Some(Line::Heading(words)) => h_flex().h(theme::PALETTE_ROW).items_end().child(command::heading(words.clone(), cx)).into_any_element(),
            Some(Line::Note(words, error)) => {
                let color = if *error { theme::danger(theme) } else { quiet };
                let note = h_flex().h(theme::PALETTE_ROW).px(theme::CLOSE).text_size(theme::READING).text_color(color);
                note.child(div().min_w_0().truncate().child(words.clone())).into_any_element()
            }
            Some(Line::Soon(ix)) => {
                let row = h_flex().h(theme::PALETTE_ROW).px(theme::CLOSE).gap(theme::PALETTE_ICON_GAP);
                row.child(div().flex_none().size(theme::ICON).rounded(theme::SMALL_RADIUS).bg(theme.sidebar_accent)).child(bar([0.45, 0.3, 0.38][ix % 3])).into_any_element()
            }
            Some(Line::Row(ix)) => self.row(*ix, cx),
            Some(Line::Said(ix)) => {
                let Some(Row::Session(session, Some(hit))) = self.rows.get(*ix) else { return div().into_any_element() };
                let from = command::from(hit, session).to_string();
                let line = command::row(("said", *ix), *ix == self.selected, command::icon(Icon::empty(), cx).into_any_element(), command::found(&hit.text, cx), Some((from.into_any_element(), String::new())), cx);
                // The session above says it all to a screen reader.
                self.choosable(line.text_color(quiet).rounded_t(px(0.)), *ix, cx).into_any_element()
            }
        }
    }

    /// There is one lit row for the pointer and the arrow keys together.
    fn choosable(&self, row: Stateful<Div>, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        row.on_mouse_move(cx.listener(move |this, _, _, cx| {
            if this.selected != ix {
                this.selected = ix;
                cx.notify();
            }
        }))
        .on_click(cx.listener(move |this, _, window, cx| {
            this.selected = ix;
            this.take(window, cx);
        }))
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let quiet = cx.theme().muted_foreground;
        let Some(row) = self.rows.get(ix) else { return div().into_any_element() };
        let words = if let Some(Open::Fitting(_, _, words)) = &self.open { words.as_str() } else { "" };
        let plain = |words: String| words.into_any_element();
        let (icon, name, beside, label) = match row {
            Row::Add(what, why) => {
                let (icon, key) = match what {
                    Add::Picture => (Lucide::Paperclip, ""),
                    Add::File => (Lucide::File, "@"),
                    Add::Session => (Lucide::MessageSquare, "#"),
                    Add::Command => (Lucide::SquareSlash, "/"),
                };
                let beside = why.clone().unwrap_or(key.into());
                (Icon::new(icon), command::name(what.name(), Vec::new(), cx), Some((beside.clone().into_any_element(), String::new())), [what.name(), &beside].join(", ").trim_end_matches(", ").to_string())
            }
            Row::Session(session, _) => {
                let (place, ago) = command::about(session, &self.shared.kept());
                let label = [&session.title, words::agent(session.agent).unwrap_or_default(), &place, &ago].join(", ");
                (command::agent(session, cx), command::name(&session.title, mention::marks(&session.title, words), cx), Some((plain(place), ago)), label)
            }
            Row::File(file) => {
                let ((name, folder), words) = (file.parts(), words.trim_end_matches('/'));
                // What fits in the name is marked there, and else in the folder.
                let marks = mention::marks(name, words.rsplit('/').next().unwrap_or_default());
                let place = if marks.is_empty() || words.contains('/') { mention::marks(folder, words.rsplit_once('/').map_or(words, |(folder, _)| folder)) } else { Vec::new() };
                let beside = (!folder.is_empty()).then(|| (command::name(folder, place, cx), String::new()));
                (icon(&file.path), command::name(name, marks, cx), beside, file.path.clone())
            }
            Row::Command(command) => {
                let (name, about) = (format!("/{}", command.name), command.about.split_whitespace().collect::<Vec<_>>().join(" "));
                let marks = mention::marks(&name, words);
                (Icon::new(Lucide::SquareSlash), command::name(&name, marks, cx), Some((plain(about.clone()), String::new())), format!("{name}, {about}"))
            }
        };
        let off = row.off();
        let icon = command::icon(icon, cx).when(off, |icon| icon.text_color(quiet.opacity(0.5)));
        let line = command::row(("choice", ix), ix == self.selected && !off, icon.into_any_element(), name, beside, cx)
            .role(Role::ListBoxOption)
            .aria_label(label)
            .when(off, |d| d.text_color(quiet.opacity(0.7)))
            .when(matches!(row, Row::Session(_, Some(_))), |d| d.rounded_b(px(0.)));
        if off { line.into_any_element() } else { self.choosable(line, ix, cx).into_any_element() }
    }
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.shown() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let menu = self.open == Some(Open::Menu);
        let label = match &self.open {
            Some(Open::Menu) | None => "Add to the text",
            Some(Open::Fitting(Asks::File, ..)) => "Files and folders",
            Some(Open::Fitting(Asks::Session, ..)) => "Sessions",
            Some(Open::Fitting(Asks::Command, ..)) => "Commands",
        };
        // The cursor stays in the text, so the lit row is said here.
        let said = match (self.rows.get(self.selected), self.lines.first()) {
            (Some(Row::File(file)), _) => file.path.clone(),
            (Some(Row::Command(command)), _) => format!("/{}, {}", command.name, command.about),
            (Some(Row::Session(session, _)), _) => format!("Session {}, {}", session.title, words::project(&session.project)),
            (Some(Row::Add(what, _)), _) => what.name().into(),
            (None, Some(Line::Note(words, _))) => words.to_string(),
            (None, _) => String::new(),
        };
        // As many whole lines as there is room for between the box and the edge, and the keys only when some are left.
        let around = theme::TIGHT * 4. + px(4.);
        let above = self.around.top() - theme::HEADER - theme::CLOSE * 2. - around;
        // A message that is edited can stand at the top of the page. Then the list opens below it.
        let below = window.viewport_size().height - self.around.bottom() - theme::CLOSE * 2. - around;
        let under = above < theme::PALETTE_ROW * 4. && below > above;
        let room = if under { below } else { above };
        let rows = !matches!(self.lines[..], [Line::Note(..)]);
        let keys = !menu && rows && room > theme::PALETTE_KEYS + theme::TIGHT + theme::PALETTE_ROW * 3.;
        let room = if keys { room - theme::PALETTE_KEYS - theme::TIGHT } else { room };
        let high = ((room / theme::PALETTE_ROW) as usize).clamp(1, theme::CHOICES).min(self.lines.len());
        let list = uniform_list("choices", self.lines.len(), cx.processor(|this, range: Range<usize>, _, cx| range.map(|at| this.line(at, cx)).collect()))
            .w_full()
            .h(theme::PALETTE_ROW * high as f32)
            .track_scroll(&self.scroll);
        let goes_on = (self.searching && !self.rows.is_empty()).then_some("Searching…");
        let floating = v_flex()
            .id("chooser")
            .occlude()
            .w_full()
            .absolute()
            .left_0()
            .map(|d| if under { d.top(relative(1.)).mt(theme::CLOSE) } else { d.bottom(relative(1.)).mb(theme::CLOSE) })
            .p(theme::TIGHT)
            .gap(theme::TIGHT)
            .rounded(theme::TRAY_RADIUS)
            .bg(theme.muted)
            .text_color(theme.popover_foreground)
            .border_1()
            .border_color(theme.foreground.opacity(0.1))
            .shadow_lg()
            .when(menu, |d| d.max_w(theme::ADD_MENU))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.around.contains(&event.position) {
                    this.close(cx);
                }
            }))
            .child(panel::card(cx).p(theme::TIGHT).child(div().id("list").role(Role::ListBox).aria_label(label).w_full().child(list)))
            .children(keys.then(|| command::keys(goes_on, cx)))
            .child(LiveRegion::new("chosen", said).absolute().size_0().overflow_hidden());
        deferred(floating).into_any_element()
    }
}

/// Puts the list above a box and gives it the keys first while it is open.
pub fn with_list(chooser: &Entity<Chooser>, field: Div) -> Div {
    fn on<A: Action>(body: Div, chooser: &Entity<Chooser>, does: impl Fn(&mut Chooser, &A, &mut Window, &mut Context<Chooser>) -> bool + 'static) -> Div {
        let chooser = chooser.clone();
        body.capture_action(move |action: &A, window, cx| {
            if chooser.update(cx, |chooser, cx| does(chooser, action, window, cx)) {
                cx.stop_propagation();
            }
        })
    }
    let body = on(div().relative().w_full(), chooser, |c, _: &MoveUp, _, cx| c.move_by(-1, cx));
    let body = on(body, chooser, |c, _: &MoveDown, _, cx| c.move_by(1, cx));
    let body = on(body, chooser, |c, _: &IndentInline, window, cx| c.take(window, cx));
    // With another key held, Enter makes a new line or sends, as always.
    let body = on(body, chooser, |c, enter: &Enter, window, cx| !enter.shift && !enter.secondary && c.take(window, cx));
    let body = on(body, chooser, |c, _: &Escape, _, cx| c.escape(cx));
    let place = chooser.clone();
    body.child(field.on_prepaint(move |bounds, _, cx| {
        place.update(cx, |chooser, _| chooser.around = bounds);
    })).child(chooser.clone())
}

const ADDS: &str = "Add pictures, files and more";

/// The button at the start of the line below the text.
pub fn add_button(chooser: &Entity<Chooser>, enabled: bool, cx: &App) -> AnyElement {
    let (open, chooser) = (chooser.read(cx).open == Some(Open::Menu), chooser.clone());
    let quiet = cx.theme().muted_foreground;
    let button = Button::new("add")
        .ghost()
        .size(theme::SEND)
        .p_0()
        .rounded(theme::SEND / 2.)
        .icon(Icon::new(IconName::Plus).with_size(theme::ICON).text_color(if enabled { quiet } else { quiet.opacity(0.4) }))
        .when(open, |b| b.bg(theme::idle(cx.theme())))
        .accessibility_label(ADDS)
        .disabled(!enabled)
        .on_click(move |_, window, cx| {
            chooser.update(cx, |chooser, cx| {
                if open {
                    chooser.close(cx);
                } else {
                    chooser.open = Some(Open::Menu);
                    chooser.read(Asks::Command, cx);
                    chooser.fill(cx);
                }
                chooser.text.clone().update(cx, |text, cx| text.focus(window, cx));
            });
        });
    if open { button.into_any_element() } else { tipped(ADDS, button).into_any_element() }
}

/// So many letters of what is sent about a session stand beside the pointer. More would not fit into the window.
const SHOWN: usize = 1200;

/// Shows the chosen files and sessions as chips in the sentence. For the field they are one letter each, with the words that
/// the agent reads as their text.
pub fn with_chips(text: Textarea, chooser: &Entity<Chooser>) -> Textarea {
    let chooser = chooser.clone();
    text.token(move |token, _, cx| {
        let name = token.token().id().clone();
        let chooser = chooser.read(cx);
        let (shared, drafts) = (&chooser.shared, chooser.shared.drafts());
        let (icon, whole, session) = match drafts.named.get(name.as_ref()) {
            Some(Named::File(path)) => (icon(path), shown(path).unwrap_or(path).to_string().into(), None),
            Some(Named::Session { id, .. }) => {
                let session = shared.sessions.borrow().iter().find(|session| session.id == *id).cloned();
                let icon = icons::agent(session.as_ref().and_then(|session| session.agent));
                // The task goes on with this one, so the pointer shows what its agent gets.
                match chooser.told(&drafts, id, &None) {
                    Some(all) => (icon, format!("Your text ends with:\n{}", clip(&all, SHOWN)).into(), None),
                    None => (icon, name.clone(), session),
                }
            }
            None => (Icon::new(Lucide::File), name.clone(), None),
        };
        let blue = Tone::You.color(cx.theme());
        let words = theme::on_tint(blue, cx.theme());
        let chip = InputToken::new(token).icon(icon.text_color(words)).h(theme::FILE_CHIP).border_0().rounded(theme::ROW_RADIUS).text_size(theme::BODY).text_color(words);
        let chip = if token.is_selected() { chip } else { chip.bg(theme::tint(blue)) };
        let chip = div().id("named").h(token.line_height()).flex().items_center().child(chip);
        match session {
            Some(session) => on_rest(chip, session, shared.clone(), true),
            None => outside(chip, whole),
        }
    })
}

/// A chip for these words of the sentence.
fn token(name: &str, what: Option<&Named>) -> InlineToken {
    let label = match what {
        Some(Named::File(path)) => shown(path).or(path.trim_end_matches('/').rsplit('/').next()).unwrap_or(path),
        _ => name.trim_start_matches('@').trim_matches('"'),
    };
    InlineToken::new(name.to_string(), name.to_string()).with_label(label.to_string())
}

fn icon(path: &str) -> Icon {
    let code = path.rsplit_once('.').is_some_and(|(_, end)| !matches!(end, "md" | "txt" | "pdf" | "csv" | "png" | "jpg" | "svg") && !end.contains('/'));
    Icon::new(if path.ends_with('/') { Lucide::Folder } else if code { Lucide::FileCode } else { Lucide::File })
}
