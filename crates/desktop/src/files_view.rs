pub mod edit;
mod list;
mod menu;
mod moving;
mod name;
mod player;
mod read;

use crate::changes_view::{FindFile, Wrap, folder, note, strip};
use crate::theme;
use crate::ui::files;
use crate::ui::folder as places;
use crate::ui::links::Rich;
use crate::ui::transcript::{Transcript, prose};
use crate::ui::{Back, PAGE, PageDown, PageUp, Shared, parts};
use agentmind_desktop::app::{GONE, is_full, shown_path};
use agentmind_desktop::files::{Root, find};
use agentmind_desktop::tree::Tree;
use edit::{EditFile, Editing};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::diff::{Diff, DiffChangeIndicator, DiffGutterMarker};
use gpui_kit::component::list::ListState;
use gpui_kit::component::text::{TextView, TextViewState};
use gpui_kit::component::{ActiveTheme as _, IconName, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use list::Rows;
use moving::Taken;
use player::Player;
use read::{Body, Lines, Shown, go_to};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The list of another computer is asked for again after this time at the earliest.
const AGAIN: Duration = Duration::from_secs(10);

pub struct FilesView {
    shared: Shared,
    /// None while no session is open, and for one whose folder is not known.
    pub at: Option<Root>,
    /// The engine writes a file by the session, here and on another device.
    session: String,
    asked: Option<Instant>,
    list: (Entity<ListState<Rows>>, Subscription),
    /// None until the first answer, and then why there is no list.
    listed: Option<Result<(), SharedString>>,
    /// Why nothing of this session can be written, from the last list. The rows that write are dimmed with it.
    cannot_write: Option<SharedString>,
    /// The same for copying, which an AgentMind on another device learned later.
    cannot_copy: Option<SharedString>,
    taken: Option<Taken>,
    /// Folders that the person made: git names no folder that holds no file, so the tree keeps them until a file is in
    /// one of them.
    made: Vec<String>,
    /// A path whose row is to be chosen and seen, until the tree has it.
    coming: Option<String>,
    /// A closed folder opens soon, because something is dragged over it.
    opens: Task<()>,
    list_task: Task<()>,
    listing: bool,
    /// There are more files than the list can have.
    full: bool,
    list_again: bool,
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
    source: bool,
    /// The person wants to see the values of the file that is wanted, until they leave it.
    uncovered: bool,
    talk: Entity<Transcript>,
    pub rich: Rich,
    width: Pixels,
    /// Has the focus while there are no lines.
    focus: FocusHandle,
    /// The wanted file is being changed, in this view or another one.
    editing: Option<(Entity<Editing>, Subscription)>,
    /// Why the file cannot be changed, after the person tried.
    refused: Option<SharedString>,
    /// The editor is on its way.
    beginning: Option<Task<()>>,
    /// Kept text that comes into the editor once it is open.
    bringing: Option<String>,
    /// A file that the menu of another row wants to edit, once it is read.
    edit_next: Option<String>,
    /// How high the cards over the file stood when last drawn, which the file leaves free at its end.
    cards: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// The `SKILL.md` of a skill, in place of a file of the folder. It can lie outside of it.
    skill: Option<Skill>,
}

struct Skill {
    name: SharedString,
    file: SharedString,
    /// None while it is read, with the words of the error when it cannot be.
    text: Option<Result<(Entity<TextViewState>, SharedString), SharedString>>,
    /// Its own, so that reading a file of the folder never drops it, and it never drops one. It ends with the page.
    _task: Task<()>,
}

impl Focusable for FilesView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.shown {
            _ if self.in_place() => self.list.0.focus_handle(cx),
            _ if let Some(editing) = self.editor(cx) => editing.read(cx).editor.read(cx).focus_handle(cx),
            Some(Shown { body: Body::Lines(lines), .. }) if self.source || lines.prose.is_none() => {
                lines.diff.focus_handle(cx)
            }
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
            session: String::new(),
            asked: None,
            list: Self::new_list(window, cx),
            listed: None,
            cannot_write: None,
            cannot_copy: None,
            taken: None,
            made: Vec::new(),
            coming: None,
            opens: Task::ready(()),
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
            uncovered: false,
            talk,
            rich,
            width: px(0.),
            focus: cx.focus_handle().tab_stop(true),
            editing: None,
            refused: None,
            beginning: None,
            bringing: None,
            edit_next: None,
            cards: Default::default(),
            skill: None,
        }
    }

    /// Shows the page of a skill as it is read: `read` gives its path and its Markdown, None when no folder has it.
    pub fn open_skill(
        &mut self,
        name: String,
        read: impl FnOnce() -> Result<Option<(String, String)>, String> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let asked = SharedString::from(name.clone());
        let task = cx.spawn_in(window, async move |this, cx| {
            let read = cx.background_spawn(async move { read() }).await;
            let _ = this.update(cx, |this, cx| {
                let Some(skill) = this.skill.as_mut().filter(|skill| skill.name == name) else { return };
                skill.text = Some(match read {
                    Ok(Some((file, words))) => {
                        skill.file = file.into();
                        let words = crate::ui::secret::markdown(&words);
                        Ok((cx.new(|cx| TextViewState::markdown(&words, cx).hit_testable(true)), words.into()))
                    }
                    Ok(None) => Err("AgentMind finds no SKILL.md for this skill here.".into()),
                    Err(why) => Err(why.into()),
                });
                cx.notify();
            });
        });
        self.skill = Some(Skill { name: asked, file: SharedString::default(), text: None, _task: task });
        cx.notify();
    }

    fn skill_page(&self, skill: &Skill, cx: &mut Context<Self>) -> Div {
        let back = parts::back(
            "Back to the files",
            cx.listener(|this, _, _, cx| {
                this.skill = None;
                cx.notify();
            }),
        );
        let top = h_flex()
            .flex_none()
            .gap(theme::TIGHT)
            .px(theme::APART)
            .py(theme::TIGHT)
            .children(back.map(|(_, button)| button))
            .child(div().flex_none().font_weight(FontWeight::MEDIUM).child(skill.name.clone()))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::SMALL)
                    .text_color(cx.theme().muted_foreground)
                    .child(shown_path(&skill.file).to_string()),
            );
        let body = match &skill.text {
            None => note(None, "The skill is being read.", cx),
            Some(Err(why)) => note(None, why.clone(), cx),
            Some(Ok((text, words))) => {
                let text = prose(
                    TextView::new(text).scrollable(true),
                    (words, Some(text.clone())),
                    &self.talk,
                    &self.rich,
                    None,
                    cx,
                );
                div()
                    .size_full()
                    .px(theme::APART)
                    .pt(theme::TIGHT)
                    .text_size(theme::READING)
                    .line_height(relative(theme::READING_LINES))
                    .child(text)
            }
        };
        v_flex().size_full().child(top).child(div().flex_1().min_h_0().child(body))
    }

    pub fn show(&mut self, at: Option<Root>, session: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.put(None, cx);
        self.skill = None;
        (self.at, self.session) = (at, session.into());
        self.asked = None;
        self.list = Self::new_list(window, cx);
        self.listed = None;
        (self.cannot_write, self.cannot_copy, self.taken) = (None, None, None);
        (self.made, self.coming) = (Vec::new(), None);
        self.list_task = Task::ready(());
        self.listing = false;
        self.full = false;
        self.list_again = false;
        self.wanted = None;
        self.browsing = false;
        (self.source, self.uncovered) = (false, false);
        (self.file_task, self.reading) = (Task::ready(()), None);
        self.follow_edit(cx);
        cx.notify();
    }

    /// Something that was read can be seen.
    pub fn holds(&self) -> bool {
        self.listed == Some(Ok(()))
    }

    pub fn here(&self) -> bool {
        self.at.is_some()
    }

    pub fn open(&mut self, path: String, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        self.skill = None;
        (self.browsing, self.source) = (false, line.is_some());
        self.uncovered &= self.wanted.as_ref().is_some_and(|(before, _)| *before == path);
        self.wanted = Some((path.clone(), line));
        self.follow_edit(cx);
        if let Some(Shown { path: shown, body: Body::Lines(lines), .. }) = &self.shown
            && *shown == path
            && let Some(line) = line
        {
            lines.diff.update(cx, |diff, cx| go_to(diff, line as usize, cx));
        }
        self.reveal(window, cx);
        if self.unread(cx) {
            self.refresh(window, cx);
        } else {
            self.read(window, cx);
        }
        cx.notify();
    }

    /// An ignored folder is open, and nobody has looked yet what lies in it.
    fn unread(&self, cx: &App) -> bool {
        let rows = self.list.0.read(cx).delegate();
        rows.to_read().iter().any(|folder| !rows.tree.read.contains(folder))
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.at.clone() else { return };
        self.read(window, cx);
        if at.folder().is_none()
            && self.listed == Some(Ok(()))
            && self.asked.is_some_and(|asked| asked.elapsed() < AGAIN)
            && !self.unread(cx)
        {
            return;
        }
        self.asked = Some(Instant::now());
        // Starting over each time would never finish while an agent writes quickly.
        if self.listing {
            self.list_again = true;
            return;
        }
        (self.listing, self.list_again) = (true, false);
        let rows = self.list.0.read(cx).delegate();
        let (backend, before, open) = (self.shared.backend.clone(), rows.tree.clone(), rows.to_read());
        let (session, made) = (self.session.clone(), self.made.clone());
        self.list_task = cx.spawn_in(window, async move |this, cx| {
            let list = async move {
                // Here it touches nothing, and for a session elsewhere it reads the table of devices, so not on the
                // window's thread.
                let why = |can: Result<(), String>| can.err().map(SharedString::from);
                let cannot = (why(backend.writes_files(&session)), why(backend.copies_files(&session)));
                let mut paths = at.list(&backend)?;
                let ignored = at.ignored(&backend, &open).unwrap_or_else(|_| before.ignored.clone());
                // A folder that the person made and that holds no file yet is named by nobody else. An agent can have
                // deleted it since; on another device nobody can look.
                let named = |made: &String| menu::in_tree(&paths, made) || ignored.contains(&format!("{made}/"));
                let there = |made: &String| at.folder().is_none_or(|folder| folder.join(made).is_dir());
                let empty: Vec<String> = made.into_iter().filter(|made| !named(made) && there(made)).collect();
                paths.extend(empty.iter().map(|made| format!("{made}/")));
                let same = (&paths, &ignored, &open) == (&before.paths, &before.ignored, &before.read);
                let tree = (!same).then(|| (is_full(&paths), Arc::new(Tree::new(paths, ignored, open))));
                Ok::<_, String>((tree, cannot, empty))
            };
            let list = cx.background_spawn(list).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.listing = false;
                let (first, worked) = (this.listed.is_none(), list.is_ok());
                match list {
                    Ok((tree, cannot, made)) => {
                        this.listed = Some(Ok(()));
                        ((this.cannot_write, this.cannot_copy), this.made) = (cannot, made);
                        if let Some((full, tree)) = tree {
                            this.full = full;
                            this.change_rows(window, cx, |rows, cx| {
                                rows.tree = tree;
                                rows.fill(cx).detach();
                            });
                            this.look_for_row(window, cx);
                        }
                        if first {
                            this.reveal(window, cx);
                        }
                    }
                    // What was listed before stays, unless the folder went.
                    Err(why) if this.listed != Some(Ok(())) || why.ends_with(GONE) => {
                        this.listed = Some(Err(why.into()))
                    }
                    Err(_) => {}
                }
                // After an error it would ask without end.
                if this.list_again || worked && this.unread(cx) {
                    this.refresh(window, cx);
                }
                cx.notify();
            });
        });
    }

    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((path, _)) = self.wanted.clone() else { return };
        self.list.0.update(cx, |list, _| list.delegate_mut().marked = Some(path.clone()));
        self.point_at(&path, window, cx);
    }

    fn beside(&self) -> bool {
        !matches!(self.listed, Some(Err(_)))
            && self.width >= theme::WITH_FILE_LIST
            && self.shared.layout.get().file_list
    }

    fn in_place(&self) -> bool {
        !self.beside() && (self.browsing || self.wanted.is_none())
    }

    pub fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.browsing = true;
        self.list.0.update(cx, |list, cx| list.focus(window, cx));
        cx.notify();
    }

    /// Only a Markdown text. Lines have keys of their own.
    fn scroll(&mut self, pages: f32, cx: &mut Context<Self>) {
        match &self.shown {
            Some(Shown { body: Body::Lines(Lines { prose: Some((text, _)), .. }), .. }) if !self.source => {
                let list = text.read(cx).list_state().clone();
                list.scroll_by(list.viewport_bounds().size.height * pages);
                cx.notify();
            }
            _ => cx.propagate(),
        }
    }

    fn wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shared.keep_layout(|layout| layout.wrap ^= true, cx);
        if let Some((editing, _)) = &self.editing {
            let wrap = self.shared.layout.get().wrap;
            let editor = editing.read(cx).editor.clone();
            editor.update(cx, |editor, cx| editor.set_soft_wrap(wrap, window, cx));
        }
        cx.notify();
    }

    fn toolbar(&self, shown: &Shown, cx: &mut Context<Self>) -> Div {
        let (at, layout) = (shown_path(&shown.path), self.shared.layout.get());
        let (within, name) = at.rsplit_once('/').unwrap_or(("", &at));
        let lines = if let Body::Lines(lines) = &shown.body { Some(lines) } else { None };
        let editing = self.editor(cx).is_some();
        let is_prose = lines.is_some_and(|lines| lines.prose.is_some()) && !editing;
        let source = is_prose.then(|| {
            parts::icon("source", Lucide::Code, "Show the source").selected(self.source).toggled(self.source).on_click(
                cx.listener(|this, _, _, cx| {
                    this.source ^= true;
                    cx.notify();
                }),
            )
        });
        let wrap = (editing || lines.is_some() && (self.source || !is_prose)).then(|| {
            let button =
                parts::untold("wrap", Lucide::TextWrap, "Wrap long lines").selected(layout.wrap).toggled(layout.wrap);
            parts::keyed(
                button.on_click(cx.listener(|this, _, window, cx| this.wrap(window, cx))),
                "Wrap long lines",
                &Wrap,
                cx,
            )
        });
        let says = if places::has_code() { "Open in VS Code".into() } else { format!("Show in {}", places::FILES) };
        // A program here cannot open what is on another computer.
        let out = self.at.as_ref().and_then(Root::folder).is_some().then(|| {
            parts::icon("open-in", Lucide::ArrowUpRight, says).on_click(cx.listener(|this, _, window, cx| {
                let (Some(Root::Here(folder)), Some((path, line))) = (this.at.clone(), this.wanted.clone()) else {
                    return;
                };
                cx.spawn_in(window, async move |_, cx| {
                    if let Some(file) = cx.background_spawn(async move { find(&folder, &path) }).await {
                        let _ = cx.update(|window, cx| places::open_file(file, line, window, cx));
                    }
                })
                .detach();
            }))
        });
        // A file in which the filter covered something can be changed here only with its values.
        let here = self.at.as_ref().and_then(Root::folder).is_some();
        let can_uncover =
            lines.is_some_and(|lines| lines.can_uncover || here && (self.uncovered || !lines.covers.is_empty()));
        let values = can_uncover.then(|| {
            parts::icon("values", Lucide::Eye, if self.uncovered { "Cover the values" } else { "Show the values" })
                .selected(self.uncovered)
                .toggled(self.uncovered)
                .on_click(cx.listener(|this, _, window, cx| this.uncover(!this.uncovered, window, cx)))
        });
        let wide = self.width >= theme::WITH_FILE_LIST;
        let list = wide.then(|| {
            let says = if layout.file_list { "Hide the list of files" } else { "Show the list of files" };
            parts::icon("file-list", Lucide::ListTree, says)
                .selected(layout.file_list)
                .toggled(layout.file_list)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.browsing = false;
                    this.shared.keep_layout(|layout| layout.file_list ^= true, cx);
                    cx.notify();
                }))
        });
        let back = (!wide)
            .then(|| parts::back("Back to the files", cx.listener(|this, _, window, cx| this.browse(window, cx))))
            .flatten();
        let buttons = h_flex()
            .gap(px(2.))
            .child(self.edit_buttons(cx))
            .children(wrap)
            .children(list)
            .children(values)
            .children(source)
            .children(out);
        let within = h_flex()
            .min_w_0()
            .gap(theme::CLOSE)
            .children(self.unsaved_dot(cx))
            .child(folder(within.into(), cx).flex_shrink(1000.));
        parts::opened(back, name, at.clone(), Some(within.flex_shrink(1000.)), buttons, cx)
    }

    /// The player of the file, which lives only as long as this is asked for with each picture of the window. Another file,
    /// and the same one after it changed, has another player.
    fn player(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Player>> {
        let Some(Shown { path, stamp, body: Body::Plays(file), .. }) = &self.shown else { return None };
        let id = SharedString::from(format!("{path} {stamp:?}"));
        Some(window.use_keyed_state(id, cx, |window, cx| Player::new(file.clone(), window, cx)))
    }

    fn body(
        &self,
        shown: &Shown,
        player: Option<Entity<Player>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match &shown.body {
            Body::Plays(_) => div().size_full().children(player).into_any_element(),
            Body::Nothing(why) => note(None, why.clone(), cx).into_any_element(),
            Body::Lines(_) | Body::Empty { .. } if let Some(editing) = self.editor(cx).cloned() => {
                self.edit_body(&editing, window, cx)
            }
            // A new file opens for writing, and that it is empty is no news to anybody.
            Body::Empty { .. } if self.beginning.is_some() => div().into_any_element(),
            Body::Empty { why, .. } => {
                let empty = div().id("empty").test_support().size_full().child(note(None, why.clone(), cx));
                empty.on_click(cx.listener(Self::edit_on_double_click)).into_any_element()
            }
            Body::Picture(picture) => {
                let picture = img(picture.clone())
                    .max_w_full()
                    .max_h_full()
                    .object_fit(ObjectFit::ScaleDown)
                    .rounded(theme::SURFACE_RADIUS);
                let label = SharedString::from(shown_path(&shown.path));
                div()
                    .id("picture")
                    .role(Role::Image)
                    .aria_label(label)
                    .size_full()
                    .p(theme::APART)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture)
                    .into_any_element()
            }
            Body::Lines(lines) => {
                let body = match &lines.prose {
                    Some((text, words)) if !self.source => {
                        let text = prose(
                            TextView::new(text).scrollable(true),
                            (words, Some(text.clone())),
                            &self.talk,
                            &self.rich,
                            None,
                            cx,
                        );
                        div()
                            .size_full()
                            .px(theme::APART)
                            .pt(theme::TIGHT)
                            .text_size(theme::READING)
                            .line_height(relative(theme::READING_LINES))
                            .child(text)
                            .into_any_element()
                    }
                    _ => self
                        .lines(lines, window, cx)
                        .on_click(cx.listener(Self::edit_on_double_click))
                        .into_any_element(),
                };
                let cut = lines.cut.then(|| {
                    strip(IconName::Info, "This file is too large to show completely. The rest is left out.".into(), cx)
                });
                v_flex().size_full().children(cut).child(div().flex_1().min_h_0().child(body)).into_any_element()
            }
        }
    }

    fn edit_on_double_click(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.click_count() == 2 {
            self.begin_edit(window, cx);
        }
    }

    fn lines(&self, lines: &Lines, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let focused = lines.diff.focus_handle(cx).is_focused(window) && window.last_input_was_keyboard();
        let size = cx.theme().mono_font_size;
        let rem = window.rem_size();
        let wrap = self.shared.layout.get().wrap;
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
            .gutter_markers(
                covers
                    .iter()
                    .enumerate()
                    .map(|(ix, cover)| DiffGutterMarker::new(("line", ix), cover.at.clone()))
                    .collect::<Vec<_>>(),
            )
            .render_gutter_marker(move |marker, window, cx| {
                let cover = covers.iter().find(|cover| cover.at == *marker.position());
                let bars = cover.map(|cover| cover.bars(size, wrap.then_some(room), window, cx)).unwrap_or_default();
                div()
                    .relative()
                    .size_full()
                    .child(div().absolute().top_0().left_full().h_full().ml(rems(0.5)).children(bars))
            });
        let ring = cx.theme().ring;
        div()
            .id("lines")
            .relative()
            .size_full()
            .child(diff)
            .when(focused, |d| d.child(div().absolute().inset_0().border_1().border_color(ring)))
    }
}

