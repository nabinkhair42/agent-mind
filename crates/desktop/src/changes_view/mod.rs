//! The changes of one session, of one commit, or of a folder without a session, in one scroll.

mod drawn;
mod files;
mod load;
mod read;
mod shown;
mod walk;
mod words;

use drawn::counts;
pub use drawn::{folder, leave_files, note, strip};
use files::Files;
pub use read::Of;
use read::{File, Shown};
pub use words::{Line, lines};

use crate::theme;
use crate::ui::parts;
use agentmind_desktop::app::{self, Compare, Size, shown_path};
use agentmind_desktop::layout::Layout;
use gpui_kit::component::diff::{DiffEvent, DiffLinePosition, DiffMode, DiffSide, DiffState};
use gpui_kit::component::list::ListState;
use gpui_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// An agent writes many lines a second, and each look at the changes starts git more than ten times.
const PACE: Duration = Duration::from_secs(2);

actions!(
    changes,
    [PreviousFile, NextFile, PreviousChange, NextChange, FoldFile, FoldAll, FindFile, Wrap, SideBySide, LeaveFiles]
);

pub fn bind_keys(cx: &mut App) {
    // Only on the lines, so that these letters can be typed into the search for a file.
    let lines = Some("ChangedLines");
    cx.bind_keys([
        KeyBinding::new("k", PreviousFile, lines),
        KeyBinding::new("j", NextFile, lines),
        KeyBinding::new("p", PreviousChange, lines),
        KeyBinding::new("n", NextChange, lines),
        KeyBinding::new("x", FoldFile, lines),
        KeyBinding::new("shift-x", FoldAll, lines),
        KeyBinding::new("t", FindFile, lines),
        KeyBinding::new("w", Wrap, lines),
        KeyBinding::new("s", SideBySide, lines),
        KeyBinding::new("escape", LeaveFiles, Some("FileList")),
    ]);
}

#[derive(Clone, PartialEq)]
pub enum Place {
    Here,
    /// On a computer that cannot be asked: why, and its id when connecting to it again helps.
    Elsewhere {
        why: String,
        reconnect: Option<String>,
    },
}

#[derive(Clone, PartialEq)]
pub struct Source {
    pub of: Of,
    pub place: Place,
    pub commit: Option<String>,
}

pub struct Arranged {
    pub side_by_side: bool,
    pub wrap: bool,
    pub file_list: bool,
}

/// A file that was asked for, with its line, has no changes, so it can only be read.
pub struct Unchanged(pub String, pub Option<u32>);

pub struct ShowCommits;

/// Where the last key press went. The next one goes on from there, because near the end the lines cannot scroll.
struct Jump {
    file: SharedString,
    change: Option<usize>,
    /// None until it is drawn.
    seen: Option<Seen>,
}

type Seen = (Option<(Pixels, SharedString)>, Option<DiffLinePosition>);

type Reads = Option<Result<usize, SharedString>>;

pub struct Changes {
    backend: Arc<app::App>,
    source: Option<Source>,
    /// What the session is known to have edited, and whether it committed. Git may still find no changes.
    edited: Vec<String>,
    committed: bool,
    compare: Compare,
    /// Its lines can be seen. Else only its size is read, for the name of its tab and the session panel.
    front: bool,
    size: Option<Size>,
    /// None until the first answer.
    shown: Option<Result<Rc<Shown>, SharedString>>,
    /// What was read before it stays.
    failed: Option<SharedString>,
    wanted: Option<(String, Option<u32>)>,
    diff: Entity<DiffState>,
    /// The next lines get their colors here, out of sight. Then the two change places.
    next_diff: Entity<DiffState>,
    next: Option<Rc<Shown>>,
    colored: Option<Subscription>,
    next_task: Task<()>,
    /// What is on screen is not what was asked for.
    outdated: bool,
    /// It has been outdated for so long that it must go.
    slow: bool,
    /// A refresh was asked for while git was still busy with the one before.
    again: bool,
    reading: bool,
    read_task: Task<()>,
    asked: Option<Instant>,
    later: Task<()>,
    slow_task: Task<()>,
    /// How many files each choice of the menu has, or why it is not possible.
    counts: [Reads; 2],
    /// The branches for "Compare against", or why there is none.
    against: Option<Result<Vec<String>, SharedString>>,
    counts_task: Task<()>,
    /// The session's branch, and the one that "All changes" compares it with.
    branches: Option<(String, String)>,
    jump: Option<Jump>,
    /// Where the headers were drawn. The first one belongs to the file that is read.
    heads: Rc<RefCell<Vec<(Pixels, SharedString)>>>,
    finder: Option<(Entity<ListState<Files>>, Subscription)>,
    list: Option<(Entity<ListState<Files>>, Subscription)>,
    /// The person wants it, where there is room.
    file_list: bool,
    focus: FocusHandle,
    side_by_side: bool,
    wrap: bool,
    width: Pixels,
    /// Connecting again, or why that failed.
    reconnecting: Option<Result<(), SharedString>>,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Arranged> for Changes {}
impl EventEmitter<crate::ui::named::Wants> for Changes {}
impl EventEmitter<ShowCommits> for Changes {}
impl EventEmitter<Unchanged> for Changes {}

impl Focusable for Changes {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.files().is_empty() { self.focus.clone() } else { self.diff.focus_handle(cx) }
    }
}

