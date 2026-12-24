//! What AgentMind keeps on this computer, and where.

use super::{Note, Page, card, heading, line, quiet_button, say};
use agentmind_desktop::app::shown_path;
use agentmind_desktop::settings::{OPEN_FOLDER, folder_size, room};
use agentmind_engine::Folders;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use std::path::PathBuf;

pub struct Data {
    /// Where the data is and how much room it takes. None until it was measured.
    folder: Option<Result<(PathBuf, u64), String>>,
    _measuring: Task<()>,
}

impl Data {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let measuring = cx.spawn(async move |this, cx| {
            let measure = || {
                let folder = Folders::find().map_err(|e| e.to_string())?.data;
                let size = folder_size(&folder).map_err(|e| e.to_string())?;
                Ok((folder, size))
            };
            let found = cx.background_spawn(async move { measure() }).await;
            let _ = this.update(cx, |this, cx| {
                this.folder = Some(found);
                cx.notify();
            });
        });
        Self { folder: None, _measuring: measuring }
    }

    fn here(&self, cx: &App) -> Div {
        let (note, path): (Note, _) = match &self.folder {
            None => (Ok("Measuring…".into()), None),
            Some(Err(why)) => (Err(format!("The folder cannot be read. {why}").into()), None),
            Some(Ok((path, size))) => (Ok(format!("{} · {}", shown_path(&path.display().to_string()), room(*size)).into()), Some(path.clone())),
        };
        let open = path.clone().map(|path| quiet_button("open-data", OPEN_FOLDER, cx).on_click(move |_, _, cx| cx.open_with_system(&path)));
        let mut note = say("data-note", note, cx);
        if let Some(path) = path {
            // Cut in the middle, so the name of the folder and the size stay.
            let whole = SharedString::from(shown_path(&path.display().to_string()));
            note = note.whitespace_nowrap().text_ellipsis_middle().overflow_hidden().tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        }
        let row = line("Data folder", note, div().children(open));
        card("On this computer", None, [row.into_any_element()], Some("AgentMind reads the files of your agents. It never changes or deletes them."), cx)
    }
}

impl Render for Data {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().child(heading(Page::Data, cx)).child(self.here(cx))
    }
}
