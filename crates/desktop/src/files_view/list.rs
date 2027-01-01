use super::FilesView;
use super::edit::after;
use super::menu::{self, NEW, Of, folder_at};
use super::moving::{Dragged, ring};
use super::name::{FIELD, Naming, What};
use crate::changes_view::{self, leave_files, note};
use crate::theme;
use crate::ui::files;
use crate::ui::parts::{Toast, Tone};
use crate::ui::popup::{At, place, with_menu};
use crate::ui::{Delete, Rename, parts};
use agentmind_desktop::app::GONE;
use agentmind_desktop::files::{Root, kind};
use agentmind_desktop::tree::{Tree, above};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::ElementExt as _;
use gpui_kit::base::actions::Cancel;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{self, Copy, Cut, DeleteToBeginningOfLine, DeleteToPreviousWordStart, Paste};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, h_flex, tooltip::Tooltip, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

impl FilesView {
    pub(super) fn new_list(window: &mut Window, cx: &mut Context<Self>) -> (Entity<ListState<Rows>>, Subscription) {
        let view = cx.weak_entity();
        let list = cx.new(|cx| {
            let rows = Rows { view: Some(view), ..Rows::default() };
            ListState::new(rows, window, cx).searchable(true)
        });
        let chosen = cx.subscribe_in(&list, window, |this, list, event: &ListEvent, window, cx| match event {
            ListEvent::Select(_) => this.coming = None,
            ListEvent::Confirm(at) => {
                this.coming = None;
                let file = list.update(cx, |list, cx| {
                    cx.notify();
                    list.delegate_mut().choose(*at)
                });
                if let Some(path) = file {
                    let twice = list.read(cx).delegate().twice.get();
                    // After one click beside the file, as in VS Code, F2, Delete and the keys of the clipboard still
                    // mean the row. Enter and a double click go on into the file.
                    if this.beside() && !twice && !window.last_input_was_keyboard() {
                        list.update(cx, |list, cx| list.focus(window, cx));
                    } else {
                        this.focus.focus(window, cx);
                    }
                    this.open(path, None, window, cx);
                } else if this.unread(cx) {
                    this.refresh(window, cx);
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
        // The buttons in the row of the filter give way to what is typed there.
        let changed = cx.observe(&list, |_, _, cx| cx.notify());
        (list, Subscription::join(chosen, changed))
    }

    /// New file, New folder and Collapse all, in the row of the filter. What is new goes where the chosen row is.
    fn tree_buttons(&self, cx: &mut Context<Self>) -> Div {
        let why = self.refuses_writing();
        let small = |button: Button| button.size(theme::SMALL_BUTTON);
        let new = NEW.map(|(name, folder, icon)| {
            small(parts::untold(name, icon, name))
                .tooltip(why.clone().unwrap_or_else(|| name.into()))
                .disabled(why.is_some())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let within = this.chosen(cx).map(|(of, path, _)| folder_at(of, &path).to_string());
                    this.begin(What::New { within: within.unwrap_or_default(), folder }, window, cx);
                }))
        });
        let collapse = small(parts::icon("collapse-all", Lucide::ChevronsDownUp, "Collapse all"))
            .on_click(cx.listener(|this, _, window, cx| this.change_rows(window, cx, |rows, _| rows.collapse_all())));
        h_flex().absolute().top(px(1.)).right(theme::TIGHT).children(new).child(collapse)
    }

    pub(super) fn tree(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match &self.listed {
            None => parts::shape("files", window, cx, |cx| {
                let row =
                    |width: f32| h_flex().h(theme::FILE_ROW).px(theme::APART).child(parts::bar(relative(width), cx));
                v_flex()
                    .id("reading")
                    .role(Role::Status)
                    .aria_label("Reading the files")
                    .pt(theme::BUTTON)
                    .children([0.4, 0.55, 0.35, 0.6, 0.45].map(row))
                    .into_any_element()
            }),
            Some(Err(why)) if why.ends_with(GONE) => {
                note(None, "This session's folder is gone.", cx).into_any_element()
            }
            Some(Err(why)) => {
                // Another device says why in a whole sentence, such as that it has to be updated.
                let here = self.at.as_ref().and_then(Root::folder).is_some();
                note(here.then_some("The files cannot be read"), why.clone(), cx).into_any_element()
            }
            Some(Ok(())) => {
                let list = &self.list.0;
                let view = cx.weak_entity();
                let full = self.full.then(|| {
                    let words = format!(
                        "Only the first {} files",
                        agentmind_desktop::words::number(list.read(cx).delegate().tree.paths.len())
                    );
                    div()
                        .flex_none()
                        .px(theme::APART)
                        .py(theme::CLOSE)
                        .text_size(theme::SMALL)
                        .text_color(cx.theme().muted_foreground)
                        .child(words)
                });
                let fades = parts::fades(list.read(cx).scroll_handle(), cx.theme().title_bar, px(0.));
                // A row of the list is cut off at its own edges, so the reason is drawn over the rows from here.
                let why = list.read(cx).delegate().said().map(|(why, at)| {
                    let said = div()
                        .max_w(theme::FILE_LIST)
                        .px(theme::CLOSE)
                        .py(theme::TIGHT)
                        .rounded(theme::SURFACE_RADIUS)
                        .border_1()
                        .border_color(cx.theme().border)
                        .bg(cx.theme().popover)
                        .text_size(theme::SMALL)
                        .text_color(theme::danger(cx.theme()))
                        .child(why);
                    let place = anchored()
                        .position(point(at.left(), at.bottom() + theme::TIGHT))
                        .snap_to_window_with_margin(theme::CLOSE);
                    div().absolute().child(deferred(place.child(said)))
                });
                let takes = cx.has_active_drag() && list.read(cx).delegate().over.as_deref() == Some("");
                let buttons = (!list.read(cx).delegate().filtered()).then(|| self.tree_buttons(cx));
                let list = List::new(list).p(theme::ROW_SIDE).search_placeholder("Filter files");
                // The ground below the rows stands for the folder of the session itself.
                let ground = with_menu(
                    leave_files(div().relative().flex_1().min_h_0()).id("ground"),
                    "Files",
                    None,
                    move |cx| menu::rows(&view, Of::Ground, "", cx),
                );
                let ground = ground
                    .on_drag_move(cx.listener(|this, event: &DragMoveEvent<Dragged>, window, cx| {
                        let from = event.drag(cx).path.clone();
                        this.drag_over(&from, event.event.position, window, cx);
                    }))
                    .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                        this.dropped(&dragged.path, window.mouse_position(), window, cx);
                    }))
                    .children(takes.then(|| ring(cx)));
                v_flex()
                    .size_full()
                    .key_context("FileTree")
                    // The field of the filter has the keyboard while nobody types in it, and would take these keys.
                    .capture_action(cx.listener(|this, _: &Copy, window, cx| this.take_chosen(false, window, cx)))
                    .capture_action(cx.listener(|this, _: &Cut, window, cx| this.take_chosen(true, window, cx)))
                    .capture_action(cx.listener(|this, _: &Paste, window, cx| this.paste_at_chosen(window, cx)))
                    .capture_action(cx.listener(|this, _: &input::Delete, window, cx| this.trash_by_key(window, cx)))
                    // Cmd+Backspace in a field on a Mac, and Ctrl+Backspace elsewhere.
                    .capture_action(
                        cx.listener(|this, _: &DeleteToBeginningOfLine, window, cx| this.trash_by_key(window, cx)),
                    )
                    .capture_action(cx.listener(|this, _: &DeleteToPreviousWordStart, window, cx| {
                        if cfg!(not(target_os = "macos")) {
                            this.trash_by_key(window, cx);
                        }
                    }))
                    .capture_action(cx.listener(|this, _: &Cancel, _, cx| {
                        if this.let_go(cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .on_action(cx.listener(|this, _: &Rename, window, cx| this.rename_chosen(window, cx)))
                    .on_action(cx.listener(|this, _: &Delete, window, cx| this.trash_chosen(window, cx)))
                    .on_action(cx.listener(|this, _: &ShowContextMenu, window, cx| this.menu_of_chosen(window, cx)))
                    .child(ground.child(list).children(buttons).child(fades).children(why))
                    .children(full)
                    .into_any_element()
            }
        }
    }
}

/// The rows of the tree, or the files that fit what was typed.
#[derive(Default)]
pub(super) struct Rows {
    pub(super) tree: Arc<Tree>,
    open: HashSet<String>,
    pub(super) rows: Vec<usize>,
    query: String,
    /// The file that is open.
    pub(super) marked: Option<String>,
    /// The row that was chosen, and its path, because rows come and go above it.
    selected: Option<(IndexPath, String)>,
    /// None only until the list was built.
    pub(super) view: Option<WeakEntity<FilesView>>,
    pub(super) naming: Option<Naming>,
    /// The folder that what is dragged would go into, empty for the top one.
    pub(super) over: Option<String>,
    /// What was cut, which is dimmed with all below it until it is pasted.
    pub(super) cut: Option<String>,
    /// Where the row that the keyboard is on was drawn, for a menu that a key opens.
    chosen: Rc<Cell<Bounds<Pixels>>>,
    /// Where the field of a name was drawn, for the reason below it.
    pub(super) spot: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the last press on a row was the second of a double click. The kit confirms each click alike, and its
    /// events can come after both presses.
    twice: Cell<bool>,
}

impl Rows {
    pub(super) fn fill(&mut self, cx: &mut Context<ListState<Self>>) -> Task<()> {
        if self.query.is_empty() {
            self.rows = self.tree.rows(&self.open);
            self.put_field();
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
                    rows.put_field();
                    cx.notify();
                }
            });
        })
    }

    /// The field for a new name stands as the first row in the folder that the new file goes in, and while files are
    /// filtered it stands above them all.
    fn put_field(&mut self) {
        let Some(What::New { within, .. }) = self.naming.as_ref().map(|naming| naming.what.clone()) else { return };
        let is = |ix: &usize| self.tree.nodes.get(*ix).is_some_and(|node| node.path == within);
        let at = match within.is_empty() || self.filtered() {
            true => Some(0),
            false => self.rows.iter().position(is).map(|at| at + 1),
        };
        // The folder it goes in is not among the rows, so only the person's own field would stand anywhere.
        if let Some(at) = at {
            self.rows.insert(at, FIELD);
        }
    }

    /// The files that fit what was typed stand there, in no folders.
    pub(super) fn filtered(&self) -> bool {
        !self.query.is_empty()
    }

    /// Opens or closes a folder. For a file it gives the path.
    fn choose(&mut self, at: IndexPath) -> Option<String> {
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        if !node.folder() {
            return Some(node.path.clone());
        }
        if !self.open.remove(&node.path) {
            self.open.insert(node.path.clone());
        }
        self.rows = self.tree.rows(&self.open);
        self.put_field();
        None
    }

    /// The row that a key works on: the one the keyboard is on, or else the file that is open.
    pub(super) fn chosen(&self) -> Option<(Of, String, Point<Pixels>)> {
        let selected = self.selected.as_ref().and_then(|(_, path)| self.place(path));
        let at = selected.or_else(|| self.place(self.marked.as_ref()?))?;
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        Some((Of::from(node), node.path.clone(), self.chosen.get().bottom_left()))
    }

    /// Every folder below this one, and the one itself.
    pub(super) fn open_below(&mut self, path: &str) {
        let below = self
            .tree
            .nodes
            .iter()
            .filter(|node| node.folder())
            .filter(|node| path.is_empty() || node.path == *path || node.path.starts_with(&format!("{path}/")));
        let below: Vec<String> = below.map(|node| node.path.clone()).collect();
        self.open.extend(below);
        self.rows = self.tree.rows(&self.open);
        self.put_field();
    }

    pub(super) fn collapse_all(&mut self) {
        self.open.clear();
        self.rows = self.tree.rows(&self.open);
        self.put_field();
    }

    pub(super) fn open_row(&mut self, path: &str) {
        self.open.insert(path.into());
        self.open.extend(above(path).map(String::from));
        self.rows = self.tree.rows(&self.open);
        self.put_field();
    }

    /// A folder that was open is so under its new name.
    pub(super) fn moved(&mut self, from: &str, to: &str) {
        self.open = self.open.drain().map(|path| after(&path, from, to).unwrap_or(path)).collect();
    }

    pub(super) fn is_open(&self, folder: &str) -> bool {
        self.open.contains(folder)
    }

    fn folder_icon(&self, path: &str) -> Icon {
        match self.open.contains(path) {
            true => Icon::new(IconName::ChevronDown),
            false => Icon::new(IconName::ChevronRight),
        }
    }

    /// The icon of the row that is renamed, so that it looks as it did.
    pub(super) fn icon_of(&self, path: &str) -> Icon {
        let node = self.tree.nodes.iter().find(|node| node.path == *path);
        match node.is_some_and(|node| node.folder()) {
            true => self.folder_icon(path),
            false => files::icon(kind(path.rsplit('/').next().unwrap_or(path))),
        }
    }

    /// Where the field for a new name stands.
    pub(super) fn field_at(&self) -> Option<IndexPath> {
        self.rows.iter().position(|ix| *ix == FIELD).map(IndexPath::new)
    }

    /// What the next list has to say of the ignored folders.
    pub(super) fn to_read(&self) -> Vec<String> {
        self.tree.to_read(&self.open)
    }

    fn open_above(&mut self, path: &str, cx: &mut Context<ListState<Self>>) {
        self.open.extend(above(path).map(String::from));
        if self.query.is_empty() {
            self.fill(cx).detach();
        }
    }

    /// None for a path whose row is not among them now.
    fn place(&self, path: &str) -> Option<IndexPath> {
        // The row with the field of a name is no node.
        let is = |ix: &usize| self.tree.nodes.get(*ix).is_some_and(|node| node.path == path);
        self.rows.iter().position(is).map(IndexPath::new)
    }

    /// After rows came or went: the one that was chosen stays chosen where it stands now.
    pub(super) fn choose_again(list: &mut ListState<Self>, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let rows = list.delegate();
        let at = rows.selected.as_ref().and_then(|(_, path)| rows.place(path));
        list.set_selected_index(at, window, cx);
    }
}

