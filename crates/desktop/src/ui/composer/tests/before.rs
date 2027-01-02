use super::*;
use crate::ui::new_task::{DRAFT, NewTask};
use agentmind::store::{Store, put_edge, put_node};
use agentmind_desktop::app::{HERE, QUOTED};
use agentmind_desktop::drafts::{Edit, Named};
use agentmind_desktop::pictures::{noted, with};

/// The keys that the kit gives to a text need the focus and a drawn window.
struct Shop {
    data: std::path::PathBuf,
    shared: Shared,
}

impl Shop {
    fn new(name: &str, cx: &mut TestAppContext) -> Self {
        let data = std::env::temp_dir().join(format!("agentmind-before-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let shared = Shared::made_up(data.clone(), cx);
        cx.update(gpui_kit::init);
        Self { data, shared }
    }

    fn say(&self, session: &str, n: usize, text: &str) {
        let mut store = Store::open(&self.data.join("graph.db")).unwrap();
        let tx = store.conn.transaction().unwrap();
        let (id, at) = (format!("message:{session}:{n}"), format!("2026-03-01T10:{n:02}:00Z"));
        put_node(&tx, &id, "message", "user", text, &at).unwrap();
        put_edge(&tx, &id, "said_in", &format!("session:{session}"), &at).unwrap();
        tx.commit().unwrap();
    }

    fn session(&self, id: &str) -> Arc<Session> {
        Arc::new(Session {
            id: format!("session:{id}"),
            title: format!("Title {id}"),
            project: "me/shop".into(),
            state: State::Ready,
            folder: Some(self.data.clone()),
            ..Default::default()
        })
    }

    fn composer<'a>(&self, cx: &'a mut TestAppContext) -> (Entity<Composer>, &'a mut VisualTestContext) {
        let (shared, session) = (self.shared.clone(), self.session("a"));
        let (composer, cx) = cx.add_window_view(|window, cx| {
            let mut composer = Composer::new(shared, window, cx);
            composer.show(session, window, cx);
            composer.focus(window, cx);
            composer
        });
        cx.run_until_parked();
        (composer, cx)
    }
}

impl Drop for Shop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.data);
    }
}

/// What stands in the box after these keys, as the agent would get it, and where the caret is.
fn press(composer: &Entity<Composer>, keys: &str, cx: &mut VisualTestContext) -> (String, usize) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
    composer.read_with(cx, |composer, cx| {
        (composer.chooser.read(cx).whole(cx), composer.input.read(cx).selected_range().start)
    })
}

fn put(composer: &Entity<Composer>, text: &str, caret: usize, cx: &mut VisualTestContext) {
    composer.update_in(cx, |composer, window, cx| {
        composer.shared.drafts().write("session:a", text.into());
        composer.fill(window, cx);
        composer.input.update(cx, |input, cx| input.set_selected_range(caret..caret, cx));
    });
    cx.run_until_parked();
}

fn at(text: &str) -> (String, usize) {
    (text.into(), 0)
}

#[gpui_kit::test]
fn up_goes_back_and_down_brings_the_draft_again(cx: &mut TestAppContext) {
    let shop = Shop::new("walk", cx);
    for (n, text) in ["First", "Second\nin two lines", "Third", "Third"].into_iter().enumerate() {
        shop.say("a", n + 1, text);
    }
    let (composer, cx) = shop.composer(cx);
    assert_eq!(press(&composer, "up", cx), at("Third"), "in an empty box");
    assert_eq!(press(&composer, "up", cx), at("Second\nin two lines"));
    assert_eq!([press(&composer, "up", cx), press(&composer, "up up", cx)], [at("First"), at("First")]);
    assert_eq!(press(&composer, "down down", cx), at("Third"));
    assert_eq!([press(&composer, "down", cx), press(&composer, "down", cx)], [at(""), at("")]);
    // Before the messages are there, each key counts.
    assert_eq!(press(&composer, "up up up down", cx), at("Second\nin two lines"));
    press(&composer, "down down", cx);

    let long = "One line\nand another one\nand the last";
    put(&composer, long, long.len(), cx);
    let (text, caret) = press(&composer, "up", cx);
    assert_eq!(text, long);
    assert!((9..25).contains(&caret), "it only moved the caret: {caret}");
    let (text, caret) = press(&composer, "up", cx);
    assert!(text == long && caret < 9);
    put(&composer, long, 0, cx);
    composer.update(cx, |composer, cx| composer.input.update(cx, |input, cx| input.set_selected_range(0..3, cx)));
    assert_eq!(press(&composer, "up", cx).0, long, "something is selected");
    put(&composer, long, 0, cx);
    assert_eq!(press(&composer, "up", cx), at("Third"));
    assert_eq!(press(&composer, "up", cx), at("Second\nin two lines"));
    // From within an earlier message the keys only move the caret.
    // On a Mac, Up in the first line also goes to its start.
    let caret = if cfg!(target_os = "macos") { 0 } else { 1 };
    assert_eq!(press(&composer, "right up", cx), ("Second\nin two lines".into(), caret));
    assert_eq!(press(&composer, "right down", cx).0, "Second\nin two lines");
    composer.update(cx, |composer, cx| composer.input.update(cx, |input, cx| input.set_selected_range(0..0, cx)));
    assert_eq!(shop.shared.drafts().text("session:a"), long, "it waits");
    assert_eq!(press(&composer, "down down", cx), at(long));

    // A changed one is a draft, and the one before it is still there.
    press(&composer, "up", cx);
    cx.simulate_input("Not ");
    assert_eq!(shop.shared.drafts().text("session:a"), "Not Third");
    let (text, caret) = press(&composer, "down", cx);
    assert!(text == "Not Third" && caret > 0, "it is no earlier message any more");
    composer.update(cx, |composer, cx| composer.input.update(cx, |input, cx| input.set_selected_range(0..0, cx)));
    assert_eq!([press(&composer, "up", cx), press(&composer, "up", cx)], [at(long), at("Third")]);
    assert_eq!(press(&composer, "down down", cx), at("Not Third"));
}

