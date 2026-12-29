//! The tasks that a session suggests, as a card below the answer that did (ADR 0042).

use super::Transcript;
use super::rows::Row;
use crate::theme;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::{OpenSession, icons, panel, secret};
use agentmind_desktop::app::{InConversation, Login, Plan, Stage, Suggested, from_computer, unchecked};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words;
use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, IconName, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Default)]
pub(super) struct Tasks {
    all: Vec<Suggested>,
    /// The sessions that the answers link, by the ids of Claude's app.
    links: HashMap<String, String>,
    /// Those whose brief is open.
    open: HashSet<String>,
    /// What the person clicked goes on.
    busy: HashSet<String>,
    looking: Option<Task<()>>,
    /// Something can be new since that began.
    again: bool,
}

/// Those that this one adds a plan to keep it, because looking for it takes long.
fn with_plans(old: &[Suggested], mut new: Vec<Suggested>) -> Vec<Suggested> {
    for one in new.iter_mut().filter(|one| one.one.plan.is_none()) {
        let before = old.iter().find(|before| before.one.id == one.one.id);
        one.one.plan = before.and_then(|before| before.one.plan.clone());
    }
    new
}

impl Transcript {
    /// Reads them again in the background. What is there stays when that fails.
    pub fn look_for_tasks(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.session.clone().filter(|_| self.lead.is_none()) else { return };
        if self.tasks.looking.is_some() {
            self.tasks.again = true;
            return;
        }
        let has = |id: &&String| self.tasks.all.iter().any(|one| one.one.id == **id && one.one.plan.is_some());
        let open: Vec<_> = self.tasks.open.iter().filter(|id| !has(id)).cloned().collect();
        let backend = self.shared.backend.clone();
        self.tasks.looking = Some(cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { backend.suggestions(&session, &open) }).await;
            let _ = this.update(cx, |this, cx| {
                this.tasks.looking = None;
                match found {
                    Ok(found) => this.show_tasks(found, cx),
                    Err(why) => eprintln!("agentmind: the suggested tasks could not be read: {why}"),
                }
                if std::mem::take(&mut this.tasks.again) {
                    this.look_for_tasks(cx);
                }
            });
        }));
    }

    /// The session that a link in this conversation means. None for one that is not known here.
    pub fn linked(&self, url: &str) -> Option<Arc<Session>> {
        let id = url.strip_prefix('#').or(url.strip_prefix("claude://claude.ai/epitaxy/"))?;
        let node = self.tasks.links.get(id).map(String::as_str).or(id.starts_with("session:").then_some(id))?;
        self.shared.sessions.borrow().iter().find(|session| session.is(node)).cloned()
    }

    pub(super) fn show_tasks(&mut self, found: InConversation, cx: &mut Context<Self>) {
        if self.tasks.links != found.links {
            self.tasks.links = found.links;
            cx.notify();
        }
        let found = with_plans(&self.tasks.all, found.tasks);
        // Also without a change here: what the sessions do that began stands in the card.
        if !found.is_empty() {
            cx.notify();
        }
        if found == self.tasks.all {
            return;
        }
        let old = std::mem::replace(&mut self.tasks.all, found);
        let keys: HashSet<i64> = old.iter().chain(&self.tasks.all).map(|one| one.key).collect();
        keys.into_iter().for_each(|key| self.measure_tasks(key, cx));
    }

    fn measure_tasks(&mut self, key: i64, cx: &mut Context<Self>) {
        if let Some(ix) = self.rows.iter().rposition(|row| row.key == key) {
            let up = self.scroller.read(cx).is_scrolled_up();
            self.resize(ix..ix + 1, 1, up, cx);
        }
        cx.notify();
    }

    pub(super) fn has_tasks(&self, key: i64) -> bool {
        self.tasks.all.iter().any(|one| one.key == key)
    }

    fn unfold_task(&mut self, one: &Suggested, cx: &mut Context<Self>) {
        if !self.tasks.open.remove(&one.one.id) {
            self.tasks.open.insert(one.one.id.clone());
            self.look_for_tasks(cx);
        }
        self.measure_tasks(one.key, cx);
    }

    /// One after the other, because each can make a worktree in the same repository.
    fn act_on_tasks(&mut self, all: Vec<Suggested>, start: bool, window: &mut Window, cx: &mut Context<Self>) {
        let all: Vec<_> = all.into_iter().filter(|one| self.tasks.busy.insert(one.one.id.clone())).collect();
        let shown = self.session.clone();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            for Suggested { session, one, .. } in all {
                let Ok(backend) = this.read_with(cx, |this, _| this.shared.backend.clone()) else { return };
                let (id, of) = (one.id.clone(), shown.clone().unwrap_or_default());
                let done = cx.background_spawn(async move {
                    let done = if start {
                        backend.start_suggestion(&session, &one.id)
                    } else {
                        backend.drop_suggestion(&session, &one.id)
                    };
                    (done, backend.suggestions(&of, &[]))
                });
                let (done, found) = done.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.tasks.busy.remove(&id);
                    let failed = |one: &Suggested| one.one.id == id && matches!(one.one.stage, Stage::Failed(_));
                    let told = found.as_ref().is_ok_and(|all| all.tasks.iter().any(failed));
                    if let Some(why) = done.err().filter(|_| !told) {
                        Toast::new("suggested", Tone::Bad, "That did not work")
                            .about(words::plainly(&why))
                            .show(window, cx);
                    }
                    if let Some(found) = found.ok().filter(|_| this.session == shown) {
                        this.show_tasks(found, cx);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

/// Below the message at `ix`, with the space to the next one.
pub(super) fn card(rows: &[Row], ix: usize, view: &Entity<Transcript>, cx: &App) -> Option<AnyElement> {
    let key = rows[ix].key;
    let this = view.read(cx);
    if rows[ix].done.is_some() || !this.has_tasks(key) {
        return None;
    }
    let all: Vec<_> = this.tasks.all.iter().filter(|one| one.key == key).cloned().collect();
    // One without checks takes a click of its own.
    let can = |one: &&Suggested| {
        one.one.stage.starts() && !this.tasks.busy.contains(&one.one.id) && !one.one.plan.as_ref().is_some_and(free)
    };
    let ready: Vec<_> = all.iter().filter(can).cloned().collect();
    let title = words::count(all.len(), "suggested task");
    let start_all = (ready.len() > 1).then(|| {
        let view = view.clone();
        parts::small(parts::quiet(("start-all", key as u64), "Start all")).on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.act_on_tasks(ready.clone(), true, window, cx))
        })
    });
    let head = h_flex()
        .h(theme::SMALL_BUTTON)
        .pl(theme::NEAR)
        .mb(theme::TIGHT)
        .justify_between()
        .child(title.clone())
        .children(start_all);
    let tray = panel::tray(cx)
        .id(("suggested", key as u64))
        .test_support()
        .role(Role::Group)
        .aria_label(title)
        .w_full()
        .max_w(theme::MEASURE)
        .text_size(theme::BODY)
        .child(head)
        .child(panel::card(cx).p(theme::TIGHT).children(all.iter().map(|one| row(one, view, cx))));
    let below = rows.get(ix + 1).map_or(px(0.), |next| if next.asks() { theme::BEFORE_YOU } else { theme::WIDE });
    Some(div().w_full().flex().justify_center().pt(theme::CLOSE).pb(below).child(tray).into_any_element())
}

