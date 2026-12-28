use super::super::picker::{Chosen, Picker};
use super::super::{Shared, parts};
use super::archived::offer;
use super::{Page, card, heading, say, still_loading};
use crate::theme;
use agentmind_desktop::app::{Event, Reply};
use agentmind_desktop::graph::Session;
use agentmind_desktop::words::{self, title_of};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

const AGAIN: Duration = Duration::from_secs(2);
const COPIED: Duration = Duration::from_secs(2);
/// The most rows of each card. One session alone has fewer.
const PROBLEMS: usize = 5;
const EVENTS: usize = 100;

pub struct Diagnostics {
    shared: Shared,
    sessions: Vec<Arc<Session>>,
    session: Entity<Picker>,
    /// Asked for from the menu of a session, which may have no event yet.
    wanted: Option<String>,
    /// All that was read last, and those of the chosen session. None until then.
    events: Option<Reply<[Vec<Event>; 2]>>,
    open: Option<i64>,
    /// The local date, to leave it out of today's times.
    today: String,
    copied: Option<Result<(), String>>,
    _reading: Task<()>,
    _chosen: Subscription,
}

impl Diagnostics {
    pub fn new(shared: Shared, sessions: Vec<Arc<Session>>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session =
            cx.new(|cx| Picker::new("Session", Some("Find a session"), Vec::new(), None, window, cx).at_top());
        let chosen = cx.subscribe(&session, |this, picker, _: &Chosen, cx| {
            let id = picker.read(cx).chosen(cx).filter(|id| !id.is_empty()).cloned();
            this.of_session(id, cx);
        });
        let mut this = Self {
            shared,
            sessions,
            session,
            wanted: None,
            events: None,
            open: None,
            today: String::new(),
            copied: None,
            _reading: Task::ready(()),
            _chosen: chosen,
        };
        this.read(cx);
        this
    }

    pub fn show(&mut self, sessions: Vec<Arc<Session>>, cx: &mut Context<Self>) {
        self.sessions = sessions;
        self.arrange(cx);
    }

    pub fn of_session(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        (self.wanted, self.open) = (id, None);
        self.read(cx);
    }

    /// The session with all that went before it in the same chat.
    fn ids(&self) -> Vec<String> {
        let Some(id) = &self.wanted else { return Vec::new() };
        let session = self.sessions.iter().find(|session| session.is(id));
        session.map_or_else(
            || vec![id.clone()],
            |session| std::iter::once(&session.id).chain(&session.earlier).cloned().collect(),
        )
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        self._reading = cx.spawn(async move |this, cx| {
            // Anew each time, because a chat can go on in another session.
            while let Ok(ids) = this.update(cx, |this, _| this.ids()) {
                let backend = backend.clone();
                let read = cx.background_spawn(async move {
                    let all = backend.log(&[])?;
                    let these = if ids.is_empty() { all.events.clone() } else { backend.log(&ids)?.events };
                    Ok((all.today, [all.events, these]))
                });
                let (today, events) = match read.await {
                    Ok((today, events)) => (today, Ok(events)),
                    Err(why) => (String::new(), Err(why)),
                };
                let _ = this.update(cx, |this, cx| {
                    if this.events.as_ref() != Some(&events) || this.today != today {
                        (this.events, this.today) = (Some(events), today);
                        this.arrange(cx);
                    }
                });
                cx.background_executor().timer(AGAIN).await;
            }
        });
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let all = self.events.as_ref().and_then(|events| events.as_ref().ok()).map(|[all, _]| all.as_slice());
        let main = |id: &str| self.sessions.iter().find(|session| session.is(id)).map(|session| session.id.as_str());
        let ids = all.unwrap_or_default().iter().map(|event| event.session.as_str()).chain(self.wanted.as_deref());
        let ids: Vec<&str> = ids.filter_map(main).collect();
        let (wanted, sessions) = (self.wanted.as_deref().and_then(main).map(String::from), &self.sessions);
        let says = |id: &str| {
            let title = title_of(id, sessions).unwrap_or("All sessions".into());
            (title.into(), Icon::new(assets::IconName::MessageSquare))
        };
        self.session.update(cx, |picker, cx| picker.choose(&wanted.unwrap_or_default(), cx));
        offer(&self.session, "All sessions", ids.into_iter(), says, cx);
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let backend = self.shared.backend.clone();
        let making = cx.background_spawn(async move { backend.log_report() });
        cx.spawn(async move |this, cx| {
            let report = making.await;
            let _ = this.update(cx, |this, cx| {
                this.copied = Some(report.map(|text| cx.write_to_clipboard(ClipboardItem::new_string(text))));
                cx.notify();
            });
            cx.background_executor().timer(COPIED).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn row(&self, group: &'static str, event: &Event, cx: &mut Context<Self>) -> AnyElement {
        let (id, open, theme) = (event.id, self.open == Some(event.id), cx.theme());
        let quiet = theme.muted_foreground;
        let color = if event.what.is_problem() { theme::danger(theme) } else { theme.foreground };
        let title = title_of(&event.session, &self.sessions).filter(|_| self.wanted.is_none());
        let at = words::clock(event.at.get(..16).unwrap_or_default(), &self.today);
        let whole = event.line(title.as_deref());
        let label = format!("{at}, {whole}");
        // A long title is cut, never what happened.
        let line = match title.as_deref().and_then(|title| whole.strip_prefix(title)) {
            Some(says) if !open => h_flex()
                .w_full()
                .min_w_0()
                .child(div().min_w_0().truncate().child(title.clone().unwrap_or_default()))
                .child(div().flex_none().child(says.to_string())),
            _ => div().w_full().whitespace_normal().child(whole),
        };
        let line = line.text_color(color);
        let about = open.then(|| {
            let why = Some(&event.why)
                .filter(|why| !why.is_empty())
                .map(|why| div().w_full().text_color(color).child(why.clone()));
            v_flex()
                .w_full()
                .whitespace_normal()
                .pt(theme::TIGHT)
                .gap(px(2.))
                .text_size(theme::SMALL)
                .text_color(quiet)
                .children(why)
                .child(words::about_event(event))
        });
        Button::new((group, id as u64))
            .text()
            .w_full()
            .h_auto()
            .px_0()
            .py(theme::CLOSE)
            .aria_expanded(open)
            .accessibility_label(label)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_start()
                    .gap(theme::NEAR)
                    .text_size(theme::BODY)
                    .line_height(theme::CODE_LINE)
                    .child(div().flex_none().text_color(quiet).font_features(theme::numbers()).child(at))
                    .child(v_flex().flex_1().min_w_0().text_left().child(line).children(about)),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.open = (this.open != Some(id)).then_some(id);
                cx.notify();
            }))
            .into_any_element()
    }

