//! The changes of one session, or of one commit: every changed file below the other, in one scroll.

mod drawn;
mod files;
mod read;
mod shown;
mod walk;
mod words;

pub use drawn::{folder, leave_files, note, strip};
use drawn::{counts, number};
use files::Files;
use read::{File, Shown};
pub use words::lines;

use crate::theme;
use crate::ui::parts;
use agentmind_desktop::app::{self, Compare, shown_path};
use agentmind_desktop::layout::Layout;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::diff::{
    DiffEvent, DiffLinePosition, DiffMode, DiffSide, DiffState,
};
use gpui_kit::component::list::ListState;
use gpui_kit::component::{ActiveTheme as _, IconName, h_flex, v_flex};
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Old content stays this long while new content is read, so quick answers never flicker.
const PATIENCE: Duration = Duration::from_millis(200);

/// A diff waits this long for its colors, so that a short one does not flash black first.
const COLORING: Duration = Duration::from_millis(80);

/// So many files are shown before the others are read.
const SOON: usize = 20;

actions!(changes, [PreviousFile, NextFile, PreviousChange, NextChange, FoldFile, FoldAll, FindFile, Wrap, SideBySide, LeaveFiles]);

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
    Elsewhere { why: String, reconnect: Option<String> },
}

/// The session whose changes are shown, and one of its commits when only that is.
#[derive(Clone, PartialEq)]
pub struct Source {
    pub session: String,
    pub place: Place,
    pub commit: Option<String>,
}

/// The person changed how lines are drawn. Keep it in the layout.
pub struct Arranged {
    pub side_by_side: bool,
    pub wrap: bool,
    pub file_list: bool,
}

/// A file that was asked for has no changes, so it can only be read. With the line that was named.
pub struct Unchanged(pub String, pub Option<u32>);

/// The person wants the commits of the session instead.
pub struct ShowCommits;

