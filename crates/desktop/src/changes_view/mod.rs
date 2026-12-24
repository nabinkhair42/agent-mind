//! The changes of one session: its changed files, and the diff of the selected one.

mod words;

use crate::theme;
use crate::ui::{panel, secret};
use agentmind_desktop::app::{self, Compare, Kind, shown_path};
use agentmind_desktop::graph::Commit;
use agentmind_desktop::layout::Layout;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{DiffFile, DiffHunkSeparator, DiffLinePosition, DiffMode, DiffParseOptions, DiffSide, DiffSpanHighlight, DiffState};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectGroup, SelectItem, SelectState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, IndexPath, Selectable as _, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use words::Row;

/// Old content stays this long while new content is read, so quick answers never flicker.
const PATIENCE: Duration = Duration::from_millis(200);

/// A diff waits this long for its colors, so that a short one does not flash black first.
const COLORING: Duration = Duration::from_millis(80);

actions!(changes, [PreviousFile, NextFile, FirstFile, LastFile, ToDiff, ToFiles, PreviousChange, NextChange]);

pub fn bind_keys(cx: &mut App) {
    let (files, diff, both) = (Some("ChangedFiles"), Some("ChangedLines"), Some("Changes"));
    cx.bind_keys([
        KeyBinding::new("up", PreviousFile, files),
        KeyBinding::new("down", NextFile, files),
        KeyBinding::new("home", FirstFile, files),
        KeyBinding::new("end", LastFile, files),
        KeyBinding::new("enter", ToDiff, files),
        KeyBinding::new("right", ToDiff, files),
        KeyBinding::new("escape", ToFiles, diff),
        KeyBinding::new("k", PreviousFile, both),
        KeyBinding::new("j", NextFile, both),
        KeyBinding::new("p", PreviousChange, both),
        KeyBinding::new("n", NextChange, both),
    ]);
}

#[derive(Clone, PartialEq)]
pub enum Place {
    Here,
    /// The name of the computer that has the project.
    Elsewhere(String),
}

/// The session whose changes are shown.
#[derive(Clone, PartialEq)]
pub struct Source {
    pub session: String,
    pub place: Place,
    pub commits: Vec<Commit>,
}

/// The person changed the panel's own sizes. Keep them in the layout.
pub struct Arranged {
    pub files_height: f32,
    pub side_by_side: bool,
}

#[derive(Clone)]
struct Choice {
    compare: Compare,
    title: SharedString,
}

impl SelectItem for Choice {
    type Value = Compare;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        secret::line("commit", &self.title, cx)
    }

    fn value(&self) -> &Compare {
        &self.compare
    }
}

type Choices = SearchableVec<SelectGroup<Choice>>;

fn choices(commits: &[Commit]) -> Choices {
    let choice = |compare, title: &str| Choice { compare, title: title.to_string().into() };
    let ranges = SelectGroup::new("Changes").items([
        choice(Compare::Session, "This session"),
        choice(Compare::Uncommitted, "Everything uncommitted"),
        choice(Compare::Branch, "The whole branch"),
    ]);
    let commit = |c: &Commit| choice(Compare::Commit(c.hash.clone()), &shown_path(c.message.lines().next().unwrap_or(&c.hash)));
    let commits = SelectGroup::new("Commits").items(commits.iter().map(commit));
    SearchableVec::new(vec![ranges, commits])
}

/// What is below the list.
struct Shown {
    row: Row,
    compare: Compare,
    lines: Result<Lines, Missing>,
}

/// Why a file has no lines on the screen.
enum Missing {
    /// It has none.
    Nothing(SharedString),
    Failed(SharedString),
}

struct Lines {
    text: String,
    file: DiffFile,
    /// What git says about the file itself, such as a new mode.
    about: Option<SharedString>,
    cut: bool,
    /// The secrets in it, covered with this color.
    covers: (Hsla, Vec<DiffSpanHighlight>),
}

