use super::*;
use crate::ui::Shared;
use agentmind_desktop::graph::Agent;
use agentmind_desktop::pictures::noted;
use gpui_kit::component::input::TextareaState;
// The kit has a `test` of its own.
use core::prelude::v1::test;

#[gpui_kit::test]
fn pictures_stand_above_the_text_and_other_files_in_it(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("agentmind-held-{}", std::process::id()));
    let shop = root.join("shop");
    std::fs::create_dir_all(&shop).unwrap();
    std::fs::write(shop.join("plan.pdf"), "made up").unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let shared = Shared::made_up(root.join("data"), cx);
    cx.update(gpui_kit::init);
    let of = |id: &str, computer: Option<&str>| Target::Session {
        id: id.into(),
        agent: Some(Agent::Claude),
        project: "shop".into(),
        folder: shop.to_str().map(Into::into),
        computer: computer.map(Into::into),
    };
    let (chooser, cx) = cx.add_window_view(|window, cx| {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        Chooser::new(shared.clone(), &text, window, cx)
    });
    let add = |to: Target, sources: Vec<Source>, cx: &mut VisualTestContext| {
        chooser.update_in(cx, |chooser, window, cx| {
            chooser.aim(Some(to), window, cx);
            chooser.add(sources, window, cx);
        });
    };
    let picture = || Source::Bytes(png.clone());

    add(of("a", None), vec![Source::Path(shop.join("plan.pdf")), picture(), Source::Bytes(b"BM made up".to_vec())], cx);
    cx.run_until_parked();
    let whole = chooser.read_with(cx, |chooser, cx| chooser.whole(cx));
    assert_eq!(noted(&whole), "[Picture]\n@plan.pdf");
    assert_eq!(chooser.read_with(cx, |chooser, cx| chooser.note(cx)).unwrap(), "Only PNG, JPEG, GIF and WebP pictures");
    let copy = &taken(&whole).1[0];
    assert!(std::fs::read(copy).unwrap() == png && Path::new(copy).starts_with(root.join("data")));

    add(of("b", Some("made-up")), vec![Source::Path(shop.join("plan.pdf")), Source::Path(shop.clone())], cx);
    cx.run_until_parked();
    let sent = chooser.read_with(cx, |chooser, cx| chooser.whole(cx));
    assert!(
        sent.contains("data") && noted(&sent).contains("@plan.pdf") && !noted(&sent).contains("agentmind-"),
        "{sent}"
    );
    assert_eq!(chooser.read_with(cx, |chooser, cx| chooser.note(cx)).unwrap(), "Only files, not folders");
    add(of("a", None), (0..=MOST).map(|_| picture()).collect(), cx);
    assert!(!chooser.read_with(cx, |chooser, _| chooser.adding()));

    // Another session came while it was copied, so it waits in the draft of the first.
    add(of("a", None), vec![picture()], cx);
    chooser.update_in(cx, |chooser, window, cx| {
        chooser.aim(Some(of("c", None)), window, cx);
        assert_eq!(chooser.show("", cx).1, 0);
    });
    cx.run_until_parked();
    assert!(!chooser.read_with(cx, |chooser, _| chooser.has_pictures()));
    assert_eq!(noted(shared.drafts().text("a")), "[Picture]");

    std::fs::remove_file(copy).unwrap();
    chooser.update(cx, |chooser, cx| chooser.show(&whole, cx));
    assert!(chooser.read_with(cx, |chooser, _| chooser.has_pictures()));
    cx.run_until_parked();
    assert!(!chooser.read_with(cx, |chooser, _| chooser.has_pictures()));
}

