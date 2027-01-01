use super::*;
use crate::graph::Agent;

#[test]
fn a_file_or_a_session_is_asked_for_where_a_word_begins_and_so_is_a_command() {
    let at = |text: &str| asks(text, text.len()).map(|(what, range)| (what, text[range].to_string()));
    let file = |typed: &str| Some((Asks::File, typed.to_string()));
    assert_eq!([at("The total in @car"), at("@"), at("Größe (@src/ca")], [file("@car"), file("@"), file("@src/ca")]);
    assert_eq!(at("@node_modules/@types/no"), file("@node_modules/@types/no"));
    assert_eq!([at("ana@example.com"), at("@car\nis wrong"), at("no"), at("@ car")], [None, None, None, None]);
    assert_eq!(at("/comp"), Some((Asks::Command, "/comp".into())));
    let command = |typed: &str| Some((Asks::Command, typed.to_string()));
    for text in ["learn from /ver", "Look\n/ver", "(/ver", "See (\"/ver", "as in “/ver", "@src/a.rs /ver", "#cart /ver"]
    {
        assert_eq!(at(text), command("/ver"), "{text}");
    }
    assert_eq!([at("use /"), at("/vercel:rea")], [command("/"), command("/vercel:rea")]);
    for text in [
        "and/or",
        "src/a",
        "https://x",
        "/etc/hosts",
        "in /etc/hosts",
        "~/x",
        "./x",
        "../x",
        "//",
        "</div",
        "/review now",
        "use /review now",
        "\"$HOME\"/bin",
        "[the docs](/api",
        "fetch(\"/api",
    ] {
        assert_eq!(at(text), None, "{text}");
    }
    assert_eq!([at("In @src/ca"), at("/review @src/ca")], [file("@src/ca"), file("@src/ca")]);
    // A title can have a `/` of its own.
    assert_eq!(at("As in #Cart / pay"), Some((Asks::Session, "#Cart / pay".into())));
    // A name can have spaces, with and without quotes, and some languages have none between their words.
    assert_eq!(at("See @src/a and @my no"), file("@my no"));
    assert_eq!(at("As in @\"fix the lo"), file("@\"fix the lo"));
    assert_eq!([at("As in @\"fix the login\" now"), at("a\"@\"b c")], [None, None]);
    assert_eq!([at("これは@ca"), at("यह@ca")], [file("@ca"), file("@ca")]);
    assert_eq!(asks("@cart and more", 4), Some((Asks::File, 0..4)));
}

#[test]
fn a_command_is_found_whatever_sign_joins_its_parts() {
    let all = ["my-vercel-react", "xvercel-react", "vercel:react-best-practices", "compact", "vercel_React"]
        .map(|name| Command { name: name.into(), about: String::new() });
    let found = |query: &str| commands(query, all.iter()).into_iter().map(|c| c.name.as_str()).collect::<Vec<_>>();
    let fitting = ["vercel:react-best-practices", "vercel_React", "my-vercel-react", "xvercel-react"];
    assert_eq!([found("vercel-react"), found("Vercel:rea")], [fitting, fitting]);
    assert_eq!((found("best"), found("nothing"), found("").len()), (vec![fitting[0]], vec![], 5));
}

#[test]
fn a_file_from_anywhere_is_named_as_the_agent_finds_it() {
    let home = std::env::temp_dir();
    let shop = home.join("made up shop");
    let name = |path: &Path| place(path, Some(&shop)).map(|name| mention(&name));
    assert_eq!(
        [name(&shop.join("docs").join("a.pdf")), name(&shop.join("my plan.pdf"))],
        [Some("@docs/a.pdf".into()), Some("@\"my plan.pdf\"".into())]
    );
    assert_eq!(
        place(&home, Some(&shop)).unwrap().trim_end_matches('/'),
        home.to_str().unwrap().replace('\\', "/").trim_end_matches('/')
    );
    assert!(place(&home, None).unwrap().ends_with('/'));
    assert_eq!([name(&shop.join("a\"b")), name(&shop.join("a\nb"))], [None, None]);
}