pub struct Changes {
    backend: Arc<app::App>,
    source: Option<Source>,
    compare: Compare,
    choice: Entity<SelectState<Choices>>,
    /// None until the first answer.
    files: Option<Result<Rc<Vec<Row>>, SharedString>>,
    /// Why the last refresh did not work. What was read before it stays.
    failed: Option<SharedString>,
    selected: usize,
    /// A file that was asked for by name and is not in the list, or not yet.
    wanted: Option<String>,
    shown: Option<Shown>,
    diff: Entity<DiffState>,
    /// The next diff gets its colors here, out of sight. Then the two change places.
    next_diff: Entity<DiffState>,
    next: Option<Shown>,
    colored: Option<Subscription>,
    next_task: Task<()>,
    /// The list or the diff on screen is not the one that was asked for.
    outdated: bool,
    /// It has been outdated for so long that it must go.
    slow: bool,
    /// A refresh was asked for while git was still busy with the one before.
    again: bool,
    reading: bool,
    list_task: Task<()>,
    diff_task: Task<()>,
    slow_task: Task<()>,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
    files_height: Pixels,
    side_by_side: bool,
    /// Wide enough for a diff side by side.
    roomy: bool,
    _watch: Vec<Subscription>,
}

impl EventEmitter<Arranged> for Changes {}

impl Focusable for Changes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// The divider between the list and the diff, while it is dragged.
struct Divider;

impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Changes {
    pub fn new(backend: Arc<app::App>, layout: Layout, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let choice = cx.new(|cx| SelectState::new(choices(&[]), Some(IndexPath::new(0)), window, cx));
        let watch = vec![
            cx.subscribe_in(&choice, window, |this, _, event: &SelectEvent<Choices>, window, cx| {
                let SelectEvent::Confirm(Some(compare)) = event else { return };
                this.choose(compare.clone(), window, cx);
            }),
            // Files can change without the session saying so, for example in the person's editor.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.refresh(window, cx);
                }
            }),
        ];
        Self {
            backend,
            source: None,
            compare: Compare::Session,
            choice,
            files: None,
            failed: None,
            selected: 0,
            wanted: None,
            shown: None,
            diff: cx.new(|cx| DiffState::new([], cx)),
            next_diff: cx.new(|cx| DiffState::new([], cx)),
            next: None,
            colored: None,
            next_task: Task::ready(()),
            outdated: false,
            slow: false,
            again: false,
            reading: false,
            list_task: Task::ready(()),
            diff_task: Task::ready(()),
            slow_task: Task::ready(()),
            focus: cx.focus_handle().tab_stop(true),
            scroll: UniformListScrollHandle::new(),
            files_height: px(layout.files_height),
            side_by_side: layout.side_by_side,
            roomy: false,
            _watch: watch,
        }
    }

    /// Shows a session. For the session that is already shown, this is a refresh.
    pub fn show(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.source.replace(source.clone());
        let same = before.as_ref().is_some_and(|b| b.session == source.session && b.place == source.place);
        if !same {
            self.compare = Compare::Session;
            (self.files, self.failed, self.shown, self.selected, self.wanted) = (None, None, None, 0, None);
            self.scroll = UniformListScrollHandle::new();
            self.outdated = true;
        }
        if !same || before.is_some_and(|b| b.commits != source.commits) {
            let compare = self.compare.clone();
            self.choice.update(cx, |choice, cx| {
                choice.set_items(choices(&source.commits), window, cx);
                choice.set_selected_value(&compare, window, cx);
            });
        }
        if same { self.refresh(window, cx) } else { self.read(window, cx) }
    }

    /// Shows what one commit changed.
    pub fn show_commit(&mut self, hash: &str, window: &mut Window, cx: &mut Context<Self>) {
        let compare = Compare::Commit(hash.into());
        self.choice.update(cx, |choice, cx| choice.set_selected_value(&compare, window, cx));
        self.choose(compare, window, cx);
    }

    /// Shows one file among what the session changed, now or once the list is there.
    pub fn show_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = Some(path);
        self.choice.update(cx, |choice, cx| choice.set_selected_value(&Compare::Session, window, cx));
        self.choose(Compare::Session, window, cx);
        if !self.outdated {
            self.show_wanted(window, cx);
        }
        cx.notify();
    }

    fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = &self.wanted else { return };
        if let Some(ix) = words::row_of(self.rows(), path) {
            self.wanted = None;
            self.select(ix, window, cx);
        }
    }

    fn choose(&mut self, compare: Compare, window: &mut Window, cx: &mut Context<Self>) {
        if self.compare != compare {
            self.compare = compare;
            self.outdated = true;
            self.read(window, cx);
        }
    }

    /// How many files are in the list.
    pub fn count(&self) -> usize {
        self.rows().len()
    }

    /// Reads the changes again. The scroll position and the selected file stay.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Starting over each time would never finish while an agent writes quickly.
        if self.reading { self.again = true } else { self.read(window, cx) }
    }

    /// None when its changes cannot be read.
    fn session(&self) -> Option<String> {
        self.source.as_ref().filter(|s| s.place == Place::Here).map(|s| s.session.clone())
    }

    /// A new task replaces the one before, so a late answer to an old question is never shown.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else { return cx.notify() };
        let (backend, compare) = (self.backend.clone(), self.compare.clone());
        (self.reading, self.again) = (true, false);
        self.wait(cx);
        self.list_task = cx.spawn_in(window, async move |this, cx| {
            let read = move || Ok(backend.changed_files(&session, &compare)?.into_iter().map(Row::new).collect());
            let files: Result<Vec<Row>, String> = cx.background_spawn(async move { read() }).await;
            let _ = this.update_in(cx, |this, window, cx| this.list(files, window, cx));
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

    fn list(&mut self, files: Result<Vec<Row>, String>, window: &mut Window, cx: &mut Context<Self>) {
        self.reading = false;
        let path = self.row().map(|r| r.file.path.clone());
        if let (Err(why), false, Some(Ok(_))) = (&files, self.outdated, &self.files) {
            self.failed = Some(why.clone().into());
            return cx.notify();
        }
        if let Ok(files) = &files {
            // A file that is gone leaves its place to the next one.
            let kept = files.iter().position(|r| Some(&r.file.path) == path.as_ref());
            self.selected = kept.unwrap_or(self.selected.min(files.len().saturating_sub(1)));
        }
        self.files = Some(files.map(Rc::new).map_err(Into::into));
        self.read_diff(window, cx);
        self.show_wanted(window, cx);
        if self.again {
            self.read(window, cx);
        }
    }

    fn rows(&self) -> &[Row] {
        self.files.as_ref().and_then(|f| f.as_ref().ok()).map_or(&[], |f| f)
    }

    fn row(&self) -> Option<&Row> {
        self.rows().get(self.selected)
    }

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.wanted = None;
        if ix < self.rows().len() && ix != self.selected {
            self.selected = ix;
            self.outdated = true;
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            self.wait(cx);
            self.read_diff(window, cx);
        }
    }

    fn read_diff(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(row), Some(session)) = (self.row().cloned(), self.session()) else {
            (self.shown, self.next, self.failed, self.outdated, self.diff_task) = (None, None, None, false, Task::ready(()));
            return cx.notify();
        };
        if let Some(why) = row.no_lines() {
            self.diff_task = Task::ready(());
            return self.show_lines(row, self.compare.clone(), Err(Missing::Nothing(why.into())), window, cx);
        }
        // It may belong to a file that is no longer the selected one.
        self.next = None;
        let (backend, compare) = (self.backend.clone(), self.compare.clone());
        self.diff_task = cx.spawn_in(window, async move |this, cx| {
            let (row, compare, lines) = cx
                .background_spawn(async move {
                    let lines = lines(&backend, &session, &compare, &row);
                    (row, compare, lines)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| this.show_lines(row, compare, lines, window, cx));
        });
        cx.notify();
    }

    fn show_lines(&mut self, row: Row, compare: Compare, lines: Result<Lines, Missing>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.shown.as_ref().filter(|s| s.row.file.path == row.file.path && s.compare == compare);
        let before = before.and_then(|s| s.lines.as_ref().ok());
        if let (Err(Missing::Failed(why)), Some(_)) = (&lines, before) {
            (self.failed, self.outdated) = (Some(why.clone()), false);
            return cx.notify();
        }
        let new = lines.as_ref().ok().filter(|new| before.is_none_or(|b| b.text != new.text));
        let new = new.map(|new| (new.file.clone(), before.and_then(|b| self.place(&b.file, &new.file, cx))));
        if lines.is_err() && self.diff.focus_handle(cx).is_focused(window) {
            self.focus.focus(window, cx);
        }
        let mode = self.mode(&row);
        self.next = Some(Shown { row, compare, lines });
        let Some((file, place)) = new else { return self.arrive(false, window, cx) };
        self.next_diff.update(cx, |diff, cx| {
            diff.set_files([file], cx);
            diff.set_mode(mode, cx);
            if let Some(place) = place {
                diff.scroll_to_line(place, cx);
            }
        });
        // The kit says so when the colors are there. Deferred, because it has just said that the file is.
        self.colored = None;
        cx.defer_in(window, |this, window, cx| {
            this.colored = Some(cx.observe_in(&this.next_diff, window, |this, _, window, cx| this.arrive(true, window, cx)));
        });
        self.next_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(COLORING).await;
            let _ = this.update_in(cx, |this, window, cx| this.arrive(true, window, cx));
        });
    }

    fn arrive(&mut self, swap: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return };
        if swap {
            let focused = self.diff.focus_handle(cx).is_focused(window);
            std::mem::swap(&mut self.diff, &mut self.next_diff);
            if focused {
                self.diff.focus_handle(cx).focus(window, cx);
            }
        }
        (self.shown, self.failed, self.outdated, self.slow) = (Some(next), None, false, false);
        (self.colored, self.slow_task, self.next_task) = (None, Task::ready(()), Task::ready(()));
        self.set_mode(cx);
        cx.notify();
    }

    /// Where the diff has to be so that the line at its top stays there. None at the start, which needs nothing.
    fn place(&self, old: &DiffFile, new: &DiffFile, cx: &App) -> Option<DiffLinePosition> {
        fn side(file: &DiffFile, side: DiffSide) -> impl Iterator<Item = (usize, &str)> {
            file.source_lines().filter(move |(at, _)| at.side() == side).map(|(at, text)| (at.line(), text.as_str()))
        }
        let state = self.diff.read(cx);
        // A deleted file has no new lines, so follow its old ones.
        let at = [DiffSide::Modified, DiffSide::Original].into_iter().find_map(|s| state.top_visible_line(s))?;
        if side(old, at.side()).next()?.0 == at.line() {
            return None;
        }
        let text = side(old, at.side()).find(|(n, _)| *n == at.line())?.1;
        let line = words::same_line(at.line(), text, side(new, at.side()))?;
        Some(DiffLinePosition::new(new.path().clone(), at.side(), line))
    }

    /// A new or deleted file has only one side.
    fn mode(&self, row: &Row) -> DiffMode {
        let two_sides = matches!(row.file.kind, Kind::Modified | Kind::Renamed);
        if self.side_by_side && self.roomy && two_sides { DiffMode::Split } else { DiffMode::Unified }
    }

    fn set_mode(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.shown.as_ref().map(|s| self.mode(&s.row)) else { return };
        self.diff.update(cx, |diff, cx| diff.set_mode(mode, cx));
    }

    fn arranged(&mut self, cx: &mut Context<Self>) {
        cx.emit(Arranged { files_height: self.files_height.into(), side_by_side: self.side_by_side });
        cx.notify();
    }

    /// The old content has been wrong for too long to stay.
    fn late(&self) -> bool {
        self.outdated && self.slow
    }

    fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sum = |count: fn(&Row) -> u32| self.rows().iter().map(count).fold(0, u32::saturating_add);
        let (added, removed) = (sum(|r| r.file.added), sum(|r| r.file.removed));
        let focused = self.choice.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let choice = match self.source.as_ref().map(|s| &s.place) {
            Some(Place::Elsewhere(_)) => div().px(theme::CLOSE).text_size(theme::BODY).child("Changes"),
            // Without its box the menu does not show by itself that it has the focus.
            _ => div().min_w_0().rounded(theme::ROW_RADIUS).border_1().border_color(if focused { cx.theme().ring } else { transparent_black() }).child(
                Select::new(&self.choice).small().appearance(false).accessibility_label("Compare").menu_width(theme::SEARCH_WIDTH),
            ),
        };
        // The text of the menu starts above the names of the files.
        h_flex().flex_none().w_full().h(theme::PANEL_HEADER).pl(theme::ROW_SIDE).pr(theme::APART).gap(theme::CLOSE).child(choice).child(div().flex_1()).when(
            !self.rows().is_empty() && !(self.reading && self.late()),
            |d| {
                let size = panel::size(self.rows().len(), added as usize, removed as usize, cx);
                d.child(size.flex_none().text_size(theme::SMALL).text_color(cx.theme().muted_foreground))
            },
        )
    }

    fn file_list(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let rows = self.rows();
        let focused = self.focus.is_focused(window) && window.last_input_was_keyboard();
        div()
            .id("files")
            .test_support()
            .key_context("ChangedFiles")
            .track_focus(&self.focus)
            .role(Role::ListBox)
            .aria_label("Changed files")
            .relative()
            .flex_none()
            .pb(theme::CLOSE)
            .h(self.files_height.min(theme::FILE_ROW * rows.len() as f32 + theme::CLOSE))
            .max_h(relative(0.6))
            .child(
                uniform_list(
                    "rows",
                    rows.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range.filter_map(|ix| Some(this.file_row(ix, this.rows().get(ix)?, focused, cx))).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .child(Scrollbar::vertical(&self.scroll))
    }

    fn file_row(&self, ix: usize, row: &Row, focused: bool, cx: &Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let selected = ix == self.selected;
        let label = SharedString::from(row.label());
        let row = h_flex()
            .id(("file", ix))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(label.clone())
            .aria_selected(selected)
            .aria_position_in_set(ix + 1)
            .aria_size_of_set(self.rows().len())
            .when(selected, |d| d.aria_active_descendant())
            .relative()
            .w_full()
            .h(theme::FILE_ROW)
            .px(px(10.))
            .gap(theme::CLOSE)
            .rounded(theme::ROW_RADIUS)
            // The kit thins `list_active` out until it is hard to see.
            .when(selected, |d| d.bg(theme.sidebar_accent))
            .when(selected && focused, |d| d.child(div().absolute().inset_0().rounded(theme::ROW_RADIUS).border_1().border_color(theme.ring)))
            .when(!selected, |d| d.hover(|d| d.bg(theme.list_hover)))
            .text_size(theme::BODY)
            .child(
                div()
                    .flex_none()
                    .w(theme::NEAR)
                    .text_size(theme::SMALL)
                    .text_color(theme.muted_foreground)
                    .child(words::kind(row.file.kind).0),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(theme::CLOSE)
                    .child(div().flex_none().max_w_full().child(secret::line("name", &row.name, cx)))
                    .child(folder(&row.folder, cx)),
            )
            .child(counts(row.file.added, row.file.removed, cx))
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            // Down rather than click: the file is there before the finger is up.
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, window, cx| this.select(ix, window, cx)));
        div().w_full().px(theme::ROW_SIDE).child(row).into_any_element()
    }

    fn file_bar(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.shown.as_ref().filter(|_| !self.late());
        let row = shown.map(|s| &s.row).or(self.row());
        let quiet = cx.theme().muted_foreground;
        let step = |id: &'static str, icon, name: &'static str, action: &dyn Action| {
            Button::new(id).ghost().xsmall().icon(icon).accessibility_label(name).tooltip_with_action(name, action, Some("Changes"))
        };
        h_flex()
            .flex_none()
            .h(theme::PANEL_HEADER)
            .px(theme::APART)
            .gap(theme::TIGHT)
            .text_size(theme::BODY)
            .children(row.map(|row| {
                let name = div().flex_none().max_w_full().child(secret::line("shown", &row.name, cx));
                h_flex().flex_1().min_w_0().gap(theme::CLOSE).child(name).child(match &row.from {
                    Some(from) => folder(&format!("renamed from {from}"), cx),
                    None => folder(&row.folder, cx),
                })
            }))
            .when(shown.is_some_and(|s| s.lines.is_ok()), |d| {
                let previous = step("previous-change", IconName::ChevronUp, "Previous change", &PreviousChange);
                let next = step("next-change", IconName::ChevronDown, "Next change", &NextChange);
                d.when(self.roomy, |d| {
                    let button = Button::new("side-by-side").ghost().xsmall().label("Side by side").text_color(quiet);
                    d.child(button.selected(self.side_by_side).on_click(cx.listener(|this, _, _, cx| {
                        this.side_by_side = !this.side_by_side;
                        this.set_mode(cx);
                        this.arranged(cx);
                    })))
                })
                .child(previous.on_click(cx.listener(|this, _, _, cx| this.diff.update(cx, |d, cx| d.previous_change(cx)))))
                .child(next.on_click(cx.listener(|this, _, _, cx| this.diff.update(cx, |d, cx| d.next_change(cx)))))
            })
    }

    fn lines(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::diff::Diff;
        let focused = self.diff.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let (ring, canvas) = (cx.theme().ring, cx.theme().title_bar);
        let color = theme::secret(cx.theme());
        let late = self.late();
        let lines = match self.shown.as_mut().filter(|_| !late).map(|s| &mut s.lines) {
            None => return if late { loading_lines(cx).into_any_element() } else { div().into_any_element() },
            Some(Err(Missing::Nothing(why))) => return note(None, why.clone(), cx).into_any_element(),
            Some(Err(Missing::Failed(why))) => return failure("This file cannot be read", why.clone(), cx),
            Some(Ok(lines)) => lines,
        };
        if lines.covers.0 != color {
            lines.covers = (color, secret::in_diff(lines.file.path(), &lines.text, color));
        }
        let covers = lines.covers.1.clone();
        v_flex()
            .size_full()
            .pb(theme::TIGHT)
            .children(lines.about.clone().map(|about| strip(IconName::Info, about, cx)))
            .when(lines.cut, |d| {
                d.child(strip(IconName::Info, "This file is too large to show completely. The rest is left out.".into(), cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        Diff::new(&self.diff)
                            .header_visible(false)
                            .hunk_separator(DiffHunkSeparator::Simple)
                            .border_0()
                            .bg(canvas)
                            .span_highlights(covers),
                    )
                    .when(focused, |d| d.child(div().absolute().inset_0().border_1().border_color(ring))),
            )
            .into_any_element()
    }

    /// What to show when there is no list.
    fn no_list(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if let Place::Elsewhere(computer) = &self.source.as_ref()?.place {
            return Some(note(None, format!("The changes are on {}, which cannot be reached now.", shown_path(computer)), cx).into_any_element());
        }
        match &self.files {
            _ if self.reading && self.late() => Some(loading(cx).into_any_element()),
            None => Some(div().into_any_element()),
            Some(Err(why)) => Some(failure("The changes cannot be read", why.clone(), cx)),
            Some(Ok(files)) if files.is_empty() => Some(note(Some("No changes"), words::no_files(&self.compare), cx).into_any_element()),
            Some(Ok(_)) => None,
        }
    }
}

/// Runs in the background.
fn lines(backend: &app::App, session: &str, compare: &Compare, row: &Row) -> Result<Lines, Missing> {
    let diff = backend.diff(session, compare, &row.file).map_err(|why| Missing::Failed(why.into()))?;
    let about = words::about_file(&diff.text);
    if !diff.text.contains("\n@@") {
        return Err(Missing::Nothing(about.unwrap_or(row.no_changed_lines().into()).into()));
    }
    let options = DiffParseOptions::new().truncated_hunks(true);
    let file = DiffFile::parse_with(&diff.text, options).ok().and_then(|files| files.into_iter().next());
    let file = file.ok_or(Missing::Failed("AgentMind does not understand what git said about this file.".into()))?;
    Ok(Lines { text: diff.text, about: about.map(Into::into), file, cut: diff.cut, covers: (transparent_black(), Vec::new()) })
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
        .child(text.max_w(theme::SEARCH_WIDTH))
}

fn failure(title: &'static str, why: SharedString, cx: &mut Context<Changes>) -> AnyElement {
    let retry = Button::new("retry").outline().small().label("Try again").on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)));
    note(Some(title), why, cx).child(retry.mt(theme::CLOSE)).into_any_element()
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
        .py(theme::CLOSE)
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(Icon::new(icon).small().mt(theme::MARKER))
        .child(div().flex_1().min_w_0().child(text))
}

