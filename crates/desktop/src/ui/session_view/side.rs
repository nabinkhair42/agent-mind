use super::{SessionView, Tab};
use crate::changes_view::{Changes, Of, Place, ShowCommits, Source, note, strip};
use crate::theme;
use crate::ui::aside::Does;
use crate::ui::files::ShowFile;
use crate::ui::named::Wants;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::terminal::{Ended, Terminal};
use crate::ui::transcript::{RunBlock, Transcript};
use crate::ui::{OpenSkill, buttons_at_right, still};
use agentmind_desktop::app::{Detail, Link, hide, shown_path};
use agentmind_desktop::drafts::{Mentioned, Pending};
use agentmind_desktop::files::Root;
use agentmind_desktop::graph::{Session, State};
use agentmind_desktop::layout::Layout;
use agentmind_desktop::words;
use gpui_kit::component::{ActiveTheme as _, IconName, TitleBar, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

/// How the panel stood beside a task: the tab in front if it was open, and whether the person worked `within` it.
pub struct Stood {
    front: Option<Tab>,
    shells: bool,
    within: bool,
}

/// The most bytes of a pasted text that the panel shows.
const PASTED: usize = 200_000;

/// As it is, without the looks of Markdown. Runs in the background.
fn plain(text: &str) -> String {
    let most = text.split(|c| c != '`').map(str::len).max().unwrap_or_default();
    let fence = "`".repeat(most.max(2) + 1);
    let cut =
        if text.len() > PASTED { "\n\nOnly the beginning is shown here. The agent can read all of it." } else { "" };
    format!("{fence}\n{}\n{fence}{cut}", hide(text))
}

impl SessionView {
    pub(super) fn show_file(&mut self, path: &str, line: Option<u32>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.front(Tab::Changes, cx);
        self.changes.update(cx, |changes, cx| changes.show_file(path.into(), line, window, cx));
        cx.notify();
    }

    /// Its `SKILL.md` in the Files tab, from the device of the session or the task.
    pub(super) fn show_skill<E>(
        &mut self,
        _: &Entity<E>,
        open: &OpenSkill,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (backend, session) = (self.shared.backend.clone(), self.session.id.clone());
        let OpenSkill { name, task, paste } = open.clone();
        let asked = name.clone();
        let read = move || match task {
            _ if paste.is_some() => {
                let text = backend.pasted(paste.as_deref().unwrap_or_default(), PASTED + 1)?;
                Ok(Some(("Pasted text".into(), plain(&text))))
            }
            Some((computer, agent, folder)) => backend.task_skill(&computer, agent, &folder, &asked),
            None => backend.skill(&session, &asked),
        };
        self.front(Tab::Files, cx);
        self.files.update(cx, |files, cx| files.open_skill(name, read, window, cx));
        self.see(window, cx);
    }

    /// A file below the folder that the session did not change.
    pub fn read_file(&mut self, ShowFile { path, line }: &ShowFile, window: &mut Window, cx: &mut Context<Self>) {
        self.front(Tab::Files, cx);
        self.files.update(cx, |files, cx| files.open(path.clone(), *line, window, cx));
        self.see(window, cx);
    }

    /// The path goes into the prompt box, as the chip after `@`, and nothing is sent.
    pub fn name_file(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |composer, cx| composer.name_file(path, window, cx));
        cx.notify();
    }

    /// What the menu of a path in Changes or in a text chose. Only the tree of the Files tab writes, so it goes there.
    pub fn wants(&mut self, wants: &Wants, window: &mut Window, cx: &mut Context<Self>) {
        if let Wants::Named(path) = wants {
            return self.name_file(path, window, cx);
        }
        // The new name is written in the row of the tree, and the editor stands in this panel: both want to be seen.
        if matches!(wants, Wants::Renamed(_) | Wants::Edited(_)) {
            self.front(Tab::Files, cx);
            self.see(window, cx);
        }
        let wants = wants.clone();
        self.files.update(cx, |files, cx| files.wants(wants, window, cx));
        cx.notify();
    }

    /// The keyboard goes there, because the list that had it is gone.
    pub fn open_found(&mut self, file: &ShowFile, window: &mut Window, cx: &mut Context<Self>) {
        self.read_file(file, window, cx);
        self.files.focus_handle(cx).focus(window, cx);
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
        self.front(Tab::Commits, cx);
        self.show_changes(window, cx);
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
        self.front(Tab::Commits, cx);
        self.show_changes(window, cx);
        self.commits.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn show_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.front(Tab::Context, cx);
        self.see(window, cx);
    }

    fn see(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.changes_seen(window) {
            self.show_changes(window, cx)
        } else {
            self.toggle_changes(window, cx)
        }
        cx.notify();
    }

    /// Git is only asked while somebody looks at the answer.
    pub fn show_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (seen, panel) = (self.changes_seen(window), self.panel_seen(window, cx));
        self.unread = !seen && !panel;
        if self.tab == Tab::Files && seen {
            self.files.update(cx, |files, cx| files.refresh(window, cx));
        }
        if self.tab == Tab::Context && seen {
            let summary = self.composer.read(cx).usage.as_ref().and_then(words::context_summary);
            self.in_context.update(cx, |page, cx| page.show(&self.session, summary, cx));
        }
        // Of what stands in front of another tab only its number is read.
        let front = seen && self.shown(cx) == Some(Tab::Changes);
        self.changes.update(cx, |changes, _| changes.turn(front));
        if self.task.is_some() {
            let Some(folder) = self.session.folder.clone().filter(|_| !self.unread) else { return };
            let source = Source { of: Of::Folder(folder), place: Place::Here, commit: None };
            return self.changes.update(cx, |changes, cx| changes.show(source, window, cx));
        }
        let Some(detail) = self.detail.as_ref().filter(|_| !self.unread) else { return };
        let place = self.place(detail);
        let session = self.session.id.clone();
        let list = (detail.commits.clone(), detail.more_commits);
        let today = detail.today.clone();
        let (edited, committed) = (detail.files.clone(), !detail.commits.is_empty());
        let looks = panel || self.shown(cx) == Some(Tab::Commits);
        let looks = looks.then(|| words::computer(&self.session).map(String::from));
        self.commits.update(cx, |commits, cx| {
            commits.show(session.clone(), place.clone(), list, today, window, cx);
            looks.into_iter().for_each(|on| commits.look(on, cx));
        });
        self.changes.update(cx, |changes, cx| {
            changes.remember(&edited, committed, cx);
            changes.show(Source { of: Of::Session(session), place, commit: None }, window, cx);
        });
    }

    fn place(&self, detail: &Detail) -> Place {
        if self.session.state != State::Elsewhere {
            return Place::Here;
        }
        let (backend, name) = (&self.shared.backend, words::computer(&self.session).unwrap_or("The other device"));
        let id = detail.computer.clone().unwrap_or_default();
        let link = backend.link(&id);
        let why = match link.problem(name) {
            Some(why) => why,
            None if backend.computers().iter().any(|computer| computer.id == id) => format!("Connecting to {name}."),
            None => format!("{name} is no longer in the team."),
        };
        Place::Elsewhere { why, reconnect: (link == Link::Disconnected).then_some(id) }
    }

    /// Why the tab in front shows only what was read before. None also for one that has nothing, which says it itself.
    fn away(&self, cx: &App) -> Option<String> {
        let holds = match self.shown(cx)? {
            Tab::Changes => self.changes.read(cx).holds(),
            Tab::Commits => self.commits.read(cx).holds(cx),
            Tab::Files => self.files.read(cx).holds(),
            Tab::Agents | Tab::Talks => true,
            Tab::Context => self.in_context.read(cx).holds(),
            Tab::Background => self.background.read(cx).holds(),
            Tab::Terminal | Tab::Aside | Tab::Wishes => false,
        };
        match self.place(self.detail.as_ref().filter(|_| holds)?) {
            Place::Elsewhere { why, .. } => Some(shown_path(&why)),
            Place::Here => None,
        }
    }

    pub fn toggle_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.narrow(window) {
            self.on_changes ^= true;
            self.focus(window, cx);
        } else {
            if self.task.is_some() {
                self.beside_task ^= true;
            } else {
                self.shared
                    .keep_layout(|layout| (layout.panel_open, layout.session_card) = (!layout.panel_open, false), cx);
            }
            self.whole = false;
            if !self.changes_seen(window) {
                // The focus may have been in the panel.
                self.focus(window, cx);
            }
        }
        self.show_changes(window, cx);
        cx.notify();
    }

    /// A narrow window shows one of the two anyway.
    pub fn toggle_whole(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let narrow = self.narrow(window);
        if narrow || !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        if !narrow {
            self.whole ^= true;
            // The prompt box may have the focus, and out of sight it would swallow every key.
            if !self.in_side(window, cx) {
                self.focus(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn open_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(terminals) = self.shared.terminals(&self.session, cx) else { return };
        if self.terminals.as_ref().is_some_and(|(open, _)| *open == terminals) {
            return;
        }
        let ended = cx.subscribe_in(&terminals, window, |this, _, _: &Ended, window, cx| {
            this.terminals = None;
            this.close_tab(Tab::Terminal, cx);
            // The keyboard was in it, and without a focus on the page no key would work.
            if this.in_side(window, cx) {
                this.side.focus(window, cx);
            }
        });
        self.terminals = Some((terminals, ended));
    }

    /// None where the session has no folder here.
    pub fn new_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Terminal>> {
        let terminal = self.shared.new_terminal(&self.session, cx)?;
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.open_tab(Tab::Terminal, window, cx);
        Some(terminal)
    }

    /// In a new terminal, because something else can run in the others.
    pub(super) fn run_in_terminal(&mut self, line: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(terminal) = self.new_terminal(window, cx) {
            terminal.update(cx, |terminal, cx| terminal.run(line, cx));
        }
    }

    pub(super) fn run_block(
        &mut self,
        _: &Entity<Transcript>,
        RunBlock(block, command): &RunBlock,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tab(Tab::Terminal, window, cx);
        let Some((terminals, _)) = &self.terminals else { return };
        self.shared.run(&self.session, *block, command.clone(), terminals, cx);
        // In another tab of it, when something runs in the one that was in front.
        terminals.focus_handle(cx).focus(window, cx);
    }

    pub(super) fn no_terminal(&self) -> Option<&'static str> {
        let why = words::no_terminal(&self.session)?;
        let unchosen = self.task.is_some() && self.session.computer.is_none();
        Some(if unchosen { "No project is chosen" } else { why })
    }

    pub fn toggle_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = self.no_terminal() {
            let title = if self.task.is_some() { "No terminal for this task" } else { "No terminal for this session" };
            return Toast::new("terminal", Tone::Calm, title).about(why).show(window, cx);
        }
        let seen = self.changes_seen(window);
        let typing =
            self.terminals.as_ref().is_some_and(|(terminals, _)| terminals.focus_handle(cx).is_focused(window));
        if seen && self.shown(cx) == Some(Tab::Terminal) && typing {
            return self.toggle_changes(window, cx);
        }
        self.show_tab(Tab::Terminal, window, cx);
    }

    pub(super) fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if !self.changes_seen(window) {
            self.toggle_changes(window, cx);
        }
        self.open_tab(tab, window, cx);
    }

    /// The question of `/btw`, or only its tab.
    pub(super) fn ask_aside(
        &mut self,
        question: &str,
        named: &[Mentioned],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tab(Tab::Aside, window, cx);
        self.aside.update(cx, |aside, cx| aside.ask(question, None, named.into(), window, cx));
    }

    /// From the button below an answer.
    pub fn ask_about(&mut self, answer: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(Tab::Aside, window, cx);
        self.aside.update(cx, |aside, cx| aside.quote(answer, window, cx));
    }

    pub(super) fn leave_aside(&mut self, does: &Does, window: &mut Window, cx: &mut Context<Self>) {
        if let Does::Add(answer) = does {
            self.composer.update(cx, |composer, cx| composer.quote(answer, window, cx));
        }
        // The panel can cover the prompt box.
        (self.on_changes, self.whole) = (false, false);
        self.focus(window, cx);
        cx.notify();
    }

    pub fn show_the_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tab(Tab::Changes, window, cx);
        self.side.focus(window, cx);
    }

    pub fn show_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.read(cx).here() {
            self.show_tab(Tab::Files, window, cx);
        }
    }

    pub fn in_side(&self, window: &Window, cx: &App) -> bool {
        self.changes_seen(window) && self.side.contains_focused(window, cx)
    }

    pub fn close_front(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.shown(cx) {
            Some(tab) => {
                self.close_tab(tab, cx);
                self.side.focus(window, cx);
            }
            None => self.toggle_changes(window, cx),
        }
    }

    pub fn changes_seen(&self, window: &Window) -> bool {
        match self.narrow(window) {
            true => self.on_changes,
            false if self.task.is_some() => self.beside_task,
            false => self.shared.layout.get().panel_open,
        }
    }

    pub(super) fn side(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let canvas = cx.theme().title_bar;
        let bar = (!self.in_one_row(window)).then(|| {
            // The kit's title bar grows with its content. Out of its sizes, the tabs are cut and the buttons stay.
            let row =
                div().relative().flex_1().h_full().child(self.tabs(window, cx).absolute().inset_0().pr(theme::NEAR));
            TitleBar::new().window_controls(false).h(theme::HEADER).pl(px(10.)).bg(canvas).border_b_0().child(row)
        });
        let body = match (self.shown(cx), &self.failed) {
            (None, _) if self.task.is_some() && self.session.folder.is_none() => {
                let why = if self.session.computer.is_some() {
                    "This project is on another device. Its files and changes come with the session."
                } else {
                    "Choose a project to see its files and changes."
                };
                note(None, why, cx).into_any_element()
            }
            (None, _) => self.to_open(cx).into_any_element(),
            (Some(Tab::Changes | Tab::Commits), Some(why)) if self.detail.is_none() => {
                let retry = parts::normal("retry", "Try again")
                    .icon(assets::IconName::RefreshCw)
                    .on_click(cx.listener(|this, _, window, cx| this.read(window, cx)));
                note(Some("The session cannot be read"), why.clone(), cx)
                    .child(retry.mt(theme::CLOSE))
                    .into_any_element()
            }
            (Some(Tab::Changes), _) => still(&self.changes, window),
            (Some(Tab::Commits), _) => still(&self.commits, window),
            (Some(Tab::Files), _) => still(&self.files, window),
            (Some(Tab::Agents), _) => still(&self.agents, window),
            (Some(Tab::Terminal), _) => {
                self.terminals.as_ref().map_or(Empty.into_any_element(), |(terminals, _)| still(terminals, window))
            }
            (Some(Tab::Context), _) => self.in_context.clone().into_any_element(),
            (Some(Tab::Background), _) => self.background.clone().into_any_element(),
            (Some(Tab::Aside), _) => still(&self.aside, window),
            (Some(Tab::Talks), _) => self.talks.clone().into_any_element(),
            (Some(Tab::Wishes), _) => self.wishes.clone().into_any_element(),
        };
        // The page header ends with a line here too, where it goes over the panel.
        let below = bar.is_some() && (self.narrow(window) || buttons_at_right(window, cx));
        v_flex()
            .track_focus(&self.side)
            .size_full()
            .bg(canvas)
            .when(below, |d| d.border_t_1().border_color(cx.theme().border))
            .children(bar.map(|bar| div().id("side-header").flex_none().w_full().child(bar)))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .children(
                        self.away(cx)
                            .map(|why| div().flex_none().pt(px(10.)).child(strip(IconName::Info, why.into(), cx))),
                    )
                    .child(div().flex_1().min_h_0().child(body)),
            )
    }

    pub fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.watch(true, window, cx);
        (self.on_changes, self.whole, self.unread) = (false, false, true);
        self.follow_task(window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn follow_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_sent(cx);
        let Some(now) = self.task.as_ref().and_then(|task| task.read(cx).becomes(cx)) else { return };
        let before = std::mem::replace(&mut self.session, now);
        let moved = (&before.folder, &before.computer) != (&self.session.folder, &self.session.computer);
        if moved {
            self.terminals = None;
        }
        self.shared.follow_task(&self.session, cx);
        if !moved {
            return;
        }
        let at = self.session.folder.clone().map(Root::Here);
        let id = self.session.id.clone();
        self.files.update(cx, |files, cx| files.show(at, &id, window, cx));
        self.unread = true;
        // It says why there is no terminal, which has changed.
        Toast::close(&"terminal".into(), window, cx);
        // Its tab stays open, with a shell in the new folder.
        if self.open[Tab::Terminal as usize] {
            self.open_terminal(window, cx);
        }
        cx.notify();
    }

    /// While the task starts, its message stands where the page of its session will show it, and Working counts below.
    fn show_sent(&mut self, cx: &mut Context<Self>) {
        let sent = self.task.as_ref().and_then(|task| task.read(cx).sent().cloned());
        let pending = sent.as_ref().map(|(text, at)| Pending {
            key: -1,
            text: text.clone(),
            taken: true,
            at: *at,
            local: self.shared.local(*at),
            ..Pending::default()
        });
        self.transcript.update(cx, |t, cx| t.before_start(pending, cx));
        if sent.is_some() && self.clock.is_none() {
            self.clock = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = this.update(cx, |this, cx| {
                    this.clock = None;
                    this.show_sent(cx);
                });
            }));
        }
    }

    /// The task became this session. Its shells go on there, and the page of the next task begins without the panel.
    pub fn hand_on(&mut self, session: &Session, window: &Window, cx: &mut Context<Self>) -> Stood {
        let same = self.task.as_ref().is_some_and(|task| !task.read(cx).apart(cx));
        let (front, within) = (self.shown(cx).filter(|_| self.changes_seen(window)), self.in_side(window, cx));
        self.terminals = None;
        let shells = self.shared.hand_terminals(session, same, cx);
        (self.open[Tab::Terminal as usize], self.on_changes, self.beside_task) = (false, false, false);
        Stood {
            front: front.map(|tab| if tab == Tab::Terminal && !shells { Tab::Changes } else { tab }),
            shells,
            within,
        }
    }

    pub fn stand(&mut self, Stood { front, shells, within }: Stood, window: &mut Window, cx: &mut Context<Self>) {
        if shells {
            self.keep_tab(Tab::Terminal, true, cx);
            self.open_terminal(window, cx);
        }
        if let Some(tab) = front {
            self.show_tab(tab, window, cx);
        }
        if !within {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// The kit's edge keeps every click from what is below it, so its place is read here.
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