#[test]
fn text_goes_before_a_picture_of_it_and_files_before_their_names() {
    let words = |text: &str| ClipboardEntry::String(ClipboardString::new(text.into()));
    let picture = || ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, vec![1]));
    let files = || ClipboardEntry::ExternalPaths(ExternalPaths([PathBuf::from("/made/up.pdf")].into_iter().collect()));
    let kinds = |entries: Vec<ClipboardEntry>| {
        pasted(&ClipboardItem { entries }, true, true)
            .iter()
            .map(|source| matches!(source, Source::Path(_)))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        [kinds(vec![words("a"), picture()]), kinds(vec![picture()]), kinds(vec![files(), words("up.pdf")])],
        [vec![], vec![false], vec![true]]
    );
}

#[gpui_kit::test]
fn a_long_paste_is_a_tile_that_undo_takes_away_and_that_can_become_text_again(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-pasted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let item = |words: &str| ClipboardItem::new_string(words.into());
    let (long, longer) = ("<b>made up</b> ".repeat(400), "made up ".repeat(5000));
    assert!(pasted(&item("made up"), true, true).is_empty() && pasted(&item(&long), false, false).is_empty());

    let shared = Shared::made_up(data.clone(), cx);
    cx.update(gpui_kit::init);
    let (chooser, cx) = cx.add_window_view(|window, cx| {
        let text = cx.new(|cx| TextareaState::new(window, cx));
        text.update(cx, |text, cx| text.set_value("What is this?", window, cx));
        Chooser::new(shared.clone(), &text, window, cx)
    });
    let paste = |words: &str, cx: &mut VisualTestContext| {
        // The field of a message that is edited takes no files, but this.
        let sources = pasted(&item(words), false, true);
        chooser.update_in(cx, |chooser, window, cx| chooser.add(sources, window, cx));
        cx.run_until_parked();
        chooser.read_with(cx, |chooser, cx| chooser.whole(cx))
    };
    let words = |cx: &mut VisualTestContext| {
        chooser.read_with(cx, |chooser, cx| {
            (chooser.text.read(cx).value().to_string(), chooser.pictures.pastes.len(), chooser.note(cx).is_some())
        })
    };
    let asks = || "What is this?".to_string();
    let whole = paste(&long, cx);
    assert_eq!(words(cx), (asks(), 1, false));
    let (said, named) = pictures::pastes(&whole);
    assert_eq!((said, shared.backend.pasted(&named[0].path, 1 << 20).unwrap()), (asks(), long.clone()));
    assert!(named[0].first.starts_with("<b>made up</b>"));

    // A draft after a restart, and a message from the graph, which has no path.
    for text in [whole.clone(), noted(&whole).into_owned()] {
        chooser.update_in(cx, |chooser, window, cx| {
            let (content, _) = chooser.show(&text, cx);
            chooser.text.clone().update(cx, |text, cx| text.set_value(content, window, cx));
        });
        cx.run_until_parked();
        assert_eq!(chooser.read_with(cx, |chooser, cx| chooser.whole(cx)), whole);
    }

    paste(&longer, cx);
    assert_eq!(words(cx), (asks(), 2, false), "longer than a message can be");
    assert!(chooser.update(cx, |chooser, cx| chooser.undo_paste(cx)));
    assert!(!chooser.update(cx, |chooser, cx| chooser.undo_paste(cx)), "the rest is for the field");
    assert_eq!(chooser.read_with(cx, |chooser, cx| chooser.whole(cx)), whole);

    paste(&longer, cx);
    for ix in [1, 0] {
        chooser
            .update_in(cx, |chooser, window, cx| chooser.as_text(chooser.pictures.pastes[ix].path.clone(), window, cx));
        cx.run_until_parked();
        let (text, left, note) = words(cx);
        assert_eq!((text.contains(&long), left, note), (ix == 0, ix + 1, true), "the first is too long for the box");
    }

    std::fs::remove_dir_all(&data).unwrap();
    chooser.update(cx, |chooser, cx| chooser.show(&whole, cx));
    cx.run_until_parked();
    assert_eq!(chooser.read_with(cx, |chooser, _| chooser.pictures.pastes.len()), 0, "its copy is gone");
}