/// Grey bars where names and lines are going to be.
fn bars(row: Pixels, widths: &[f32], cx: &App) -> Div {
    let bar = |width: &f32| div().w(relative(*width)).h(theme::CLOSE).rounded(theme::SMALL_RADIUS).bg(cx.theme().sidebar_accent);
    v_flex().px(theme::NEAR).children(widths.iter().map(|width| h_flex().h(row).child(bar(width))))
}

fn loading_lines(cx: &App) -> Div {
    bars(theme::CODE_LINE, &[0.5, 0.35, 0.6, 0.7, 0.3, 0.55, 0.45], cx).pt(theme::TIGHT)
}

fn loading(cx: &App) -> impl IntoElement + use<> {
    let line = || div().border_t_1().border_color(cx.theme().border);
    v_flex()
        .id("loading")
        .role(Role::Status)
        .aria_label("Reading the changes")
        .size_full()
        .child(bars(theme::FILE_ROW, &[0.4, 0.3, 0.45, 0.35], cx))
        .child(line().child(bars(theme::PANEL_HEADER, &[0.3], cx)))
        .child(line().child(loading_lines(cx)))
}

/// Cut at its start, because the nearest folder says the most.
fn folder(path: &str, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_start()
        .text_size(theme::SMALL)
        .text_color(cx.theme().muted_foreground)
        .child(path.to_string())
}

