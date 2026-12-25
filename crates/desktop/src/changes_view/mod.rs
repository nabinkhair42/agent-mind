//! The changes of one session, or of one commit: every changed file below the other, in one scroll.

mod files;
mod read;
mod words;

use crate::theme;
use crate::ui::{panel, parts, secret};
use agentmind_desktop::app::{self, Compare, Kind, shown_path};
use agentmind_desktop::layout::Layout;
use files::Files;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffChangeIndicator, DiffEvent, DiffFile, DiffGutterMarker, DiffHunkSeparator, DiffLinePosition, DiffMode, DiffSide, DiffState,
};
use gpui_kit::component::list::{List, ListEvent, ListState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use read::{Body, File, Shown};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
pub use words::lines;
use words::{Changed, Group, Row};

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
    wanted: Option<String>,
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

impl Focusable for Changes {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.files().is_empty() { self.focus.clone() } else { self.diff.focus_handle(cx) }
    }
}

impl Changes {
    pub fn new(backend: Arc<app::App>, layout: Layout, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let [diff, next_diff] = [(); 2].map(|_| cx.new(|cx| DiffState::new([], cx)));
        let mut watch = vec![
            // Files can change without the session saying so, for example in the person's editor. A commit cannot.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && !matches!(this.compare, Compare::Commit(_)) {
                    this.refresh(window, cx);
                }
            }),
        ];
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
    pub fn show_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = Some(path);
        self.choose(Compare::Session, window, cx);
        self.show_wanted(window, cx);
        cx.notify();
    }

    fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.wanted.as_ref().filter(|_| !self.outdated) else { return };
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
        cx.notify();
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

    fn jump_to(&mut self, file: SharedString, change: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.jump = Some(Jump { file, change, seen: None });
        // The next frame draws it, so the one after knows where it is.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |this, _, cx| {
                let seen = this.seen(cx);
                if let Some(jump) = &mut this.jump {
                    jump.seen = Some(seen);
                }
                // The edges and signs of the lines are made for the place where it was before.
                cx.notify();
            })
        });
        cx.notify();
    }

    fn go_to(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.diff.update(cx, |diff, cx| {
            diff.set_file_collapsed(path, false, cx);
            diff.scroll_to_file(path, cx);
        });
        self.opened(path, window, cx);
        self.jump_to(path.clone(), None, window, cx);
    }

    fn step_file(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.current(cx).and_then(|path| self.content()?.places.get(&path).copied());
        let next = now.and_then(|ix| self.files().get(ix.checked_add_signed(step)?)).map(|f| f.diff.path().clone());
        if let Some(path) = next {
            self.diff.update(cx, |diff, cx| diff.scroll_to_file(&path, cx));
            self.jump_to(path, None, window, cx);
        }
    }

    /// Goes to the next change in the files that are open.
    fn step_change(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.diff.read(cx);
        let open = self.files().iter().enumerate().filter(|(_, f)| !state.is_file_collapsed(f.diff.path()));
        let all: Vec<(usize, Group)> = open.flat_map(|(ix, f)| f.groups.iter().map(move |g| (ix, *g))).collect();
        let jumped = self.jumped(cx);
        let target = match jumped.and_then(|jump| jump.change) {
            Some(ix) if forward => Some(ix + 1),
            Some(ix) => ix.checked_sub(1),
            None => {
                let top = jumped.map_or_else(|| self.seen(cx).1, |_| None);
                let at = top.as_ref().and_then(|top| Some((*self.content()?.places.get(top.path())?, number(top))));
                // After a jump to a file, its first change is the next one.
                let file = jumped.and_then(|jump| self.content()?.places.get(&jump.file).copied());
                let after = all.partition_point(|(ix, group)| match (file, at) {
                    (Some(file), _) => *ix < file,
                    (None, Some((file, (old, line)))) => *ix < file || (*ix == file && if old { group.old <= line } else { group.new <= line }),
                    (None, None) => false,
                });
                if forward { Some(after) } else { after.checked_sub(1) }
            }
        };
        let Some((change, (ix, group))) = target.and_then(|ix| Some((ix, *all.get(ix)?))) else { return };
        let path = self.files()[ix].diff.path().clone();
        let (side, line) = if group.removed > 0 { (DiffSide::Original, group.old) } else { (DiffSide::Modified, group.new) };
        self.diff.update(cx, |diff, cx| diff.scroll_to_line(DiffLinePosition::new(path.clone(), side, line), cx));
        self.jump_to(path, Some(change), window, cx);
    }

    /// A file that was closed at first has not been read yet.
    fn opened(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.content().and_then(|shown| shown.file(path)).is_some_and(|f| f.body == Body::Waiting) {
            self.refresh(window, cx);
        }
    }

    fn fold(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let close = !self.diff.read(cx).is_file_collapsed(path);
        // The header at the top is a copy, which goes when the lines below it go.
        let top = self.seen(cx).0.is_some_and(|(_, first)| first == *path);
        self.diff.update(cx, |diff, cx| {
            diff.set_file_collapsed(path, close, cx);
            if close && top {
                diff.scroll_to_file(path, cx);
            }
        });
        if !close {
            self.opened(path, window, cx);
        }
        self.jump_to(path.clone(), None, window, cx);
    }

    fn all_closed(&self, cx: &App) -> bool {
        let state = self.diff.read(cx);
        self.files().iter().all(|f| state.is_file_collapsed(f.diff.path()))
    }

    /// Closes every file, or opens those that were open at first.
    fn fold_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let close = !self.all_closed(cx);
        // When only long and generated files are there, the person wants those.
        let some = self.files().iter().any(|f| f.closed.is_none());
        let paths: Vec<_> = self.files().iter().filter(|f| close || !some || f.closed.is_none()).map(|f| f.diff.path().clone()).collect();
        let current = self.current(cx);
        self.diff.update(cx, |diff, cx| {
            diff.set_files_collapsed(paths, close, cx);
            if let Some(path) = &current {
                diff.scroll_to_file(path, cx);
            }
        });
        if !close && !some {
            self.refresh(window, cx);
        }
        self.jump = None;
        cx.notify();
    }

    /// Opens or closes the search for a file.
    fn find(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            self.finder = None;
            return cx.notify();
        }
        if let Some((list, _)) = self.list.as_ref().filter(|_| self.listed()) {
            return list.update(cx, |list, cx| list.focus(window, cx));
        }
        self.finder = self.new_list(theme::PALETTE_ROW, window, cx);
        if let Some((list, _)) = &self.finder {
            list.update(cx, |list, cx| list.focus(window, cx));
        }
        cx.notify();
    }

    fn new_list(&self, row: Pixels, window: &mut Window, cx: &mut Context<Self>) -> Option<(Entity<ListState<Files>>, Subscription)> {
        let shown = self.content().filter(|shown| !shown.files.is_empty())?.clone();
        let list = cx.new(|cx| ListState::new(Files::new(shown, row), window, cx).searchable(true));
        let chosen = cx.subscribe_in(&list, window, |this, list, event: &ListEvent, window, cx| match event {
            ListEvent::Confirm(at) => {
                let path = list.read(cx).delegate().path(*at);
                this.finder = None;
                this.diff.focus_handle(cx).focus(window, cx);
                if let Some(path) = path {
                    this.go_to(&path, window, cx);
                }
                cx.notify();
            }
            ListEvent::Cancel => {
                this.finder = None;
                // A list that stays shows all files again, so that the marked one is among them.
                list.update(cx, |list, cx| list.set_query("", window, cx));
                this.diff.focus_handle(cx).focus(window, cx);
                cx.notify();
            }
            ListEvent::Select(_) => {}
        });
        Some((list, chosen))
    }

    /// The list beside the lines, with what was read last.
    fn file_list(&mut self, shown: &Rc<Shown>, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.listed() {
            return None;
        }
        if self.list.is_none() {
            self.list = self.new_list(theme::FILE_ROW, window, cx);
        }
        let list = self.list.as_ref()?.0.clone();
        list.update(cx, |list, _| list.delegate_mut().show(shown));
        let list = List::new(&list).p(theme::ROW_SIDE).search_placeholder("Filter files");
        Some(div().flex_none().w(theme::FILE_LIST).h_full().map(leave_files).border_l_1().border_t_1().border_color(cx.theme().border).child(list))
    }

    /// The file that is read changed: the list shows where it is.
    fn mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some((list, _)), current) = (&self.list, self.current(cx)) else { return };
        let in_use = list.focus_handle(cx).contains_focused(window, cx);
        list.update(cx, |list, cx| {
            // What the keys chose means nothing once they are elsewhere, and would look like a second marked file.
            if !in_use && list.selected_index().is_some() {
                list.set_selected_index(None, window, cx);
            }
            if let Some(at) = list.delegate_mut().mark(current) {
                list.scroll_to_item(at, ScrollStrategy::Nearest, window, cx);
                cx.notify();
            }
        });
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

    /// Chooses what is compared. It says of each choice what it holds, how much that is, or why it is not possible.
    fn scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = words::scopes().into_iter().find(|(compare, ..)| *compare == self.compare).map_or("Changes", |(_, title, _)| title);
        let name = h_flex().gap(px(6.)).text_size(theme::BODY).child(now).child(Icon::new(IconName::ChevronDown).with_size(theme::MARK).text_color(cx.theme().muted_foreground));
        let view = cx.entity();
        // It never reaches past the panel, in which it starts where the button does.
        let most = (self.width - theme::PANEL_SIDE * 2.).max(theme::MENU_LEAST);
        Button::new("compare")
            .h(theme::SEND)
            .px(theme::NEAR)
            .border_0()
            .bg(cx.theme().sidebar_accent)
            .rounded_full()
            .accessibility_label(format!("Compare: {now}"))
            .child(name)
            .dropdown_menu(move |menu, _, cx| {
                let this = view.read(cx);
                let mut menu = menu.accessibility_label("Compare").min_w(px(0.)).max_w(most);
                for (ix, (compare, title, meaning)) in words::scopes().into_iter().enumerate() {
                    let (line, choose, reads) = (view.clone(), view.clone(), this.reads(ix));
                    let meaning = match &this.branches {
                        Some((_, base)) if compare == Compare::Branch => format!("since {base}").into(),
                        _ => SharedString::from(meaning),
                    };
                    let said = meaning.clone();
                    let label = match &reads {
                        Some(Ok(count)) => format!("{title}, {meaning}, {}", agentmind_desktop::words::count(*count, "file")),
                        Some(Err(why)) => format!("{title}, not possible: {why}"),
                        None => format!("{title}, {meaning}"),
                    };
                    let item = PopupMenuItem::element(move |_, cx| scope_line(title, said.clone(), line.read(cx).reads(ix), cx).max_w(most - theme::MENU_AROUND));
                    let item = item.accessibility_label(label).checked(this.compare == compare).disabled(matches!(reads, Some(Err(_))));
                    menu = menu.item(item.on_click(move |_, window, cx| choose.update(cx, |this, cx| this.choose(compare.clone(), window, cx))));
                }
                menu
            })
            .on_open_change(cx.listener(|this, open: &bool, _, cx| {
                if *open {
                    this.read_counts(cx);
                }
            }))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let bar = h_flex().flex_none().w_full().h(theme::PANEL_HEADER).pl(theme::PANEL_SIDE).pr(theme::NEAR).gap(px(10.));
        let of_commit = matches!(self.compare, Compare::Commit(_));
        // Without git there is nothing to choose. Without a default branch some choices still work.
        let choice = !of_commit && !(0..3).all(|ix| matches!(self.reads(ix), Some(Err(_))));
        let bar = bar.children(choice.then(|| self.scope(cx)));
        let Some(shown) = self.content().filter(|shown| !shown.files.is_empty() && !self.late()) else { return bar };
        let total = if of_commit {
            panel::size(shown.files.len(), shown.added, shown.removed, cx).pl(px(6.)).text_size(theme::SMALL).text_color(cx.theme().muted_foreground)
        } else {
            counts(shown.added, shown.removed, cx)
        };
        // What is compared with what, by the names that git has for it.
        let named = self.branches.as_ref().filter(|_| self.compare == Compare::Branch && self.width >= theme::WITH_BRANCHES);
        let named = named.map(|(current, base)| {
            let (quiet, label) = (cx.theme().muted_foreground, SharedString::from(format!("{current} compared with {base}")));
            let name = |name: &str| div().min_w_0().truncate().child(name.to_string());
            h_flex()
                .id("branches")
                .role(Role::Label)
                .aria_label(label.clone())
                .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
                .h(theme::SEND)
                .max_w(theme::BRANCHES)
                .min_w_0()
                .px(theme::NEAR)
                .gap(theme::CLOSE)
                .rounded_full()
                .border_1()
                .border_color(cx.theme().border)
                .text_size(theme::BODY)
                .child(name(current))
                .child(Icon::new(IconName::ArrowRight).with_size(theme::MARK).text_color(quiet))
                .child(name(base))
        });
        let button = |id: &'static str, icon: Lucide, name: &'static str, action: &dyn Action| {
            parts::icon(id, icon, name).tooltip_with_action(name, action, Some("ChangedLines"))
        };
        let (fold, name) = if self.all_closed(cx) { (Lucide::UnfoldVertical, "Open all files") } else { (Lucide::FoldVertical, "Close all files") };
        // Where there is room the button shows and hides the list beside the lines, and elsewhere a menu with the same list.
        let wide = self.width >= theme::WITH_FILE_LIST;
        let view = cx.entity();
        let list = self.finder.as_ref().map(|(list, _)| list.clone());
        let finder = Popover::new("find-file")
            .anchor(Anchor::TopRight)
            // As the search over all sessions looks.
            .p(theme::TIGHT)
            .rounded(theme::SURFACE_RADIUS)
            .border_color(cx.theme().sidebar_accent)
            .open(list.is_some())
            .on_open_change(move |open, window, cx| view.update(cx, |this, cx| this.find(*open, window, cx)))
            // The popover takes the focus when it opens, and it belongs to the field in it.
            .when_some(self.finder.as_ref(), |popover, (list, _)| popover.track_focus(&list.focus_handle(cx)))
            .trigger(button("files", Lucide::ListTree, "Go to a file", &FindFile))
            .content(move |_, _, _| {
                div().w(theme::MENU_WIDTH).map(leave_files).children(list.as_ref().map(|list| List::new(list).max_h(theme::FINDER_HEIGHT).search_placeholder("Go to a file")))
            });
        let list_button = wide.then(|| {
            let name = if self.file_list { "Hide the list of files" } else { "Show the list of files" };
            let button = parts::icon("file-list", Lucide::ListTree, name);
            button.selected(self.file_list).toggled(self.file_list).on_click(cx.listener(|this, _, _, cx| this.arrange(|this| this.file_list ^= true, cx)))
        });
        // The pointer leaves the keys with the lines.
        let back = |this: &Self, window: &mut Window, cx: &mut Context<Self>| {
            if !window.last_input_was_keyboard() {
                this.diff.focus_handle(cx).focus(window, cx);
            }
        };
        bar.child(total.flex_none()).children(named).child(div().flex_1()).child(
            h_flex()
                .flex_none()
                .gap(px(2.))
                .children((!wide).then_some(finder))
                .when(self.roomy(), |d| {
                    let split = button("side-by-side", Lucide::Columns2, "Side by side", &SideBySide).selected(self.side_by_side).toggled(self.side_by_side);
                    d.child(split.on_click(cx.listener(move |this, _, window, cx| {
                        this.arrange(|this| this.side_by_side ^= true, cx);
                        back(this, window, cx);
                    })))
                })
                .children((self.mode() == DiffMode::Unified).then(|| button("wrap", Lucide::TextWrap, "Wrap long lines", &Wrap).selected(self.wrap).toggled(self.wrap).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.arrange(|this| this.wrap ^= true, cx);
                        back(this, window, cx);
                    },
                ))))
                .child(button("fold-all", fold, name, &FoldAll).on_click(cx.listener(move |this, _, window, cx| {
                    this.fold_all(window, cx);
                    back(this, window, cx);
                })))
                .children(list_button),
        )
    }

    /// The changed lines around the place that is read. Nothing else can be on the screen, and there can be very many.
    fn changed_lines(&self, shown: &Shown, closed: &HashSet<SharedString>, cx: &App) -> Vec<DiffLinePosition> {
        const BEFORE: usize = 60;
        const LINES: usize = 500;
        let top = self.seen(cx).1;
        let first = top.as_ref().and_then(|top| shown.places.get(top.path()).copied()).unwrap_or(0);
        let start = top.zip(shown.files.get(first)).map_or(0, |(top, file)| {
            let (old, line) = number(&top);
            file.changed.partition_point(|c| if old { c.old < line } else { c.new < line }).saturating_sub(BEFORE)
        });
        let files = shown.files[first.min(shown.files.len())..].iter().filter(|f| !closed.contains(f.diff.path()));
        let lines = files.flat_map(|f| f.changed.iter().map(move |c| (f.diff.path(), c)));
        let at = |(path, line): (&SharedString, &Changed)| {
            let (side, number) = if line.added { (DiffSide::Modified, line.new) } else { (DiffSide::Original, line.old) };
            DiffLinePosition::new(path.clone(), side, number)
        };
        lines.skip(start).take(LINES).map(at).collect()
    }

    fn lines(&self, shown: &Rc<Shown>, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let focused = self.diff.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let (ring, canvas, line) = (cx.theme().ring, cx.theme().title_bar, cx.theme().border);
        let state = self.diff.read(cx);
        let closed: HashSet<SharedString> = shown.files.iter().map(|f| f.diff.path()).filter(|path| state.is_file_collapsed(path)).cloned().collect();
        // Side by side there is too little room for long lines, so they always wrap there.
        let split = self.mode() == DiffMode::Split;
        let wrap = self.wrap || split;
        let covers = shown.files.iter().flat_map(|f| &f.covers);
        let spans: Vec<_> = covers.clone().flat_map(|cover| cover.spans(cx)).collect();
        let changed = self.changed_lines(shown, &closed, cx);
        self.heads.borrow_mut().clear();
        // The kit has room for these only while there is one, so one always stands at a line that no file has.
        let always = shown.files.first().map(|f| DiffLinePosition::new(f.diff.path().clone(), DiffSide::Modified, 0));
        let markers = always.into_iter().chain(changed).chain(covers.map(|cover| cover.at.clone()));
        let markers = markers.enumerate().map(|(ix, at)| DiffGutterMarker::new(("line", ix), at));
        let notes = shown.files.iter().enumerate().filter(|(_, f)| (f.about.is_some() || f.cut) && !closed.contains(f.diff.path()));
        let notes = notes.map(|(ix, f)| DiffAnnotation::file(("note", ix), f.diff.path().clone()));
        let (size, rem) = (cx.theme().mono_font_size, window.rem_size());
        // What the kit leaves for the text beside the numbers, the lane for the bars, the sign and the edges.
        let (numbers, lane) = (size * 0.7 * shown.digits as f32 + rem, size * 1.6);
        let beside = if split { numbers } else { numbers * 2. };
        let room = if split { self.room() / 2. } else { self.room() } - beside - lane - rem * 1.5;
        let (heads, view) = (self.heads.clone(), cx.entity());
        let marks = cx.entity();
        let seen = |view: &Entity<Self>, window: &mut Window, cx: &App| {
            if view.read(cx).listed() {
                let view = view.clone();
                window.on_next_frame(move |window, cx| view.update(cx, |this, cx| this.mark(window, cx)));
            }
        };
        let (for_head, for_note, for_notice, for_marker) = (shown.clone(), shown.clone(), shown.clone(), shown.clone());
        let (retry, width, reading) = (cx.entity(), self.room(), self.reading);
        let diff = Diff::new(&self.diff)
            .hunk_separator(DiffHunkSeparator::Simple)
            // The signs stand in the lane, together with the colored edge.
            .change_indicator(DiffChangeIndicator::None)
            .soft_wrap(wrap)
            .border_0()
            .bg(canvas)
            .text_size(size)
            .span_highlights(spans)
            .gutter_markers(markers)
            .render_gutter_marker(move |marker, window, cx| {
                let at = marker.position();
                let file = for_marker.file(at.path());
                let cover = file.and_then(|f| f.covers.iter().find(|cover| cover.at == *at));
                // The old side has a line at its end.
                let room = if split && at.side() == DiffSide::Original { room - px(1.) } else { room };
                let bars = cover.map(|cover| cover.bars(size, wrap.then_some(room), window, cx)).unwrap_or_default();
                let added = at.side() == DiffSide::Modified;
                let line = file.and_then(|f| Some((f, f.changed(added, at.line())?)));
                let color = if added { theme::added(cx.theme()) } else { theme::danger(cx.theme()) };
                let sign = line.map(|_| div().absolute().inset_0().flex().items_center().justify_center().text_color(color).child(if added { "+" } else { "−" }));
                // As high as the line is with everything that wrapped, at the very edge of the panel.
                let edge = line.map(|(file, line)| {
                    let lines = if wrap { secret::wrapped(file.text(line), size, room, window, cx) } else { 1 };
                    div().absolute().top_0().left(-(beside + rem * 0.5)).w(theme::CHANGED_EDGE).h(lane * lines as f32).bg(color)
                });
                // The text starts a little after this lane.
                let bars = div().absolute().top_0().left_full().h_full().ml(rems(0.5)).children(bars);
                div().relative().size_full().children(sign).children(edge).child(bars)
            })
            .annotations(notes)
            .render_annotation(move |note, _, cx| {
                let file = for_note.file(note.path());
                let cut = file.is_some_and(|f| f.cut).then_some("This file is too large to show completely. The rest is left out.");
                let words = file.and_then(|f| f.about.clone()).into_iter().chain(cut.map(Into::into));
                v_flex().gap(theme::TIGHT).text_size(theme::SMALL).text_color(cx.theme().muted_foreground).children(words.map(|words| div().whitespace_normal().child(words)))
            })
            .render_header(move |file: &DiffFile, _, cx| {
                let Some(ix) = for_head.places.get(file.path()) else { return div() };
                let above = ix.checked_sub(1).is_some_and(|above| closed.contains(for_head.files[above].diff.path()));
                head(&for_head.files[*ix], above, &heads, &view, cx)
            })
            .notice(move |file, _, cx| Some(notice(for_notice.file(file.path())?, width, reading, &retry, cx)));
        div()
            .relative()
            .size_full()
            .key_context("ChangedLines")
            .child(diff)
            .child(div().absolute().top_0().left_0().w_full().h(px(1.)).bg(line))
            // Drawn last, so it knows which headers were.
            .child(gpui_kit::canvas(move |_, window, cx| seen(&marks, window, cx), |_, _, _, _| {}).absolute().size_0())
            .when(focused, |d| d.child(div().absolute().inset_0().border_1().border_color(ring)))
    }

    /// What to show when there are no lines.
    fn instead(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.shown {
            _ if self.reading && self.late() => Some(loading(cx).into_any_element()),
            None => Some(div().into_any_element()),
            Some(Err(why)) if why.ends_with(app::GONE) => Some(self.gone(cx)),
            Some(Err(why)) => {
                let retry = parts::starts(parts::normal("retry", "Try again"), Lucide::RefreshCw, self.reading).on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)));
                let buttons = h_flex().mt(theme::CLOSE).gap(theme::NEAR).child(retry).children(self.to_commits(cx));
                Some(note(Some("The changes cannot be read"), why.clone(), cx).child(buttons).into_any_element())
            }
            Some(Ok(shown)) if shown.files.is_empty() => {
                let (title, words) = words::no_files(&self.compare, !self.edited.is_empty(), self.committed);
                Some(note(Some(title), words, cx).children(self.to_commits(cx).map(|button| button.mt(theme::CLOSE))).into_any_element())
            }
            Some(Ok(_)) => None,
        }
    }

    /// The folder will not come back, so trying again helps nobody. What the graph knows of the session does.
    fn gone(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = if matches!(self.compare, Compare::Commit(_)) { &[][..] } else { &self.edited };
        let text = if files.is_empty() { "" } else { "It edited these files." };
        let list = v_flex().id("edited").flex_shrink(1.).min_h_0().max_w_full().overflow_y_scroll().my(theme::CLOSE).gap(theme::TIGHT);
        let list = list.font_family(cx.theme().mono_font_family.clone()).text_size(theme::SMALL).children(files.iter().map(|path| div().flex_none().child(shown_path(path))));
        note(Some("This session's folder is gone"), text, cx).child(list).children(self.to_commits(cx)).into_any_element()
    }

    /// Connects to the computer that has the changes again. They follow by themselves.
    fn reconnect(&mut self, computer: String, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.reconnecting = Some(Ok(()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = cx.background_spawn(async move { backend.reconnect(&computer) }).await;
            let _ = this.update(cx, |this, cx| {
                this.reconnecting = done.err().map(|why| Err(why.into()));
                cx.notify();
            });
        })
        .detach();
    }

    /// The way to the commits, when they can say what git cannot find.
    fn to_commits(&self, cx: &mut Context<Self>) -> Option<Button> {
        let useful = self.compare == Compare::Session && self.committed;
        useful.then(|| parts::normal("to-commits", "Show the commits").on_click(cx.listener(|_, _, _, cx| cx.emit(ShowCommits))))
    }
}