    fn cards(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Div> {
        let one = |row: AnyElement, cx: &App| vec![card("Events", None, [row], None, cx)];
        let events = match &self.events {
            None => return one(still_loading("events", "Reading the log", window, cx), cx),
            Some(Err(why)) => {
                let why = say("log-problem", Err(format!("The log cannot be read. {why}").into()), cx);
                return one(why.py(theme::NEAR).into_any_element(), cx);
            }
            Some(Ok([_, these])) if these.is_empty() => {
                let none = say("no-events", Ok("Nothing happened in the last 14 days.".into()), cx);
                return one(none.py(theme::NEAR).into_any_element(), cx);
            }
            Some(Ok([_, these])) => these,
        };
        let problems: Vec<_> = events
            .iter()
            .filter(|event| event.what.is_problem())
            .take(PROBLEMS)
            .map(|event| self.row("problem", event, cx))
            .collect();
        let rows: Vec<_> = events.iter().take(EVENTS).map(|event| self.row("event", event, cx)).collect();
        let problems = (!problems.is_empty()).then(|| card("Problems", None, problems, None, cx));
        problems.into_iter().chain([card("Events", None, rows, None, cx)]).collect()
    }
}

impl Render for Diagnostics {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (label, icon) = match self.copied {
            Some(Ok(())) => ("Copied", Icon::new(IconName::Check)),
            _ => ("Copy report", Icon::new(IconName::Copy)),
        };
        let copy = parts::normal("copy-report", label)
            .icon(icon)
            .tooltip("The last hour, without titles, folders or names")
            .on_click(cx.listener(|this, _, _, cx| this.copy(cx)));
        let icon = Icon::new(assets::IconName::MessageSquare);
        let above = h_flex()
            .flex_wrap()
            .justify_between()
            .gap(theme::CLOSE)
            .child(div().min_w_0().child(Picker::draw(&self.session, "", icon, None, false, cx)))
            .child(copy);
        let failed = self.copied.as_ref().and_then(|copied| copied.as_ref().err());
        let failed = failed.map(|why| say("copy-problem", Err(format!("Nothing was copied. {why}").into()), cx));
        let cards = self.cards(window, cx);
        v_flex()
            .w_full()
            .child(heading(Page::Diagnostics, cx))
            .child(v_flex().gap(theme::NEAR).child(above).children(failed).children(cards))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gpui_kit::component::Root;

    #[gpui_kit::test]
    fn the_events_of_a_chat_go_on_with_its_next_session(cx: &mut TestAppContext) {
        let data = std::env::temp_dir().join(format!("agentmind-chat-{}", std::process::id()));
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::apply(cx);
        });
        let backend = shared.backend.clone();
        let first = Session { id: "session:a".into(), ..Session::default() };
        let next = Session { id: "session:b".into(), earlier: vec![first.id.clone()], ..Session::default() };
        let mut page = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| Diagnostics::new(shared, vec![first.into()], window, cx));
            page = Some(view.clone());
            Root::new(view, window, cx)
        });
        let page = page.unwrap();
        page.update(cx, |page, cx| page.of_session(Some("session:a".into()), cx));
        cx.run_until_parked();
        // The first look at the log makes its table.
        backend.log(&[]).unwrap();
        let folders = agentmind_engine::Folders { data: data.clone(), ..Default::default() };
        let store = agentmind::store::Store::open(&folders.graph()).unwrap();
        let sql = "INSERT INTO event(at, session, way, what, why) VALUES (unixepoch(), 'b', '', 'started', '')";
        store.conn.execute(sql, []).unwrap();
        page.update(cx, |page, cx| page.show(vec![next.into()], cx));
        cx.executor().advance_clock(AGAIN);
        cx.run_until_parked();
        let found = page.read_with(cx, |page, _| match &page.events {
            Some(Ok(events)) => events.each_ref().map(Vec::len),
            _ => panic!("nothing was read"),
        });
        assert_eq!(found, [1, 1]);
        drop((store, backend));
        let _ = std::fs::remove_dir_all(data);
    }
}
