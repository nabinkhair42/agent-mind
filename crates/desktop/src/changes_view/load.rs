//! Asks for the changes in the background, and puts them on screen once their colors are ready.

use super::drawn::number;
use super::read::{File, Of, Shown};
use super::{Changes, Unchanged, read, words};
use agentmind_desktop::app::Compare;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::*;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Old content stays this long while new content is read, so quick answers never flicker.
const PATIENCE: Duration = Duration::from_millis(200);

/// A diff waits this long for its colors, so that a short one does not flash black first.
const COLORING: Duration = Duration::from_millis(80);

/// So many files are shown before the others are read.
const SOON: usize = 20;

impl Changes {
    /// A new task replaces the one before, so a late answer to an old question is never shown.
    pub(super) fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(of) = self.of() else { return cx.notify() };
        if !self.front {
            return self.read_size(of, window, cx);
        }
        let backend = self.backend.clone();
        let compare = self.compare.clone();
        let first = self.outdated;
        let diff = self.diff.read(cx);
        let open = |f: &&File| !first && f.closed.is_some() && !diff.is_file_collapsed(f.diff.path());
        let open: HashSet<String> = self.files().iter().filter(open).map(|f| f.row.file.path.clone()).collect();
        (self.reading, self.again) = (true, false);
        (self.asked, self.later) = (Some(Instant::now()), Task::ready(()));
        self.wait(cx);
        self.read_task = cx.spawn_in(window, async move |this, cx| {
            let ask = (backend.clone(), of.clone(), compare.clone());
            let list = cx.background_spawn(async move { read::list(&ask.0, &ask.1, &ask.2, &open) }).await;
            let (mut shown, wanted) = match list {
                Ok(list) => list,
                Err(why) => return drop(this.update_in(cx, |this, window, cx| this.fail(why, window, cx))),
            };
            let soon = if first { wanted.len().min(SOON) } else { wanted.len() };
            for (part, last) in [(wanted[..soon].to_vec(), soon == wanted.len()), (wanted[soon..].to_vec(), true)] {
                let ask = (backend.clone(), of.clone(), compare.clone());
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

    fn read_size(&mut self, of: Of, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, compare) = (self.backend.clone(), self.compare.clone());
        (self.reading, self.again) = (true, false);
        (self.asked, self.later) = (Some(Instant::now()), Task::ready(()));
        self.read_task = cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move {
                let branches = match &of {
                    Of::Session(session) => backend.branches(session).ok().flatten(),
                    Of::Folder(_) => None,
                };
                (read::changed(&backend, &of, &compare), branches)
            });
            let (found, branches) = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading = false;
                this.branches = branches;
                this.size = found.ok().map(|(files, _)| read::size(&files)).or(this.size);
                if this.again {
                    this.read(window, cx);
                }
                cx.notify();
            });
        });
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
            self.shown = Some(Err(why.into()));
            self.next = None;
            self.failed = None;
            self.outdated = false;
            if focused {
                self.focus.focus(window, cx);
            }
        }
        self.read_counts(true, cx);
        self.unchanged(cx);
        cx.notify();
    }

    fn unchanged(&mut self, cx: &mut Context<Self>) {
        if let Some((path, line)) = self.wanted.take() {
            cx.emit(Unchanged(path, line));
        }
    }

    fn prepare(&mut self, new: Shown, last: bool, window: &mut Window, cx: &mut Context<Self>) {
        if last {
            self.reading = false;
            // Each count asks git as much as the changes do, so after the first time only the open menu asks for them.
            let known = |(ix, scope): (usize, words::Scope)| scope.compare == self.compare || self.counts[ix].is_some();
            let all = !words::scopes().into_iter().enumerate().all(known);
            if all || self.compare == Compare::Branch {
                self.read_counts(all, cx);
            }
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
                this.colored =
                    Some(cx.observe_in(&this.next_diff, window, |this, _, window, cx| this.arrive(window, cx)));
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
        self.failed = None;
        self.size = None;
        self.outdated = false;
        self.slow = false;
        self.slow_task = Task::ready(());
        self.show_wanted(window, cx);
        if !self.reading {
            self.unchanged(cx);
        }
        cx.notify();
    }

    /// Where the new lines have to be so that nothing moves: a line, or the header of a file.
    pub(super) fn place(&self, old: &Shown, new: &Shown, cx: &App) -> Option<Result<DiffLinePosition, SharedString>> {
        let state = self.diff.read(cx);
        // A deleted file has no new lines, so follow its old ones.
        let top = [DiffSide::Modified, DiffSide::Original].into_iter().find_map(|s| state.top_visible_line(s))?;
        let lines = |file: &File| file.diff.source_lines().map(|(at, text)| (at, text.clone())).collect::<Vec<_>>();
        let before = lines(old.file(top.path())?);
        let ix = before.iter().position(|(at, _)| at.side() == top.side() && at.line() == top.line())?;
        let shown = |(at, _): &&(DiffLinePosition, SharedString)| {
            old.file(top.path()).is_some_and(|f| f.groups.iter().any(|g| words::near(g, number(at))))
        };
        // Nothing of this file is above the first line, so its header is what has to stay.
        if !before[..ix].iter().any(|line| shown(&line)) {
            return Some(Err(top.path().clone()));
        }
        // The kit puts a line below the header that stays at the top. The one below it now is about two lines further.
        let file = new.file(top.path())?;
        let (at, text) = before[ix..].iter().take(3).rfind(shown).unwrap_or(&before[ix]);
        let after = lines(file);
        let numbered = after
            .iter()
            .filter(|(other, _)| other.side() == at.side())
            .map(|(other, text)| (other.line(), text.as_ref()));
        let line = words::same_line(at.line(), text, numbered)?;
        Some(Ok(DiffLinePosition::new(top.path().clone(), at.side(), line)))
    }

    /// The names of the branches and, with `all`, what else the menu has.
    pub(super) fn read_counts(&mut self, all: bool, cx: &mut Context<Self>) {
        let Some(Of::Session(session)) = self.of().filter(|_| !matches!(self.compare, Compare::Commit(_))) else {
            return;
        };
        let (backend, now) = (self.backend.clone(), self.compare.clone());
        self.counts_task = cx.spawn(async move |this, cx| {
            let ask = (backend.clone(), session.clone());
            let branches = cx.background_spawn(async move { ask.0.branches(&ask.1) }).await;
            let _ = this.update(cx, |this, cx| {
                this.branches = branches.ok().flatten();
                cx.notify();
            });
            if all {
                let ask = (backend.clone(), session.clone());
                let around = cx.background_spawn(async move { ask.0.around(&ask.1)?.branches }).await;
                let _ = this.update(cx, |this, cx| {
                    this.against = Some(around.map_err(Into::into));
                    cx.notify();
                });
            }
            for (ix, words::Scope { compare, .. }) in
                words::scopes().into_iter().enumerate().filter(|(_, scope)| all && scope.compare != now)
            {
                let (backend, of) = (backend.clone(), Of::Session(session.clone()));
                let read = cx.background_spawn(async move { read::changed(&backend, &of, &compare) }).await;
                let read = read.map(|(files, _)| files.len());
                let _ = this.update(cx, |this, cx| {
                    this.counts[ix] = Some(read.map_err(Into::into));
                    cx.notify();
                });
            }
        });
    }
}