impl Changes {
    pub fn new(backend: Arc<app::App>, layout: Layout, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let [diff, next_diff] = [(); 2].map(|_| cx.new(|cx| DiffState::new([], cx)));
        let mut watch = Vec::new();
        for diff in [&diff, &next_diff] {
            // It learns its width and its colors only while it is drawn, and then has to be drawn again.
            watch.push(cx.observe(diff, |_, _, cx| cx.notify()));
            watch.push(cx.subscribe_in(diff, window, |this, _, event: &DiffEvent, window, cx| match event {
                DiffEvent::Scrolled => this.jump = None,
                DiffEvent::FileExpanded(path) => this.opened(path, window, cx),
                _ => {}
            }));
        }
        Self {
            backend,
            source: None,
            edited: Vec::new(),
            committed: false,
            compare: Compare::Branch,
            front: true,
            size: None,
            shown: None,
            failed: None,
            wanted: None,
            diff,
            next_diff,
            next: None,
            colored: None,
            next_task: Task::ready(()),
            outdated: false,
            slow: false,
            again: false,
            reading: false,
            read_task: Task::ready(()),
            asked: None,
            later: Task::ready(()),
            slow_task: Task::ready(()),
            counts: [None, None],
            against: None,
            counts_task: Task::ready(()),
            branches: None,
            jump: None,
            heads: Rc::default(),
            finder: None,
            list: None,
            file_list: layout.file_list,
            focus: cx.focus_handle().tab_stop(true),
            side_by_side: layout.side_by_side,
            wrap: layout.wrap,
            width: px(0.),
            reconnecting: None,
            _watch: watch,
        }
    }

    /// What is known of the session, for when git finds nothing. Say it before `show`.
    pub fn remember(&mut self, edited: &[String], committed: bool, cx: &mut Context<Self>) {
        if self.edited != edited || self.committed != committed {
            (self.edited, self.committed) = (edited.to_vec(), committed);
            cx.notify();
        }
    }

    /// Shows a session or a commit. For the one that is already shown, this is a refresh.
    pub fn show(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        if self.source.as_ref() == Some(&source) {
            return self.news(window, cx);
        }
        if self.source.as_ref().is_some_and(|now| now.of == source.of && now.commit == source.commit) {
            return self.moved(source, window, cx);
        }
        self.compare = match (&source.of, &source.commit) {
            (Of::Folder(_), _) => Compare::Uncommitted,
            (_, Some(commit)) => Compare::Commit(commit.clone()),
            _ => Compare::Branch,
        };
        // A file can be asked for before the session was read.
        self.wanted.take_if(|_| self.source.is_some());
        (self.source, self.reconnecting) = (Some(source), None);
        self.shown = None;
        self.size = None;
        self.next = None;
        self.failed = None;
        self.jump = None;
        self.finder = None;
        (self.counts, self.against) = ([None, None], None);
        self.branches = None;
        self.list = None;
        self.outdated = true;
        self.read(window, cx);
    }

    /// The device with the changes went away or came back. What was read before stays.
    fn moved(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        (self.source, self.reconnecting) = (Some(source), None);
        self.outdated |= self.content().is_none();
        (self.read_task, self.later) = (Task::ready(()), Task::ready(()));
        (self.reading, self.again, self.failed) = (false, false, None);
        self.read(window, cx);
    }