fn counts(added: u32, removed: u32, cx: &App) -> Div {
    let theme = cx.theme();
    let count = |sign: &str, n: u32, color| div().text_color(color).child(format!("{sign}{n}"));
    h_flex()
        .flex_none()
        .gap(theme::TIGHT)
        .text_size(theme::SMALL)
        .font_features(theme::numbers())
        .when(added > 0, |d| d.child(count("+", added, theme::added(theme))))
        .when(removed > 0, |d| d.child(count("−", removed, theme::danger(theme))))
}

impl Render for Changes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, roomy) = (cx.entity(), self.roomy);
        let outside = v_flex().size_full().text_color(cx.theme().foreground).on_prepaint(move |bounds, window, _| {
            let fits = bounds.size.width >= theme::SIDE_BY_SIDE;
            if fits != roomy {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.roomy = fits;
                        this.set_mode(cx);
                        cx.notify();
                    })
                });
            }
        });
        if self.source.is_none() {
            return outside;
        }
        let header = self.header(window, cx);
        if let Some(instead) = self.no_list(cx) {
            let body = div().id("files").key_context("ChangedFiles").track_focus(&self.focus).size_full().child(instead);
            return outside.child(header).child(div().flex_1().min_h_0().child(body));
        }
        let lines = self.lines(window, cx);
        let failed = self.failed.clone().map(|why| strip(IconName::TriangleAlert, format!("These changes may be out of date. {why}").into(), cx));
        let gone = self.wanted.as_ref().filter(|_| !self.outdated && !self.reading);
        let gone = gone.map(|path| strip(IconName::Info, format!("{} has no changes to show.", shown_path(path)).into(), cx));
        let body = v_flex()
                .id("changes")
                .key_context("Changes")
                .flex_1()
                .min_h_0()
                .on_action(cx.listener(|this, _: &PreviousFile, window, cx| this.select(this.selected.saturating_sub(1), window, cx)))
                .on_action(cx.listener(|this, _: &NextFile, window, cx| this.select(this.selected + 1, window, cx)))
                .on_action(cx.listener(|this, _: &FirstFile, window, cx| this.select(0, window, cx)))
                .on_action(cx.listener(|this, _: &LastFile, window, cx| this.select(this.rows().len() - 1, window, cx)))
                .on_action(cx.listener(|this, _: &PreviousChange, _, cx| this.diff.update(cx, |d, cx| d.previous_change(cx))))
                .on_action(cx.listener(|this, _: &NextChange, _, cx| this.diff.update(cx, |d, cx| d.next_change(cx))))
                .on_action(cx.listener(|this, _: &ToFiles, window, cx| this.focus.focus(window, cx)))
                .on_action(cx.listener(|this, _: &ToDiff, window, cx| {
                    if this.shown.as_ref().is_some_and(|s| s.lines.is_ok()) {
                        this.diff.focus_handle(cx).focus(window, cx);
                    }
                }))
                .on_drag_move(cx.listener(|this, drag: &DragMoveEvent<Divider>, _, cx| {
                    let most = drag.bounds.size.height * 0.6;
                    this.files_height = (drag.event.position.y - drag.bounds.top()).clamp(theme::FILE_ROW * 2., most);
                    cx.notify();
                }))
                .on_drop(cx.listener(|this, _: &Divider, _, cx| this.arranged(cx)))
                .children(failed)
                .children(gone)
                .child(self.file_list(window, cx))
                .child(
                    v_flex()
                        .id("lines")
                        .key_context("ChangedLines")
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(self.file_bar(cx))
                        .child(div().flex_1().min_h_0().child(lines))
                        .child(resize_handle("divider", Axis::Vertical).on_drag(Divider, |_, _, _, cx| cx.new(|_| Divider))),
                );
        outside.child(header).child(body)
    }
}
