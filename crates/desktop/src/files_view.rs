//! The files of a session's folder: a tree with a field to filter it, and the file that was chosen, to read.

use crate::changes_view::{FindFile, Wrap, folder, leave_files, note, strip};
use crate::theme;
use crate::ui::files;
use crate::ui::folder as places;
use crate::ui::links::Rich;
use crate::ui::secret::{self, Cover};
use crate::ui::transcript::{Transcript, prose};
use crate::ui::{Shared, parts};
use agentmind_desktop::app::{GONE, is_full, shown_path};
use agentmind_desktop::files::{Root, Stamp, find, kind};
use agentmind_desktop::tree::{Tree, above};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::diff::{Diff, DiffChangeIndicator, DiffFile, DiffGutterMarker, DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, IndexPath, Selectable as _, Sizable as _, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The lines wait this long for their colors, so that a file does not flash black first.
const COLORING: Duration = Duration::from_millis(80);
/// A longer Markdown text is shown as its source, because the window lays out each paragraph.
const PROSE: usize = 256 << 10;
/// So many lines stand above the one that was asked for.
const ABOVE: usize = 5;

/// The list of another computer is asked for again after this time at the earliest.
const AGAIN: Duration = Duration::from_secs(10);

struct Shown {
    path: String,
    stamp: Stamp,
    body: Body,
}

enum Body {
    Lines(Lines),
    Picture(Arc<RenderImage>),
    /// Why there is nothing to see.
    Nothing(SharedString),
}

struct Lines {
    /// The kit's view of a diff, in which nothing changed: it has line numbers, colors, a selection, and room for the bars
    /// over the secrets.
    diff: Entity<DiffState>,
    covers: Vec<Cover>,
    digits: usize,
    cut: bool,
    /// The same as text, when it is Markdown.
    prose: Option<(Entity<TextViewState>, SharedString)>,
    /// The kit learns the width and the colors only while it draws, and then has to be drawn again.
    _drawn: Subscription,
}

/// What was read in the background.
enum Ready {
    Lines { file: DiffFile, covers: Vec<Cover>, digits: usize, cut: bool, prose: Option<String> },
    Picture(Arc<RenderImage>),
    Nothing(String),
}

pub struct FilesView {
    shared: Shared,
    /// None while no session is open, and for one whose folder is not known.
    at: Option<Root>,
    /// When the list was asked for last.
    asked: Option<Instant>,
    list: (Entity<ListState<Rows>>, Subscription),
    /// None until the first answer, and then why there is no list.
    listed: Option<Result<(), SharedString>>,
    list_task: Task<()>,
    listing: bool,
    /// There are more files than the list can have.
    full: bool,
    /// A refresh was asked for while the one before still ran.
    list_again: bool,
    /// The file that was chosen, and its line.
    wanted: Option<(String, Option<u32>)>,
    shown: Option<Shown>,
    /// Waits for its colors, out of sight.
    next: Option<Shown>,
    file_task: Task<()>,
    /// The file that is being read, and whether it was asked for again.
    reading: Option<(String, bool)>,
    next_task: Task<()>,
    colored: Option<Subscription>,
    /// The tree stands in place of the file, where there is no room beside it.
    browsing: bool,
    /// Markdown is shown as it is written.
    source: bool,
    talk: Entity<Transcript>,
    /// What a Markdown text here names.
    pub rich: Rich,
    width: Pixels,
    /// Has the focus while there are no lines.
    focus: FocusHandle,
}

impl Focusable for FilesView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.shown {
            _ if self.in_place() => self.list.0.focus_handle(cx),
            Some(Shown { body: Body::Lines(lines), .. }) if self.source || lines.prose.is_none() => lines.diff.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl FilesView {
    pub fn new(shared: Shared, talk: Entity<Transcript>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rich = Rich::new(cx);
        // A picture in the text has another height once it was read.
        cx.subscribe(&rich.files, |this, _, _: &files::PictureRead, cx| {
            if let Some(Shown { body: Body::Lines(Lines { prose: Some((text, _)), .. }), .. }) = &this.shown {
                text.read(cx).list_state().remeasure();
                cx.notify();
            }
        })
        .detach();
        Self {
            shared,
            at: None,
            asked: None,
            list: Self::new_list(window, cx),
            listed: None,
            list_task: Task::ready(()),
            listing: false,
            full: false,
            list_again: false,
            wanted: None,
            shown: None,
            next: None,
            file_task: Task::ready(()),
            reading: None,
            next_task: Task::ready(()),
            colored: None,
            browsing: false,
            source: false,
            talk,
            rich,
            width: px(0.),
            focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn new_list(window: &mut Window, cx: &mut Context<Self>) -> (Entity<ListState<Rows>>, Subscription) {
        let list = cx.new(|cx| ListState::new(Rows::default(), window, cx).searchable(true));
        let chosen = cx.subscribe_in(&list, window, |this, list, event: &ListEvent, window, cx| match event {
            ListEvent::Confirm(at) => {
                let file = list.update(cx, |list, cx| {
                    cx.notify();
                    list.delegate_mut().choose(*at)
                });
                if let Some(path) = file {
                    this.focus.focus(window, cx);
                    this.open(path, None, window, cx);
                }
            }
            ListEvent::Cancel if this.wanted.is_some() => {
                this.browsing = false;
                list.update(cx, |list, cx| list.set_query("", window, cx));
                this.focus_handle(cx).focus(window, cx);
                cx.notify();
            }
            _ => {}
        });
        (list, chosen)
    }

    /// Another session: nothing of the one before stays.
    pub fn show(&mut self, at: Option<Root>, window: &mut Window, cx: &mut Context<Self>) {
        self.put(None, cx);
        (self.at, self.asked, self.list, self.listed) = (at, None, Self::new_list(window, cx), None);
        (self.list_task, self.listing, self.list_again) = (Task::ready(()), false, false);
        (self.wanted, self.browsing, self.source) = (None, false, false);
        (self.file_task, self.reading) = (Task::ready(()), None);
        cx.notify();
    }

    pub fn here(&self) -> bool {
        self.at.is_some()
    }

    pub fn open(&mut self, path: String, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        (self.browsing, self.source) = (false, line.is_some());
        self.wanted = Some((path.clone(), line));
        if let Some(Shown { path: shown, body: Body::Lines(lines), .. }) = &self.shown
            && *shown == path
            && let Some(line) = line
        {
            lines.diff.update(cx, |diff, cx| go_to(diff, line as usize, cx));
        }
        self.reveal(window, cx);
        self.read(window, cx);
        cx.notify();
    }

    /// Reads the list and the file again. The place in both stays.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.at.clone() else { return };
        self.read(window, cx);
        if at.folder().is_none() && self.listed == Some(Ok(())) && self.asked.is_some_and(|asked| asked.elapsed() < AGAIN) {
            return;
        }
        self.asked = Some(Instant::now());
        // Starting over each time would never finish while an agent writes quickly.
        if self.listing {
            self.list_again = true;
            return;
        }
        (self.listing, self.list_again) = (true, false);
        let (backend, before) = (self.shared.backend.clone(), self.list.0.read(cx).delegate().tree.clone());
        self.list_task = cx.spawn_in(window, async move |this, cx| {
            let list = async move {
                let paths = at.list(&backend)?;
                Ok::<_, String>((paths != before.paths).then(|| (is_full(&paths), Arc::new(Tree::new(paths)))))
            };
            let list = cx.background_spawn(list).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.listing = false;
                let first = this.listed.is_none();
                match list {
                    Ok(tree) => {
                        this.listed = Some(Ok(()));
                        if let Some((full, tree)) = tree {
                            this.full = full;
                            this.list.0.update(cx, |list, cx| {
                                list.delegate_mut().tree = tree;
                                list.delegate_mut().fill(cx).detach();
                                cx.notify();
                            });
                        }
                        if first {
                            this.reveal(window, cx);
                        }
                    }
                    // What was listed before stays, unless the folder went.
                    Err(why) if this.listed != Some(Ok(())) || why == GONE => this.listed = Some(Err(why.into())),
                    Err(_) => {}
                }
                if this.list_again {
                    this.refresh(window, cx);
                }
                cx.notify();
            });
        });
    }

    /// Marks the chosen file in the tree, in open folders.
    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _)) = &self.wanted else { return };
        self.list.0.update(cx, |list, cx| {
            if let Some(at) = list.delegate_mut().mark(path, cx) {
                list.scroll_to_item(at, ScrollStrategy::Nearest, window, cx);
            }
            cx.notify();
        });
    }

    /// Reads the chosen file, when it is another one or changed since. An answer about an earlier one is never shown.
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some((path, _))) = (self.at.clone(), self.wanted.clone()) else { return };
        if let Some((reading, again)) = &mut self.reading
            && *reading == path
        {
            *again = true;
            return;
        }
        self.reading = Some((path.clone(), false));
        let known = self.next.as_ref().or(self.shown.as_ref()).filter(|shown| shown.path == path).map(|shown| shown.stamp);
        self.file_task = cx.spawn_in(window, async move |this, cx| {
            let of = path.clone();
            let ready = cx.background_spawn(async move { ready(&at, &of, known) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let again = this.reading.take().is_some_and(|(_, again)| again);
                match ready {
                    Some((stamp, ready)) => this.prepare(path, stamp, ready, window, cx),
                    // The person came back to it before another one was there.
                    None if this.next.as_ref().is_some_and(|next| next.path != path) => (this.next, this.colored) = (None, None),
                    None => {}
                }
                if again {
                    this.read(window, cx);
                }
            });
        });
    }

    /// Gives new lines their colors before they are seen.
    fn prepare(&mut self, path: String, stamp: Stamp, ready: Ready, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.shown.as_ref().filter(|shown| shown.path == path);
        let place = before.and_then(|shown| if let Body::Lines(lines) = &shown.body { lines.diff.read(cx).top_visible_line(DiffSide::Modified) } else { None });
        let (line, same) = (self.wanted.as_ref().and_then(|(_, line)| *line), before.is_some());
        let body = match ready {
            Ready::Nothing(why) => Body::Nothing(why.into()),
            Ready::Picture(picture) => Body::Picture(picture),
            Ready::Lines { file, covers, digits, cut, prose } => {
                let diff = cx.new(|cx| {
                    let mut diff = DiffState::new([], cx).with_context_lines(None);
                    diff.set_files([file], cx);
                    match (place, line) {
                        (Some(place), _) => diff.scroll_to_line(DiffLinePosition::new(diff.files()[0].path().clone(), DiffSide::Modified, place.line()), cx),
                        (None, Some(line)) if !same => go_to(&mut diff, line as usize, cx),
                        _ => {}
                    }
                    diff
                });
                let prose = prose.map(|text| {
                    self.rich.files.update(cx, |files, cx| files.within(self.at.clone(), path.clone(), cx));
                    (cx.new(|cx| TextViewState::markdown(&text, cx).hit_testable(true)), SharedString::from(text))
                });
                self.colored = Some(cx.observe_in(&diff, window, |this, _, window, cx| this.arrive(window, cx)));
                let _drawn = cx.observe(&diff, |_, _, cx| cx.notify());
                Body::Lines(Lines { diff, covers, digits, cut, prose, _drawn })
            }
        };
        let waits = matches!(body, Body::Lines(_));
        self.next = Some(Shown { path, stamp, body });
        if !waits {
            return self.arrive(window, cx);
        }
        self.next_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(COLORING).await;
            let _ = this.update_in(cx, |this, window, cx| this.arrive(window, cx));
        });
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return };
        let focused = self.focus.is_focused(window) || !self.in_place() && self.focus_handle(cx).is_focused(window);
        self.put(Some(next), cx);
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn put(&mut self, shown: Option<Shown>, cx: &mut Context<Self>) {
        (self.next, self.colored, self.next_task) = (None, None, Task::ready(()));
        if let Some(Shown { body: Body::Picture(picture), .. }) = std::mem::replace(&mut self.shown, shown) {
            cx.drop_image(picture, None);
        }
    }

    /// The tree stands beside the file. Why there is none, the file says itself.
    fn beside(&self) -> bool {
        !matches!(self.listed, Some(Err(_))) && self.width >= theme::WITH_FILE_LIST && self.shared.layout.get().file_list
    }

    fn in_place(&self) -> bool {
        !self.beside() && (self.browsing || self.wanted.is_none())
    }

    /// The cursor goes to the field above the tree.
    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.browsing = true;
        self.list.0.update(cx, |list, cx| list.focus(window, cx));
        cx.notify();
    }

    fn wrap(&mut self, cx: &mut Context<Self>) {
        self.shared.keep_layout(|layout| layout.wrap ^= true, cx);
        cx.notify();
    }

    fn toolbar(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let (at, layout) = (shown_path(&shown.path), self.shared.layout.get());
        let (within, name) = at.rsplit_once('/').unwrap_or(("", &at));
        let label = SharedString::from(at.clone());
        let title = h_flex()
            .id("file-name")
            .role(Role::Heading)
            .aria_label(label.clone())
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .flex_1()
            .min_w_0()
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(files::icon(kind(name)).with_size(theme::SMALL_ICON).flex_none().text_color(cx.theme().muted_foreground))
            .child(div().min_w_0().child(secret::line("name", name, cx)))
            .child(folder(within.into(), cx).flex_shrink(1000.));
        let lines = if let Body::Lines(lines) = &shown.body { Some(lines) } else { None };
        let is_prose = lines.is_some_and(|lines| lines.prose.is_some());
        let source = is_prose.then(|| {
            parts::icon("source", Lucide::Code, "Show the source").selected(self.source).toggled(self.source).on_click(cx.listener(|this, _, _, cx| {
                this.source ^= true;
                cx.notify();
            }))
        });
        let wrap = (lines.is_some() && (self.source || !is_prose)).then(|| {
            let button = parts::icon("wrap", Lucide::TextWrap, "Wrap long lines").tooltip_with_action("Wrap long lines", &Wrap, Some("ChangedLines"));
            button.selected(layout.wrap).toggled(layout.wrap).on_click(cx.listener(|this, _, _, cx| this.wrap(cx)))
        });
        let says = if places::has_code() { "Open in VS Code".into() } else { format!("Show in {}", places::FILES) };
        // A program here cannot open what is on another computer.
        let out = self.at.as_ref().and_then(Root::folder).is_some().then(|| parts::icon("open-in", Lucide::ArrowUpRight, says).on_click(cx.listener(|this, _, window, cx| {
            let (Some(Root::Here(folder)), Some((path, line))) = (this.at.clone(), this.wanted.clone()) else { return };
            cx.spawn_in(window, async move |_, cx| {
                if let Some(file) = cx.background_spawn(async move { find(&folder, &path) }).await {
                    let _ = cx.update(|window, cx| places::open_file(file, line, window, cx));
                }
            })
            .detach();
        })));
        let wide = self.width >= theme::WITH_FILE_LIST;
        let says = if wide && layout.file_list { "Hide the list of files" } else { "Show the list of files" };
        let list = parts::icon("file-list", Lucide::ListTree, says).when(wide, |b| b.selected(layout.file_list).toggled(layout.file_list));
        let list = list.on_click(cx.listener(move |this, _, window, cx| {
            if wide {
                this.browsing = false;
                this.shared.keep_layout(|layout| layout.file_list ^= true, cx);
                cx.notify();
            } else {
                this.browse(window, cx);
            }
        }));
        let buttons = h_flex().flex_none().gap(px(2.)).children(wrap).child(list).children(source).children(out);
        h_flex().flex_none().w_full().h(theme::PANEL_HEADER).pl(theme::PANEL_SIDE).pr(theme::NEAR).gap(px(10.)).child(title).child(buttons)
    }

    fn body(&self, shown: &Shown, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match &shown.body {
            Body::Nothing(why) => note(None, why.clone(), cx).into_any_element(),
            Body::Picture(picture) => {
                let picture = img(picture.clone()).max_w_full().max_h_full().object_fit(ObjectFit::ScaleDown).rounded(theme::SURFACE_RADIUS);
                let label = SharedString::from(shown_path(&shown.path));
                div().id("picture").role(Role::Image).aria_label(label).size_full().p(theme::APART).flex().items_center().justify_center().child(picture).into_any_element()
            }
            Body::Lines(lines) => {
                let body = match &lines.prose {
                    Some((text, words)) if !self.source => {
                        let text = prose(TextView::new(text).scrollable(true), Some((text.clone(), words.clone())), &self.talk, &self.rich, cx);
                        div().size_full().px(theme::APART).pt(theme::TIGHT).text_size(theme::READING).line_height(relative(theme::READING_LINES)).child(text).into_any_element()
                    }
                    _ => self.lines(lines, window, cx).into_any_element(),
                };
                let cut = lines.cut.then(|| strip(IconName::Info, "This file is too large to show completely. The rest is left out.".into(), cx));
                v_flex().size_full().children(cut).child(div().flex_1().min_h_0().child(body)).into_any_element()
            }
        }
    }

    fn lines(&self, lines: &Lines, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let focused = lines.diff.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let (size, rem, wrap) = (cx.theme().mono_font_size, window.rem_size(), self.shared.layout.get().wrap);
        let width = if self.beside() { self.width - theme::FILE_LIST } else { self.width };
        // What the kit leaves for the text beside the numbers, the lane for the bars and the edges.
        let room = width - (size * 0.7 * lines.digits as f32 + rem) - size * 1.6 - rem * 1.5;
        let covers = lines.covers.clone();
        let diff = Diff::new(&lines.diff)
            .header_visible(false)
            .change_indicator(DiffChangeIndicator::None)
            .soft_wrap(wrap)
            .border_0()
            .bg(cx.theme().title_bar)
            .text_size(size)
            .span_highlights(covers.iter().flat_map(|cover| cover.spans(cx)).collect::<Vec<_>>())
            .gutter_markers(covers.iter().enumerate().map(|(ix, cover)| DiffGutterMarker::new(("line", ix), cover.at.clone())).collect::<Vec<_>>())
            .render_gutter_marker(move |marker, window, cx| {
                let cover = covers.iter().find(|cover| cover.at == *marker.position());
                let bars = cover.map(|cover| cover.bars(size, wrap.then_some(room), window, cx)).unwrap_or_default();
                // The text starts a little after this lane.
                div().relative().size_full().child(div().absolute().top_0().left_full().h_full().ml(rems(0.5)).children(bars))
            });
        let ring = cx.theme().ring;
        div().relative().size_full().child(diff).when(focused, |d| d.child(div().absolute().inset_0().border_1().border_color(ring)))
    }

    fn tree(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.listed {
            None => parts::shape("files", window, cx, |cx| {
                let row = |width: f32| h_flex().h(theme::FILE_ROW).px(theme::APART).child(parts::bar(relative(width), cx));
                v_flex().id("reading").role(Role::Status).aria_label("Reading the files").pt(theme::BUTTON).children([0.4, 0.55, 0.35, 0.6, 0.45].map(row)).into_any_element()
            }),
            Some(Err(why)) if *why == GONE => note(None, "This session's folder is gone.", cx).into_any_element(),
            Some(Err(why)) => note((!why.contains("My device")).then_some("The files cannot be read"), why.clone(), cx).into_any_element(),
            Some(Ok(())) => {
                let list = &self.list.0;
                let full = self.full.then(|| {
                    let words = format!("Only the first {} files", agentmind_desktop::words::number(list.read(cx).delegate().tree.paths.len()));
                    div().flex_none().px(theme::APART).py(theme::CLOSE).text_size(theme::SMALL).text_color(cx.theme().muted_foreground).child(words)
                });
                let list = List::new(list).p(theme::ROW_SIDE).search_placeholder("Filter files");
                v_flex().size_full().child(leave_files(div().flex_1().min_h_0()).child(list)).children(full).into_any_element()
            }
        }
    }
}

