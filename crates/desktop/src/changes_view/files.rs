//! The list to jump to a file, with a field to search in it.

use super::read::Shown;
use super::{about, counts};
use crate::theme;
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, h_flex};
use gpui_kit::*;
use std::rc::Rc;

pub struct Files {
    shown: Rc<Shown>,
    found: Vec<usize>,
    selected: Option<IndexPath>,
}

impl Files {
    pub fn new(shown: Rc<Shown>) -> Self {
        Self { found: (0..shown.files.len()).collect(), shown, selected: None }
    }

    /// The name a diff has for the file in this row.
    pub fn path(&self, at: IndexPath) -> Option<SharedString> {
        Some(self.shown.files.get(*self.found.get(at.row)?)?.diff.path().clone())
    }
}

impl ListDelegate for Files {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, _: &mut Context<ListState<Self>>) -> Task<()> {
        let query = query.to_lowercase();
        let fits = |ix: &usize| {
            let path = self.shown.files[*ix].row.path().to_lowercase();
            query.split_whitespace().all(|word| path.contains(word))
        };
        self.found = (0..self.shown.files.len()).filter(fits).collect();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let row = &self.shown.files.get(*self.found.get(at.row)?)?.row;
        let content = h_flex().w_full().min_w_0().gap(theme::CLOSE).child(about(row, cx)).child(counts(row.file.added as usize, row.file.removed as usize, cx));
        let item = ListItem::new(at).h(theme::FILE_ROW).py_0().px(theme::CLOSE).rounded(theme::ROW_RADIUS).text_size(theme::BODY);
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
