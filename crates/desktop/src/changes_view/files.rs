//! The list of changed files with a field to search in it: beside the lines, or in a menu to jump to one.

use super::drawn::about;
use super::read::Shown;
use super::{counts, folder};
use crate::theme;
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, h_flex, tooltip::Tooltip};
use gpui_kit::*;
use std::rc::Rc;

pub struct Files {
    /// How high a row is.
    height: Pixels,
    shown: Rc<Shown>,
    found: Vec<usize>,
    selected: Option<IndexPath>,
    query: String,
    /// The file whose lines are read now.
    marked: Option<SharedString>,
}

impl Files {
    pub fn new(shown: Rc<Shown>, height: Pixels) -> Self {
        Self {
            height,
            found: (0..shown.files.len()).collect(),
            shown,
            selected: None,
            query: String::new(),
            marked: None,
        }
    }

    /// The files were read again. The search stays.
    pub fn show(&mut self, shown: &Rc<Shown>) {
        if !Rc::ptr_eq(&self.shown, shown) {
            self.shown = shown.clone();
            self.find();
        }
    }

    /// Marks the file that is read. Says where it is when that is new.
    pub fn mark(&mut self, path: Option<SharedString>) -> Option<IndexPath> {
        if self.marked == path {
            return None;
        }
        self.marked = path;
        let row = |ix: &usize| Some(self.shown.files[*ix].diff.path()) == self.marked.as_ref();
        self.found.iter().position(row).map(IndexPath::new)
    }

    fn find(&mut self) {
        let fits = |ix: &usize| {
            let path = self.shown.files[*ix].row.path().to_lowercase();
            self.query.split_whitespace().all(|word| path.contains(word))
        };
        self.found = (0..self.shown.files.len()).filter(fits).collect();
    }

    /// The name a diff has for the file in this row.
    pub fn path(&self, at: IndexPath) -> Option<SharedString> {
        Some(self.shown.files.get(*self.found.get(at.row)?)?.diff.path().clone())
    }
}

impl ListDelegate for Files {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, _: &mut Context<ListState<Self>>) -> Task<()> {
        self.query = query.to_lowercase();
        self.find();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let file = self.shown.files.get(*self.found.get(at.row)?)?;
        let (row, marked) = (&file.row, self.marked.as_ref() == Some(file.diff.path()));
        let label = SharedString::from(row.label());
        let content = h_flex().id("file").tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx));
        let content = content
            .w_full()
            .min_w_0()
            .gap(theme::CLOSE)
            .child(about(row, cx).child(folder(row.folder.clone(), cx)))
            .child(counts(row.file.added as usize, row.file.removed as usize, cx));
        let item = ListItem::new(at)
            .h(self.height)
            .py_0()
            .px(theme::CLOSE)
            .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
            .text_size(theme::BODY);
        let item = if marked { item.bg(cx.theme().sidebar_accent) } else { item };
        Some(item.selected(self.selected == Some(at)).child(content))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        Some(self.shown.files.get(*self.found.get(at.row)?)?.row.label().into())
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        let quiet = cx.theme().muted_foreground;
        div().p(theme::NEAR).text_size(theme::BODY).text_color(quiet).child("No file has this in its name.")
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, cx: &mut Context<ListState<Self>>) {
        self.selected = at;
        cx.notify();
    }
}