/// Stands for a file whose values can be seen.
struct Uncovered;

impl Render for FilesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = v_flex().size_full().text_color(cx.theme().foreground);
        let page = parts::measured(page, self.width, cx, |this, width, _| this.width = width);
        if self.width == px(0.) {
            return page;
        }
        if let Some(skill) = &self.skill {
            return page.child(self.rich.card.clone()).child(self.skill_page(skill, cx));
        }
        if self.in_place() {
            return page.child(self.tree(window, cx));
        }
        if self.uncovered {
            // It is gone once this no longer draws the file, whatever stands in its place.
            let view = cx.weak_entity();
            window.use_keyed_state("uncovered", cx, |window, cx: &mut Context<Uncovered>| {
                let covers = move |_: &mut Uncovered, window: &mut Window, cx: &mut App| {
                    let _ = view.update(cx, |this, cx| this.uncover(false, window, cx));
                };
                cx.on_release_in(window, covers).detach();
                Uncovered
            });
        }
        let side = self.beside().then(|| {
            div()
                .flex_none()
                .w(theme::FILE_LIST)
                .h_full()
                .border_l_1()
                .border_color(cx.theme().border)
                .child(self.tree(window, cx))
        });
        let file = v_flex()
            .id("file")
            // Its letters would never reach the editor.
            .when(self.editor(cx).is_none(), |d| d.key_context("ChangedLines"))
            .relative()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PageUp, _, cx| this.scroll(-PAGE, cx)))
            .on_action(cx.listener(|this, _: &PageDown, _, cx| this.scroll(PAGE, cx)))
            .flex_1()
            .min_w_0()
            .h_full()
            .on_action(cx.listener(|this, _: &FindFile, window, cx| this.browse(window, cx)))
            .on_action(cx.listener(|this, _: &Wrap, window, cx| this.wrap(window, cx)))
            .on_action(cx.listener(|this, _: &EditFile, window, cx| this.begin_edit(window, cx)))
            .when(self.width < theme::WITH_FILE_LIST, |d| {
                d.on_action(cx.listener(|this, _: &Back, window, cx| this.browse(window, cx)))
            });
        let player = self.player(window, cx);
        let file = file.when_some(player.clone(), |d, player| {
            d.on_key_down(cx.listener(move |this, event, window, cx| {
                if this.focus.is_focused(window) {
                    player.update(cx, |player, cx| {
                        player.arrow(event, window, cx);
                        player.space(event, window, cx);
                    });
                }
            }))
        });
        let refused = self.refused.clone().map(|why| strip(IconName::Info, why, cx));
        let file = match &self.shown {
            Some(shown) => file.child(self.toolbar(shown, cx)).children(refused).child({
                let body = self.body(shown, player, window, cx);
                self.under_cards(body, window, cx)
            }),
            None if self.wanted.is_none() => file.child(note(None, "No file is open.", cx)),
            None => file,
        };
        let file = file.children(parts::ringed(&self.focus, window, cx));
        page.child(self.rich.card.clone()).child(h_flex().items_start().flex_1().min_h_0().child(file).children(side))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn another_folder_does_not_say_that_files_are_missing(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-full-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let empty = root.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        view.update_in(cx, |view, window, cx| {
            view.full = true;
            view.show(Some(Root::Here(empty)), "session:a", window, cx);
            view.refresh(window, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| assert!(view.listed == Some(Ok(())) && !view.full));
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    #[gpui_kit::test]
    fn an_empty_folder_that_the_person_made_goes_when_an_agent_deletes_it(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-made-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let shop = root.join("shop");
        std::fs::create_dir_all(shop.join("drafts")).unwrap();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        let listed = |cx: &mut VisualTestContext| {
            view.update_in(cx, |view, window, cx| view.refresh(window, cx));
            cx.run_until_parked();
            view.read_with(cx, |view, _| view.made.clone())
        };
        view.update_in(cx, |view, window, cx| {
            view.show(Some(Root::Here(shop.clone())), "session:a", window, cx);
            view.keep_made("drafts".into());
        });
        assert_eq!(listed(cx), ["drafts"]);
        std::fs::remove_dir(shop.join("drafts")).unwrap();
        assert!(listed(cx).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    /// Draws the player alone, and knows the last one.
    struct Page(Entity<FilesView>, Option<WeakEntity<Player>>);

    impl Render for Page {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let player = self.0.update(cx, |files, cx| files.player(window, cx));
            self.1 = player.as_ref().map(Entity::downgrade);
            div().children(player)
        }
    }

    #[gpui_kit::test]
    fn a_player_is_gone_once_another_file_or_none_is_shown(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-player-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            Page(cx.new(|cx| FilesView::new(shared, talk, window, cx)), None)
        });
        let mut show = |path: Option<&str>| {
            page.update(cx, |page, cx| {
                page.0.update(cx, |files, _| {
                    let shown = |path: &str| Shown {
                        path: path.into(),
                        stamp: None,
                        uncovered: false,
                        body: Body::Plays(root.join(path)),
                    };
                    files.shown = path.map(shown);
                });
                cx.notify();
            });
            cx.run_until_parked();
            page.read_with(cx, |page, _| page.1.clone())
        };
        let first = show(Some("a.mp4")).unwrap();
        assert!(first.upgrade().is_some());
        let second = show(Some("b.mp3")).unwrap();
        assert!(first.upgrade().is_none() && second.upgrade().is_some());
        assert!(show(None).is_none() && second.upgrade().is_none());
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    struct Front(Entity<FilesView>, bool);

    impl Render for Front {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().children(self.1.then(|| self.0.clone()))
        }
    }

    #[gpui_kit::test]
    fn the_values_of_a_file_are_covered_again_once_it_is_out_of_sight(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-values-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".env"), "PORT=3000\n").unwrap();
        cx.update(gpui_kit::init);
        let (page, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            Front(cx.new(|cx| FilesView::new(shared, talk, window, cx)), true)
        });
        let files = page.read_with(cx, |page, _| page.0.clone());
        let covers = |cx: &mut VisualTestContext| {
            for _ in 0..3 {
                cx.run_until_parked();
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.update(|_, _| ());
            }
            files.read_with(cx, |files, _| match &files.shown {
                Some(Shown { body: Body::Lines(lines), uncovered, .. }) => Some((lines.covers.len(), *uncovered)),
                _ => None,
            })
        };
        files.update_in(cx, |files, window, cx| {
            files.width = px(900.); // It is measured with the next frame, which never comes in a test.
            files.show(Some(Root::Here(folder)), "session:a", window, cx);
            files.refresh(window, cx);
            files.open(".env".into(), None, window, cx);
        });
        assert_eq!(covers(cx), Some((1, false)));
        files.update_in(cx, |files, window, cx| files.uncover(true, window, cx));
        assert_eq!(covers(cx), Some((0, true)));
        page.update(cx, |page, cx| {
            page.1 = false;
            cx.notify();
        });
        assert_eq!(covers(cx), Some((1, false)));
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    /// A folder with a file, and the view on it.
    fn with_a_file<'a>(
        name: &str,
        cx: &'a mut TestAppContext,
    ) -> (std::path::PathBuf, Entity<FilesView>, &'a mut VisualTestContext) {
        let root = std::env::temp_dir().join(format!("agentmind-skill-{name}-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("cart.txt"), "one\n").unwrap();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        view.update_in(cx, |view, window, cx| view.show(Some(Root::Here(folder)), "session:a", window, cx));
        (root, view, cx)
    }

    fn open_skill(view: &Entity<FilesView>, cx: &mut VisualTestContext) {
        view.update_in(cx, |view, window, cx| {
            view.open_skill("deploy".into(), || Ok(Some(("deploy/SKILL.md".into(), "Ship it".into()))), window, cx)
        });
    }

    fn skill_read(view: &Entity<FilesView>, cx: &mut VisualTestContext) -> bool {
        view.read_with(cx, |view, _| view.skill.as_ref().is_some_and(|skill| matches!(skill.text, Some(Ok(_)))))
    }

    #[gpui_kit::test]
    fn a_skill_clicked_while_a_file_is_open_is_read(cx: &mut TestAppContext) {
        let (root, view, cx) = with_a_file("clicked", cx);
        view.update_in(cx, |view, window, cx| view.open("cart.txt".into(), None, window, cx));
        cx.run_until_parked();
        // As the click does: the skill, then the files again.
        open_skill(&view, cx);
        view.update_in(cx, |view, window, cx| view.refresh(window, cx));
        cx.run_until_parked();
        assert!(skill_read(&view, cx));
        let _ = std::fs::remove_dir_all(root);
    }

    #[gpui_kit::test]
    fn a_refresh_while_a_skill_is_read_keeps_it(cx: &mut TestAppContext) {
        let (root, view, cx) = with_a_file("refresh", cx);
        view.update_in(cx, |view, window, cx| view.open("cart.txt".into(), None, window, cx));
        cx.run_until_parked();
        open_skill(&view, cx);
        // An agent changes the open file meanwhile.
        std::fs::write(root.join("shop/cart.txt"), "two\n").unwrap();
        view.update_in(cx, |view, window, cx| view.refresh(window, cx));
        cx.run_until_parked();
        assert!(skill_read(&view, cx));
        let _ = std::fs::remove_dir_all(root);
    }

    #[gpui_kit::test]
    fn a_file_that_was_being_read_stands_there_after_a_skill(cx: &mut TestAppContext) {
        let (root, view, cx) = with_a_file("back", cx);
        view.update_in(cx, |view, window, cx| view.open("cart.txt".into(), None, window, cx));
        open_skill(&view, cx);
        cx.run_until_parked();
        view.update_in(cx, |view, window, cx| {
            view.skill = None;
            view.refresh(window, cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            assert_eq!(view.shown.as_ref().map(|shown| shown.path.as_str()), Some("cart.txt"));
        });
        let _ = std::fs::remove_dir_all(root);
    }
}
