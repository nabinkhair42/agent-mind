use super::parts::{self, fades};
use super::{Shared, now, secret};
use crate::changes_view::{note, strip};
use crate::theme;
use agentmind_desktop::app::{BackgroundTask as Task, Output, Reply, TaskState as State, from_computer, shown_path};
use agentmind_desktop::graph::{Session, State as Does};
use agentmind_desktop::words;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::{ScrollableElement as _, Scrollbar};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

const LOOK: Duration = Duration::from_secs(1);
/// The same for a session on another device, which has to be asked.
const LOOK_THERE: Duration = Duration::from_secs(3);
const MORE: usize = 10;

pub struct Tasks {
    shared: Shared,
    session: String,
    all: Option<Reply<Vec<Task>>>,
    /// Why the last look did not work. What was read before it stays.
    late: Option<String>,
    /// Its device cannot be asked now.
    away: bool,
    /// The session did something since.
    stale: bool,
    /// By their id. None until it was read, or why it cannot be.
    open: HashMap<String, Option<Reply<Output>>>,
    ending: HashSet<String>,
    failed: Option<String>,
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
            late: None,
            away: false,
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
    pub fn show(&mut self, session: &Session, cx: &mut Context<Self>) {
        if self.session != session.id {
            *self = Self { session: session.id.clone(), ..Self::new(self.shared.clone()) };
        }
        self.away = session.state == Does::Elsewhere;
        self.stale = true;
        cx.notify();
    }

    /// Something that was read can be seen.
    pub fn holds(&self) -> bool {
        matches!(self.all, Some(Ok(_)))
    }

    fn tasks(&self) -> impl Iterator<Item = &Task> {
        self.all.iter().flatten().flatten()
    }

    pub fn running(&self) -> impl Iterator<Item = &Task> {
        self.tasks().filter(|task| task.state == State::Runs)
    }

    pub fn finished(&self) -> usize {
        self.tasks().filter(|task| task.state != State::Runs).count()
    }