fn row(one: &Suggested, view: &Entity<Transcript>, cx: &App) -> AnyElement {
    let (this, theme) = (view.read(cx), cx.theme());
    let quiet = theme.muted_foreground;
    let Suggested { one: task, .. } = one;
    let name = |what: &str| ElementId::from(format!("{what}-{}", task.id));
    // Another device never says with whose login it starts.
    let account = task.plan.as_ref().filter(|_| from_computer(&one.session).is_none());
    let account = account.and_then(|plan| this.shared.backend.account_of(plan));
    let busy = this.tasks.busy.contains(&task.id) || task.stage == Stage::Starting;
    let open = this.tasks.open.contains(&task.id);
    let began = match &task.stage {
        Stage::Began(id) => this.shared.sessions.borrow().iter().find(|session| session.is(id)).cloned(),
        _ => None,
    };
    // The title of one from `agentmind start` is its first line.
    let goal = task.brief.lines().map(str::trim).find(|line| !line.is_empty() && *line != task.title);
    let goal = goal.unwrap_or_default();
    let said = |words: &'static str| div().flex_none().text_size(theme::SMALL).text_color(quiet).child(words);
    let end = h_flex().flex_none().h(theme::SMALL_BUTTON).gap(theme::TIGHT);
    let end = match &task.stage {
        Stage::Open | Stage::Failed(_) | Stage::Starting => {
            let act = |start: bool| {
                let (view, one) = (view.clone(), one.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.act_on_tasks(vec![one.clone()], start, window, cx))
                }
            };
            let start = parts::normal(name("start"), "Start session");
            // Several stand below each other.
            let start = start.accessibility_label(format!("Start session: {}", task.title));
            let start = parts::small(parts::starts(start, IconName::Plus, busy)).on_click(act(true));
            let drop = parts::icon(name("dismiss"), IconName::Close, "Dismiss").size(theme::SMALL_BUTTON);
            let drop = drop.accessibility_label(format!("Dismiss: {}", task.title));
            end.child(start).child(drop.disabled(busy).on_click(act(false)))
        }
        Stage::Began(_) => match &began {
            Some(session) => end.child(state(session, cx)),
            None => end.child(said("Started")),
        },
        Stage::BeganThere => end.child(said("Started in Claude's app")),
        Stage::OnlyThere => end.child(said("Starts only in Claude's app")),
        Stage::Expired => end.child(said("Expired")),
    };
    let title = div().min_w_0().font_weight(FontWeight::MEDIUM).child(secret::line("suggested", &task.title, cx));
    let title: AnyElement = match &began {
        Some(_) => title.into_any_element(),
        None => {
            let (view, one) = (view.clone(), one.clone());
            fold(name("brief"), &task.title, open)
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(theme::TIGHT)
                        .text_size(theme::BODY)
                        .child(title)
                        .child(parts::chevron(open)),
                )
                .on_click(move |_, _, cx| view.update(cx, |this, cx| this.unfold_task(&one, cx)))
                .into_any_element()
        }
    };
    let above = h_flex().w_full().gap(theme::NEAR).child(div().flex().flex_1().min_w_0().child(title)).child(end);
    let failed = if let Stage::Failed(why) = &task.stage { Some(words::plainly(why)) } else { None };
    let whole = v_flex()
        .w_full()
        .px(theme::CLOSE)
        .py(theme::ROW_SIDE)
        .rounded(theme::ROW_RADIUS)
        .child(above)
        .when(!open || began.is_some(), |d| {
            d.child(div().pr(theme::CLOSE).text_color(quiet).child(secret::lines("goal", goal, 2, cx)))
        })
        // An agent chose how that one starts, so it can be seen without a click.
        .children(task.plan.as_ref().filter(|_| !open && task.stage.starts()).map(|plan| {
            let color = if free(plan) { theme::danger(theme) } else { quiet };
            div()
                .pt(theme::TIGHT)
                .text_size(theme::SMALL)
                .text_color(color)
                .truncate()
                .child(words::plan_short(plan, account.as_ref()))
        }))
        .children(failed.map(|why| div().pt(theme::TIGHT).text_color(theme::danger(theme)).child(why)))
        .children((open && began.is_none()).then(|| brief(one, account.as_ref(), cx)));
    let Some(session) = began else { return whole.into_any_element() };
    let (view, to) = (view.clone(), OpenSession { id: session.id.clone(), hit: None });
    parts::reached(whole.id(name("began")), cx)
        .test_support()
        .role(Role::Link)
        .aria_label(format!("{}, {}", task.title, words::state(&session)))
        .cursor_pointer()
        .hover(|d| d.bg(cx.theme().sidebar_accent))
        .on_click(move |_, _, cx| view.update(cx, |_, cx| cx.emit(to.clone())))
        .into_any_element()
}