#[gpui_kit::test]
fn nothing_is_lost_when_an_earlier_message_goes_out_or_the_page_turns(cx: &mut TestAppContext) {
    let shop = Shop::new("sent", cx);
    shop.say("a", 1, "Why?");
    shop.say("b", 1, "Of the other session");
    let (composer, cx) = shop.composer(cx);
    put(&composer, "Half", 0, cx);
    assert_eq!(press(&composer, "up", cx), at("Why?"));
    let turn = |to: &str, cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| composer.show(shop.session(to), window, cx));
        cx.run_until_parked();
    };
    turn("b", cx);
    assert_eq!([press(&composer, "up", cx), press(&composer, "up", cx)], [(); 2].map(|_| at("Of the other session")));
    turn("a", cx);
    assert_eq!(press(&composer, "", cx).0, "Half");

    put(&composer, "Half", 0, cx);
    press(&composer, "up", cx);
    let sent = |cx: &mut VisualTestContext| {
        composer.update_in(cx, |composer, window, cx| {
            // Nothing here takes it to the queue.
            composer.shared.drafts().bring("session:a");
            composer.send(false, window, cx);
        });
        cx.run_until_parked();
        shop.shared.drafts().next("session:a").map(|(_, next)| next.text)
    };
    assert_eq!(sent(cx).as_deref(), Some("Why?"));
    assert_eq!(press(&composer, "", cx), at(""), "Enter empties the box");
    assert_eq!([press(&composer, "up", cx), press(&composer, "up", cx)], [at("Why?"), at("Half")]);
    assert_eq!(press(&composer, "down down", cx), at(""));

    // A follow-up that is being changed is no place for others.
    shop.shared.drafts().edits.insert(
        "session:a".into(),
        Edit { followup: 1, whole: "Queued".into(), was: "Queued".into(), now: "Queued".into() },
    );
    composer.update_in(cx, |composer, window, cx| {
        composer.fill(window, cx);
        composer.input.update(cx, |input, cx| input.set_selected_range(0..0, cx));
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(press(&composer, "up", cx), at("Queued"));
}

#[gpui_kit::test]
fn chips_and_pictures_come_back_where_they_are_still_there(cx: &mut TestAppContext) {
    let shop = Shop::new("chips", cx);
    std::fs::write(shop.data.join("cart.rs"), "").unwrap();
    let below = |name: &str, id: &str| format!("\n\n{name}\n{QUOTED} About it:\n> session: session:{id}");
    let text = "See @cart.rs, @gone.rs, @\"Title b\" and @Gone";
    shop.say("a", 1, &format!("{text}{}{}", below("@\"Title b\"", "b"), below("@Gone", "gone")));
    shop.say("a", 2, "[Picture]\nLike this");
    shop.shared.sessions.replace(vec![shop.session("a"), shop.session("b")]);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let copy = shop.shared.backend.keep_picture(&png.into_inner()[..]).unwrap().unwrap();
    let (composer, cx) = shop.composer(cx);
    shop.shared.drafts().named.insert("@plan.pdf".into(), Named::File("plan.pdf".into()));
    let own = with("Half of @plan.pdf", &[copy]);
    put(&composer, &own, 0, cx);
    let chips = |cx: &mut VisualTestContext| {
        composer.read_with(cx, |composer, cx| {
            composer.input.read(cx).tokens().iter().map(|token| token.token().id().to_string()).collect::<Vec<_>>()
        })
    };
    assert_eq!(press(&composer, "up", cx), at("Like this"), "its picture is gone");
    composer.read_with(cx, |composer, cx| {
        assert_eq!(composer.chooser.read(cx).note(cx).unwrap(), "A picture is no longer here");
        assert!(!composer.chooser.read(cx).adding());
    });
    assert_eq!(press(&composer, "up", cx), at(text));
    assert_eq!(chips(cx), ["@cart.rs", "@\"Title b\""]);
    composer.read_with(cx, |composer, cx| assert_eq!(composer.chooser.read(cx).named(cx)[0].id, "session:b"));
    assert_eq!(press(&composer, "down down", cx), at(&own));
    assert_eq!((chips(cx), &*noted(&own)), (vec!["@plan.pdf".to_string()], "[Picture]\nHalf of @plan.pdf"));
}

#[gpui_kit::test]
fn an_open_list_and_a_word_that_is_being_composed_keep_the_keys(cx: &mut TestAppContext) {
    let shop = Shop::new("list", cx);
    shop.say("a", 1, "Why?");
    let (composer, cx) = shop.composer(cx);
    composer.update(cx, |composer, cx| composer.chooser.update(cx, |chooser, cx| chooser.offer(cx)));
    cx.run_until_parked();
    assert_eq!(press(&composer, "up", cx), at(""), "the choice moves");
    assert_eq!(press(&composer, "escape up", cx), at("Why?"));
    press(&composer, "down", cx);
    composer.update_in(cx, |composer, window, cx| {
        composer.input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "न", Some(0..0), window, cx);
            assert!(input.marked_text_range(window, cx).is_some());
        });
    });
    cx.run_until_parked();
    assert_eq!(press(&composer, "up", cx).0, "न");
}

