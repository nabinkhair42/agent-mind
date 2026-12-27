//! Notifications of the operating system: a session finished or needs the person. The window library talks to the system on
//! threads of its own, asks for its permission with the first one, and does nothing in a program that is no app, as in tests.

use agentmind_desktop::app::Overview;
use agentmind_desktop::kept::Kept;
use agentmind_desktop::layout::Layout;
use agentmind_desktop::notify::{Notices, STILL};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

/// Outside the window, because AgentMind goes on without it.
#[derive(Default)]
struct Told(Notices);

impl Global for Told {}

/// `open` gets the id of the session.
pub fn on_click(open: impl Fn(String, &mut App) + 'static, cx: &App) {
    cx.on_system_notification_response(move |clicked, cx| open(clicked.tag.to_string(), cx));
}

/// Takes in what the sessions do now, and tells what is worth it in a moment.
pub fn see(overview: &Overview, layout: &Rc<Cell<Layout>>, kept: &Arc<Mutex<Kept>>, cx: &mut App) {
    let now = cx.background_executor().now();
    if !cx.default_global::<Told>().0.see(overview, now) {
        return;
    }
    let (layout, kept) = (layout.clone(), kept.clone());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STILL).await;
        cx.update(|cx| {
            let front = cx
                .windows()
                .into_iter()
                .any(|window| window.update(cx, |_, window, _| window.is_window_active()).unwrap_or_default());
            let now = cx.background_executor().now();
            let kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
            for notice in cx.default_global::<Told>().0.settle(now, &layout.get(), front, &kept) {
                cx.show_system_notification(SystemNotification {
                    // A newer one for the same session takes its place.
                    tag: notice.session.into(),
                    title: notice.title.into(),
                    body: notice.body.into(),
                    actions: Vec::new(),
                });
            }
        });
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentmind_desktop::graph::{Latest, Session, State};
    // The kit has a `test` of its own.
    use core::prelude::v1::test;

    fn overview(state: State, needs_you: Option<&str>) -> Overview {
        let session = Session {
            id: "session:a".into(),
            title: "Count".into(),
            project: "shop".into(),
            at: 0,
            agent: None,
            computer: None,
            state,
            needs_you: needs_you.map(String::from),
            blocked: None,
            folder: None,
            worktree: None,
            removed: None,
            resumes: false,
            latest: Latest::default(),
            agents_working: 0,
            queued: 0,
            failed: None,
            followup: None,
            model: None,
            effort: None,
            was_open: false,
            goes_on: false,
            needs_app: false,
            copies: false,
            others: Vec::new(),
            joinable: false,
            attach: None,
            paused: None,
            rights: None,
            earlier: Vec::new(),
            account: None,
            speaks: None,
        };
        Overview { sessions: vec![Arc::new(session)], ..Overview::default() }
    }

    #[gpui_kit::test]
    fn the_system_gets_one_notification_and_a_click_names_the_session(cx: &mut TestAppContext) {
        let (layout, kept) = (Rc::default(), Arc::default());
        let clicked = Rc::new(Cell::new(None));
        let told = clicked.clone();
        cx.update(|cx| {
            cx.set_app_identity("made.up", "Made up");
            on_click(move |session, _| told.set(Some(session)), cx);
        });
        let see = |cx: &mut TestAppContext, state, needs_you| {
            cx.update(|cx| super::see(&overview(state, needs_you), &layout, &kept, cx))
        };
        see(cx, State::Working, None);
        see(cx, State::Working, Some("Wants to run rm -r made-up"));
        see(cx, State::Ready, None);
        assert!(cx.shown_system_notifications().is_empty());
        cx.executor().advance_clock(STILL);
        cx.run_until_parked();
        let shown = cx.shown_system_notifications();
        let words: Vec<_> = shown.iter().map(|one| (one.title.as_ref(), one.body.as_ref())).collect();
        assert_eq!(words, [("Count", "Finished · shop")]);

        cx.simulate_system_notification_response(SystemNotificationResponse {
            tag: shown[0].tag.clone(),
            action_id: None,
        });
        assert_eq!(clicked.take().as_deref(), Some("session:a"));
    }
}
