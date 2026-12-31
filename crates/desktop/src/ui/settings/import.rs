use super::super::parts::{Toast, Tone};
use super::super::{Shared, folder, now, parts};
use super::agents::named;
use super::{Note, Page, card, heading, line, say, still_loading};
use crate::theme;
use agentmind_desktop::app::{App as Backend, shown_path};
use agentmind_desktop::graph::Agent;
use agentmind_desktop::import::{Ask, Import};
use agentmind_desktop::settings::{folder_size, found, imported, look, removing, room, unread};
use agentmind_desktop::words;
use agentmind_engine::Folders;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// It can also be started elsewhere.
const FAST: Duration = Duration::from_millis(300);
const SLOW: Duration = Duration::from_secs(1);

/// Sessions that Remove took out, with `session:`.
#[derive(Clone)]
pub struct Removed(pub Vec<String>);

pub struct Imports {
    shared: Shared,
    /// Where the data is and how much room it takes. None until it was measured.
    folder: Option<Result<(PathBuf, u64), String>>,
    import: Option<Result<Import, String>>,
    /// It read while this page was open, so what it found is news.
    seen: bool,
    _measuring: Task<()>,
    _importing: Task<()>,
}

impl EventEmitter<Removed> for Imports {}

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
        Self { shared, folder: None, import: None, seen: false, _measuring: measuring, _importing: importing }
    }

    /// `again` first asks for another look.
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
                let reading = import.as_ref().is_ok_and(|import| import.reading);
                let shown = this.update(cx, |this, cx| {
                    this.seen |= reading;
                    this.import = Some(import);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
                cx.background_executor().timer(if reading { FAST } else { SLOW }).await;
            }
        })
    }

    fn import_again(&mut self, cx: &mut Context<Self>) {
        if let Some(Ok(import)) = &mut self.import {
            (import.reading, import.found) = (true, None);
        }
        self._importing = Self::follow(self.shared.backend.clone(), true, cx);
        cx.notify();
    }

    /// On reads it at once, as Import again does. Off keeps what was imported, so nothing asks first.
    fn switch(&mut self, agent: Agent, on: bool, cx: &mut Context<Self>) {
        if let Some(Ok(import)) = &mut self.import {
            import.agents.iter_mut().filter(|one| one.agent == agent).for_each(|one| one.on = Some(on));
        }
        let backend = self.shared.backend.clone();
        self._importing = cx.spawn(async move |this, cx| {
            let set = backend.clone();
            if let Err(why) = cx.background_spawn(async move { set.import_agent(agent, on) }).await {
                let _ = this.update(cx, |this, _| this.import = Some(Err(why)));
            }
            let Ok(follow) = this.update(cx, |this, cx| {
                this.seen |= on;
                Self::follow(backend, false, cx)
            }) else {
                return;
            };
            follow.await;
        });
        cx.notify();
    }

    /// The question counts what really goes, because a session that was begun here or works stays.
    fn ask_remove(&mut self, agent: Agent, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let team = backend.computers().len() > 1;
        let this = cx.weak_entity();
        cx.spawn_in(window, async move |_, cx| {
            let counting = backend.clone();
            let removal = cx.background_spawn(async move { counting.removal(agent) }).await;
            let _ = cx.update(|window, cx| {
                let removal = match removal {
                    Ok(removal) => removal,
                    Err(why) => {
                        return Toast::new("remove", Tone::Bad, "That did not work").about(why).show(window, cx);
                    }
                };
                let (title, about, verb) = match removing(agent, removal, team) {
                    Ok(question) => question,
                    Err(why) => {
                        return Toast::new("remove", Tone::Calm, "Nothing to remove").about(why).show(window, cx);
                    }
                };
                parts::asking_to_lose(title, about, verb).open(window, cx, move |_, cx| {
                    let (backend, this) = (backend.clone(), this.clone());
                    let removing = cx.background_spawn(async move { backend.remove_imported(agent) });
                    cx.spawn(async move |cx| {
                        // Also those that went before it failed, so that their tabs and drafts go too.
                        let (ids, done) = removing.await;
                        let _ = this.update(cx, |this, cx| {
                            cx.emit(Removed(ids));
                            this._importing = Self::follow(this.shared.backend.clone(), false, cx);
                        });
                        done
                    })
                });
            });
        })
        .detach();
    }

    fn imports(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let import = match &self.import {
            Some(Ok(import)) => import,
            Some(Err(why)) => {
                let why = say("import-problem", Err(format!("What was imported cannot be read. {why}").into()), cx)
                    .py(theme::NEAR);
                return card("Providers", None, [why.into_any_element()], None, cx);
            }
            None => {
                return card(
                    "Providers",
                    None,
                    [still_loading("import", "Looking for sessions on this device", window, cx)],
                    None,
                    cx,
                );
            }
        };
        let state = div()
            .id("import-state")
            .role(Role::Status)
            .font_features(theme::numbers())
            .children(look(import, self.seen));
        let again = parts::starts(
            parts::small(parts::normal("import-again", "Import again")),
            assets::IconName::RefreshCw,
            import.reading,
        )
        .on_click(cx.listener(|this, _, _, cx| this.import_again(cx)));
        let state = h_flex().flex_none().gap(theme::NEAR).child(state).child(again).into_any_element();

        let quiet = cx.theme().muted_foreground;
        let (here, others): (Vec<_>, Vec<_>) =
            import.agents.iter().partition(|agent| agent.sessions > 0 || agent.found.is_some());
        let mut rows: Vec<AnyElement> = Vec::new();
        for agent in here {
            // Until the answer to the question after an update, everything is read as before.
            let on = agent.on.unwrap_or(import.ask == Some(Ask::Keep));
            let about = match (&agent.found, agent.sessions) {
                (Some(here), 0) => found(here),
                _ if on => imported(agent, now()),
                _ => format!("{} · Off, nothing new is read", imported(agent, now())),
            };
            // A long folder gives way, the switch never.
            let about = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .text_right()
                .text_color(quiet)
                .font_features(theme::numbers())
                .child(about);
            let name = named(agent.agent, cx).flex_1().min_w(theme::SETTING);
            let which = agent.agent;
            let switch = Switch::new(SharedString::from(format!("import-{}", which.name())))
                .accessibility_label(words::agent(Some(which)).unwrap_or_default())
                .checked(on)
                .on_click(cx.listener(move |this, on: &bool, _, cx| this.switch(which, *on, cx)));
            let remove = (agent.sessions > 0).then(|| {
                parts::small(parts::danger(SharedString::from(format!("remove-{}", which.name())), "Remove", cx))
                    .on_click(cx.listener(move |this, _, window, cx| this.ask_remove(which, window, cx)))
            });
            rows.push(
                h_flex()
                    .flex_wrap()
                    .min_h(theme::NAV_ROW)
                    .py(theme::CLOSE)
                    .gap_x(theme::WIDE)
                    .gap_y(theme::TIGHT)
                    .child(name)
                    .child(about)
                    // As high with Remove as without, so that the rows below do not move when it goes.
                    .child(h_flex().flex_none().h(theme::SMALL_BUTTON).gap(theme::NEAR).children(remove).child(switch))
                    .into_any_element(),
            );
        }
        if !others.is_empty() {
            let others = others.iter().map(|agent| named(agent.agent, cx));
            let line = h_flex().flex_wrap().gap_x(theme::APART).gap_y(theme::TIGHT).py(theme::NEAR).text_color(quiet);
            rows.push(line.child("No sessions on this device").children(others).into_any_element());
        }
        if let Some((files, folders)) = unread(&import.unread) {
            let folders = folders.into_iter().map(|line| div().text_color(quiet).child(line));
            rows.push(
                v_flex()
                    .id("unread")
                    .role(Role::Status)
                    .py(theme::NEAR)
                    .gap(px(2.))
                    .child(files)
                    .children(folders)
                    .into_any_element(),
            );
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .py(theme::NEAR)
                    .text_color(quiet)
                    .child("Looking for sessions on this device.")
                    .into_any_element(),
            );
        }
        card("Providers", Some(state), rows, None, cx)
    }

    fn here(&self, cx: &App) -> Div {
        let (note, path): (Note, _) = match &self.folder {
            None => (Ok("Measuring…".into()), None),
            Some(Err(why)) => (Err(format!("The folder cannot be read. {why}").into()), None),
            Some(Ok((path, size))) => (
                Ok(format!("{} · {}", shown_path(&path.display().to_string()), room(*size)).into()),
                Some(path.clone()),
            ),
        };
        let open = path.clone().map(|path| {
            parts::normal("show-data", format!("Show in {}", folder::FILES))
                .icon(assets::IconName::FolderOpen)
                .on_click(move |_, window, cx| folder::show(path.clone(), window, cx))
        });
        let mut note = say("data-note", note, cx);
        if let Some(path) = path {
            // Cut in the middle, so the name of the folder and the size stay.
            let whole = SharedString::from(shown_path(&path.display().to_string()));
            note = note
                .whitespace_nowrap()
                .text_ellipsis_middle()
                .overflow_hidden()
                .tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx));
        }
        let row = line("Data folder", note, div().children(open));
        card("On this device", None, [row.into_any_element()], None, cx)
    }
}

impl Render for Imports {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .w_full()
            .child(heading(Page::Import))
            .child(v_flex().gap(theme::NEAR).child(self.imports(window, cx)).child(self.here(cx)))
    }
}