fn fold(id: ElementId, title: &str, open: bool) -> Button {
    parts::line_button(id).accessibility_label(title.to_string()).aria_expanded(open)
}

fn state(session: &Arc<Session>, cx: &App) -> Div {
    let tone = Tone::of(session);
    h_flex()
        .gap(theme::ROW_SIDE)
        .text_size(theme::SMALL)
        .text_color(tone.color(cx.theme()))
        .child(icons::mark(session.agent, cx))
        .child(parts::sign(tone, cx))
        .child(words::state(session).to_string())
}

/// Without checks.
fn free(plan: &Plan) -> bool {
    plan.choice.mode.as_deref().is_some_and(unchecked)
}

fn brief(one: &Suggested, account: Option<&Login>, cx: &App) -> Div {
    let id = ElementId::from(format!("brief-text-{}", one.one.id));
    let text = div().p(theme::NEAR).child(secret::whole("brief", &one.one.brief, cx));
    // The conversation takes the wheel from a plain area that scrolls, but not from one of the kit.
    let text = text.overflow_y_scrollbar().id(id).max_h(theme::PRINTED);
    v_flex()
        .pt(theme::TIGHT)
        .pb(theme::TIGHT)
        .pr(theme::CLOSE)
        .gap(theme::NEAR)
        .child(div().rounded(theme::ROW_RADIUS).bg(cx.theme().muted).child(text))
        .children(one.one.plan.as_ref().map(|plan| facts(plan, account, free(plan), cx)))
}

/// How it starts: all that the person says yes to beside the task.
pub fn facts(plan: &Plan, account: Option<&Login>, free: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let facts = words::plan(plan, account).into_iter().map(|(name, value)| {
        let red = free && name == "Mode";
        h_flex()
            .items_start()
            .gap(theme::NEAR)
            .child(div().flex_none().w(theme::FACT).text_color(theme.muted_foreground).child(name))
            .child(div().flex_1().min_w_0().when(red, |d| d.text_color(theme::danger(theme))).child(value))
    });
    v_flex().gap(theme::TIGHT).children(facts)
}