/// Scrolls to a line and marks it.
fn go_to(diff: &mut DiffState, line: usize, cx: &mut Context<DiffState>) {
    let path = diff.files()[0].path().clone();
    diff.scroll_to_line(DiffLinePosition::new(path.clone(), DiffSide::Modified, line.saturating_sub(ABOVE).max(1)), cx);
    diff.set_selected_lines(Some(DiffLineRange::new(path, DiffSide::Modified, line, line)), cx);
}

/// None when it is as it was. Not on the window's thread.
fn ready(at: &Root, path: &str, known: Option<Stamp>) -> Option<(Stamp, Ready)> {
    let (stamp, shown) = at.read(path, known)?;
    let ready = match shown {
        agentmind_desktop::files::Shown::Nothing(why) => Ready::Nothing(why),
        agentmind_desktop::files::Shown::Picture(picture) => Ready::Picture(picture),
        agentmind_desktop::files::Shown::Text(diff) => {
            let markdown = [".md", ".mdx", ".markdown"].iter().any(|end| path.to_ascii_lowercase().ends_with(end)) && diff.text.len() <= PROSE && !diff.cut;
            // Behind the three lines of a diff, each line begins with a space.
            let words = |diff: &str| diff.split_inclusive('\n').skip(3).map(|line| line.get(1..).unwrap_or_default()).collect::<String>();
            let prose = markdown.then(|| secret::markdown(&words(&diff.text)));
            let name = diff.text.lines().next().and_then(|line| line.strip_prefix("--- a/")).unwrap_or_default();
            let (text, mut covers) = secret::in_diff(name, &diff.text);
            covers.retain(|cover| cover.at.side() == DiffSide::Modified);
            let words = words(&text);
            let file = DiffFile::unchanged(name.to_string(), &words);
            let digits = words.lines().count().max(1).ilog10() as usize + 1;
            Ready::Lines { file, covers, digits, cut: diff.cut, prose }
        }
    };
    Some((stamp, ready))
}

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, width) = (cx.entity(), self.width);
        let page = v_flex().size_full().text_color(cx.theme().foreground).on_prepaint(move |bounds, window, _| {
            if bounds.size.width != width {
                window.on_next_frame(move |_, cx| {
                    view.update(cx, |this, cx| {
                        this.width = bounds.size.width;
                        cx.notify();
                    })
                });
            }
        });
        if width == px(0.) {
            return page;
        }
        if self.in_place() {
            return page.child(self.tree(window, cx));
        }
        let side = self.beside().then(|| div().flex_none().w(theme::FILE_LIST).h_full().border_l_1().border_color(cx.theme().border).child(self.tree(window, cx)));
        let file = v_flex()
            .id("file")
            .key_context("ChangedLines")
            .track_focus(&self.focus)
            .flex_1()
            .min_w_0()
            .h_full()
            .on_action(cx.listener(|this, _: &FindFile, window, cx| this.browse(window, cx)))
            .on_action(cx.listener(|this, _: &Wrap, _, cx| this.wrap(cx)));
        let file = match &self.shown {
            Some(shown) => file.child(self.toolbar(shown, cx)).child(div().flex_1().min_h_0().child(self.body(shown, window, cx))),
            None if self.wanted.is_none() => file.child(note(None, "No file is open.", cx)),
            None => file,
        };
        page.child(self.rich.card.clone()).child(h_flex().items_start().flex_1().min_h_0().child(file).children(side))
    }
}

