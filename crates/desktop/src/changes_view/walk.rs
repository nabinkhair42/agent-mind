//! Moves between files and changes, and folds them.

use super::drawn::number;
use super::files::Files;
use super::read::{Body, Shown};
use super::words::Group;
use super::{Changes, Jump, leave_files};
use crate::theme;
use crate::ui::parts;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::diff::{DiffLinePosition, DiffSide};
use gpui_kit::component::list::{List, ListEvent, ListState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

impl Changes {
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

    pub(super) fn go_to(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.diff.update(cx, |diff, cx| {
            diff.set_file_collapsed(path, false, cx);
            diff.scroll_to_file(path, cx);
        });
        self.opened(path, window, cx);
        self.jump_to(path.clone(), None, window, cx);
    }

    pub(super) fn step_file(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.current(cx).and_then(|path| self.content()?.places.get(&path).copied());
        let next = now.and_then(|ix| self.files().get(ix.checked_add_signed(step)?)).map(|f| f.diff.path().clone());
        if let Some(path) = next {
            self.diff.update(cx, |diff, cx| diff.scroll_to_file(&path, cx));
            self.jump_to(path, None, window, cx);
        }
    }

    /// Goes to the next change in the files that are open.
    pub(super) fn step_change(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                    (None, Some((file, (old, line)))) => {
                        *ix < file || (*ix == file && if old { group.old <= line } else { group.new <= line })
                    }
                    (None, None) => false,
                });
                if forward { Some(after) } else { after.checked_sub(1) }
            }
        };
        let Some((change, (ix, group))) = target.and_then(|ix| Some((ix, *all.get(ix)?))) else { return };
        let path = self.files()[ix].diff.path().clone();
        let (side, line) =
            if group.removed > 0 { (DiffSide::Original, group.old) } else { (DiffSide::Modified, group.new) };
        self.diff.update(cx, |diff, cx| diff.scroll_to_line(DiffLinePosition::new(path.clone(), side, line), cx));
        self.jump_to(path, Some(change), window, cx);
    }

    /// A file that was closed at first has not been read yet.
    pub(super) fn opened(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.content().and_then(|shown| shown.file(path)).is_some_and(|f| f.body == Body::Waiting) {
            self.refresh(window, cx);
        }
    }

    pub(super) fn fold(&mut self, path: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn all_closed(&self, cx: &App) -> bool {
        let state = self.diff.read(cx);
        self.files().iter().all(|f| state.is_file_collapsed(f.diff.path()))
    }

    /// Closes every file, or opens those that were open at first.
    pub(super) fn fold_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let close = !self.all_closed(cx);
        // When only long and generated files are there, the person wants those.
        let some = self.files().iter().any(|f| f.closed.is_none());
        let paths: Vec<_> = self
            .files()
            .iter()
            .filter(|f| close || !some || f.closed.is_none())
            .map(|f| f.diff.path().clone())
            .collect();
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
    pub(super) fn find(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !open {
            self.finder = None;
            return cx.notify();
        }
        if let Some((list, _)) = self.list.as_ref().filter(|_| self.listed()) {
            return list.update(cx, |list, cx| list.focus(window, cx));
        }
        self.finder = self.new_list(theme::NAV_ROW, window, cx);
        if let Some((list, _)) = &self.finder {
            list.update(cx, |list, cx| list.focus(window, cx));
        }
        cx.notify();
    }

    fn new_list(
        &self,
        row: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(Entity<ListState<Files>>, Subscription)> {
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
    pub(super) fn file_list(&mut self, shown: &Rc<Shown>, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        if !self.listed() {
            return None;
        }
        if self.list.is_none() {
            self.list = self.new_list(theme::FILE_ROW, window, cx);
        }
        let list = self.list.as_ref()?.0.clone();
        list.update(cx, |list, _| list.delegate_mut().show(shown));
        let fades = parts::fades(list.read(cx).scroll_handle(), cx.theme().title_bar, px(0.));
        let list = List::new(&list).p(theme::ROW_SIDE).search_placeholder("Filter files");
        Some(
            div()
                .relative()
                .flex_none()
                .w(theme::FILE_LIST)
                .h_full()
                .map(leave_files)
                .border_l_1()
                .border_t_1()
                .border_color(cx.theme().border)
                .child(list)
                .child(fades),
        )
    }

    /// The file that is read changed: the list shows where it is.
    pub(super) fn mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
}
