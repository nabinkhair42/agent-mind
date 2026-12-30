use super::*;

/// Made-up secrets are put together here, so no scanner takes this file for a leak.
fn fake(prefix: &str) -> String {
    format!("{prefix}{}", "a1B2".repeat(10))
}

#[test]
fn secrets_are_replaced_by_their_kind() {
    let long = fake("");
    let pem = |edge: &str| format!("-----{edge} RSA PRIVATE KEY-----");
    for (text, want) in [
        (format!("use {} now", fake("ghp_")), "use [secret removed: GitHub token] now"),
        (fake("xapp-1-"), "[secret removed: Slack token]"),
        (fake("xoxb-1-"), "[secret removed: Slack token]"),
        (format!("https://pay.test/?{}", fake("sk_live_")), "https://pay.test/?[secret removed: Stripe key]"),
        (fake("sk-ant-api03-"), "[secret removed: API key]"),
        (format!("{}\n{long}\n{} end", pem("BEGIN"), pem("END")), "[secret removed: private key] end"),
        (format!("{}\n{long}", pem("BEGIN")), "[secret removed: private key]"),
        (format!("eyJ{long}.{long}.{long}"), "[secret removed: login token]"),
        (format!("Cookie: a=1; sid={long}"), "[secret removed: session cookie]"),
        (
            format!("better-auth.session_data={}", long.repeat(30)),
            "better-auth.session_data=[secret removed: session cookie]",
        ),
        (format!("VAPID_PRIVATE_KEY={long}"), "VAPID_PRIVATE_KEY=[secret removed: private key]"),
        (format!("Private Key:\n{long}"), "Private Key:\n[secret removed: private key]"),
        (
            format!("https://s3.test/a?X-Amz-Date=1&X-Amz-Signature={long}"),
            "https://s3.test/a?X-Amz-Date=1&X-Amz-Signature=[secret removed: signature]",
        ),
        ("PASSWORD=hunter2hunter2".into(), "PASSWORD=[secret removed: password]"),
        ("PASSWORD=p@ss,w;rd next".into(), "PASSWORD=[secret removed: password] next"),
        ("the password is abc123".into(), "the password is [secret removed: password]"),
        ("password: abc".into(), "password: [secret removed: password]"),
        (r#"{"password": "two words", "a": 1}"#.into(), r#"{"password": "[secret removed: password]", "a": 1}"#),
        (r#"{"api_key": "abcdef123456"}"#.into(), r#"{"api_key": "[secret removed: API key]"}"#),
        (r#"{\"client_secret\":\"abcdef123456\"}"#.into(), r#"{\"client_secret\":\"[secret removed: secret value]"}"#),
        ("Authorization: Bearer abcdef123456".into(), "Authorization: Bearer [secret removed: token]"),
        ("-H 'Authorization: Basic abcdef123456'".into(), "-H 'Authorization: Basic [secret removed: token]'"),
        ("deploy --token abcdef123456 now".into(), "deploy --token [secret removed: token] now"),
        ("curl -u me:abc x.test".into(), "curl -u me:[secret removed: password] x.test"),
        ("token=$TOKEN&password=abc".into(), "token=$TOKEN&password=[secret removed: password]"),
    ] {
        assert_eq!(clean(&text), want);
    }
}

#[test]
fn passwords_leave_addresses_and_ports_stay() {
    for password in ["hunter2hunter2", "p@ssw0rd", "abc", "1", "12345", "9ab/cd", "9/cd", "a/b@c", "1:2"] {
        assert_eq!(
            clean(&format!("postgres://me:{password}@db:5432/x")),
            "postgres://me:[secret removed: password]@db:5432/x"
        );
    }
    assert_eq!(clean("redis://:abc@cache"), "redis://:[secret removed: password]@cache");
    assert_eq!(
        clean("http://localhost:3000,postgres://a:b@c"),
        "http://localhost:3000,postgres://a:[secret removed: password]@c"
    );
    for same in [
        "http://localhost:3000",
        "http://localhost:3000/@scope/app",
        "see http://10.0.0.1:8080/a?b=c.",
        "ws://box:9229/x",
        "http://localhost:3000.",
        "http://[::1]:3000/abcdef",
        "postgres://me:${PW}@db",
        "git@github.com:me/app.git",
    ] {
        assert_eq!(clean(same), same);
    }
}

#[test]
fn code_and_prose_stay() {
    for same in [
        "the token count is 5",
        "the password is wrong",
        "max_token=128000",
        "password: string;",
        "token: process.env.TOKEN,",
        "apiKey: getKey(1)",
        "const token = await login()",
        "{ password: password, token: accessToken }",
        "API_KEY=$KEY",
        "secret: \"${{ secrets.X }}\"",
        "sk-loading-spinner-large",
        "the bearer authentication scheme",
        "PWD=/home/me",
        r#""token": "The number of tokens""#,
    ] {
        assert_eq!(clean(same), same);
    }
}

#[test]
fn a_piece_of_a_key_is_removed_line_by_line() {
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut seed = 7u32;
    let mut key = |length: usize| -> String {
        let next = |_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            alphabet[(seed >> 16) as usize % 64] as char
        };
        (0..length).map(next).collect()
    };
    let marker = "[secret removed: key material]";
    for (before, after) in [
        ("", ""),
        ("+", ""),
        ("-", "\r\n"),
        (" ", "\n"),
        ("    ", " "),
        ("text\n+  ", "\r\nmore text"),
        ("@@ -1 +1 @@\n-", "\n"),
    ] {
        assert_eq!(clean(&format!("{before}{}{after}", key(64))), format!("{before}{marker}{after}"));
    }
    assert_eq!(clean(&format!("+{}\n+{}==\n", key(64), key(60))), format!("+{marker}\n+{marker}\n"));
    for same in [
        "0123456789abcdef".repeat(4),
        format!("+{}  src/cart.rs", "0123456789ABCDEF".repeat(4)),
        format!("/home/me/Projects/App2/{}cart.rs", "Sources/".repeat(8)),
        format!("+checksum = \"{}\"", "0123456789abcdef".repeat(4)),
        format!("+      \"integrity\": \"sha512-{}==\",", key(86)),
    ] {
        assert_eq!(clean(&same), same);
    }
}

#[test]
fn unfinished_text_shows_no_piece_of_a_secret() {
    let long = fake("");
    let edge = |edge: &str| format!("-----{edge} RSA PRIVATE KEY-----");
    for (before, secret) in [
        ("use ", fake("ghp_")),
        ("the header is\nAuthorization: Bearer ", long.clone()),
        ("PASSWORD=", "hunter2hunter2".into()),
        (r#"{"a": 1, "password": ""#, "zebra lamp".into()),
        ("the api_key: '", "ab1cd2ef3gh4".into()),
        ("Private Key:\n\"", "ab1cd2ef3gh4".into()),
        ("Cookie: ", format!("a=1; b=2; sid={long}")),
        ("curl -u me:", "abc123".into()),
        ("open postgres://me:", "p@ss/w0rd".into()),
        ("", format!("{}\n{long}\n{long}\n{}", edge("BEGIN"), edge("END"))),
        ("Look:\n", format!("{long}{long}")),
    ] {
        let whole = format!("First words. {before}{secret}\nand more words\n");
        // The names and the frame of a key tell nothing.
        let pieces: Vec<&str> = if secret.contains("-----") {
            vec![&long[..4]]
        } else {
            secret.split([' ', ';']).filter(|piece| !piece.is_empty()).collect()
        };
        for at in (0..=whole.len()).filter(|at| whole.is_char_boundary(*at)) {
            let shown = unfinished(&whole[..at]);
            let rest = shown.strip_prefix(&format!("First words. {before}")).unwrap_or_default();
            for piece in &pieces {
                let begin = &piece[..piece.len().min(4)];
                assert!(!rest.contains(begin), "{begin:?} of {secret:?} is in {shown:?}");
            }
        }
        assert_eq!(unfinished(&whole), clean(&whole), "what is whole is shown");
    }
    assert_eq!(unfinished("The cart is em"), "The cart is ");
    assert_eq!(unfinished("Der Korb wäre fast"), "Der Korb wäre ");
    assert_eq!(unfinished("the password is wrong, so"), "the password is ");
}

#[test]
fn cleaning_twice_changes_nothing() {
    let parts = [
        "password=",
        "token: ",
        "\"secret\": \"",
        "Bearer ",
        "://u:",
        "://",
        "@",
        "\"",
        "'",
        " ",
        "/",
        ":",
        "&",
        "]",
        "\n",
        "abc",
        "9ab",
        "12345",
        "[secret removed: password]",
        "[secret removed]",
        "Cookie: a=",
        "$X",
        &fake("ghp_"),
        &fake("sk-"),
        &fake(""),
    ];
    for a in parts {
        for b in parts {
            for c in parts {
                let once = clean(&[a, b, c].concat());
                assert_eq!(clean(&once), once);
            }
        }
    }
}

#[test]
fn a_file_that_leaves_has_no_values_of_variables_and_no_home_folder() {
    let away = |text: &str| outside(text, Some(Path::new("/srv/people/ana")));
    for (text, want) in [
        (
            "export API_URL='https://a b' PORT=3000 cargo test",
            "export API_URL=[secret removed: value] PORT=[secret removed: value] cargo test",
        ),
        ("$env:MODE=\"dev\"", "$env:MODE=[secret removed: value]"),
        ("A=$B, if N==1, KEY=[secret removed: API key]", "A=$B, if N==1, KEY=[secret removed: API key]"),
        ("let x = 5; y=6", "let x = 5; y=6"),
        ("/srv/people/ana/shop and projects/-srv-people-ana-shop", "~/shop and projects/~-shop"),
        ("in /Users/ben/shop, file:///home/ben/a.rs and C:\\Users\\Ben\\shop", "in ~/shop, file:/~/a.rs and ~\\shop"),
        ("https://example.com/home/about", "https://example.com/home/about"),
    ] {
        assert_eq!(away(text), want);
        assert_eq!(away(want), want, "twice changes nothing");
    }
}