/// The rows of the tree, or the files that fit what was typed.
#[derive(Default)]
struct Rows {
    tree: Arc<Tree>,
    /// The folders that are open.
    open: HashSet<String>,
    rows: Vec<usize>,
    query: String,
    /// The file that is shown.
    marked: Option<String>,
    selected: Option<IndexPath>,
}

impl Rows {
    /// The files are looked through in the background, and an answer to something typed earlier is dropped.
    fn fill(&mut self, cx: &mut Context<ListState<Self>>) -> Task<()> {
        if self.query.is_empty() {
            self.rows = self.tree.rows(&self.open);
            return Task::ready(());
        }
        // The rows of the tree before this one mean nothing in it.
        self.rows.retain(|ix| *ix < self.tree.nodes.len());
        let (tree, query) = (self.tree.clone(), self.query.clone());
        cx.spawn(async move |list, cx| {
            let of = (tree.clone(), query.clone());
            let found = cx.background_spawn(async move { of.0.find(&of.1) }).await;
            let _ = list.update(cx, |list, cx| {
                let rows = list.delegate_mut();
                if rows.query == query && Arc::ptr_eq(&rows.tree, &tree) {
                    rows.rows = found;
                    cx.notify();
                }
            });
        })
    }

    /// Opens or closes a folder. Says which file is meant otherwise.
    fn choose(&mut self, at: IndexPath) -> Option<String> {
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        if !node.folder() {
            return Some(node.path.clone());
        }
        if !self.open.remove(&node.path) {
            self.open.insert(node.path.clone());
        }
        self.rows = self.tree.rows(&self.open);
        None
    }

