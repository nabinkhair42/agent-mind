//! The side panel: when it opens, and which file, commit or change it shows.

use super::header::buttons_at_right;
use super::{SessionView, Tab};
use crate::changes_view::{Changes, Place, ShowCommits, Source, note};
use crate::theme;
use crate::ui::files::ShowFile;
use crate::ui::parts::{self};
use crate::ui::still;
use crate::ui::terminal::{Ended, Terminal};
use agentmind_desktop::app::Link;
use agentmind_desktop::graph::State;
use agentmind_desktop::layout::Layout;
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, TitleBar, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

impl SessionView {
    pub(super) fn show_file(&mut self, path: &str, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.tab = Tab::Changes;
        self.changes.update(cx, |changes, cx| changes.show_file(path.into(), line, window, cx));
        cx.notify();
    }

    /// A file below the folder that the session did not change.
    pub(super) fn read_file(
        &mut self,
        ShowFile { path, line }: &ShowFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab = Tab::Files;
        self.files.update(cx, |files, cx| files.open(path.clone(), *line, window, cx));
        if self.changes_seen(window) {
            self.show_changes(window, cx)
        } else {
            self.toggle_changes(window, cx)
        }
        cx.notify();
    }

    pub(super) fn show_wanted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(hit) = self.wanted.take() else { return };
        let name = hit.text.replace(['\u{2}', '\u{3}'], "");
        if hit.kind == "file" {
            return self.show_file(&name, None, window, cx);
        }
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.tab = Tab::Commits;
        self.commits.update(cx, |commits, cx| commits.open_named(&name, window, cx));
        cx.notify();
    }

    pub(super) fn show_commits(
        &mut self,
        _: &Entity<Changes>,
        _: &ShowCommits,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.tab = Tab::Commits;
        self.commits.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn show_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.tab, self.with_context) = (Tab::Context, true);
        if self.changes_seen(window) {
            self.show_changes(window, cx)
        } else {
            self.toggle_changes(window, cx)
        }
        cx.notify();
    }

    /// Git is only asked while somebody looks at the answer.
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unread = !self.changes_seen(window);
        if self.tab == Tab::Files && !self.unread {
            self.files.update(cx, |files, cx| files.refresh(window, cx));
        }
        if self.tab == Tab::Context && !self.unread {
            self.in_context.update(cx, |page, cx| page.show(&self.session, cx));
        }
        let Some(detail) = self.detail.as_ref().filter(|_| !self.unread) else { return };
        let place = match self.session.state {
            State::Elsewhere => {
                let (backend, name) =
                    (&self.shared.backend, words::computer(&self.session).unwrap_or("The other device"));
                let id = detail.computer.clone().unwrap_or_default();
                let link = backend.link(&id);
                let why = match link.problem(name) {
                    Some(why) => why,
                    None if backend.computers().iter().any(|computer| computer.id == id) => {
                        format!("Connecting to {name}.")
                    }
                    None => format!("{name} is no longer in the team."),
                };
                Place::Elsewhere { why, reconnect: (link == Link::Disconnected).then_some(id) }
            }
            _ => Place::Here,
        };
        let session = self.session.id.clone();
        let list = detail.commits.clone();
        let today = detail.today.clone();
        let (edited, committed) = (detail.files.clone(), !list.is_empty());
        self.commits.update(cx, |commits, cx| commits.show(session.clone(), place.clone(), list, today, cx));
        self.changes.update(cx, |changes, cx| {
            changes.remember(&edited, committed, cx);
            changes.show(Source { session, place, commit: None }, window, cx);
        });
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.on_changes ^= true;
            self.focus(window, cx);
        } else {
            self.shared.keep_layout(|layout| layout.panel_open ^= true, cx);
            self.whole = false;
            if !self.changes_seen(window) {
                // The focus may have been in the panel.
                self.focus(window, cx);
            }
        }
        self.show_changes(window, cx);
        cx.notify();
    }

    pub(super) fn open_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(terminals) = self.shared.terminals(&self.session, cx) else { return };
        if self.terminals.as_ref().is_some_and(|(open, _)| *open == terminals) {
            return;
        }
        let ended = cx.subscribe(&terminals, |this, _, _: &Ended, cx| {
            this.terminals = None;
            if this.tab == Tab::Terminal {
                this.tab = Tab::Changes;
            }
            cx.notify();
        });
        self.terminals = Some((terminals, ended));
    }

    /// Opens a new terminal in front of the others, with the keyboard in it. None where the session has no folder here.
    pub fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
        let terminal = self.shared.new_terminal(&self.session, cx)?;
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.open_tab(Tab::Terminal, window, cx);
        Some(terminal)
    }

    /// Shows the terminal and types a command there.
    pub(super) fn run_in_terminal(&mut self, line: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.open_tab(Tab::Terminal, window, cx);
        if let Some((terminal, _)) = &self.terminal {
            terminal.update(cx, |terminal, cx| terminal.run(line, cx));
        }
    }

    /// To the terminal, and away from it once it has the keyboard.
    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.folder.is_none() || self.session.computer.is_some() {
            return;
        }
        let seen = self.changes_seen(window);
        let typing =
            self.terminals.as_ref().is_some_and(|(terminals, _)| terminals.focus_handle(cx).is_focused(window));
        if seen && self.tab == Tab::Terminal && typing {
            return self.toggle_changes(window, cx);
        }
        if !seen {
            self.toggle_changes(window, cx);
        }
        self.open_tab(Tab::Terminal, window, cx);
    }

    pub fn changes_seen(&self, window: &Window) -> bool {
        if self.narrow(window) { self.on_changes } else { self.shared.layout.get().panel_open }
    }

    /// The changes, the commits, the files, the terminal and the agents, each behind a tab.
    pub(super) fn side(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let canvas = cx.theme().title_bar;
        let bar = (!self.in_one_row(window)).then(|| {
            // The kit's title bar grows with its content. Taken out of its sizes, the tabs are cut and the buttons always stay.
            let row =
                div().relative().flex_1().h_full().child(self.tabs(window, cx).absolute().inset_0().pr(theme::NEAR));
            TitleBar::new().window_controls(false).h(theme::HEADER).pl(px(10.)).bg(canvas).border_b_0().child(row)
        });
        let body = match (self.tab, &self.failed) {
            (Tab::Changes | Tab::Commits, Some(why)) if self.detail.is_none() => {
                let retry = parts::normal("retry", "Try again")
                    .icon(assets::IconName::RefreshCw)
                    .on_click(cx.listener(|this, _, window, cx| this.read(window, cx)));
                note(Some("The session cannot be read"), why.clone(), cx)
                    .child(retry.mt(theme::CLOSE))
                    .into_any_element()
            }
            (Tab::Changes, _) => still(&self.changes, window),
            (Tab::Commits, _) => still(&self.commits, window),
            (Tab::Files, _) => still(&self.files, window),
            (Tab::Agents, _) => still(&self.agents, window),
            (Tab::Terminal, _) => {
                self.terminals.as_ref().map_or(Empty.into_any_element(), |(terminals, _)| still(terminals, window))
            }
            (Tab::Context, _) => self.in_context.clone().into_any_element(),
        };
        // The page header ends with a line here too, where it goes over the panel.
        let below = bar.is_some() && (self.narrow(window) || buttons_at_right(window, cx));
        v_flex()
            .size_full()
            .bg(canvas)
            .when(below, |d| d.border_t_1().border_color(cx.theme().border))
            .children(bar.map(|bar| div().id("side-header").flex_none().w_full().child(bar)))
            .child(div().flex_1().min_h_0().border_t_1().border_color(cx.theme().border).child(body))
    }

    /// Two clicks on the edge of the side panel give it the width that it has at first, as at the sidebar. The kit's edge
    /// keeps every click from what is below it, so its place is read here.
    pub(super) fn usual_width(&self, x: Pixels, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edge) = self.panes.read(cx).sizes().get(1).map(|side| window.viewport_size().width - *side) else {
            return;
        };
        if (x - edge).abs() <= theme::EDGE {
            let usual = Layout::default().changes_width;
            self.panes.update(cx, |panes, cx| panes.resize_panel(1, px(usual), window, cx));
            self.shared.keep_layout(|layout| layout.changes_width = usual, cx);
        }
    }
}
