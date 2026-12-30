use super::FilesView;
use crate::changes_view::{folder, leave_files, note};
use crate::theme;
use crate::ui::files;
use crate::ui::parts;
use agentmind_desktop::app::GONE;
use agentmind_desktop::files::{Root, kind};
use agentmind_desktop::tree::{Tree, above};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _, h_flex, tooltip::Tooltip, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::Arc;

impl FilesView {
    pub(super) fn new_list(window: &mut Window, cx: &mut Context<Self>) -> (Entity<ListState<Rows>>, Subscription) {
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
        (list, chosen)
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
                let list = List::new(list).p(theme::ROW_SIDE).search_placeholder("Filter files");
                v_flex()
                    .size_full()
                    .child(leave_files(div().relative().flex_1().min_h_0()).child(list).child(fades))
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
    rows: Vec<usize>,
    query: String,
    marked: Option<String>,
    selected: Option<IndexPath>,
}

impl Rows {
    pub(super) fn fill(&mut self, cx: &mut Context<ListState<Self>>) -> Task<()> {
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
        None
    }

    /// What the next list has to say of the ignored folders.
    pub(super) fn to_read(&self) -> Vec<String> {
        self.tree.to_read(&self.open)
    }

    pub(super) fn mark(&mut self, path: &str, cx: &mut Context<ListState<Self>>) -> Option<IndexPath> {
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

    fn render_item(
        &mut self,
        at: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let node = self.tree.nodes.get(*self.rows.get(at.row)?)?;
        let ((within, name), theme) = (node.parts(), cx.theme());
        let label = SharedString::from(node.path.clone());
        let quiet = theme.muted_foreground;
        let flat = !self.query.is_empty();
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
            .child(div().min_w_0().truncate().when(node.ignored, |d| d.text_color(quiet)).child(name.to_string()))
            .when(flat, |d| d.child(folder(within.into(), cx).flex_shrink(1000.)));
        let item = ListItem::new(at)
            .h(theme::FILE_ROW)
            .py_0()
            .px(theme::CLOSE)
            .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
            .text_size(theme::BODY);
        let item = if self.marked.as_ref() == Some(&node.path) { item.bg(theme.sidebar_accent) } else { item };
        // What a click chose would look like a second marked file.
        Some(item.selected(self.selected == Some(at) && window.last_input_was_keyboard()).child(content))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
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
        self.selected = at;
        cx.notify();
    }
}