    /// Whoever draws it or a part of it says so each time, because it is read only then.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        // Without its device, only what was not read yet says why.
        let asks = !(self.away && self.holds()) || self.open.values().any(Option::is_none);
        if self.reading.is_none() && asks && (self.stale || self.running().next().is_some()) {
            let look = if from_computer(&self.session).is_some() { LOOK_THERE } else { LOOK };
            self.read(if self.stale { Duration::ZERO } else { look }, cx);
        }
    }

    fn read(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let (backend, session) = (self.shared.backend.clone(), self.session.clone());
        self.stale = false;
        self.reading = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let Ok(open) = this.update(cx, |this, _| this.unprinted()) else { return };
            let asked = open.clone();
            let found = cx.background_spawn(async move { backend.background(&session, &asked) }).await;
            let _ = this.update(cx, |this, cx| {
                this.reading = None;
                let mut why = "It is not there any more.".to_string();
                let mut printed = HashMap::new();
                match found {
                    Ok(all) => {
                        let split = all.into_iter().map(|(task, output)| {
                            printed.extend(output.map(|output| (task.id.clone(), output)));
                            task
                        });
                        (this.all, this.late) = (Some(Ok(split.collect())), None);
                    }
                    Err(e) => {
                        why.clone_from(&e);
                        if this.holds() { this.late = Some(e) } else { this.all = Some(Err(e)) }
                    }
                }
                for id in open {
                    let new = printed.remove(&id).ok_or(why.clone());
                    if let Some(now) = this.open.get_mut(&id).filter(|now| new.is_ok() || !matches!(now, Some(Ok(_)))) {
                        *now = Some(new);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// Those that are open and can have printed more than was read.
    fn unprinted(&self) -> Vec<String> {
        let over = |id: &String| {
            let task = self.tasks().find(|task| task.id == *id);
            task.is_some_and(|task| task.state != State::Runs)
        };
        let whole = |(id, output): &(&String, &Option<Reply<Output>>)| matches!(output, Some(Ok(_))) && over(id);
        self.open.iter().filter(|one| !whole(one)).map(|(id, _)| id.clone()).collect()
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

    /// None for one that cannot be ended alone.
    pub fn ends(&self, task: &Task, this: &Entity<Self>) -> Option<Button> {
        let (this, id) = (this.clone(), task.id.clone());
        (task.state == State::Runs && task.stays.is_empty()).then(|| {
            parts::icon(SharedString::from(format!("end-{id}")), Icon::empty().path("stop.svg"), "Stop it")
                .loading(self.ending.contains(&id))
                .on_click(move |_, _, cx| this.update(cx, |this, cx| this.end(id.clone(), cx)))
        })
    }

    /// Why the last one was not ended.
    pub fn not_ended(&self, cx: &App) -> Option<Stateful<Div>> {
        let why = self.failed.clone()?;
        let red = theme::danger(cx.theme());
        Some(div().id("not-ended").role(Role::Alert).text_size(theme::BODY).text_color(red).child(why))
    }

    fn card(&self, task: &Task, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (quiet, open) = (theme.muted_foreground, self.open.get(&task.id));
        let time = time(task);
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
        let ends = self.ends(task, &cx.entity()).map(|button| button.mr(theme::TIGHT));
        v_flex()
            .w_full()
            .rounded(theme::SURFACE_RADIUS)
            .bg(cx.theme().muted)
            .child(h_flex().w_full().child(head).children(ends))
            .children(open.map(|output| self.printed(task, output.as_ref(), cx)))
            .into_any_element()
    }

    fn printed(&self, task: &Task, output: Option<&Reply<Output>>, cx: &App) -> Div {
        let theme = cx.theme();
        let stays = (task.state == State::Runs && !task.stays.is_empty()).then(|| {
            let words = div().text_size(theme::SMALL).font_family(theme.font_family.clone());
            words.text_color(theme.muted_foreground).child(shown_path(&task.stays))
        });
        let place = v_flex()
            .px(theme::NEAR)
            .pb(theme::NEAR)
            .gap(theme::CLOSE)
            .font_family(theme.mono_font_family.clone())
            .text_size(theme::SMALL)
            .line_height(theme::CODE_LINE)
            .text_color(theme.muted_foreground);
        let output = match output {
            None => return place.child("Reading it"),
            Some(Err(why)) => return place.child(shown_path(why)),
            Some(Ok(output)) => output,
        };
        let cut = (output.cut > 0).then(|| format!("… {} earlier", words::count(output.cut, "line")));
        let text = match output.text.as_deref() {
            None if task.state == State::Runs => "What it prints is not known yet.",
            None => "What it printed is not there any more.",
            Some("") if task.state == State::Runs => "It has printed nothing yet.",
            Some("") => "It printed nothing.",
            Some(text) => text,
        };
        let below = v_flex().pt(theme::CLOSE).border_t_1().border_color(theme.border).children(cut);
        let scrolls = div().child(secret::whole("printed", text, cx)).overflow_y_scrollbar();
        place
            .children(stays)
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

/// How long it ran, or runs already.
pub fn time(task: &Task) -> String {
    let end = task.ended.or((task.state == State::Runs).then(now));
    words::took(end.map(|end| (end - task.began).max(1) * 1000))
}

impl Render for Tasks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Only a page that is seen is drawn.
        self.look(cx);
        let all = match &self.all {
            None => return note(None, "What runs in the background is being read.", cx).into_any_element(),
            // Another device says why in a whole sentence, such as that it has to be updated.
            Some(Err(why)) => {
                let title = from_computer(&self.session).is_none().then_some("This cannot be shown");
                return note(title, shown_path(why), cx).into_any_element();
            }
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
        let failed = self.not_ended(cx);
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
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(page)
            .child(fades(&self.scroll, cx.theme().title_bar, px(0.)))
            .child(Scrollbar::vertical(&self.scroll));
        let late = self.late.as_ref().filter(|_| !self.away).map(|why| {
            let words = format!("This may be out of date. {}", shown_path(why)).into();
            div().flex_none().pt(px(10.)).child(strip(IconName::TriangleAlert, words, cx))
        });
        v_flex().size_full().children(late).child(list).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[gpui_kit::test]
    fn a_stop_that_failed_is_not_told_on_the_page_of_another_session(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-ends-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        let tasks = cx.new(|_| Tasks::new(shared));
        let session = |id: &str| Session { id: id.into(), ..Session::default() };
        let ends = |then: &str, cx: &mut TestAppContext| {
            tasks.update(cx, |tasks, cx| {
                tasks.show(&session("session:a"), cx);
                tasks.end("none".into(), cx);
                tasks.show(&session(then), cx);
            });
            cx.run_until_parked();
            tasks.read_with(cx, |tasks, _| tasks.failed.is_some())
        };
        assert_eq!([ends("session:a", cx), ends("session:b", cx)], [true, false]);
        let _ = std::fs::remove_dir_all(data); // Windows does not delete an open file.
    }
}