    /// Say it before `show`, which then reads at once what was only counted.
    pub fn turn(&mut self, front: bool) {
        if front && !self.front {
            (self.asked, self.reading) = (None, false);
        }
        self.front = front;
    }

    /// Something that was read can be seen.
    pub fn holds(&self) -> bool {
        self.content().is_some() && !self.outdated
    }

    pub fn show_file(&mut self, path: String, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = Some((path, line));
        let counted = !self.front;
        self.turn(true);
        self.choose(Compare::Branch, window, cx);
        self.show_wanted(window, cx);
        if (counted || self.wanted.is_some()) && !self.reading {
            self.read(window, cx);
        }
        cx.notify();
    }

    fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _)) = self.wanted.as_ref().filter(|_| !self.outdated) else { return };
        let found =
            words::row_of(self.files().iter().map(|f| &f.row), path).map(|ix| self.files()[ix].diff.path().clone());
        if let Some(path) = found {
            self.wanted = None;
            self.go_to(&path, window, cx);
        }
    }

    fn choose(&mut self, compare: Compare, window: &mut Window, cx: &mut Context<Self>) {
        // From a device that is away nothing else can be read.
        if self.compare != compare && self.of().is_some() {
            self.compare = compare;
            (self.outdated, self.jump) = (true, None);
            self.read(window, cx);
        }
    }

    pub fn count(&self) -> usize {
        self.size().files
    }

    pub fn size(&self) -> Size {
        let of = |shown: &Rc<Shown>| Size { files: shown.files.len(), added: shown.added, removed: shown.removed };
        self.size.or_else(|| self.content().map(of)).unwrap_or(Size { files: 0, added: 0, removed: 0 })
    }

    /// The one that is checked out, or a commit without one.
    pub fn branch(&self) -> Option<&str> {
        self.branches.as_ref().map(|(current, _)| current.as_str())
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Starting over each time would never finish while an agent writes quickly.
        if self.reading { self.again = true } else { self.read(window, cx) }
    }

    /// The session did something. Nobody waits for this, so git is asked every `PACE` at most, and always after the last one.
    fn news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let since = self.asked.map_or(PACE, |asked| asked.elapsed());
        if !self.reading && since >= PACE {
            return self.read(window, cx);
        }
        let wait = PACE.checked_sub(since).filter(|wait| !wait.is_zero()).unwrap_or(PACE);
        self.later = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update_in(cx, |this, window, cx| this.news(window, cx));
        });
    }

    /// None when the changes cannot be read.
    pub fn of(&self) -> Option<Of> {
        self.source.as_ref().filter(|s| s.place == Place::Here).map(|s| s.of.clone())
    }

    fn content(&self) -> Option<&Rc<Shown>> {
        self.shown.as_ref()?.as_ref().ok()
    }

    fn files(&self) -> &[File] {
        self.content().map_or(&[], |shown| &shown.files)
    }

    /// Why nothing else can be read now.
    fn away(&self) -> Option<SharedString> {
        match &self.source.as_ref()?.place {
            Place::Elsewhere { why, .. } => Some(shown_path(why).into()),
            Place::Here => None,
        }
    }

    fn reads(&self, ix: usize) -> Reads {
        let other = self.compare != words::scopes()[ix].compare;
        if let Some(why) = self.away().filter(|_| other) {
            return Some(Err(why));
        }
        if other || self.outdated {
            return self.counts[ix].clone();
        }
        self.shown.as_ref().map(|shown| shown.as_ref().map(|shown| shown.files.len()).map_err(Clone::clone))
    }

    fn seen(&self, cx: &App) -> Seen {
        let state = self.diff.read(cx);
        let line = [DiffSide::Modified, DiffSide::Original].into_iter().find_map(|s| state.top_visible_line(s));
        let first = self.heads.borrow().iter().min_by(|a, b| f32::from(a.0).total_cmp(&b.0.into())).cloned();
        (first, line)
    }

    /// The last jump, as long as nothing moved since.
    fn jumped(&self, cx: &App) -> Option<&Jump> {
        self.jump.as_ref().filter(|jump| jump.seen.as_ref().is_none_or(|seen| *seen == self.seen(cx)))
    }

    fn current(&self, cx: &App) -> Option<SharedString> {
        self.jumped(cx)
            .map(|jump| jump.file.clone())
            .or_else(|| self.seen(cx).0.map(|(_, path)| path))
            .or_else(|| Some(self.files().first()?.diff.path().clone()))
    }

    fn roomy(&self) -> bool {
        self.room() >= theme::SIDE_BY_SIDE
    }

    fn mode(&self) -> DiffMode {
        if self.side_by_side && self.roomy() { DiffMode::Split } else { DiffMode::Unified }
    }

    pub fn take(&mut self, layout: Layout, cx: &mut Context<Self>) {
        let now = (layout.side_by_side, layout.wrap, layout.file_list);
        if now != (self.side_by_side, self.wrap, self.file_list) {
            self.arrange(|this| (this.side_by_side, this.wrap, this.file_list) = now, cx);
        }
    }

    fn arrange(&mut self, change: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        change(self);
        let mode = self.mode();
        self.diff.update(cx, |diff, cx| diff.set_mode(mode, cx));
        cx.emit(Arranged { side_by_side: self.side_by_side, wrap: self.wrap, file_list: self.file_list });
        cx.notify();
    }

    fn listed(&self) -> bool {
        self.file_list && self.width >= theme::WITH_FILE_LIST
    }

    fn room(&self) -> Pixels {
        if self.listed() { self.width - theme::FILE_LIST } else { self.width }
    }

    fn late(&self) -> bool {
        self.outdated && self.slow
    }
}

