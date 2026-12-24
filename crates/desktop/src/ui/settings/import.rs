//! What was imported from the agents, and where AgentMind keeps it.

use super::super::{Shared, folder, icons::mark, now};
use super::{Note, Page, card, heading, line, quiet_button, say};
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::import::Import;
use agentmind_desktop::settings::{folder_size, imported, look, room, unread};
use agentmind_desktop::words;
use agentmind_engine::Folders;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Between two looks at the import, while it reads and otherwise.
const FAST: Duration = Duration::from_millis(300);
const SLOW: Duration = Duration::from_secs(3);

pub struct Imports {
    shared: Shared,
    /// Where the data is and how much room it takes. None until it was measured.
    folder: Option<Result<(PathBuf, u64), String>>,
    /// None until it was read.
    import: Option<Result<Import, String>>,
    /// The person asked for another look on this page.
    asked: bool,
    _measuring: Task<()>,
    _importing: Task<()>,
}

impl Imports {
    pub fn new(shared: Shared, cx: &mut Context<Self>) -> Self {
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
        let importing = Self::follow(shared.backend.clone(), false, cx);
        Self { shared, folder: None, import: None, asked: false, _measuring: measuring, _importing: importing }
    }

    /// Keeps the import up to date while the page is open. `again` first asks for another look.
    fn follow(backend: Arc<Backend>, mut again: bool, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let (backend, ask) = (backend.clone(), std::mem::take(&mut again));
                let import = cx.background_spawn(async move {
                    if ask {
                        backend.import_again();
                    }
                    backend.import()
                });
                let import = import.await;
                let pause = if import.as_ref().is_ok_and(|import| import.reading) { FAST } else { SLOW };
                let shown = this.update(cx, |this, cx| {
                    this.import = Some(import);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(pause).await;
            }
        })
    }

    fn import_again(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok(import)) = &mut self.import {
            (import.reading, import.found) = (true, None);
        }
        self.asked = true;
        self._importing = Self::follow(self.shared.backend.clone(), true, cx);
        cx.notify();
    }

    fn imports(&self, cx: &mut Context<Self>) -> Div {
        let foot = Some("AgentMind finds and imports all sessions by itself. Secrets it recognizes are removed before anything is stored.");
        let import = match &self.import {
            Some(Ok(import)) => import,
            Some(Err(why)) => {
                let why = say("import-problem", Err(format!("What was imported cannot be read. {why}").into()), cx).py(theme::NEAR);
                return card("Agents", None, [why.into_any_element()], foot, cx);
            }
            None => &Import::default(),
        };
        let state = div().id("import-state").role(Role::Status).font_features(theme::numbers()).children(look(import, self.asked));
        let again = quiet_button("import-again", "Import again", cx)
            .xsmall()
            .px(theme::CLOSE)
            .disabled(self.import.is_none() || import.reading)
            .on_click(cx.listener(|this, _, _, cx| this.import_again(cx)));
        let state = h_flex().flex_none().gap(theme::NEAR).child(state).child(again).into_any_element();

        let quiet = cx.theme().muted_foreground;
        let (here, others): (Vec<_>, Vec<_>) = import.agents.iter().partition(|agent| agent.sessions > 0);
        let name = |agent| words::agent(Some(agent)).unwrap_or_default();
        let mut rows: Vec<AnyElement> = Vec::new();
        for agent in here {
            let about = div().flex_none().text_color(quiet).font_features(theme::numbers()).child(imported(agent, now()));
            let name = h_flex().flex_1().min_w_0().gap(theme::CLOSE).child(mark(Some(agent.agent), cx)).child(name(agent.agent));
            rows.push(h_flex().min_h(theme::NAV_ROW).py(theme::CLOSE).gap(theme::WIDE).child(name).child(about).into_any_element());
        }
        if !others.is_empty() {
            let others = others.iter().map(|agent| h_flex().gap(theme::CLOSE).child(mark(Some(agent.agent), cx)).child(name(agent.agent)));
            let line = h_flex().flex_wrap().gap_x(theme::APART).gap_y(theme::TIGHT).py(theme::NEAR).text_color(quiet);
            rows.push(line.child("No sessions on this computer").children(others).into_any_element());
        }
        if let Some((files, folders)) = unread(&import.unread) {
            let folders = folders.into_iter().map(|line| div().text_color(quiet).child(line));
            rows.push(v_flex().id("unread").role(Role::Status).py(theme::NEAR).gap(px(2.)).child(files).children(folders).into_any_element());
        }
        if rows.is_empty() {
            rows.push(div().py(theme::NEAR).text_color(quiet).child("Looking for sessions on this computer.").into_any_element());
        }
        card("Agents", Some(state), rows, foot, cx)
    }

    fn here(&self, cx: &App) -> Div {
        let (note, path): (Note, _) = match &self.folder {
            None => (Ok("Measuring…".into()), None),
            Some(Err(why)) => (Err(format!("The folder cannot be read. {why}").into()), None),
            Some(Ok((path, size))) => (Ok(format!("{} · {}", shown_path(&path.display().to_string()), room(*size)).into()), Some(path.clone())),
        };
        let open = path.clone().map(|path| quiet_button("show-data", format!("Show in {}", folder::FILES), cx).on_click(move |_, _, cx| folder::show(path.clone(), cx)));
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

impl Render for Imports {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w_full().child(heading(Page::Import, cx)).child(v_flex().gap(theme::NEAR).child(self.imports(cx)).child(self.here(cx)))
    }
}