/// The kit's list tells us about Escape and passes it on. Without this it would also leave the session.
fn leave_files(list: Div) -> Div {
    list.key_context("FileList").on_action(|_: &LeaveFiles, _, _| {})
}

/// Whether a line belongs to the old file, and its number.
fn number(at: &DiffLinePosition) -> (bool, usize) {
    (at.side() == DiffSide::Original, at.line())
}

fn scope_line(title: &'static str, meaning: SharedString, reads: Reads, cx: &App) -> Div {
    let quiet = cx.theme().muted_foreground;
    let name = div().flex_none().child(title);
    let line = |words: SharedString| div().min_w_0().text_size(theme::SMALL).text_color(quiet).child(words);
    let row = v_flex().flex_1().min_w_0().py(px(5.)).pr(theme::TIGHT).text_size(theme::BODY);
    match reads {
        Some(Err(why)) => row.child(name).child(line(why).whitespace_normal()),
        reads => {
            let count = reads.and_then(Result::ok);
            let count = div().flex_none().pl(theme::NEAR).text_size(theme::SMALL).text_color(quiet).font_features(theme::numbers()).children(count.map(agentmind_desktop::words::number));
            row.child(h_flex().w_full().gap(theme::CLOSE).child(name).child(line(meaning).flex_1().truncate()).child(count))
        }
    }
}