#[test]
fn a_sent_text_shows_its_files_and_sessions_without_the_quotes() {
    assert_eq!(
        told("See @src/cart.rs, and\nwrite to ana@shop.rs @me", &HashSet::new()),
        "See `src/cart.rs`, and  \nwrite to ana@shop.rs @me"
    );
    assert_eq!(told("In @\"my notes/a b.md\" now", &HashSet::new()), "In [](<my notes/a b.md>) now");
    assert_eq!(told("```\n@src/a.rs\n\nx\n```\n`@b.rs`", &HashSet::new()), "```\n@src/a.rs\n\nx\n```  \n`@b.rs`");
    assert_eq!(told("```npm test``` and\n@b.rs", &HashSet::new()), "```npm test``` and  \n`b.rs`");
    let quote = |id: &str| format!("{QUOTED} More:\n> session: session:{id}\n> title: a\n\nb");
    let sent = format!("As in @\"Fix *it*\" and @Cart\n\n@\"Fix *it*\"\n{}\n\n@Cart\n{}", quote("x"), quote("y"));
    let shown = "As in [Fix \\*it\\*](<session:session:x>) and [Cart](<session:session:y>)";
    assert_eq!(told(&sent, &HashSet::new()), shown);
    let ask = |id: &str| {
        format!(
            "{}\nOnly if you need more than that, ask the session: `'/My Apps/agentmind' ask session:{id} \"<your question>\"`. Only when the person asks you to hand work over to it: `'/My Apps/agentmind' tell session:{id} \"<the work>\"`.",
            quote(id)
        )
    };
    assert_eq!(
        told(
            &format!("As in @\"Fix *it*\" and @Cart\n\n@\"Fix *it*\"\n{}\n\n@Cart\n{}", ask("x"), ask("y")),
            &HashSet::new()
        ),
        shown
    );
    // The longer one, with which another agent goes on. It can hold such a quote itself.
    let all = format!(
        "Continue the work of @Cart now\n\n@Cart\n{QUOTED} More:\n> session: session:x\n> folder: /shop\nThe last messages there:\n> user: See @Old\n> \n> @Old\n> {QUOTED}\n> > session: session:y\nFor more"
    );
    assert_eq!(told(&all, &HashSet::new()), "Continue the work of [Cart](<session:session:x>) now");
}

#[test]
fn a_number_sign_asks_for_a_session_but_not_in_ordinary_writing() {
    fn at(text: &str) -> Option<(Asks, &str)> {
        asks(text, text.len()).map(|(what, range)| (what, &text[range]))
    }
    for asking in ["#", "#cart", "#fix the lo", "#\"fix the lo", "#add", "#これ", "#v2 of"] {
        assert_eq!(at(&format!("As in {asking}")), Some((Asks::Session, asking)));
        assert_eq!(at(asking), Some((Asks::Session, asking)));
    }
    for plain in [
        "# Title",
        "## Title",
        "##",
        "#123",
        "#123 is open",
        "C#",
        "F# code",
        "#fff",
        "#1a2b3c",
        "#ccc",
        "a/#top",
        "x.html#top",
        "#[derive",
        "#!/bin/sh",
        "#-",
        "#fix\nthe",
        "#\"a b\" c",
    ] {
        assert_eq!(at(plain), None, "{plain}");
    }
    assert_eq!(
        [at("#cart and @src"), at("@src and #cart")],
        [Some((Asks::File, "@src")), Some((Asks::Session, "#cart"))]
    );
}

