use super::*;

#[test]
fn files_are_told_from_code_branches_and_commits() {
    let read = |text: &str| named(text).map(|n| (n.path, n.line));
    let file = |path: &str, line| Some((path.to_string(), line));
    assert_eq!(read("src/cart.rs"), file("src/cart.rs", None));
    assert_eq!(read("cart.rs:42"), file("cart.rs", Some(42)));
    assert_eq!(read("src/cart.rs:42:7"), file("src/cart.rs", Some(42)));
    assert_eq!(read("src/cart.rs:42-50"), file("src/cart.rs", Some(42)));
    assert_eq!(read("app/[id]/(shop)/page.tsx#L3-L9"), file("app/[id]/(shop)/page.tsx", Some(3)));
    assert_eq!(read(r"C:\shop\cart.rs:42"), file(r"C:\shop\cart.rs", Some(42)));
    assert_eq!(read(".env.local"), file(".env.local", None));
    let code = [
        "main",
        "feature/cart",
        "release/1.2",
        "1a2b3c4",
        "cart.total()",
        "process.env",
        "console.log",
        "cat src/cart.rs",
        "https://a.example/cart.rs",
        "*.rs",
        ".rs",
        "$HOME/a.rs",
        "std::fs",
        "a.rs:0:",
        r"\\evil.example\share\a.png",
        "//evil.example/a.png",
        "",
    ];
    for text in code {
        assert_eq!(read(text), None, "{text}");
    }
    let spaced = linked("My%20shop/cart.rs#L4").unwrap();
    assert_eq!((spaced.parts(), spaced.line), (("My shop/", "cart.rs"), Some(4)));
    assert_eq!(linked("https://a.example/a.png"), None);
    let linked = |url: &str| linked(url).map(|n| (n.path, n.line));
    assert_eq!(linked("file:///C:/My%20shop/k%C3%A4se.rs#L4"), file("C:/My shop/käse.rs", Some(4)));
    assert_eq!(
        [linked("/C:/shop/cart.rs:7"), linked("file:///work/a%2Cb.png"), linked("100%.rs")],
        [file("C:/shop/cart.rs", Some(7)), file("/work/a,b.png", None), file("100%.rs", None)]
    );
}