/// The header of a file. The kit draws the arrow before it and the lines around it.
fn head(file: &File, below_closed: bool, heads: &Rc<RefCell<Vec<(Pixels, SharedString)>>>, view: &Entity<Changes>, cx: &App) -> Div {
    let theme = cx.theme();
    let (path, heads, view) = (file.diff.path().clone(), heads.clone(), view.clone());
    let (label, place) = (SharedString::from(file.row.label()), path.clone());
    // What the kit leaves free around this content, so that the grey under the pointer fills the whole header.
    let (around, side) = (rems(-0.25), px(-60.));
    let fill = div().absolute().top(around).bottom(around).left(side).right(rems(-0.75)).group_hover("head", |d| d.bg(theme.list_hover));
    // The line below a closed file and the one above this would lie next to each other. This header is drawn later, so it can hide the first.
    let cover = below_closed.then(|| div().absolute().top(rems(-0.25)).mt(px(-2.)).left(side).right(rems(-0.75)).h(px(1.)).bg(theme.title_bar));
    let why = file.closed.filter(|why| !why.is_empty());
    let why = why.map(|why| div().flex_none().text_size(theme::SMALL).text_color(theme.muted_foreground).child(why));
    let content = h_flex()
        .id("head")
        .group("head")
        .relative()
        .w_full()
        .min_w_0()
        .h(theme::FILE_HEADER)
        .gap(theme::NEAR)
        .text_size(theme::BODY)
        .role(Role::Heading)
        .aria_label(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
        .children(cover)
        .child(fill)
        .child(about(&file.row, cx).child(folder(file.row.from.as_ref().map_or(file.row.folder.clone(), |from| format!("renamed from {from}")), cx)))
        .children(why)
        .child(counts(file.row.file.added as usize, file.row.file.removed as usize, cx))
        .on_prepaint(move |bounds, _, _| heads.borrow_mut().push((bounds.top(), place.clone())))
        .on_click(move |_, window, cx| view.update(cx, |this, cx| this.fold(&path, window, cx)));
    div().w_full().min_w_0().child(content)
}

/// Below the header of a file that has no lines. The row is as wide as the longest line, so the text gets a width of its own.
fn notice(file: &File, width: Pixels, reading: bool, view: &Entity<Changes>, cx: &App) -> AnyElement {
    let quiet = h_flex().w(width).gap(theme::NEAR).px(theme::NEAR).py(px(10.)).text_size(theme::BODY).text_color(cx.theme().muted_foreground);
    match &file.body {
        Body::Waiting => quiet.child("Reading the lines").into_any_element(),
        Body::Nothing(why) => quiet.child(div().min_w_0().child(why.clone())).into_any_element(),
        Body::Failed(why) => {
            let (id, view) = (SharedString::from(format!("retry {}", file.diff.path())), view.clone());
            let retry = parts::starts(parts::small(parts::normal(id, "Try again")), Lucide::RefreshCw, reading);
            let retry = retry.on_click(move |_, window, cx| view.update(cx, |this, cx| this.refresh(window, cx)));
            quiet.child(div().min_w_0().child(format!("This file cannot be read. {why}"))).child(retry).into_any_element()
        }
        Body::Lines => div().into_any_element(),
    }
}

pub fn note(title: Option<&'static str>, text: impl Into<SharedString>, cx: &App) -> Div {
    let text = div().id("note").role(Role::Status).text_color(cx.theme().muted_foreground).child(text.into());
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(theme::TIGHT)
        .p(theme::WIDE)
        .text_size(theme::BODY)
        .text_center()
        .children(title.map(|title| div().font_weight(FontWeight::MEDIUM).child(title)))
        .child(text.max_w(theme::MENU_WIDTH))
}

/// One quiet line above the content it is about.
fn strip(icon: IconName, text: SharedString, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .id("strip")
        .role(Role::Status)
        .flex_none()
        .items_start()
        .gap(theme::CLOSE)
        .px(theme::NEAR)
        .pb(px(10.))
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small().mt(theme::MARKER))
        .child(div().flex_1().min_w_0().child(text))
}

