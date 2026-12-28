//! What the agent of a session runs in the background, as in Claude's app: what runs now, with a button that ends it, and
//! below that what is over. One opens to its command and what it printed.

use super::parts::{self, fades};
use super::{Shared, now, secret};
use crate::changes_view::note;
use crate::theme;
use agentmind_desktop::app::{BackgroundTask as Task, Output, TaskState as State, shown_path};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// How often it looks while something runs.
const LOOK: Duration = Duration::from_secs(1);
/// So many of those that are over stand there at first, and come with each click on "Show more".
const MORE: usize = 10;

pub struct Tasks {
    shared: Shared,
    session: String,
    /// None until they were read.
    all: Option<Result<Vec<Task>, String>>,
    /// The session did something since.
    stale: bool,
    /// What the open ones printed, by their id. None until that was read.
    open: HashMap<String, Option<Output>>,
    /// Those that a click ends.
    ending: HashSet<String>,
    failed: Option<String>,
    /// Whether those that are over are folded away, and how many of them stand there.
    folded: bool,
    most: usize,
    scroll: ScrollHandle,
    reading: Option<gpui_kit::Task<()>>,
}

impl Tasks {
    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            session: String::new(),
            all: None,
            stale: true,
            open: HashMap::new(),
            ending: HashSet::new(),
            failed: None,
            folded: false,
            most: MORE,
            scroll: ScrollHandle::new(),
            reading: None,
        }
    }

    /// The session on the page, again whenever it did something. It is only read while somebody looks.
    pub fn show(&mut self, session: &str, cx: &mut Context<Self>) {
        if self.session != session {
            *self = Self { session: session.into(), ..Self::new(self.shared.clone()) };
        }
        self.stale = true;
        cx.notify();
    }

    fn runs(&self) -> bool {
        self.all.iter().flatten().flatten().any(|task| task.state == State::Runs)
    }

    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let (backend, session) = (self.shared.backend.clone(), self.session.clone());
        self.stale = false;
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let Ok(open) = this.update(cx, |this, _| this.open.keys().cloned().collect::<Vec<_>>()) else { return };
            let asked = session.clone();
            let read = cx.background_spawn(async move {
                let all = backend.background(&asked);
                let of = |id: &String| all.as_ref().ok()?.iter().find(|task| task.id == *id).map(Task::output);
                let printed: Vec<_> = open.iter().map(|id| (id.clone(), of(id))).collect();
                (all, printed)
            });
            let (all, printed) = read.await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                if this.session == session {
                    this.all = Some(all);
                    for (id, output) in printed {
                        // It can have been closed meanwhile.
                        this.open.entry(id).and_modify(|now| *now = output);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn press(&mut self, id: String, cx: &mut Context<Self>) {
        if self.open.remove(&id).is_none() {
            self.open.insert(id, None);
            self.reading = None;
            self.stale = true;
        }
        cx.notify();
    }

    fn end(&mut self, id: String, cx: &mut Context<Self>) {
        self.ending.insert(id.clone());
        self.failed = None;
        let (backend, session) = (self.shared.backend.clone(), self.session.clone());
        let (asked, task) = (session.clone(), id.clone());
        let done = cx.background_spawn(async move { backend.end_background(&asked, &task) });
        cx.spawn(async move |this, cx| {
            let done = done.await;
            let _ = this.update(cx, |this, cx| {
                if this.session == session {
                    this.ending.remove(&id);
                    (this.failed, this.stale) = (done.err(), true);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn card(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (quiet, open) = (theme.muted_foreground, self.open.get(&task.id));
        let runs = task.state == State::Runs;
        let time = words::took(task.ended.or(runs.then(now)).map(|end| (end - task.began).max(1) * 1000));
        let says = match (task.state, task.code) {
            (State::Runs | State::Done, _) => None,
            (State::Failed, Some(code)) => Some(format!("Exit code {code}")),
            (State::Failed, None) => Some("Failed".into()),
            (State::Stopped, _) => Some("Stopped".into()),
            (State::Unknown, _) => Some("No end recorded".into()),
        };
        let name = shown_path(&task.name);
        let label = [Some(name.clone()), says.clone(), Some(time.clone())].into_iter().flatten();
        let label = label.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
        let failed = task.state == State::Failed;
        let beside = h_flex()
            .flex_none()
            .gap(theme::CLOSE)
            .text_size(theme::SMALL)
            .text_color(quiet)
            .font_features(theme::numbers())
            .children(says.map(|says| div().when(failed, |d| d.text_color(theme::danger(theme))).child(says)))
            .child(time);
        let chevron = if open.is_some() { IconName::ChevronDown } else { IconName::ChevronRight };
        let words = h_flex()
            .w_full()
            .gap(theme::CLOSE)
            .text_size(theme::BODY)
            .child(div().min_w_0().child(secret::line("task", &name, cx)))
            .child(Icon::new(chevron).with_size(theme::MARK).flex_none().text_color(quiet))
            .child(div().flex_1())
            .child(beside);
        let id = task.id.clone();
        let head = Button::new(SharedString::from(format!("task-{id}")))
            .ghost()
            .flex_1()
            .min_w_0()
            .h(theme::TO_OPEN_ROW)
            .px(theme::NEAR)
            .rounded(theme::SURFACE_RADIUS)
            .accessibility_label(label)
            .aria_expanded(open.is_some())
            .child(words)
            .on_click(cx.listener(move |this, _, _, cx| this.press(id.clone(), cx)));
        let id = task.id.clone();
        let ends = runs.then(|| {
            parts::icon(SharedString::from(format!("end-{id}")), Icon::empty().path("stop.svg"), "Stop it")
                .loading(self.ending.contains(&id))
                .mr(theme::TIGHT)
                .on_click(cx.listener(move |this, _, _, cx| this.end(id.clone(), cx)))
        });
        v_flex()
            .w_full()
            .rounded(theme::SURFACE_RADIUS)
            .bg(cx.theme().muted)
            .child(h_flex().w_full().child(head).children(ends))
            .children(open.map(|output| self.printed(task, output.as_ref(), cx)))
            .into_any_element()
    }

    fn printed(&self, task: &Task, output: Option<&Output>, cx: &App) -> Div {
        let theme = cx.theme();
        let place = v_flex()
            .px(theme::NEAR)
            .pb(theme::NEAR)
            .gap(theme::CLOSE)
            .font_family(theme.mono_font_family.clone())
            .text_size(theme::SMALL)
            .line_height(theme::CODE_LINE)
            .text_color(theme.muted_foreground);
        let Some(output) = output else { return place.child("Reading it") };
        let cut = (output.cut > 0).then(|| format!("… {} earlier", words::count(output.cut, "line")));
        let text = match output.text.as_deref() {
            None => "What it printed is not there any more.",
            Some("") if task.state == State::Runs => "It has printed nothing yet.",
            Some("") => "It printed nothing.",
            Some(text) => text,
        };
        let below = v_flex().pt(theme::CLOSE).border_t_1().border_color(theme.border).children(cut);
        let scrolls = div().child(secret::whole("printed", text, cx)).overflow_y_scrollbar();
        place
            .child(div().text_color(theme.foreground).child(secret::whole("asked", &format!("$ {}", output.asked), cx)))
            .child(below.child(scrolls.id(SharedString::from(format!("printed-{}", task.id))).max_h(theme::PRINTED)))
    }

    fn heading(&self, name: &'static str, count: usize, cx: &App) -> Div {
        h_flex()
            .gap(theme::TIGHT)
            .text_size(theme::BODY)
            .text_color(cx.theme().muted_foreground)
            .child(name)
            .child(div().font_features(theme::numbers()).child(words::number(count)))
    }
}

impl Render for Tasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only a page that is seen is drawn, so it looks only then.
        if self.reading.is_none() && (self.stale || self.runs()) {
            self.read(if self.stale { Duration::ZERO } else { LOOK }, cx);
        }
        let all = match &self.all {
            None => return note(None, "What runs in the background is being read.", cx).into_any_element(),
            Some(Err(why)) => return note(Some("This cannot be read"), why.clone(), cx).into_any_element(),
            Some(Ok(all)) if all.is_empty() => {
                return note(
                    Some("Nothing in the background"),
                    "Commands that the agent runs beside its work stand here.",
                    cx,
                )
                .into_any_element();
            }
            Some(Ok(all)) => all.clone(),
        };
        let (running, over): (Vec<_>, Vec<_>) = all.into_iter().partition(|task| task.state == State::Runs);
        let failed = self.failed.clone().map(|why| {
            div()
                .id("not-ended")
                .role(Role::Alert)
                .text_size(theme::BODY)
                .text_color(theme::danger(cx.theme()))
                .child(why)
        });
        let section = || v_flex().w_full().gap(theme::CLOSE);
        let now = (!running.is_empty()).then(|| {
            let cards = running.iter().map(|task| self.card(task, cx)).collect::<Vec<_>>();
            section().child(self.heading("Running", running.len(), cx)).children(failed).children(cards)
        });
        let ended = (!over.is_empty()).then(|| {
            let chevron = if self.folded { IconName::ChevronRight } else { IconName::ChevronDown };
            let head = self.heading("Finished", over.len(), cx).child(Icon::new(chevron).with_size(theme::MARK));
            let head = Button::new("finished")
                .ghost()
                .small()
                .ml(-theme::CLOSE)
                .px(theme::CLOSE)
                .accessibility_label(format!("Finished, {}", words::number(over.len())))
                .aria_expanded(!self.folded)
                .child(head)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.folded ^= true;
                    cx.notify();
                }));
            let most = if self.folded { 0 } else { self.most };
            let cards = over.iter().take(most).map(|task| self.card(task, cx)).collect::<Vec<_>>();
            let more = (!self.folded && over.len() > most).then(|| {
                parts::quiet("more-tasks", "Show more").on_click(cx.listener(|this, _, _, cx| {
                    this.most += MORE * 2;
                    cx.notify();
                }))
            });
            section().items_start().child(head).children(cards).children(more)
        });
        let page = div()
            .id("background")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(v_flex().w_full().p(theme::NEAR).gap(theme::WIDE).children(now).children(ended));
        div()
            .relative()
            .size_full()
            .child(page)
            .child(fades(&self.scroll, cx.theme().title_bar, px(0.)))
            .child(Scrollbar::vertical(&self.scroll))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_stop_that_failed_is_not_told_on_the_page_of_another_session(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-ends-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        let tasks = cx.new(|_| Tasks::new(shared));
        let ends = |then: &str, cx: &mut TestAppContext| {
            tasks.update(cx, |tasks, cx| {
                tasks.show("session:a", cx);
                tasks.end("none".into(), cx);
                tasks.show(then, cx);
            });
            cx.run_until_parked();
            tasks.read_with(cx, |tasks, _| tasks.failed.is_some())
        };
        assert_eq!([ends("session:a", cx), ends("session:b", cx)], [true, false]);
        let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
    }
}
