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
    assert_eq!(chooser.read_with(cx, |chooser, _| chooser.note()).unwrap(), "Only PNG, JPEG, GIF and WebP pictures");
    let copy = &taken(&whole).1[0];
    assert!(std::fs::read(copy).unwrap() == png && Path::new(copy).starts_with(root.join("data")));

    // For another computer a file is copied as well, and a folder stays. There can be only so many.
    add(of("b", Some("made-up")), vec![Source::Path(shop.join("plan.pdf")), Source::Path(shop.clone())], cx);
    cx.run_until_parked();
    let sent = chooser.read_with(cx, |chooser, cx| chooser.whole(cx));
    assert!(
        sent.contains("data") && noted(&sent).contains("@plan.pdf") && !noted(&sent).contains("agentmind-"),
        "{sent}"
    );
    assert_eq!(chooser.read_with(cx, |chooser, _| chooser.note()).unwrap(), "Only files, not folders");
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

    // A copy that is gone leaves the box.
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
        pasted(&ClipboardItem { entries }).iter().map(|source| matches!(source, Source::Path(_))).collect::<Vec<_>>()
    };
    assert_eq!(
        [kinds(vec![words("a"), picture()]), kinds(vec![picture()]), kinds(vec![files(), words("up.pdf")])],
        [vec![], vec![false], vec![true]]
    );
}
