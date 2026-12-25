//! The list that floats above the box: the files of the project and the other sessions after `@`, the agent's commands
//! after `/`, and what `+` offers. The cursor stays in the text all the time, so one can go on typing.

use super::hint;
use crate::theme;
use crate::ui::picker::{floating, menu_row};
use crate::ui::{Shared, icons, now, secret};
use agentmind_desktop::app::{App as Backend, Command, HERE, Reply, hide};
use agentmind_desktop::drafts::{Named, Sessions};
use agentmind_desktop::graph::Session;
use agentmind_desktop::mention::{self, Asks, File, Files};
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Enter, Escape, IndentInline, InlineToken, InputContent, InputEvent, InputToken, MoveDown, MoveUp, Textarea, TextareaState};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, ElementExt as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::ops::Range;
use std::sync::Arc;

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

/// So many of the files and of the sessions stand in the list while it has both. More letters find the others.
const BOTH: [usize; 2] = [6, 5];

/// What the list shows.
#[derive(Clone, PartialEq)]
enum Open {
    /// What `+` offers.
    Menu,
    /// The files or commands that fit what stands in this part of the text.
    Fitting(Asks, Range<usize>),
}

#[derive(Clone)]
enum Row {
    Add(Add, Option<SharedString>),
    File(File),
    Session(Arc<Session>),
    Command(Command),
}

/// The rows of `+`.
#[derive(Clone, Copy, PartialEq)]
enum Add {
    File,
    Session,
    Command,
}

impl Add {
    fn name(self) -> &'static str {
        match self {
            Self::File => "File or folder",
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
            (Self::Session(a), Self::Session(b)) => a.id == b.id,
            (Self::Command(a), Self::Command(b)) => a.name == b.name,
            _ => false,
        }
    }
}

pub struct Chooser {
    shared: Shared,
    text: Entity<TextareaState>,
    target: Option<Target>,
    /// None until they have been read.
    files: Option<Reply<Arc<Files>>>,
    commands: Option<Reply<Vec<Command>>>,
    reading: [Task<()>; 2],
    open: Option<Open>,
    /// `+` asked for only the files or only the sessions.
    only: Option<Add>,
    rows: Vec<Row>,
    selected: usize,
    scroll: ScrollHandle,
    /// Escape closed the list for the word that begins here.
    closed: Option<usize>,
    /// The computer and the folder of a task that the files in its text are from.
    from: Option<(String, String)>,
    /// The box and its buttons, where a click does not close the list.
    around: Bounds<Pixels>,
    _watch: [Subscription; 2],
}

impl Chooser {
    pub fn new(shared: Shared, text: &Entity<TextareaState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let watch = [
            cx.subscribe_in(text, window, |this, _, event: &InputEvent, _, cx| match event {
                InputEvent::Change => this.follow(true, cx),
                InputEvent::Blur => drop(this.close(cx)),
                _ => {}
            }),
            // The cursor can leave the word without a change.
            cx.observe(text, |this, _, cx| this.follow(false, cx)),
        ];
        Self {
            shared,
            text: text.clone(),
            target: None,
            files: None,
            commands: None,
            reading: [Task::ready(()), Task::ready(())],
            open: None,
            only: None,
            rows: Vec::new(),
            selected: 0,
            scroll: ScrollHandle::new(),
            closed: None,
            from: None,
            around: Bounds::default(),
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
            // Later, because this is called while the page is drawn.
            cx.defer_in(window, |this, window, cx| this.forget_files(window, cx));
        }
        self.from = from;
    }