/// Grey bars where the files and their lines are going to be.
fn loading(cx: &App) -> impl IntoElement + use<> {
    let bar = |width: f32| parts::bar(relative(width), cx);
    let file = |head: f32, lines: &[f32]| {
        let head = h_flex().h(theme::PANEL_HEADER).px(theme::NEAR).border_y_1().border_color(cx.theme().border).child(bar(head));
        v_flex().child(head).child(v_flex().px(theme::NEAR).py(theme::TIGHT).children(lines.iter().map(|width| h_flex().h(theme::CODE_LINE).child(bar(*width)))))
    };
    v_flex()
        .id("loading")
        .role(Role::Status)
        .aria_label("Reading the changes")
        .size_full()
        .overflow_hidden()
        .child(file(0.4, &[0.5, 0.35, 0.6, 0.7, 0.3]))
        .child(file(0.3, &[0.55, 0.45, 0.65, 0.4]))
}

/// The state and the name of a file. A name that is too long loses its middle.
fn about(row: &Row, cx: &App) -> Div {
    let theme = cx.theme();
    let (icon, color) = match row.file.kind {
        Kind::Added => (Lucide::SquarePlus, theme::added(theme)),
        Kind::Deleted => (Lucide::SquareMinus, theme::danger(theme)),
        Kind::Modified => (Lucide::SquareDot, theme.muted_foreground),
        Kind::Renamed => (Lucide::SquareArrowRight, theme.muted_foreground),
    };
    let (start, ending) = row.name.split_at(row.ending());
    h_flex()
        .flex_1()
        .min_w_0()
        .gap(theme::CLOSE)
        .child(Icon::new(icon).with_size(theme::SMALL_ICON).text_color(color))
        .child(h_flex().min_w_0().child(div().min_w_0().child(secret::line("name", start, cx))).child(div().flex_none().child(ending.to_string())))
}

/// Cut at its start, because the nearest folder says the most.
fn folder(path: String, cx: &App) -> Div {
    let quiet = div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis_start().text_size(theme::SMALL);
    quiet.text_color(cx.theme().muted_foreground).child(path)
}

fn counts(added: usize, removed: usize, cx: &App) -> Div {
    let theme = cx.theme();
    let count = |sign: &str, n: usize, color| (n > 0).then(|| div().text_color(color).child(format!("{sign}{}", agentmind_desktop::words::number(n))));
    h_flex()
        .flex_none()
        .gap(theme::TIGHT)
        .text_size(theme::SMALL)
        .font_features(theme::numbers())
        .children(count("+", added, theme::added(theme)))
        .children(count("−", removed, theme::danger(theme)))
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
        let gone = self.wanted.as_ref().filter(|_| !self.outdated && !self.reading);
        let gone = gone.map(|path| strip(IconName::Info, format!("{} has no changes to show.", shown_path(path)).into(), cx));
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
            .children(gone)
            .child(h_flex().items_start().flex_1().min_h_0().child(div().flex_1().min_w_0().h_full().child(self.lines(&shown, window, cx))).children(list));
        outside.child(toolbar).child(body)
    }
}