impl ListDelegate for Rows {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut Context<ListState<Self>>) -> Task<()> {
        self.query = query.trim().into();
        if self.filtered() {
            return self.fill(cx);
        }
        self.fill(cx).detach();
        // The kit chooses the first row after this, which in the tree is one that nobody chose.
        cx.spawn_in(window, async move |list, cx| {
            let _ = list.update_in(cx, |list, window, cx| {
                list.set_selected_index(None, window, cx);
            });
        })
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn render_item(
        &mut self,
        at: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let item = ListItem::new(at)
            .h(theme::FILE_ROW)
            .py_0()
            .px_0()
            .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
            .text_size(theme::BODY);
        if self.rows.get(at.row) == Some(&FIELD) {
            // All rows of the list are as high as the first one, so the reason stands over the next one.
            return Some(item.child(self.field(cx)?));
        }
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        // While a menu stands open, the name of the row below the pointer would lie over its rows.
        let shut = place(cx).read(cx).is_open();
        let ((within, name), theme) = (node.parts(), cx.theme());
        let label = SharedString::from(node.path.clone());
        let quiet = theme.muted_foreground;
        let flat = !self.query.is_empty();
        let (icon, of) = match node.folder() {
            true => (self.folder_icon(&node.path), Of::Folder),
            false => (files::icon(kind(name)), Of::File),
        };
        let renaming = matches!(&self.naming, Some(Naming { what: What::Rename { path }, .. }) if *path == node.path);
        if renaming {
            return Some(item.child(self.field(cx)?));
        }
        let takes = cx.has_active_drag() && self.over.as_ref() == Some(&node.path);
        let cut = self.cut.as_ref().is_some_and(|cut| after(&node.path, cut, "").is_some());
        let (path, folder) = (node.path.clone(), node.folder());
        let content = h_flex()
            .id("file")
            .when(!shut, |d| d.tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx)))
            .relative()
            .w_full()
            .h(theme::FILE_ROW)
            .min_w_0()
            .gap(theme::CLOSE)
            .when(cut, |d| d.opacity(0.5))
            .pr(theme::CLOSE)
            .pl(theme::CLOSE + if flat { px(0.) } else { theme::APART * node.depth as f32 })
            .children(takes.then(|| ring(cx)))
            .when(!flat, |d| {
                let list = cx.weak_entity();
                d.on_drag(Dragged { path, folder, at: Point::default() }, move |dragged, at, _, cx| {
                    // An earlier one can have ended outside of the tree.
                    let _ = list.update(cx, |list, _| list.delegate_mut().over = None);
                    cx.new(|_| Dragged { at, ..dragged.clone() })
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|list, event: &MouseDownEvent, _, _| list.delegate().twice.set(event.click_count >= 2)),
            )
            .child(icon.with_size(theme::SMALL_ICON).flex_none().text_color(quiet))
            .child(div().min_w_0().truncate().when(node.ignored, |d| d.text_color(quiet)).child(name.to_string()))
            .when(flat, |d| d.child(changes_view::folder(within.into(), cx).flex_shrink(1000.)));
        let (view, path) = (self.view.clone(), node.path.clone());
        let content = with_menu(content, if of == Of::Folder { "Folder" } else { "File" }, None, move |cx| {
            view.as_ref().map_or_else(Vec::new, |view| menu::rows(view, of, &path, cx))
        });
        let marked = self.marked.as_ref() == Some(&node.path);
        let item = if marked { item.bg(theme.sidebar_accent) } else { item };
        // What a click chose would look like a second marked file.
        let on = self.selected.as_ref().is_some_and(|(row, _)| *row == at);
        let chosen = on && window.last_input_was_keyboard();
        let place = self.chosen.clone();
        let content = content
            .when(on || marked && self.selected.is_none(), |d| d.on_prepaint(move |bounds, _, _| place.set(bounds)));
        Some(item.selected(chosen).child(content))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        if self.rows.get(at.row) == Some(&FIELD) {
            return Some("Name".into());
        }
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        let state = if !node.folder() {
            ""
        } else if self.open.contains(&node.path) {
            ", open folder"
        } else {
            ", closed folder"
        };
        let ignored = if node.ignored { ", ignored" } else { "" };
        Some(format!("{}{state}{ignored}", node.path).into())
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        let words = if self.query.is_empty() { "This folder is empty." } else { "No file has this in its name." };
        div().p(theme::NEAR).text_size(theme::BODY).text_color(cx.theme().muted_foreground).child(words)
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        let path = |at: IndexPath| Some(self.tree.nodes.get(*self.rows.get(at.row)?)?.path.clone());
        self.selected = at.and_then(|at| Some((at, path(at)?)));
        cx.notify();
    }
}