    /// Another project does not have the files that were chosen, so they are only words again.
    fn forget_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let (words, caret) = (text.value().to_string(), text.selected_range());
        let names: Vec<String> = text.tokens().iter().map(|token| token.token().id().to_string()).collect();
        let before = names.len();
        let files = {
            let mut drafts = self.shared.drafts();
            names.into_iter().filter(|name| matches!(drafts.named.get(name), Some(Named::File(_))) && drafts.named.remove(name).is_some()).count()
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
    pub fn content(&self, text: String) -> InputContent {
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
                found.push((name.to_string(), id.clone(), about.clone()));
            }
        }
        found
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
        let (backend, id, key) = (self.shared.backend.clone(), session.id.clone(), name.clone());
        cx.spawn(async move |this, cx| {
            // Without an answer it is asked again when the text is sent, and an error is told there.
            let Ok(says) = cx.background_spawn(async move { backend.mention(&id) }).await else { return };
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
        self.only = None;
        if was {
            cx.notify();
        }
        was
    }

    /// Looks at the word before the cursor. Only typing opens the list; moving the cursor can close it.
    fn follow(&mut self, typed: bool, cx: &mut Context<Self>) {
        let text = self.text.read(cx);
        let caret = text.selected_range();
        let asks = if caret.is_empty() { mention::asks(&text.value(), caret.start) } else { None };
        // A chosen file is finished, also when the cursor stands right behind it.
        let asks = asks.filter(|(_, range)| !text.tokens().iter().any(|token| token.range().contains(&range.start)));
        let Some((what, range)) = asks else {
            self.closed = None;
            if typed || self.open != Some(Open::Menu) {
                self.close(cx);
            }
            return;
        };
        let now = Open::Fitting(what, range.clone());
        if self.closed == Some(range.start) || self.open.as_ref() == Some(&now) || (!typed && !matches!(self.open, Some(Open::Fitting(..)))) {
            return;
        }
        if !matches!(&self.open, Some(Open::Fitting(before, _)) if *before == what) {
            self.read(what, cx);
        }
        self.open = Some(now);
        self.fill(cx);
    }

    /// Reads the files or the commands again, each time the list opens. What was read before is there at once.
    fn read(&mut self, what: Asks, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else { return };
        let backend = self.shared.backend.clone();
        self.reading[what as usize] = cx.spawn(async move |this, cx| {
            let asked = target.clone();
            let (files, commands) = cx
                .background_spawn(async move {
                    match (what, &asked) {
                        (Asks::File, _) => (Some(asked.files(&backend).map(Arc::new)), None),
                        (Asks::Command, Target::Session { id, .. }) => (None, Some(backend.commands(id))),
                        (Asks::Command, Target::Task { .. }) => (None, Some(Ok(Vec::new()))),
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
                // The lit row stays lit, or Enter would take another one than a moment before.
                let lit = this.rows.get(this.selected).cloned();
                this.fill(cx);
                if let Some(ix) = lit.and_then(|lit| this.rows.iter().position(|row| row.same(&lit))) {
                    this.selected = ix;
                    this.show_lit();
                }
            });
        });
    }

    fn typed(&self, cx: &App) -> String {
        let Some(Open::Fitting(_, range)) = &self.open else { return String::new() };
        self.text.read(cx).value().get(range.start + 1..range.end).unwrap_or_default().into()
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.rows = match &self.open {
            None => Vec::new(),
            Some(Open::Menu) => {
                let none = self.sessions("").is_empty().then(|| "There is no other one".into());
                vec![Row::Add(Add::File, None), Row::Add(Add::Session, none), Row::Add(Add::Command, self.no_commands())]
            }
            // Both come at once, so that Enter never takes a row that just moved.
            Some(Open::Fitting(Asks::File, _)) if self.waits() => Vec::new(),
            Some(Open::Fitting(Asks::File, _)) => {
                let mut files = match &self.files {
                    Some(Ok(files)) if self.only != Some(Add::Session) => files.find(&typed),
                    _ => Vec::new(),
                };
                let mut sessions = if self.only == Some(Add::File) { Vec::new() } else { self.sessions(&typed) };
                if !files.is_empty() && !sessions.is_empty() {
                    files.truncate(BOTH[0]);
                    sessions.truncate(BOTH[1]);
                }
                files.into_iter().cloned().map(Row::File).chain(sessions.into_iter().map(Row::Session)).collect()
            }
            Some(Open::Fitting(Asks::Command, _)) => {
                let all = self.commands.as_ref().and_then(|all| all.as_ref().ok()).into_iter().flatten();
                let typed = typed.to_lowercase();
                let (begin, hold): (Vec<_>, Vec<_>) = all.filter(|c| c.name.to_lowercase().contains(&typed)).cloned().partition(|c| c.name.to_lowercase().starts_with(&typed));
                begin.into_iter().chain(hold).map(Row::Command).collect()
            }
        };
        self.selected = 0;
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    /// The other sessions whose title or project has these letters, the latest first.
    fn sessions(&self, typed: &str) -> Vec<Arc<Session>> {
        let here = if let Some(Target::Session { id, .. }) = &self.target { id.as_str() } else { "" };
        let fits = words::matches(typed.trim_matches('"'));
        self.shared.sessions.borrow().iter().filter(|session| session.id != here && fits(session)).take(mention::MOST).cloned().collect()
    }

    /// What was asked for is still being read.
    fn waits(&self) -> bool {
        match self.open {
            Some(Open::Fitting(Asks::Command, _)) => self.commands.is_none() && matches!(self.target, Some(Target::Session { .. })),
            _ => self.files.is_none() && self.target.is_some() && self.only != Some(Add::Session),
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

    /// What stands in the list in place of the files, and whether that is an error.
    fn nothing(&self) -> Option<(SharedString, bool)> {
        match self.open {
            Some(Open::Fitting(Asks::File, _)) => {}
            Some(Open::Fitting(Asks::Command, _)) if self.waits() => return Some(("Looking for commands".into(), false)),
            _ => return None,
        }
        let empty = self.rows.is_empty();
        match &self.files {
            _ if self.only == Some(Add::Session) => empty.then(|| ("No session has this title".into(), false)),
            None if self.target.is_none() => Some(("Choose a project to see its files".into(), false)),
            None => Some(("Looking for files".into(), false)),
            Some(Err(why)) => Some((format!("The files cannot be listed. {why}").into(), true)),
            Some(Ok(_)) if self.only == Some(Add::File) => empty.then(|| ("No file has this name".into(), false)),
            Some(Ok(_)) => empty.then(|| ("No file or session has this name".into(), false)),
        }
    }

    /// Whether the list is on the screen. Without a command that fits there is none, because `/` can also be just text.
    fn shown(&self) -> bool {
        self.open.is_some() && (!self.rows.is_empty() || self.nothing().is_some())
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
        // The headings stand between the rows.
        let line = self.selected + self.heads(self.selected);
        self.scroll.scroll_to_item(if self.selected == 0 { 0 } else { line });
    }

    /// Takes the lit row. True also while the files are still being read: Enter must not send half a name.
    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.clone().filter(|_| self.shown()) else { return false };
        let Some(row) = self.rows.get(self.selected).cloned() else { return self.waits() };
        if row.off() {
            return true;
        }
        self.close(cx);
        let token = match &row {
            Row::File(file) => {
                let (name, what) = (mention::mention(&file.path), Named::File(file.path.clone()));
                let token = token(&name, Some(&what));
                self.shared.drafts().named.insert(name, what);
                Some(token)
            }
            Row::Session(session) => Some(token(&self.name_session(session, cx), None)),
            _ => None,
        };
        if let Row::Add(what, _) = row {
            self.only = Some(what);
        }
        // Later, because the text tells this list about every change.
        let (this, text) = (cx.entity(), self.text.clone());
        window.defer(cx, move |window, cx| {
            text.update(cx, |text, cx| {
                match (row, open) {
                    (Row::File(_) | Row::Session(_), Open::Fitting(_, range)) => {
                        let spaced = text.value().get(range.end..).is_some_and(|rest| rest.starts_with(char::is_whitespace));
                        let done = token.is_some_and(|token| text.replace_range_with_token(range, token, window, cx).is_ok());
                        if done && !spaced {
                            text.replace(" ", window, cx);
                        }
                    }
                    (Row::Command(command), Open::Fitting(_, range)) => {
                        text.set_selected_range(range, cx);
                        text.replace(format!("/{} ", command.name), window, cx);
                    }
                    (Row::Add(what @ (Add::File | Add::Session), _), _) => {
                        let glued = text.value()[..text.selected_range().start].ends_with(|c: char| !c.is_whitespace());
                        // In quotes, so that more than one word of a title can be typed.
                        let begin = if what == Add::Session { "@\"" } else { "@" };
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
            // The text tells every change later, so this also comes after that.
            window.defer(cx, move |_, cx| this.update(cx, |this, _| if this.open.is_none() { this.only = None }));
        });
        true
    }

    fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.shown() {
            return false;
        }
        if let Some(Open::Fitting(_, range)) = &self.open {
            self.closed = Some(range.start);
        }
        self.close(cx)
    }

    /// The words above a row that begins a group.
    fn heading(&self, ix: usize) -> Option<String> {
        let first = |same: fn(&Row) -> bool| same(&self.rows[ix]) && !self.rows[..ix].iter().any(same);
        match (&self.open, &self.target) {
            (Some(Open::Fitting(Asks::Command, _)), Some(Target::Session { agent, .. })) if ix == 0 => Some(format!("Commands of {agent}")),
            (Some(Open::Fitting(..)), Some(target)) if first(|row| matches!(row, Row::File(_))) => Some(format!("Files in {}", target.project())),
            (Some(Open::Fitting(..)), _) if first(|row| matches!(row, Row::Session(_))) => Some("Sessions".into()),
            _ => None,
        }
    }

    /// How many lines that are not rows stand above this row.
    fn heads(&self, ix: usize) -> usize {
        (0..=ix).filter(|ix| self.heading(*ix).is_some()).count() + usize::from(self.nothing().is_some())
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (row, quiet) = (&self.rows[ix], theme.muted_foreground);
        let (icon, name, about): (Icon, SharedString, SharedString) = match row {
            Row::Add(what, why) => {
                let icon = match what {
                    Add::File => Lucide::File,
                    Add::Session => Lucide::MessageSquare,
                    Add::Command => Lucide::SquareSlash,
                };
                (Icon::new(icon), what.name().into(), why.clone().unwrap_or_default())
            }
            Row::Session(session) => {
                let place = [words::project(&session.project).to_string(), words::computer(session).unwrap_or_default().into(), words::ago(session.at, now())];
                (icons::agent(session.agent), session.title.clone().into(), place.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ").into())
            }
            Row::File(file) => {
                let (name, folder) = file.parts();
                (icon(&file.path), name.to_string().into(), folder.to_string().into())
            }
            Row::Command(command) => (Icon::new(Lucide::SquareSlash), format!("/{}", command.name).into(), command.about.split_whitespace().collect::<Vec<_>>().join(" ").into()),
        };
        let key = match row {
            Row::Add(Add::File, _) => Some("@"),
            Row::Add(Add::Command, None) => Some("/"),
            _ => None,
        };
        let key = key.map(|key| h_flex().flex_none().size(theme::KEY).justify_center().rounded(theme::SMALL_RADIUS).bg(theme.list_active).text_size(theme::SMALL).text_color(quiet).child(key));
        let off = row.off();
        menu_row(h_flex())
            .id(("choice", ix))
            .role(Role::ListBoxOption)
            .aria_label(format!("{name} {about}"))
            .aria_selected(ix == self.selected)
            .flex_none()
            .w_full()
            .gap(theme::PALETTE_ICON_GAP)
            .text_size(theme::BODY)
            .when(ix == self.selected && !off, |d| d.bg(theme.list_active))
            .child(icon.with_size(theme::ICON).flex_none().text_color(if off { quiet.opacity(0.5) } else { quiet }))
            .child(match row {
                // A long title must leave room for its project.
                Row::Session(session) => div().min_w_0().max_w(relative(0.7)).truncate().child(secret::line("title", &session.title, cx)),
                _ => div().min_w_0().truncate().when(off, |d| d.text_color(quiet.opacity(0.7))).child(name),
            })
            .child(div().flex_1().min_w_0().truncate().text_size(theme::SMALL).text_color(quiet).child(about))
            .children(key)
            .when(!off, |d| {
                // There is one lit row for the pointer and the arrow keys together.
                d.on_mouse_move(cx.listener(move |this, _, _, cx| {
                    if this.selected != ix {
                        this.selected = ix;
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.selected = ix;
                    this.take(window, cx);
                }))
            })
    }
}

impl Render for Chooser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.shown() {
            return div().into_any_element();
        }
        let theme = cx.theme();
        let menu = self.open == Some(Open::Menu);
        let label = match (&self.open, &self.target) {
            (Some(Open::Menu), _) | (None, _) => "Add to the text".to_string(),
            (Some(Open::Fitting(Asks::Command, _)), _) => "Commands".into(),
            _ => "Files and sessions".into(),
        };
        let (nothing, quiet, danger) = (self.nothing(), theme.muted_foreground, theme::danger(theme));
        // The cursor stays in the text, so the lit row is said here.
        let said = match self.rows.get(self.selected) {
            Some(Row::File(file)) => file.path.clone(),
            Some(Row::Command(command)) => format!("/{}, {}", command.name, command.about),
            Some(Row::Session(session)) => format!("Session {}, {}", session.title, words::project(&session.project)),
            Some(Row::Add(what, _)) => what.name().into(),
            None => nothing.as_ref().map(|(words, _)| words.to_string()).unwrap_or_default(),
        };
        let heading = |name: String| h_flex().flex_none().h(theme::CHOICES_HEADING).px(theme::CLOSE).text_size(theme::SMALL).text_color(quiet).child(div().truncate().child(name));
        let mut lines = Vec::new();
        if let Some((words, error)) = nothing {
            let line = div().flex_none().min_h(theme::NAV_ROW).px(theme::CLOSE).py(theme::ROW_SIDE).text_size(theme::BODY);
            lines.push(line.text_color(if error { danger } else { quiet }).child(words).into_any_element());
        }
        for ix in 0..self.rows.len() {
            lines.extend(self.heading(ix).map(|name| heading(name).into_any_element()));
            lines.push(self.row(ix, cx).into_any_element());
        }
        let list = v_flex()
            .id("choices")
            .role(Role::ListBox)
            .aria_label(label)
            .w_full()
            .p(theme::TIGHT)
            .max_h(theme::CHOICES.min(window.viewport_size().height * theme::CHOICES_SHARE))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(lines);
        let floating = floating(cx)
            .id("chooser")
            .w_full()
            .absolute()
            .left_0()
            .bottom(relative(1.))
            .mb(theme::CLOSE)
            .when(menu, |d| d.max_w(theme::ADD_MENU))
            .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if !this.around.contains(&event.position) {
                    this.close(cx);
                }
            }))
            .child(list)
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
    body.child(field.on_prepaint(move |bounds, _, cx| place.update(cx, |chooser, _| chooser.around = bounds))).child(chooser.clone())
}

/// The button at the start of the line below the text.
pub fn add_button(chooser: &Entity<Chooser>, enabled: bool, cx: &App) -> Button {
    let (open, chooser) = (chooser.read(cx).open == Some(Open::Menu), chooser.clone());
    let quiet = cx.theme().muted_foreground;
    Button::new("add")
        .ghost()
        .size(theme::SEND)
        .p_0()
        .rounded(theme::SEND / 2.)
        .icon(Icon::new(IconName::Plus).with_size(theme::ICON).text_color(if enabled { quiet } else { quiet.opacity(0.4) }))
        .when(open, |b| b.bg(theme::idle(cx.theme())))
        .accessibility_label("Add a file, a session or a command")
        .when(!open, |b| b.tooltip("Add a file, a session or a command"))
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
        })
}

/// Shows the chosen files and sessions as chips in the sentence. For the field they are one letter each, with the words that
/// the agent reads as their text.
pub fn with_chips(text: Textarea, chooser: &Entity<Chooser>) -> Textarea {
    let chooser = chooser.clone();
    text.token(move |token, _, cx| {
        let name = token.token().id().clone();
        // The pointer shows what is sent.
        let shared = &chooser.read(cx).shared;
        let (icon, whole) = match shared.drafts().named.get(name.as_ref()) {
            Some(Named::File(path)) => (icon(path), path.clone().into()),
            Some(Named::Session { id, about }) => {
                let agent = shared.sessions.borrow().iter().find(|session| session.id == *id).and_then(|session| session.agent);
                (icons::agent(agent), about.as_ref().map_or(name.clone(), |about| format!("Your text ends with:\n{about}").into()))
            }
            None => (Icon::new(Lucide::File), name.clone()),
        };
        let chip = InputToken::new(token).icon(icon.text_color(cx.theme().muted_foreground)).h(theme::FILE_CHIP).border_0().rounded(theme::ROW_RADIUS).text_size(theme::BODY);
        let chip = if token.is_selected() { chip } else { chip.bg(theme::idle(cx.theme())) };
        div().id("named").h(token.line_height()).flex().items_center().child(chip).tooltip(hint(whole))
    })
}

/// A chip for these words of the sentence.
fn token(name: &str, what: Option<&Named>) -> InlineToken {
    let label = match what {
        Some(Named::File(path)) => path.trim_end_matches('/').rsplit('/').next().unwrap_or(path),
        _ => name.trim_start_matches('@').trim_matches('"'),
    };
    InlineToken::new(name.to_string(), name.to_string()).with_label(label.to_string())
}

fn icon(path: &str) -> Icon {
    let code = path.rsplit_once('.').is_some_and(|(_, end)| !matches!(end, "md" | "txt" | "pdf" | "csv" | "png" | "jpg" | "svg") && !end.contains('/'));
    Icon::new(if path.ends_with('/') { Lucide::Folder } else if code { Lucide::FileCode } else { Lucide::File })
}