#[gpui_kit::test]
fn a_new_task_brings_back_those_of_its_project(cx: &mut TestAppContext) {
    let shop = Shop::new("task", cx);
    for (session, text) in [("a", "Add coupons"), ("b", "Fix the tax"), ("c", "Of another project")] {
        shop.say(session, 1 + usize::from(session == "a"), text);
        shop.say(session, 9, "Not the first");
    }
    let other = Session { project: "me/docs".into(), ..Session::clone(&shop.session("c")) };
    shop.shared.sessions.replace(vec![shop.session("a"), shop.session("b"), Arc::new(other)]);
    shop.shared.drafts().write(DRAFT, "Half".into());
    let shared = shop.shared.clone();
    let (task, cx) = cx.add_window_view(|window, cx| {
        let mut task = NewTask::new(shared, window, cx);
        task.choose_made_up(HERE, "me/shop", "/none/shop", cx);
        task.focus(window, cx);
        task
    });
    cx.run_until_parked();
    let press = |keys: &str, cx: &mut VisualTestContext| {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        task.read_with(cx, |task, cx| task.words(cx))
    };
    assert_eq!([press("up", cx), press("up", cx), press("up", cx)], ["Add coupons", "Fix the tax", "Fix the tax"]);
    assert_eq!(shop.shared.drafts().text(DRAFT), "Half");
    assert_eq!([press("down", cx), press("down", cx)], ["Add coupons", "Half"]);
}

#[gpui_kit::test]
fn a_line_about_the_text_goes_with_it_and_one_about_a_failure_stays(cx: &mut TestAppContext) {
    let shop = Shop::new("line", cx);
    shop.say("a", 1, "Why?");
    let (composer, cx) = shop.composer(cx);
    let line = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let drawn = cx.update(|window, _| window.find_all("send-error").len());
        let said = shop.shared.drafts().problem("session:a").cloned();
        assert_eq!(drawn, usize::from(said.is_some()));
        said
    };
    let asked = Some("Write the wish after /wish.".to_string());
    let wish = |cx: &mut VisualTestContext| {
        put(&composer, "/wish", 0, cx);
        composer.update_in(cx, |composer, window, cx| composer.send(false, window, cx));
        assert_eq!(line(cx), asked);
    };
    wish(cx);
    // A change that is none, such as a picture that was read.
    composer.update(cx, |composer, cx| composer.input.update(cx, |_, cx| cx.emit(InputEvent::Change)));
    assert_eq!(line(cx), asked);
    cx.simulate_input("x");
    assert_eq!(line(cx), None);
    wish(cx);
    assert_eq!(press(&composer, "up", cx), at("Why?"));
    assert_eq!(line(cx), None, "Up changes it too");

    let edit = |now: &str| Edit { followup: 1, whole: "Old".into(), was: "Old".into(), now: now.into() };
    shop.shared.drafts().edits.insert("session:a".into(), edit("New"));
    composer.update_in(cx, |composer, window, cx| {
        composer.queue = [1, 2].map(|id| Followup { id, editable: true, ..Followup::default() }).to_vec();
        composer.fill(window, cx);
        composer.start_editing(2, window, cx);
    });
    assert_eq!(line(cx).as_deref(), Some("Save or cancel your change first."));
    cx.simulate_input("er");
    assert_eq!(line(cx), None);
    shop.shared.drafts().edits.clear();

    for failed in ["Your answer did not arrive.", "Your follow-up was not queued."] {
        shop.shared.drafts().trouble("session:a", failed.into());
        cx.simulate_input("More");
        assert_eq!(line(cx).as_deref(), Some(failed));
    }
}
