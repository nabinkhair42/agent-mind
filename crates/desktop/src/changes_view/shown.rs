//! The bar above the changes, the changes, and what stands there when there are none.

use super::drawn::{compares, counts, head, leave_files, loading, note, notice, number};
use super::read::{Of, Shown};
use super::words::Changed;
use super::{Changes, FindFile, FoldAll, ShowCommits, SideBySide, Wrap, words};
use crate::theme;
use crate::ui::popup::{Opens, floating};
use crate::ui::{panel, parts, secret};
use agentmind_desktop::app;
use agentmind_desktop::app::{Compare, shown_path};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffChangeIndicator, DiffFile, DiffGutterMarker, DiffHunkSeparator, DiffLinePosition,
    DiffMode, DiffSide,
};
use gpui_kit::component::list::List;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::rc::Rc;

impl Changes {
    /// Chooses what is compared. It says of each choice what it holds, how much that is, or why it is not possible.
    fn scope(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let now = words::scopes()
            .into_iter()
            .find(|scope| scope.compare == self.compare)
            .map_or("Changes", |scope| scope.title);
        let name = h_flex()
            .gap(px(6.))
            .text_size(theme::BODY)
            .child(now)
            .child(Icon::new(IconName::ChevronDown).with_size(theme::MARK).text_color(cx.theme().muted_foreground));
        // It never reaches past the panel, in which it starts where the button does.
        let most = (self.width - theme::PANEL_SIDE * 2.).max(theme::MENU_LEAST);
        let button = Button::new("compare")
            .h(theme::SEND)
            .px(theme::NEAR)
            .border_0()
            .bg(cx.theme().sidebar_accent)
            .rounded_full()
            .accessibility_label(format!("Compare: {now}"))
            .child(name);
        let this = cx.weak_entity();
        Opens::new("compare", "Compare", &cx.entity(), compares, button)
            .wide(theme::MENU_LEAST.min(most), most)
            .on_open_change(move |open, _, cx| {
                if open {
                    let _ = this.update(cx, |this, cx| this.read_counts(true, cx));
                }
            })
    }

    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let bar =
            h_flex().flex_none().w_full().h(theme::PANEL_HEADER).pl(theme::PANEL_SIDE).pr(theme::NEAR).gap(px(10.));
        let of_commit = matches!(self.compare, Compare::Commit(_));
        // Without git there is nothing to choose. Without a default branch some choices still work.
        let of_folder = matches!(self.of(), Some(Of::Folder(_)));
        let choice = !of_commit && !of_folder && !(0..3).all(|ix| matches!(self.reads(ix), Some(Err(_))));
        let bar = bar.children(choice.then(|| self.scope(cx)));
        let only = of_folder && self.content().is_some();
        let bar = bar.children(only.then(|| div().flex_none().text_size(theme::BODY).child("Uncommitted")));
        let Some(shown) = self.content().filter(|shown| !shown.files.is_empty() && !self.late()) else { return bar };
        let total = if of_commit {
            panel::size(shown.files.len(), shown.added, shown.removed, cx)
                .pl(px(6.))
                .text_size(theme::SMALL)
                .text_color(cx.theme().muted_foreground)
        } else {
            counts(shown.added, shown.removed, cx)
        };
        // What is compared with what, by the names that git has for it.
        let named =
            self.branches.as_ref().filter(|_| self.compare == Compare::Branch && self.width >= theme::WITH_BRANCHES);
        let named = named.map(|(current, base)| {
            let (quiet, label) =
                (cx.theme().muted_foreground, SharedString::from(format!("{current} compared with {base}")));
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
        let (fold, name) = if self.all_closed(cx) {
            (Lucide::UnfoldVertical, "Open all files")
        } else {
            (Lucide::FoldVertical, "Close all files")
        };
        // Where there is room the button shows and hides the list beside the lines, and elsewhere a menu with the same list.
        let wide = self.width >= theme::WITH_FILE_LIST;
        let view = cx.entity();
        let list = self.finder.as_ref().map(|(list, _)| list.clone());
        let finder = Popover::new("find-file")
            .anchor(Anchor::TopRight)
            .offset(theme::TIGHT)
            .appearance(false)
            .open(list.is_some())
            .on_open_change(move |open, window, cx| view.update(cx, |this, cx| this.find(*open, window, cx)))
            // The popover takes the focus when it opens, and it belongs to the field in it.
            .when_some(self.finder.as_ref(), |popover, (list, _)| popover.track_focus(&list.focus_handle(cx)))
            .trigger(parts::untold("files", Lucide::ListTree, "Go to a file"))
            .content(move |_, _, cx| {
                let list = list.as_ref().map(|list| {
                    let fades = parts::fades(list.read(cx).scroll_handle(), cx.theme().popover, theme::SURFACE_RADIUS);
                    let list = List::new(list).max_h(theme::FINDER_HEIGHT).p(theme::TIGHT);
                    div().relative().child(list.search_placeholder("Go to a file")).child(fades)
                });
                floating(div().map(leave_files).children(list), cx).w(theme::MENU_WIDTH)
            });
        let list_button = wide.then(|| {
            let name = if self.file_list { "Hide the list of files" } else { "Show the list of files" };
            let button = parts::icon("file-list", Lucide::ListTree, name);
            button
                .selected(self.file_list)
                .toggled(self.file_list)
                .on_click(cx.listener(|this, _, _, cx| this.arrange(|this| this.file_list ^= true, cx)))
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
                .children((!wide).then(|| parts::keyed(finder, "Go to a file", &FindFile, cx)))
                .when(self.roomy(), |d| {
                    let split = parts::untold("side-by-side", Lucide::Columns2, "Side by side")
                        .selected(self.side_by_side)
                        .toggled(self.side_by_side);
                    let split = split.on_click(cx.listener(move |this, _, window, cx| {
                        this.arrange(|this| this.side_by_side ^= true, cx);
                        back(this, window, cx);
                    }));
                    d.child(parts::keyed(split, "Side by side", &SideBySide, cx))
                })
                .children((self.mode() == DiffMode::Unified).then(|| {
                    let wrap = parts::untold("wrap", Lucide::TextWrap, "Wrap long lines")
                        .selected(self.wrap)
                        .toggled(self.wrap)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.arrange(|this| this.wrap ^= true, cx);
                            back(this, window, cx);
                        }));
                    parts::keyed(wrap, "Wrap long lines", &Wrap, cx)
                }))
                .child({
                    let fold =
                        parts::untold("fold-all", fold, name).on_click(cx.listener(move |this, _, window, cx| {
                            this.fold_all(window, cx);
                            back(this, window, cx);
                        }));
                    parts::keyed(fold, name, &FoldAll, cx)
                })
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
            let (side, number) =
                if line.added { (DiffSide::Modified, line.new) } else { (DiffSide::Original, line.old) };
            DiffLinePosition::new(path.clone(), side, number)
        };
        lines.skip(start).take(LINES).map(at).collect()
    }

    pub(super) fn lines(&self, shown: &Rc<Shown>, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let focused = self.diff.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let ring = cx.theme().ring;
        let canvas = cx.theme().title_bar;
        let line = cx.theme().border;
        let state = self.diff.read(cx);
        let closed: HashSet<SharedString> =
            shown.files.iter().map(|f| f.diff.path()).filter(|path| state.is_file_collapsed(path)).cloned().collect();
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
        let notes = shown
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| (f.about.is_some() || f.cut) && !closed.contains(f.diff.path()));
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
        let for_head = shown.clone();
        let for_note = shown.clone();
        let for_notice = shown.clone();
        let for_marker = shown.clone();
        let retry = cx.entity();
        let width = self.room();
        let reading = self.reading;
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
                let sign = line.map(|_| {
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(color)
                        .child(if added { "+" } else { "−" })
                });
                // As high as the line is with everything that wrapped, at the very edge of the panel.
                let edge = line.map(|(file, line)| {
                    let lines = if wrap { secret::wrapped(file.text(line), size, room, window, cx) } else { 1 };
                    div()
                        .absolute()
                        .top_0()
                        .left(-(beside + rem * 0.5))
                        .w(theme::CHANGED_EDGE)
                        .h(lane * lines as f32)
                        .bg(color)
                });
                // The text starts a little after this lane.
                let bars = div().absolute().top_0().left_full().h_full().ml(rems(0.5)).children(bars);
                div().relative().size_full().children(sign).children(edge).child(bars)
            })
            .annotations(notes)
            .render_annotation(move |note, _, cx| {
                let file = for_note.file(note.path());
                let cut = file
                    .is_some_and(|f| f.cut)
                    .then_some("This file is too large to show completely. The rest is left out.");
                let words = file.and_then(|f| f.about.clone()).into_iter().chain(cut.map(Into::into));
                v_flex()
                    .gap(theme::TIGHT)
                    .text_size(theme::SMALL)
                    .text_color(cx.theme().muted_foreground)
                    .children(words.map(|words| div().whitespace_normal().child(words)))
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
    pub(super) fn instead(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        match &self.shown {
            _ if self.reading && self.late() => Some(loading(cx).into_any_element()),
            None => Some(div().into_any_element()),
            Some(Err(why)) if why.ends_with(app::GONE) => Some(self.gone(cx)),
            Some(Err(why)) => {
                let retry = parts::starts(parts::normal("retry", "Try again"), Lucide::RefreshCw, self.reading)
                    .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)));
                let buttons = h_flex().mt(theme::CLOSE).gap(theme::NEAR).child(retry).children(self.to_commits(cx));
                Some(note(Some("The changes cannot be read"), why.clone(), cx).child(buttons).into_any_element())
            }
            Some(Ok(shown)) if shown.files.is_empty() => {
                let (title, words) = words::no_files(
                    &self.compare,
                    words::Did { edited: !self.edited.is_empty(), committed: self.committed },
                );
                Some(
                    note(Some(title), words, cx)
                        .children(self.to_commits(cx).map(|button| button.mt(theme::CLOSE)))
                        .into_any_element(),
                )
            }
            Some(Ok(_)) => None,
        }
    }

    /// The folder will not come back, so trying again helps nobody. What the graph knows of the session does.
    fn gone(&self, cx: &mut Context<Self>) -> AnyElement {
        let files = if matches!(self.compare, Compare::Commit(_)) { &[][..] } else { &self.edited };
        let text = if files.is_empty() { "" } else { "It edited these files." };
        let list = v_flex()
            .id("edited")
            .flex_shrink(1.)
            .min_h_0()
            .max_w_full()
            .overflow_y_scroll()
            .items_start()
            .my(theme::CLOSE)
            .gap(theme::TIGHT);
        let list = list
            .font_family(cx.theme().mono_font_family.clone())
            .text_size(theme::SMALL)
            .children(files.iter().map(|path| div().flex_none().child(shown_path(path))));
        note(Some("This session's folder is gone"), text, cx)
            .child(list)
            .children(self.to_commits(cx))
            .into_any_element()
    }

    /// Connects to the computer that has the changes again. They follow by themselves.
    pub(super) fn reconnect(&mut self, computer: String, cx: &mut Context<Self>) {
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
        useful.then(|| {
            parts::normal("to-commits", "Show the commits").on_click(cx.listener(|_, _, _, cx| cx.emit(ShowCommits)))
        })
    }
}
