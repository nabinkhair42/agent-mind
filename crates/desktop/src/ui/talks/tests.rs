use super::*;
use core::prelude::v1::test;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};

fn party(id: &str) -> Party {
    Party { session: format!("session:{id}"), title: format!("Work {id}"), ..Party::default() }
}

fn one(id: &str, state: &str) -> Exchange {
    let said = Said {
        id: 7,
        first: true,
        words: "Which port? ".repeat(400),
        at: 5,
        state: "Waiting",
        end: false,
        queued: true,
    };
    Exchange {
        id: id.into(),
        key: id.into(),
        question: id.starts_with("ask:"),
        began: party("a"),
        other: party("b"),
        state: state.into(),
        why: String::new(),
        open: true,
        closed: false,
        began_at: 5,
        last_at: 5,
        said: vec![said],
        done: None,
    }
}

#[test]
fn a_color_means_the_same_as_everywhere() {
    let tones = ["Working", "Needs its person", "Answered", "Failed", "Waiting", "Refused"].map(tone);
    assert!(tones == [Tone::Busy, Tone::You, Tone::Good, Tone::Bad, Tone::Calm, Tone::Calm]);
}

#[gpui_kit::test]
fn the_list_opens_to_what_was_said_and_a_removed_one_leads_back(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-talks-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
    });
    let (view, cx) = cx.add_window_view(|_, cx| {
        let rich = Rich::new(cx);
        let transcript = cx.new(|cx| Transcript::new(shared.clone(), rich.clone(), ListAlignment::Top, cx));
        Talks::new(shared, transcript, rich, cx)
    });
    cx.simulate_resize(size(px(400.), px(500.)));
    let session = Arc::new(Session { id: "session:b".into(), ..Session::default() });
    view.update(cx, |view, cx| view.show(&session, cx));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.count()), None, "a session without one has no such tab");
    let label = |ix: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find(("talk", ix)).label().map(|label| label.split(", ").take(2).collect::<Vec<_>>().join(", "))
        })
    };
    view.update(cx, |view, cx| {
        view.take(Ok(vec![one("ask:1", "Answered"), one("tell:2", "Failed")]), Ok(None));
        cx.notify();
    });
    assert_eq!(label(0, cx).as_deref(), Some("Asked by Work a, Answered"), "from the other side");
    assert_eq!(label(1, cx).as_deref(), Some("Work from Work a, Failed"));
    assert_eq!(view.read_with(cx, |view, _| view.count()), Some(2));
    view.update(cx, |view, cx| {
        let talk = Talk {
            one: Exchange {
                done: Some(Done { files: vec!["src/cart.rs".into(); 30], said: "Pushed.".into(), ..Done::default() }),
                ..one("tell:2", "Answered")
            },
            times: vec!["2026-01-31 14:05".into(); 2],
            today: "2026-01-31".into(),
            older: Some("Studio".into()),
        };
        view.open = Some("tell:2".into());
        view.take(Ok(vec![one("tell:2", "Answered")]), Ok(Some(Some(talk))));
        cx.notify();
    });
    let seen = |label: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.render_frame(cx);
            window.find_all_by_label(label).len()
        })
    };
    assert_eq!(["Back to the talks", "Remove", "End"].map(|label| seen(label, cx)), [1, 1, 1]);
    view.update(cx, |view, _| {
        view.take(Ok(vec![one("ask:1", "Answered")]), Ok(Some(None)));
        assert!(view.open.is_none() && view.talk.is_none() && view.selected == 0);
    });
    let _ = std::fs::remove_dir_all(data);
}
