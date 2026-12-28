use super::*;
use crate::ui::Shared;
// The kit has a `test` of its own.
use core::prelude::v1::test;

#[gpui_kit::test]
fn what_was_asked_for_one_session_does_not_come_to_another(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-switch-{}", std::process::id()));
    let shared = Shared::made_up(data.clone(), cx);
    cx.update(gpui_kit::init);
    let away = |id: &str| Source {
        of: Of::Session(id.into()),
        place: Place::Elsewhere { why: "It is away.".into(), reconnect: Some("made-up".into()) },
        commit: None,
    };
    let (changes, cx) =
        cx.add_window_view(|window, cx| Changes::new(shared.backend.clone(), Layout::default(), window, cx));
    changes.update_in(cx, |changes, window, cx| {
        // A file can be clicked before the session was read.
        changes.show_file("cart.rs".into(), None, window, cx);
        changes.show(away("a"), window, cx);
        assert!(changes.wanted.is_some());
        changes.reconnect("made-up".into(), cx);
    });
    cx.run_until_parked();
    assert!(changes.read_with(cx, |changes, _| matches!(changes.reconnecting, Some(Err(_)))));
    changes.update_in(cx, |changes, window, cx| {
        changes.reconnect("made-up".into(), cx);
        changes.show(away("b"), window, cx);
    });
    cx.run_until_parked();
    assert!(changes.read_with(cx, |changes, _| changes.reconnecting.is_none() && changes.wanted.is_none()));
    let _ = std::fs::remove_dir_all(data);
}