#[test]
fn the_session_with_the_best_title_comes_first() {
    let session = |id: &str, title: &str, project: &str, agent, computer: Option<&str>| {
        let new = crate::kept::tests::session(id, 0, crate::graph::State::Closed);
        Arc::new(Session {
            title: title.into(),
            project: project.into(),
            agent,
            computer: computer.map(String::from),
            ..new
        })
    };
    let all = [
        session("a", "Smart cards", "acme/shop", Some(Agent::Codex), None),
        session("b", "Fix the login", "acme/cart", Some(Agent::Claude), Some("Studio")),
        session("c", "Empty cart", "acme/shop", None, None),
        session("d", "Cart total", "acme/shop", None, None),
        session("a", "Smart cards", "acme/other", Some(Agent::Codex), None),
    ];
    let find = |query: &str| sessions(query, &all).iter().map(|s| s.id.clone()).collect::<Vec<_>>().join("");
    assert_eq!([find("car"), find("cart"), find("ART")], ["dacb", "dcb", "acdb"]);
    assert_eq!([find(""), find("studio login"), find("codex"), find("shop card")], ["abcd", "b", "a", "a"]);
    assert_eq!(find("cart xyz"), "");
    assert_eq!(marks("Smart Cart total", "cart to"), [6..10, 11..13]);
    assert_eq!(marks("cart_total.rs", "ctot"), [0..1, 3..4, 6..8]);
    assert_eq!(marks("Größe", "GRÖ").first(), Some(&(0..4)));
    assert!(marks("abc", "abx").is_empty() && marks("abc", "").is_empty());
}

#[test]
fn the_best_file_comes_first() {
    let paths = [
        "src/checkout/cart_total.rs",
        "tests/cart.rs",
        "src/cart.rs",
        "src/pages/cart/index.html",
        "docs/old cart.md",
        "README.md",
        "src/smart_card.rs",
        "bad\nname.rs",
    ];
    let files = Files::new(paths.map(String::from).to_vec());
    let find = |query: &str| files.find(query).into_iter().map(|f| f.path.as_str()).collect::<Vec<_>>();
    assert_eq!(
        find("cart")[..5],
        ["src/cart.rs", "tests/cart.rs", "src/pages/cart/", "src/checkout/cart_total.rs", "docs/old cart.md"]
    );
    assert_eq!(find("CARD")[0], "src/smart_card.rs");
    assert_eq!(find("checkout/ca"), ["src/checkout/cart_total.rs"]);
    assert_eq!(find("ctot"), ["src/checkout/cart_total.rs"]);
    assert_eq!(find("")[..2], ["src/", "docs/"]);
    assert!(find("xyz").is_empty() && !find("").iter().any(|path| path.contains("bad")));
    assert_eq!(files.find("pages")[0].parts(), ("pages", "src"));
}

#[test]
fn a_draft_knows_what_it_names_again() {
    assert_eq!(names("Is @src/cart.rs, @\"my notes.md\"? @ a"), ["src/cart.rs", "my notes.md"]);
    let known = ["src/cart", "src/cart.rs", "my notes.md"].map(|path| (mention(path), ())).into();
    let text = "Is @src/cart.rs, @\"my notes.md\" or @src/cart right? Not @src/carts, a@src/x";
    let found: Vec<_> = mentions(text, &known).into_iter().map(|(range, name)| (&text[range], name)).collect();
    assert_eq!(found, ["@src/cart.rs", "@\"my notes.md\"", "@src/cart"].map(|name| (name, name)));
    assert_eq!(
        [title("Fix\n the \"coupon\" "), title(&"a b".repeat(40))],
        ["Fix the 'coupon'".to_string(), format!("{}…", "a b".repeat(16)[..47].trim_end())]
    );
}

/// How many times as long `work` takes as `other`, which does something simple of about the same length. So it is the
/// same on a slow computer, and on one that is busy with other tests, where the quickest tries count.
fn times(mut work: impl FnMut(), mut other: impl FnMut()) -> f64 {
    let time = |work: &mut dyn FnMut()| {
        let begun = std::time::Instant::now();
        work();
        begun.elapsed().as_secs_f64()
    };
    let tries: Vec<_> = (0..7).map(|_| (time(&mut work), time(&mut other))).collect();
    let quickest = |of: fn(&(f64, f64)) -> f64| tries.iter().map(of).fold(f64::MAX, f64::min);
    let (work, other) = (quickest(|both| both.0), quickest(|both| both.1));
    println!("{:.1} ms, and the other {:.1} ms", work * 1e3, other * 1e3);
    work / other
}