#[test]
fn a_file_is_read_with_limits_and_without_its_secrets() {
    let root = std::env::temp_dir().join(format!("agentmind-read-{}", std::process::id()));
    let folder = root.join("shop");
    std::fs::create_dir_all(folder.join("docs")).unwrap();
    let put = |path: &str, bytes: &[u8]| std::fs::write(folder.join(path), bytes).unwrap();
    put("docs/a b.rs", b"let a = 1;\r\npassword = abcdefgh\r\n\xe2\x80\xaeb");
    put("a.bin", b"a\0b");
    put("none.txt", b"");
    put("large.txt", &vec![b'a'; (4 << 20) + 1]);
    put("logo.svg", b"<svg/>");
    put("bad.png", b"\x89PNG\0");
    image::RgbaImage::new(40, 20).save(folder.join("logo.png")).unwrap();
    std::fs::write(root.join("out.rs"), "out").unwrap();
    let text = |path: &str| match read(&folder, path) {
        Shown::Text(diff) => diff.text,
        Shown::Picture(picture) => format!("{} wide", picture.size(0).width.0),
        Shown::Plays(_) => "plays".into(),
        Shown::Nothing(why) => why,
    };
    assert_eq!(
        text("docs/a b.rs"),
        "--- a/a_b.rs\n+++ b/a_b.rs\n@@ -1,3 +1,3 @@\n let a = 1;\n password = [secret removed: password]\n <U+202E>b\n"
    );
    assert_eq!(text("logo.svg"), "--- a/logo.svg\n+++ b/logo.svg\n@@ -1,1 +1,1 @@\n <svg/>\n");
    assert_eq!(
        [text("logo.png"), text("a.bin"), text("bad.png")],
        ["40 wide", "This file is binary.", "This file is binary."]
    );
    assert_eq!([text("none.txt"), text("large.txt")], ["This file is empty.", "This file is too large to show."]);
    assert_eq!([text("gone.rs"), text("docs")], ["This file is no longer there.", "This file cannot be shown."]);
    // A document names files beside itself, or from the top.
    let named = |path: &str| find_from(&folder, "docs/guide.md", path);
    assert_eq!(
        [named("a b.rs"), named("../a.bin"), named("a.bin")],
        [Some("docs/a b.rs".into()), Some("a.bin".into()), Some("a.bin".into())]
    );
    assert_eq!([named("none.rs"), named("/a.bin")], [None, None]);
    assert!(named("../../out.rs").unwrap().ends_with("/out.rs"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("out.rs"), folder.join("link.rs")).unwrap();
        assert_eq!(text("link.rs"), "This file cannot be shown.", "a link leads out of the folder");
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_video_or_a_sound_plays_and_nothing_else_with_such_a_name() {
    let folder = std::env::temp_dir().join(format!("agentmind-plays-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let plays = |path: &str, bytes: &[u8]| {
        std::fs::write(folder.join(path), bytes).unwrap();
        matches!(read(&folder, path), Shown::Plays(_))
    };
    assert!(plays("a.mp4", b"\0\0\0\x18ftypisom"));
    assert!(plays("A.WAV", b"RIFF\x24\0\0\0WAVEfmt "));
    assert!(!plays("a.bin", b"\0\0\0\x18ftypisom"));
    assert!(!plays("none.mp4", b""));
    let address = "#EXTM3U\nhttps://a.example/a.mp4\n\0";
    assert!(!plays("list.mp4", address.as_bytes()));
    assert!(!plays("marked.mp3", format!("\u{feff}{address}").as_bytes()));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(folder.join("a.bin"), folder.join("link.mp4")).unwrap();
        assert!(playable(&folder.join("link.mp4")).is_none(), "a link leads to something else");
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_video_on_another_device_says_where_it_plays() {
    let says = |path: &str, why: &str| not_sent(path, why.into());
    assert_eq!(says("docs/a.mov", TOO_LARGE), "This video plays only on the device where it is.");
    assert_eq!(says("a.mp3", BINARY), "This sound plays only on the device where it is.");
    assert_eq!([says("a.bin", BINARY), says("a.mp4", "It is away.")], [BINARY, "It is away."]);
}

#[test]
fn a_changed_file_is_known_by_its_name_when_only_one_has_it() {
    let changed = ["src/cart.rs", "tests/cart.rs", "src/money.rs", "money.rs"].map(String::from);
    let among = |path: &str| among(&changed, Some(Path::new("/work/shop")), path).map(String::as_str);
    assert_eq!(among("src/cart.rs"), Some("src/cart.rs"));
    assert_eq!(among("/work/shop/tests/cart.rs"), Some("tests/cart.rs"));
    assert_eq!(among("cart.rs"), None);
    assert_eq!(among("money.rs"), Some("money.rs"));
    assert_eq!(among("rt.rs"), None);
    let there = |path: &str| super::among(&changed, None, path).map(String::as_str);
    assert_eq!(
        [there(r"C:\work\shop\src\cart.rs"), there("/work/shop/src/money.rs"), there("/work/shop/other.rs")],
        [Some("src/cart.rs"), Some("src/money.rs"), None]
    );
}

#[test]
fn the_site_is_where_the_address_really_leads() {
    assert_eq!(site("https://github.com/acme/shop"), "github.com");
    assert_eq!(site("https://github.com@evil.example/acme"), "evil.example");
    assert_eq!(site(r"https://evil.example\@github.com"), "evil.example");
    assert_eq!(site("http://localhost:3000?x=@a"), "localhost:3000");
    assert_eq!(
        pictures("a ![x](docs/a.png \"t\") ![](https://a.example/b.png) ![y](c.png)").collect::<Vec<_>>(),
        ["docs/a.png", "c.png"]
    );
}
