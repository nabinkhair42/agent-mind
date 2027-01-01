use super::*;
use crate::graph::State;

#[test]
fn a_command_to_another_session_is_known_however_it_is_written() {
    let says = |command: &str| talk(Kind::Ran, command).map(|talk| (talk.verb, talk.to, talk.says));
    let ask = |says: &str| Some((Verb::Ask, "session:1b-2c".to_string(), says.to_string()));
    for command in [
        r#"agentmind ask session:1b-2c "Why cents?""#,
        "agentmind ask session:1b-2c 'Why cents?'",
        r"agentmind ask session:1b-2c Why\ cents?",
        r#"/Applications/AgentMind.app/Contents/MacOS/agentmind ask "session:1b-2c" "Why cents?" 2>&1"#,
        r#"'/Users/me/My Apps/agentmind' ask session:1b-2c "Why cents?""#,
        r#"& 'C:/Program Files/AgentMind/agentmind.exe' ask session:1b-2c "Why cents?""#,
        r#"C:\Tools\agentmind.exe ask session:1b-2c "Why cents?""#,
        r#"cd "/w/my shop" && agentmind ask session:1b-2c "Why cents?""#,
        "agentmind ask session:1b-2c \"$(cat <<'EOF'\nWhy cents?\nEOF\n)\"",
        "agentmind ask session:1b-2c \"$(cat <<'EOF' Why cents? EOF )\"",
    ] {
        assert_eq!(says(command), ask("Why cents?"), "{command}");
    }
    assert_eq!(says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't"#), None, "a quote that does not end");
    assert_eq!(
        says(r#"agentmind ask session:1b-2c "Is it \"5 & 6\" or $5; don't guess…"#),
        ask(r#"Is it "5 & 6" or $5; don't guess…"#),
        "it was cut"
    );
    for tell in [
        "agentmind tell 1b 'Do it'",
        "agentmind tell --notify 1b 'Do it'",
        "agentmind tell --mode 'Read only' --quiet --model small --effort high 1b 'Do it'",
        "agentmind tell --from tell:2 1b 'Do it'",
    ] {
        assert_eq!(says(tell), Some((Verb::Tell, "1b".into(), "Do it".into())));
    }
    let used = |command: &str| talk(Kind::Used, command).map(|talk| talk.verb);
    assert_eq!(used("agentmind tell 1b 'Do it'"), Some(Verb::Say), "a tool of the agent itself");
    assert_eq!(used("agentmind tell --quiet 1b 'Do it'"), Some(Verb::Tell));
    assert_eq!(says("agentmind reply ask:57 'In cents.'"), Some((Verb::Reply, "ask:57".into(), "In cents.".into())));
    assert_eq!([says("agentmind reply soon 'x'"), says("agentmind reply ask:5")], [None, None]);
    assert_eq!(says("agentmind sessions 'sign in'"), Some((Verb::Find, "sign in".into(), String::new())));
    assert_eq!(says("agentmind sessions"), Some((Verb::Find, String::new(), String::new())));
    for command in
        ["agentmind read 'sign in'", "agentmind read 'sign in' 10", r#"cd /w/shop && agentmind read "sign in""#]
    {
        assert_eq!(says(command), Some((Verb::Read, "sign in".into(), String::new())), "{command}");
    }
    assert_eq!(
        says("agentmind ask 'Cart; totals' 'x'"),
        Some((Verb::Ask, "Cart; totals".into(), "x".into())),
        "a name"
    );
    for other in [
        "agentmind tell --mode plan",
        "agentmind tell --unknown x 1b 'Do it'",
        "agentmind tell --model small 1b 'Do it' && ls",
        "agentmind read a\nls",
        "agentmind read a; ls",
        "agentmind read",
        "agentmind ask a 'x' && rm -rf y",
        "agentmind ask a 'x'\nrm -rf y",
        "agentmind ask a 'x' rm -rf y",
        "agentmind ask a 'x' > notes.md",
        r#"agentmind ask a "$(cat secret)""#,
        "agentmind ask a \"`cat secret`\"",
        "agentmind ask a $(cat secret)",
        "agentmind ask a \"$(cat <<EOF\n$(cat secret)\nEOF\n)\"",
        "agentmind ask a",
        "agentmind search x",
        "echo agentmind ask a 'x'",
        "",
    ] {
        assert_eq!(says(other), None, "{other}");
    }
    assert_eq!(talk(Kind::Searched, "agentmind sessions"), None);
}

#[test]
fn what_a_command_printed_stands_without_the_signs_for_the_agent() {
    let shown = |text: &str| printed(&format!("{QUOTES}\n\n{text}"));
    let about = |id: &str, text: &str| (Some(id.to_string()), text.to_string());
    assert_eq!(shown(&format!("{ANSWERS}\n> In cents.\n>\n> > Always.\n")), (None, "In cents.\n\n> Always.".into()));
    assert_eq!(
        shown(&format!(
            "{COPY}session:@2/a answers. It knows what that session wrote down until just now:\n> title: Cart\n>\n> In cents.\n"
        )),
        about("session:@2/a", "In cents.")
    );
    assert_eq!(
        shown("Told session:a:\n> title: Cart\nThis is tell:4. Waiting."),
        about("session:a", "This is tell:4. Waiting.")
    );
    assert_eq!(
        shown("## session:a\n> title: Cart\n> state: Ready\n\nThis was free."),
        about("session:a", "title: Cart\nstate: Ready")
    );
    assert_eq!(
        shown("## tell:4\n> session: session:a\n> title: Cart\n> state: Answered\nIt is over."),
        about("session:a", "title: Cart\nstate: Answered")
    );
    assert_eq!(
        shown("Several fit.\n\n## session:a\n> title: A\n\n## session:b\n> title: B\n\nFor all"),
        (None, "Several fit.\n\n\ntitle: A\n\n\ntitle: B".into())
    );
    assert_eq!(shown("Nothing found."), (None, "Nothing found.".into()));
    assert_eq!(printed("This waits."), (None, "This waits.".into()));
}

#[test]
fn a_line_shows_the_name_that_was_used_and_leads_to_the_only_session_with_it() {
    let session = |id: &str, title: &str| {
        Arc::new(Session { title: title.into(), ..crate::kept::tests::session(id, 0, State::Closed) })
    };
    let all = [
        session("session:a", "Fix the sign-in page"),
        session("session:b", "Cart"),
        session("session:c", "Cart totals"),
        session("session:d", "Export"),
        session("session:e", "Export"),
    ];
    let leads = |to: &str, exact| {
        let (session, title) = other(&all, to, exact);
        (session.map(|session| session.id.clone()), title)
    };
    let to = |id: &str, title: &str| (Some(id.to_string()), title.to_string());
    assert_eq!(leads("session:a", None), to("session:a", "Fix the sign-in page"));
    assert_eq!(leads("a", None), to("session:a", "Fix the sign-in page"));
    assert_eq!(leads("the Sign in session", None), to("session:a", "the Sign in session"));
    assert_eq!(leads("fix the sign-in", None), to("session:a", "fix the sign-in"));
    assert_eq!(leads("cart", None), to("session:b", "cart"));
    assert_eq!(
        [leads("export", None), leads("ign", None), leads("the session", None)],
        ["export", "ign", "the session"].map(|name| (None, name.into()))
    );
    assert_eq!(leads("its old name", Some("session:d")), to("session:d", "its old name"));
    assert_eq!(leads("tell:4", Some("session:b")), to("session:b", "Cart"));
    assert_eq!(
        [leads("tell:4", None), leads("session:x", None)],
        [(None, "another session".into()), (None, "another session".into())]
    );
}

#[test]
fn a_session_is_the_same_on_every_computer() {
    assert!(is("session:a-1", "a-1") && is("session:@2/a-1", "session:a-1") && is("session:a-1", "session:@7/a-1"));
    assert!(!is("session:@2/a-1", "session:1") && !is("session:a", ""));
}