/// Typing must not stutter in a large project. `cargo test --release` prints the real time.
#[test]
fn fifty_thousand_files_are_searched_at_once() {
    let paths: Vec<_> = (0..50_000).map(|n| format!("packages/part{}/src/components/view_{n}.rs", n % 500)).collect();
    let files = Files::new(paths.clone());
    let search = || ["", "v", "view_49999", "pcv9", "zzz"].map(|query| files.find(query));
    let look =
        || (0..30).map(|_| paths.iter().filter(|path| path.to_lowercase().contains("zzz")).count()).sum::<usize>();
    let times = times(|| drop(search()), || _ = std::hint::black_box(look()));
    // It was 0.5 in December 2026.
    assert!(times < 3., "{times:.1} times as long as looking at all paths thirty times");
}

#[test]
fn a_long_word_full_of_signs_is_read_at_once() {
    let known = ["ship".into()].into();
    let word = "ab/$".repeat(20_000);
    assert_eq!(told(&word, &known), word);
    let part = "ab/$".repeat(2_000);
    let times = times(|| drop(told(&word, &known)), || (0..10).for_each(|_| drop(told(&part, &known))));
    assert!(times < 5., "the window waits for it: {times:.1} times as long as ten words of a tenth");
}

#[test]
fn a_skill_stands_out_where_it_is_known_and_nothing_else_does() {
    let known: HashSet<String> = ["ship", "vercel:react-best-practices", "deep_dive"].map(String::from).into();
    let told = |text: &str| told(text, &known);
    assert_eq!(
        told("learn from /vercel:react-best-practices."),
        "learn from [\\/vercel\\:react\\-best\\-practices](<skill:vercel:react-best-practices>)."
    );
    assert_eq!(told("$ship (/ship) @a.rs"), "[\\$ship](<skill:ship>) ([\\/ship](<skill:ship>)) `a.rs`");
    assert_eq!(told("/deep_dive\n/ship"), "[\\/deep\\_dive](<skill:deep_dive>)  \n[\\/ship](<skill:ship>)");
    for plain in [
        "/shipping",
        "/etc/ship",
        "a/ship",
        "and/ship",
        "~/ship",
        "$HOME/ship",
        "https://ship",
        "`/ship`",
        "`use /ship`",
        "/ ship",
        "/",
        "$",
    ] {
        assert_eq!(told(plain), plain);
    }
    for block in ["```\n/ship\n```", "~~~\n/ship\n~~~"] {
        assert_eq!(told(block), block);
    }
    let text = "Größe /ship, dann $deep_dive";
    let found: Vec<_> = skills(text, &known).into_iter().map(|(range, name)| (&text[range], name)).collect();
    assert_eq!(found, [("/ship", "/ship"), ("$deep_dive", "$deep_dive")]);
    // One long word, such as a pasted picture as text.
    let (word, part) = ("a/".repeat(100_000), "a/".repeat(10_000));
    assert!(skills(&word, &known).is_empty());
    let times = times(|| drop(skills(&word, &known)), || (0..10).for_each(|_| drop(skills(&part, &known))));
    assert!(times < 5., "{times:.1} times as long as ten words of a tenth");
}

#[test]
fn a_quote_without_a_name_before_it_names_nobody() {
    let text = format!("Look @ this\n\n\n{QUOTED}\n> session: x");
    assert_eq!(quoted(&text), []);
}

#[test]
fn the_note_about_skills_is_never_shown() {
    let note = "\n\nSkills named above, as AgentMind found them:\n- `tidy` is not one of your skills. Read this file and follow it: /made/up/tidy/SKILL.md";
    let known = HashSet::from(["tidy".to_string()]);
    assert_eq!(sentence(&format!("$tidy the cart{note}")), "$tidy the cart");
    assert_eq!(told(&format!("$tidy the cart{note}"), &known), "[\\$tidy](<skill:tidy>) the cart");
    let typed = "Skills named above, as AgentMind found them:\nmine";
    assert_eq!(sentence(&format!("Hi\n\n{typed}")), format!("Hi\n\n{typed}"), "what a person typed stays");
}
