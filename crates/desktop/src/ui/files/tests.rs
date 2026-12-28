use super::in_text::frame;
use super::*;
use core::prelude::v1::test;
use gpui_kit::component::WindowExt as _;
use std::path::PathBuf;

#[gpui_kit::test]
fn only_pictures_on_the_disk_are_shown(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("agentmind-shown-{}", std::process::id()));
    let folder = root.join("shop");
    std::fs::create_dir_all(&folder).unwrap();
    for at in [root.join("out.png"), folder.join("in.png")] {
        image::RgbaImage::new(40, 20).save(at).unwrap();
    }
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    let mut shown = |folder: Option<PathBuf>, url: &str| {
        files.update(cx, |files, cx| {
            files.open(folder.map(Root::Here), None, cx);
            files.prepare(url, cx);
        });
        cx.run_until_parked();
        files.update(cx, |files, cx| files.picture(url, cx).map(|(size, _)| size))
    };
    assert_eq!(shown(Some(folder.clone()), "in.png"), Some(size(px(40.), px(20.))));
    assert_eq!(shown(None, "in.png"), None, "no folder is known");
    assert!(shown(Some(folder.clone()), "../out.png").is_some());
    for url in ["https://a.example/in.png", "file:///in.png", "data:image/png;base64,AA==", "none.png"] {
        assert_eq!(shown(Some(folder.clone()), url), None, "{url}");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn what_the_file_before_named_is_not_shown_in_the_next_one(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(format!("agentmind-within-{}", std::process::id()));
    std::fs::create_dir_all(root.join("a")).unwrap();
    image::RgbaImage::new(40, 20).save(root.join("a/cart.png")).unwrap();
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    files.update(cx, |files, cx| {
        files.within(Some(Root::Here(root.clone())), "a/README.md".into(), cx);
        files.prepare("cart.png", cx);
        files.look("cart.png".into(), cx);
        files.within(Some(Root::Here(root.clone())), "b/README.md".into(), cx);
    });
    cx.run_until_parked();
    files.read_with(cx, |files, _| assert!(files.pictures.is_empty() && files.there.is_empty()));
    std::fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn pictures_on_another_computer_are_asked_for_again_later(cx: &mut TestAppContext) {
    let data = std::env::temp_dir().join(format!("agentmind-asked-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let backend =
        Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    let mut ask = |computer: Option<&str>| {
        files.update(cx, |files, cx| {
            files.open(None, computer.map(Into::into), cx);
            files.prepare_sent(7, &backend, cx);
            files.prepare_sent(8, &backend, cx);
            assert_eq!(
                files.small.values().filter(|small| small.reading).count(),
                if computer.is_some() { 1 } else { 2 },
                "one at a time from there"
            );
        });
        cx.run_until_parked();
        files.update(cx, |files, cx| {
            files.prepare_sent(7, &backend, cx);
            (files.small[&Whose::Message(7)].pictures.is_some(), files.asking)
        })
    };
    // The graph has no such message. Here that is known, and there it can come later.
    assert_eq!([ask(None), ask(Some("Ana's Mac"))], [(true, false), (false, false)]);
    drop(backend);
    std::fs::remove_dir_all(data).unwrap();
}

#[gpui_kit::test]
fn a_picture_that_comes_later_is_shown_when_it_is_looked_at_again(cx: &mut TestAppContext) {
    let folder = std::env::temp_dir().join(format!("agentmind-later-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (file, long_ago) = (folder.join("late.png"), Instant::now().checked_sub(AGAIN * 2).unwrap());
    // Half of it, as while the agent writes it.
    std::fs::write(&file, b"\x89PNG\r\n\x1a\n").unwrap();
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    files.update(cx, |files, cx| files.open(Some(Root::Here(folder.clone())), None, cx));
    let mut look = |ago: bool| {
        files.update(cx, |files, cx| {
            if ago {
                files.failed.values_mut().for_each(|at| *at = long_ago);
                files.small.values_mut().for_each(|small| small.asked = Some(long_ago));
            }
            files.picture("late.png", cx);
            let file = file.clone();
            files.prepare_these(Whose::Message(7), move || Some(vec![Sent::File(file)]), cx);
        });
        cx.run_until_parked();
        files.update(cx, |files, cx| (files.picture("late.png", cx).is_some(), files.small[&Whose::Message(7)].whole()))
    };
    assert_eq!(look(false), (false, false));
    image::RgbaImage::new(40, 20).save(&file).unwrap();
    assert_eq!([look(false), look(true)], [(false, false), (true, true)], "not at every drawing");
    std::fs::remove_dir_all(folder).unwrap();
}

#[gpui_kit::test]
fn a_picture_opens_also_beside_another_message_with_one(cx: &mut TestAppContext) {
    struct Page(Entity<Files>, Spot);
    impl Render for Page {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .w(px(400.))
                .items_start()
                .children([7, 8].map(|message| small_pictures(&self.0, &self.1, &Whose::Message(message), 1, cx)))
        }
    }
    let data = std::env::temp_dir().join(format!("agentmind-beside-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let backend =
        Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    for message in [7, 8] {
        let png = png.clone();
        files.update(cx, |files, cx| {
            files.prepare_these(Whose::Message(message), move || Some(vec![Sent::Bytes(png)]), cx)
        });
    }
    cx.run_until_parked();
    let spot = files.read_with(cx, |files, _| files.spot(&backend, "session:none".into(), 7));
    let (_, cx) = cx.add_window_view(|window, cx| {
        let page = cx.new(|_| Page(files, spot));
        gpui_kit::component::Root::new(page, window, cx)
    });
    // The lower one: the upper one must not take the end of its click.
    cx.simulate_click(Point { x: px(10.), y: px(110.) }, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
    std::fs::remove_dir_all(data).unwrap();
}

#[gpui_kit::test]
fn a_picture_leaves_no_empty_place_below_it(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    for (wide, height) in [(700., 300.), (400., 240.)] {
        cx.draw(Point::default(), size(px(wide), px(900.)), |_, _| {
            v_flex()
                .w_full()
                .child(v_flex().w_full().items_start().child(frame(size(px(500.), px(300.)), div())))
                .child(div().debug_selector(|| "below".into()).h(px(10.)))
        });
        assert_eq!(cx.debug_bounds("below").unwrap().top(), px(height), "{wide}");
    }
}

#[gpui_kit::test]
fn small_pictures_far_from_the_screen_leave_and_come_back(cx: &mut TestAppContext) {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    let look = |message: i64, cx: &mut TestAppContext| {
        let png = png.clone();
        files.update(cx, |files, cx| {
            files
                .small
                .values_mut()
                .for_each(|small| small.near = small.near.and_then(|near| near.checked_sub(DRAWN * 2)));
            files.prepare_these(Whose::Message(message), move || Some(vec![Sent::Bytes(png)]), cx);
        });
        cx.run_until_parked();
        files.read_with(cx, |files, _| {
            (
                files.small[&Whose::Message(0)].known,
                files.small[&Whose::Message(0)].whole(),
                files.small.values().filter(|small| small.whole()).count(),
            )
        })
    };
    let last = SMALL_KEPT as i64;
    let seen: Vec<_> = (0..=last).map(|message| look(message, cx)).collect();
    assert_eq!([seen[SMALL_KEPT - 1], seen[SMALL_KEPT]], [(true, true, SMALL_KEPT), (true, false, SMALL_KEPT)]);
    assert_eq!(look(0, cx), (true, true, SMALL_KEPT));
}

#[gpui_kit::test]
fn the_pictures_of_a_conversation_come_in_its_order(cx: &mut TestAppContext) {
    use agentmind_desktop::app::Pictured;
    let data = std::env::temp_dir().join(format!("agentmind-order-{}", std::process::id()));
    std::fs::create_dir_all(&data).unwrap();
    let backend =
        Arc::new(Backend::open(agentmind_engine::Folders { data: data.clone(), ..Default::default() }).unwrap());
    let files = cx.update(|cx| cx.new(|_| Files::default()));
    files.update(cx, |files, cx| files.open(Some(Root::Here(data.clone())), None, cx));
    let spot = files.read_with(cx, |files, _| files.spot(&backend, "session:a".into(), 7));
    let words = "See\n\n![Cart](out/cart.png \"now\")\n![](<b c.jpg>)\n\n- ![](shop(1).png)\n\nNot ![this](in.png) one\n\n```\n![](code.png)\n```\n![](https://a.example/web.png)\n\n![](drawn.svg)\n\n<img src=\"tag.gif\" alt=\"Tag\">";
    let found = vec![
        Pictured::Sent { message: 7, count: 2 },
        Pictured::Ask(8),
        Pictured::Step { owner: "session:a".into(), step: "look".into(), count: 1 },
        Pictured::Words { message: 8, words: words.into() },
    ];
    let of = |place: Place| match place {
        Place::Shot(Which::Named(8, url), shot) => format!("{}: {url}", shot.name),
        Place::Shot(Which::Of(whose, ix), shot) => format!("{}: {whose:?} {ix}", shot.name),
        Place::Shot(..) => unreachable!(),
        Place::Ask(message) => format!("ask {message}"),
    };
    assert_eq!(
        spot.places(found).into_iter().map(of).collect::<Vec<_>>(),
        [
            "Picture 1 of 2: Message(7) 0",
            "Picture 2 of 2: Message(7) 1",
            "ask 8",
            "Picture: Step((\"session:a\", \"look\")) 0",
            "Cart: out/cart.png",
            "b c.jpg: b c.jpg",
            "shop(1).png: shop(1).png",
            "Tag: tag.gif",
        ]
    );
    drop((spot, backend));
    std::fs::remove_dir_all(data).unwrap();
}
