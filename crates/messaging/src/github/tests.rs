use super::*;

#[test]
fn without_gh_nothing_else_is_asked() {
    assert_eq!(silent(Error::NoCommand("gh".into())), Refused::All);
    assert_eq!(silent("no answer in time".into()), Refused::This);
}

#[test]
fn only_the_plain_address_of_one_pull_request_or_issue_counts() {
    for good in ["https://github.com/acme/shop/pull/297", "https://github.com/a-c-me/.shop_1.x/issues/1"] {
        assert_eq!(Address::parse(good).unwrap().to_string(), good);
    }
    let long = format!("https://github.com/{}/shop/pull/1", "a".repeat(40));
    for bad in [
        "http://github.com/acme/shop/pull/1",
        "https://github.com.evil.example/acme/shop/pull/1",
        "https://github.com@evil.example/acme/shop/pull/1",
        "https://GitHub.com/acme/shop/pull/1",
        "https://github.com/acme/shop/pull/1/files",
        "https://github.com/acme/shop/pull/1?x=1",
        "https://github.com/acme/shop/pull/1#a",
        "https://github.com/acme/shop/pull/",
        "https://github.com/acme/shop/pull/01",
        "https://github.com/acme/shop/pull/-1",
        "https://github.com/acme/shop/pull/1 --web",
        "https://github.com/acme/shop/pull/99999999999",
        "https://github.com/acme/shop/pulls/1",
        "https://github.com/acme/../pull/1",
        "https://github.com/acme//pull/1",
        "https://github.com/-acme/shop/pull/1",
        "https://github.com/ac_me/shop/pull/1",
        "https://github.com/acme/sh%2fop/pull/1",
        "https://github.com/acme/shöp/pull/1",
        &long,
    ] {
        assert_eq!(Address::parse(bad), None, "{bad}");
    }
    assert!(!is_login("app/dependabot") && !is_login("") && is_login("ana-1"));
}

#[test]
fn only_a_public_site_is_asked_for_its_icon() {
    for good in ["docs.rs", "a-b.docs.example.com", "GitHub.com", "xn--bcher-kva.ch"] {
        assert!(is_public(good), "{good}");
    }
    for bad in [
        "",
        "localhost",
        "router",
        "nas.local",
        "wiki.corp",
        "10.0.0.1",
        "0x7f.1",
        "[::1]",
        "docs.rs:8080",
        "docs.rs.",
        "-a.com",
        "a b.com",
        "bücher.ch",
        "a.com/x",
        "evil.example",
    ] {
        assert!(!is_public(bad), "{bad}");
    }
}

/// A stand-in for `gh`. The real one, with somebody's login, is never started here.
#[cfg(unix)]
#[test]
fn a_stand_in_for_gh_answers() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("agentmind-gh-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let gh = folder.join("gh");
    let ask = |url: &str, script: &str| {
        std::fs::write(&gh, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        ask_with(gh.to_str().unwrap(), &Address::parse(url).unwrap())
    };
    let pull = "https://github.com/acme/shop/pull/7";
    let answer = r#"[ "$GH_PROMPT_DISABLED $1 $2 $3" = "1 pr view https://github.com/acme/shop/pull/7" ] || exit 1
echo '{"additions":59,"author":{"login":"ana"},"changedFiles":5,"createdAt":1798091000,"deletions":1,"isDraft":true,"state":"OPEN","title":"Count in cents"}'"#;
    let mut item = Item {
        title: "Count in cents".into(),
        author: "ana".into(),
        at: 1798091000,
        state: State::Draft,
        changes: Some([59, 1, 5]),
    };
    assert_eq!(ask(pull, answer), Ok(item.clone()));
    (item.state, item.changes) = (State::Closed, None);
    let answer =
        r#"echo '{"author":{"login":"ana"},"createdAt":1798091000,"state":"CLOSED","title":"Count in cents"}'"#;
    assert_eq!(ask("https://github.com/acme/shop/issues/7", answer), Ok(item));
    assert_eq!(ask(pull, "echo 'To get started, please run:  gh auth login' >&2; exit 4"), Err(Refused::All));
    assert_eq!(ask(pull, "echo 'Could not resolve to a Repository' >&2; exit 1"), Err(Refused::This));
    assert_eq!(ask(pull, "echo nothing"), Err(Refused::This));
    std::fs::remove_dir_all(folder).unwrap();
}

/// A stand-in for a site that sends the request on, here on this computer only.
#[test]
fn an_icon_follows_no_redirect() {
    use std::io::{Read as _, Write as _};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", server.local_addr().unwrap());
    let there = format!("{site}/there");
    std::thread::spawn(move || {
        for mut client in server.incoming().map_while(Result::ok) {
            let mut asked = [0; 1024];
            let n = client.read(&mut asked).unwrap_or(0);
            let answer = if asked[..n].starts_with(b"GET /there ") {
                "200 OK\r\nContent-Length: 4\r\n\r\nicon".into()
            } else {
                format!("302 Found\r\nLocation: {there}\r\nContent-Length: 0\r\n\r\n")
            };
            let _ = client.write_all(format!("HTTP/1.1 {answer}").as_bytes());
        }
    });
    let get = |redirects| {
        let mut ask = curl(&format!("{site}/favicon.ico"), redirects);
        // Without TLS and past any proxy of this computer, only for the stand-in.
        ask.args(["--proto", "=http", "--proto-redir", "=http", "--noproxy", "*"]).output().unwrap()
    };
    assert!(!get(ICON_REDIRECTS).status.success());
    assert_eq!(get(FACE_REDIRECTS).stdout, b"icon");
}