impl FilesView {
    /// The keys work on the row that the keyboard is on, or else on the file that is open.
    fn chosen(&self, cx: &App) -> Option<(Of, String, Point<Pixels>)> {
        self.list.0.read(cx).delegate().chosen()
    }

    pub(super) fn rename_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, path, _)) = self.chosen(cx) else { return cx.propagate() };
        self.begin(What::Rename { path }, window, cx);
    }

    pub(super) fn trash_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((of, path, _)) = self.chosen(cx) else { return cx.propagate() };
        if let Some(why) = self.refuses_writing() {
            return Toast::new("files", Tone::Bad, "This session cannot be changed").about(why).show(window, cx);
        }
        self.trash(path, of == Of::Folder, window, cx);
    }

    /// Whether the keys mean the rows, and not a name or a filter that is being typed.
    fn keys_mean_rows(&self, cx: &App) -> bool {
        let rows = self.list.0.read(cx).delegate();
        rows.naming.is_none() && !rows.filtered()
    }

    /// Only for a row that the person chose since they typed: who empties the filter with these keys and presses once
    /// more must not lose the file that is open.
    fn trash_by_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.keys_mean_rows(cx) && self.list.0.read(cx).delegate().selected.is_some() {
            cx.stop_propagation();
            self.trash_chosen(window, cx);
        }
    }

    fn take_chosen(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, path, _)) = self.chosen(cx).filter(|_| self.keys_mean_rows(cx)) else { return };
        cx.stop_propagation();
        self.take(path, cut, window, cx);
    }

    fn paste_at_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keys_mean_rows(cx) || !self.holds_taken(cx) {
            return;
        }
        cx.stop_propagation();
        let (of, path) = self.chosen(cx).map_or((Of::Ground, String::new()), |(of, path, _)| (of, path));
        self.paste(of, &path, window, cx);
    }

    /// The menu key and Ctrl+Enter open the menu of that row where it stands.
    pub(super) fn menu_of_chosen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((of, path, place_of)) = self.chosen(cx) else { return cx.propagate() };
        let rows = menu::rows(&cx.weak_entity(), of, &path, cx);
        let (at, owner) = (place(cx), cx.new(|_| ()));
        let name = if of == Of::Folder { "Folder" } else { "File" };
        At::show(&at, place_of, name, &owner, move |_, _| rows.clone(), window, cx);
    }

    pub(super) fn change_rows(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Rows, &mut Context<ListState<Rows>>),
    ) {
        self.list.0.update(cx, |list, cx| {
            change(list.delegate_mut(), cx);
            Rows::choose_again(list, window, cx);
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn scroll_to_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.0.update(cx, |list, cx| {
            if let Some(at) = list.delegate().field_at() {
                list.scroll_to_item(at, ScrollStrategy::Nearest, window, cx);
            }
        });
    }

    /// The folders above this path open, and its row is chosen and comes into sight, now or once the tree has it. The
    /// keyboard stays where it is.
    pub(super) fn point_at(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.change_rows(window, cx, |rows, cx| rows.open_above(path, cx));
        self.coming = Some(path.into());
        self.look_for_row(window, cx);
    }

    pub(super) fn look_for_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = &self.coming else { return };
        let there = self.list.0.update(cx, |list, cx| {
            let Some(at) = list.delegate().place(path) else { return false };
            list.set_selected_index(Some(at), window, cx);
            list.scroll_to_item(at, ScrollStrategy::Nearest, window, cx);
            true
        });
        if there {
            self.coming = None;
        }
    }
}

#[cfg(test)]
mod tests;