    /// Marks a file and opens the folders around it. Says where it is.
    fn mark(&mut self, path: &str, cx: &mut Context<ListState<Self>>) -> Option<IndexPath> {
        self.marked = Some(path.into());
        self.open.extend(above(path).map(String::from));
        if self.query.is_empty() {
            self.fill(cx).detach();
        }
        self.rows.iter().position(|ix| self.tree.nodes[*ix].path == path).map(IndexPath::new)
    }
}

impl ListDelegate for Rows {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Task<()> {
        self.query = query.trim().into();
        self.fill(cx)
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn render_item(&mut self, at: IndexPath, window: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        let ((within, name), theme) = (node.parts(), cx.theme());
        let (label, quiet, flat) = (SharedString::from(node.path.clone()), theme.muted_foreground, !self.query.is_empty());
        let icon = if !node.folder() {
            files::icon(kind(name))
        } else if self.open.contains(&node.path) {
            Icon::new(IconName::ChevronDown)
        } else {
            Icon::new(IconName::ChevronRight)
        };
        let content = h_flex()
            .id("file")
            .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
            .w_full()
            .min_w_0()
            .gap(theme::CLOSE)
            .when(!flat, |d| d.pl(theme::APART * node.depth as f32))
            .child(icon.with_size(theme::SMALL_ICON).flex_none().text_color(quiet))
            .child(div().min_w_0().truncate().child(name.to_string()))
            .when(flat, |d| d.child(folder(within.into(), cx).flex_shrink(1000.)));
        let item = ListItem::new(at).h(theme::FILE_ROW).py_0().px(theme::CLOSE).rounded(theme::SURFACE_RADIUS - theme::TIGHT).text_size(theme::BODY);
        let item = if self.marked.as_ref() == Some(&node.path) { item.bg(theme.sidebar_accent) } else { item };
        // What a click chose would look like a second marked file.
        Some(item.selected(self.selected == Some(at) && window.last_input_was_keyboard()).child(content))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        let state = if !node.folder() { "" } else if self.open.contains(&node.path) { ", open folder" } else { ", closed folder" };
        Some(format!("{}{state}", node.path).into())
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        let words = if self.query.is_empty() { "This folder is empty." } else { "No file has this in its name." };
        div().p(theme::NEAR).text_size(theme::BODY).text_color(cx.theme().muted_foreground).child(words)
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        self.selected = at;
        cx.notify();
    }
}