impl Render for Changes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let outside = v_flex().size_full().text_color(cx.theme().foreground);
        let outside = parts::measured(outside, self.width, cx, |this, width, cx| {
            this.width = width;
            let mode = this.mode();
            this.diff.update(cx, |diff, cx| diff.set_mode(mode, cx));
        });
        let Some(source) = &self.source else { return outside };
        let focus = self.focus.clone();
        let empty = |instead: AnyElement| div().id("changes").track_focus(&focus).flex_1().min_h_0().child(instead);
        if let Place::Elsewhere { why, reconnect } = &source.place
            && !self.holds()
        {
            let why = match &self.reconnecting {
                Some(Err(failed)) => failed.clone(),
                _ => shown_path(why).into(),
            };
            let button = reconnect.clone().map(|computer| {
                let button = parts::normal("reconnect", "Reconnect").loading(matches!(self.reconnecting, Some(Ok(()))));
                button
                    .mt(theme::CLOSE)
                    .on_click(cx.listener(move |this, _, _, cx| this.reconnect(computer.clone(), cx)))
            });
            return outside.child(empty(note(None, why, cx).children(button).into_any_element()));
        }
        let toolbar = self.toolbar(cx);
        let list = self
            .content()
            .filter(|shown| !shown.files.is_empty())
            .cloned()
            .and_then(|shown| self.file_list(&shown, window, cx));
        if let Some(instead) = self.instead(cx) {
            return outside.child(toolbar).child(empty(instead));
        }
        let Some(shown) = self.content().cloned() else { return outside };
        let failed = self
            .failed
            .clone()
            .map(|why| strip(IconName::TriangleAlert, format!("These changes may be out of date. {why}").into(), cx));
        let body = v_flex()
            .id("changes")
            .flex_1()
            .min_h_0()
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| this.step_file(-1, window, cx)))
            .on_action(cx.listener(|this, _: &NextFile, window, cx| this.step_file(1, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChange, window, cx| this.step_change(false, window, cx)))
            .on_action(cx.listener(|this, _: &NextChange, window, cx| this.step_change(true, window, cx)))
            .on_action(cx.listener(|this, _: &FoldFile, window, cx| {
                if let Some(path) = this.current(cx) {
                    this.fold(&path, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FoldAll, window, cx| this.fold_all(window, cx)))
            .on_action(cx.listener(|this, _: &FindFile, window, cx| this.find(true, window, cx)))
            .on_action(cx.listener(|this, _: &Wrap, _, cx| this.arrange(|this| this.wrap ^= true, cx)))
            .on_action(cx.listener(|this, _: &SideBySide, _, cx| {
                if this.roomy() {
                    this.arrange(|this| this.side_by_side ^= true, cx);
                }
            }))
            .children(failed)
            .children(shown.own.clone().map(|why| strip(IconName::Info, why, cx)))
            .child(
                h_flex()
                    .items_start()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(self.lines(&shown, window, cx)))
                    .children(list),
            );
        outside.child(toolbar).child(body)
    }
}

#[cfg(test)]
mod tests;