/// Where the last key press went. While nothing else moves the lines, the next one goes on from there: near the end of
/// the list the lines cannot move further, but the files and changes below still have their turn.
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
    /// The files that the session is known to have edited, and whether it committed. Git may still find no changes.
    edited: Vec<String>,
    committed: bool,
    compare: Compare,
    /// None until the first answer.
    shown: Option<Result<Rc<Shown>, SharedString>>,
    /// Why the last refresh did not work. What was read before it stays.
    failed: Option<SharedString>,
    /// A file that was asked for by name and is not in the list, or not yet.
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
    slow_task: Task<()>,
    /// How many files each choice of the menu has, or why it is not possible.
    counts: [Reads; 3],
    counts_task: Task<()>,
    /// The session's branch, and the one that "Whole branch" compares it with.
    branches: Option<(String, String)>,
    jump: Option<Jump>,
    /// Where the headers were drawn. The first one belongs to the file that is read.
    heads: Rc<RefCell<Vec<(Pixels, SharedString)>>>,
    /// The search for a file, while it is open.
    finder: Option<(Entity<ListState<Files>>, Subscription)>,
    /// The list beside the lines.
    list: Option<(Entity<ListState<Files>>, Subscription)>,
    /// The person wants it, where there is room.
    file_list: bool,
    /// Has the focus while there are no lines.
    focus: FocusHandle,
    side_by_side: bool,
    wrap: bool,
    width: Pixels,
    /// Connecting again, or why that failed.
    reconnecting: Option<Result<(), SharedString>>,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Arranged> for Changes {}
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
            compare: Compare::Session,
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
            slow_task: Task::ready(()),
            counts: [None, None, None],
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
            return self.refresh(window, cx);
        }
        self.compare = source.commit.clone().map_or(Compare::Session, Compare::Commit);
        (self.source, self.reconnecting) = (Some(source), None);
        (self.shown, self.next, self.failed, self.wanted, self.jump, self.finder) = (None, None, None, None, None, None);
        (self.counts, self.branches, self.list) = ([None, None, None], None, None);
        self.outdated = true;
        self.read(window, cx);
    }

    /// Shows one file among what the session changed, now or once it has been read.
    pub fn show_file(&mut self, path: String, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = Some((path, line));
        self.choose(Compare::Session, window, cx);
        self.show_wanted(window, cx);
        if self.wanted.is_some() && !self.reading {
            self.read(window, cx);
        }
        cx.notify();
    }

    fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _)) = self.wanted.as_ref().filter(|_| !self.outdated) else { return };
        let found = words::row_of(self.files().iter().map(|f| &f.row), path).map(|ix| self.files()[ix].diff.path().clone());
        if let Some(path) = found {
            self.wanted = None;
            self.go_to(&path, window, cx);
        }
    }

    fn choose(&mut self, compare: Compare, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare != compare {
            self.compare = compare;
            (self.outdated, self.jump) = (true, None);
            self.read(window, cx);
        }
    }

    /// How many files changed.
    pub fn count(&self) -> usize {
        self.files().len()
    }

    /// Reads the changes again. The place and the closed files stay.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Starting over each time would never finish while an agent writes quickly.
        if self.reading { self.again = true } else { self.read(window, cx) }
    }

    /// None when its changes cannot be read.
    fn session(&self) -> Option<String> {
        self.source.as_ref().filter(|s| s.place == Place::Here).map(|s| s.session.clone())
    }

    fn content(&self) -> Option<&Rc<Shown>> {
        self.shown.as_ref()?.as_ref().ok()
    }

    fn files(&self) -> &[File] {
        self.content().map_or(&[], |shown| &shown.files)
    }

    /// A new task replaces the one before, so a late answer to an old question is never shown.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return cx.notify() };
        let (backend, compare, first) = (self.backend.clone(), self.compare.clone(), self.outdated);
        let diff = self.diff.read(cx);
        let open = |f: &&File| !first && f.closed.is_some() && !diff.is_file_collapsed(f.diff.path());
        let open: HashSet<String> = self.files().iter().filter(open).map(|f| f.row.file.path.clone()).collect();
        (self.reading, self.again) = (true, false);
        self.wait(cx);
        self.read_task = cx.spawn_in(window, async move |this, cx| {
            let ask = (backend.clone(), session.clone(), compare.clone());
            let list = cx.background_spawn(async move { read::list(&ask.0, &ask.1, &ask.2, &open) }).await;
            let (mut shown, wanted) = match list {
                Ok(list) => list,
                Err(why) => return drop(this.update_in(cx, |this, window, cx| this.fail(why, window, cx))),
            };
            let soon = if first { wanted.len().min(SOON) } else { wanted.len() };
            for (part, last) in [(wanted[..soon].to_vec(), soon == wanted.len()), (wanted[soon..].to_vec(), true)] {
                let ask = (backend.clone(), session.clone(), compare.clone());
                let filled = cx.background_spawn(async move {
                    read::fill(&mut shown, &part, &ask.0, &ask.1, &ask.2)?;
                    Ok::<_, String>((shown.clone(), shown))
                });
                let ready = match filled.await {
                    Ok((ready, rest)) => {
                        shown = rest;
                        ready
                    }
                    Err(why) => return drop(this.update_in(cx, |this, window, cx| this.fail(why, window, cx))),
                };
                if this.update_in(cx, |this, window, cx| this.prepare(ready, last, window, cx)).is_err() || last {
                    return;
                }
            }
        });
        cx.notify();
    }

    fn wait(&mut self, cx: &mut Context<Self>) {
        self.slow = false;
        self.slow_task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            let _ = this.update(cx, |this, cx| {
                this.slow = true;
                cx.notify();
            });
        });
    }

    fn fail(&mut self, why: String, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = false;
        if !self.outdated && self.content().is_some() {
            self.failed = Some(why.into());
        } else {
            let focused = self.diff.focus_handle(cx).is_focused(window);
            (self.shown, self.next, self.failed, self.outdated) = (Some(Err(why.into())), None, None, false);
            if focused {
                self.focus.focus(window, cx);
            }
        }
        self.read_counts(cx);
        self.unchanged(cx);
        cx.notify();
    }

    fn unchanged(&mut self, cx: &mut Context<Self>) {
        if let Some((path, line)) = self.wanted.take() {
            cx.emit(Unchanged(path, line));
        }
    }

    /// Gives new lines their colors before they are seen.
    fn prepare(&mut self, new: Shown, last: bool, window: &mut Window, cx: &mut Context<Self>) {
        if last {
            self.reading = false;
            self.read_counts(cx);
        }
        let before = self.content().filter(|_| !self.outdated).cloned();
        if self.next.is_none() && before.as_ref().is_some_and(|before| before.same(&new)) {
            self.settle(window, cx);
        } else {
            let old = self.diff.read(cx);
            let is_closed = |f: &&File| match &before {
                Some(before) if before.file(f.diff.path()).is_some() => old.is_file_collapsed(f.diff.path()),
                _ => f.closed.is_some(),
            };
            let (closed, open): (Vec<_>, Vec<_>) = new.files.iter().partition(is_closed);
            let paths = |files: Vec<&File>| files.iter().map(|f| f.diff.path().clone()).collect::<Vec<_>>();
            let (closed, open) = (paths(closed), paths(open));
            let place = before.and_then(|before| self.place(&before, &new, cx));
            // Closing files moves the first header out of sight, so the top has to be asked for too.
            let place = place.or_else(|| Some(Err(new.files.first()?.diff.path().clone())));
            let mode = self.mode();
            self.next_diff.update(cx, |diff, cx| {
                diff.set_files(new.files.iter().map(|f| f.diff.clone()), cx);
                diff.set_files_collapsed(open, false, cx);
                diff.set_files_collapsed(closed, true, cx);
                diff.set_mode(mode, cx);
                match place {
                    Some(Ok(line)) => diff.scroll_to_line(line, cx),
                    Some(Err(file)) => diff.scroll_to_file(&file, cx),
                    None => {}
                }
            });
            self.next = Some(Rc::new(new));
            // The kit says so when the colors are there. Deferred, because it has just said that the files are.
            self.colored = None;
            cx.defer_in(window, |this, window, cx| {
                this.colored = Some(cx.observe_in(&this.next_diff, window, |this, _, window, cx| this.arrive(window, cx)));
            });
            self.next_task = cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(COLORING).await;
                let _ = this.update_in(cx, |this, window, cx| this.arrive(window, cx));
            });
        }
        if last && self.again {
            self.read(window, cx);
        }
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return };
        let focused = self.focus.is_focused(window) || self.diff.focus_handle(cx).is_focused(window);
        std::mem::swap(&mut self.diff, &mut self.next_diff);
        (self.shown, self.jump) = (Some(Ok(next)), None);
        // The old lines would only take memory.
        self.next_diff.update(cx, |diff, cx| diff.set_files([], cx));
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        self.settle(window, cx);
    }

    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.colored, self.next_task) = (None, Task::ready(()));
        (self.failed, self.outdated, self.slow, self.slow_task) = (None, false, false, Task::ready(()));
        self.show_wanted(window, cx);
        if !self.reading {
            self.unchanged(cx);
        }
        cx.notify();
    }

    /// Where the new lines have to be so that nothing moves: a line, or the header of a file.
    fn place(&self, old: &Shown, new: &Shown, cx: &App) -> Option<Result<DiffLinePosition, SharedString>> {
        let state = self.diff.read(cx);
        // A deleted file has no new lines, so follow its old ones.
        let top = [DiffSide::Modified, DiffSide::Original].into_iter().find_map(|s| state.top_visible_line(s))?;
        let lines = |file: &File| file.diff.source_lines().map(|(at, text)| (at, text.clone())).collect::<Vec<_>>();
        let before = lines(old.file(top.path())?);
        let ix = before.iter().position(|(at, _)| at.side() == top.side() && at.line() == top.line())?;
        let shown = |(at, _): &&(DiffLinePosition, SharedString)| old.file(top.path()).is_some_and(|f| f.groups.iter().any(|g| words::near(g, number(at))));
        // Nothing of this file is above the first line, so its header is what has to stay.
        if !before[..ix].iter().any(|line| shown(&line)) {
            return Some(Err(top.path().clone()));
        }
        // The kit puts a line below the header that stays at the top. The one below it now is about two lines further.
        let file = new.file(top.path())?;
        let (at, text) = before[ix..].iter().take(3).rfind(shown).unwrap_or(&before[ix]);
        let after = lines(file);
        let numbered = after.iter().filter(|(other, _)| other.side() == at.side()).map(|(other, text)| (other.line(), text.as_ref()));
        let line = words::same_line(at.line(), text, numbered)?;
        Some(Ok(DiffLinePosition::new(top.path().clone(), at.side(), line)))
    }

    /// Asks for the numbers in the menu, so that they are there before it opens.
    fn read_counts(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session().filter(|_| !matches!(self.compare, Compare::Commit(_))) else { return };
        let (backend, now) = (self.backend.clone(), self.compare.clone());
        self.counts_task = cx.spawn(async move |this, cx| {
            let ask = (backend.clone(), session.clone());
            let branches = cx.background_spawn(async move { ask.0.branches(&ask.1) }).await;
            let _ = this.update(cx, |this, cx| {
                this.branches = branches.ok().flatten();
                cx.notify();
            });
            for (ix, (compare, ..)) in words::scopes().into_iter().enumerate().filter(|(_, (compare, ..))| *compare != now) {
                let (backend, session) = (backend.clone(), session.clone());
                let read = cx.background_spawn(async move { backend.changed_files(&session, &compare).map(|files| files.len()) }).await;
                let _ = this.update(cx, |this, cx| {
                    this.counts[ix] = Some(read.map_err(Into::into));
                    cx.notify();
                });
            }
        });
    }

    fn reads(&self, ix: usize) -> Reads {
        if self.compare != words::scopes()[ix].0 || self.outdated {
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

    /// The file that is read now.
    fn current(&self, cx: &App) -> Option<SharedString> {
        self.jumped(cx).map(|jump| jump.file.clone()).or_else(|| self.seen(cx).0.map(|(_, path)| path)).or_else(|| Some(self.files().first()?.diff.path().clone()))
    }

    /// Wide enough for a diff side by side.
    fn roomy(&self) -> bool {
        self.room() >= theme::SIDE_BY_SIDE
    }

    fn mode(&self) -> DiffMode {
        if self.side_by_side && self.roomy() { DiffMode::Split } else { DiffMode::Unified }
    }

    fn arrange(&mut self, change: impl FnOnce(&mut Self), cx: &mut Context<Self>) {
        change(self);
        let mode = self.mode();
        self.diff.update(cx, |diff, cx| diff.set_mode(mode, cx));
        cx.emit(Arranged { side_by_side: self.side_by_side, wrap: self.wrap, file_list: self.file_list });
        cx.notify();
    }

    /// The list of files stands beside the lines.
    fn listed(&self) -> bool {
        self.file_list && self.width >= theme::WITH_FILE_LIST
    }

    /// What is left for the lines.
    fn room(&self) -> Pixels {
        if self.listed() { self.width - theme::FILE_LIST } else { self.width }
    }

    /// The old content has been wrong for too long to stay.
    fn late(&self) -> bool {
        self.outdated && self.slow
    }

}

impl Render for Changes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, width) = (cx.entity(), self.width);
        let outside = v_flex().size_full().text_color(cx.theme().foreground).on_prepaint(move |bounds, window, _| {
            if bounds.size.width != width {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.width = bounds.size.width;
                        let mode = this.mode();
                        this.diff.update(cx, |diff, cx| diff.set_mode(mode, cx));
                        cx.notify();
                    })
                });
            }
        });
        let Some(source) = &self.source else { return outside };
        let focus = self.focus.clone();
        let empty = |instead: AnyElement| div().id("changes").track_focus(&focus).flex_1().min_h_0().child(instead);
        if let Place::Elsewhere { why, reconnect } = &source.place {
            let why = match &self.reconnecting {
                Some(Err(failed)) => failed.clone(),
                _ => shown_path(why).into(),
            };
            let button = reconnect.clone().map(|computer| {
                let button = parts::normal("reconnect", "Reconnect").loading(matches!(self.reconnecting, Some(Ok(()))));
                button.mt(theme::CLOSE).on_click(cx.listener(move |this, _, _, cx| this.reconnect(computer.clone(), cx)))
            });
            return outside.child(empty(note(None, why, cx).children(button).into_any_element()));
        }
        let toolbar = self.toolbar(cx);
        let list = self.content().filter(|shown| !shown.files.is_empty()).cloned().and_then(|shown| self.file_list(&shown, window, cx));
        if let Some(instead) = self.instead(cx) {
            return outside.child(toolbar).child(empty(instead));
        }
        let Some(shown) = self.content().cloned() else { return outside };
        let failed = self.failed.clone().map(|why| strip(IconName::TriangleAlert, format!("These changes may be out of date. {why}").into(), cx));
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
            .child(h_flex().items_start().flex_1().min_h_0().child(div().flex_1().min_w_0().h_full().child(self.lines(&shown, window, cx))).children(list));
        outside.child(toolbar).child(body)
    }
}
