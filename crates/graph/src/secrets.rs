//! The secret filter. Every text passes through [`clean`] before it is stored or shared. It knows secrets by their
//! shape or by the name beside them, so a password in an ordinary sentence, or a random string without a name, gets
//! through.

use regex::{Captures, Regex};
use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

/// Raise this whenever a rule below changes: graphs cleaned by older rules are then cleaned again.
pub const RULES: u32 = 2;

/// Formats that are recognizable on their own. The groups inside a pattern must not capture.
const SHAPES: &[(&str, &str)] = &[
    (
        "private key",
        r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----(?su:.*?)(?:-----END [A-Z0-9 ]*PRIVATE KEY(?: BLOCK)?-----|\z)",
    ),
    ("private key", r"AGE-SECRET-KEY-1[A-Z0-9]{20,}"),
    ("Stripe key", r"(?:sk|pk|rk)_(?:live|test)_[A-Za-z0-9]{10,}"),
    ("webhook secret", r"whsec_[A-Za-z0-9+/=_-]{16,}"),
    ("GitHub token", r"gh[a-z]_[A-Za-z0-9]{20,}|github_pat_\w{20,}"),
    ("GitLab token", r"\bgl(?:pat|dt|rt|cbt|ptt|oas|soat|ft|imt|agent)-[\w-]{16,}"),
    ("npm token", r"npm_[A-Za-z0-9]{30,}"),
    ("PyPI token", r"pypi-[\w-]{30,}"),
    ("AWS key", r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b"),
    ("Google key", r"AIza[\w-]{30,}|GOCSPX-[\w-]{20,}|\bya29\.[\w-]{20,}"),
    ("Slack token", r"xox[a-z](?:\.xox[a-z])?-[\w-]{10,}|xapp-[\w-]{10,}"),
    (
        "webhook address",
        r"hooks\.slack\.com/(?:services|workflows|triggers)/[\w/-]+|discord(?:app)?\.com/api/webhooks/\d+/[\w-]+",
    ),
    ("Telegram token", r"\b\d{8,10}:AA[\w-]{30,}"),
    ("login token", r"eyJ[\w-]{8,}\.[\w-]{8,}(?:\.[\w-]*)*|eyJ[\w+/=%.-]{80,}"),
    ("session cookie", r#"(?i:\bcookie["']?:\s*["']?)[\w.%-]+=(?u:[^\r\n"']{6,})"#),
    ("API key", r"\b(?:key|fc)-[0-9a-f]{32}\b"),
    // Kept when it holds no digit and no capital letter: that is a name, such as sk-loading-spinner-large.
    (
        "API key",
        r"\b(?:(?:sk|pk|rk)[-_]|gsk_|xai-|hf_|r8_|ph[cx]_|napi_|sbp_|lin_api_|ntn_|fig[du]_|dop_v1_|shp(?:at|ss|ca)_|dckr_pat_|sntry[su]_|tvly-|pplx-|nvapi-|cf[ua]t_|vc[a-z]_|re_|hvs\.|SG\.|ATATT3)[\w.-]{16,}",
    ),
];

/// Or a marker left by an earlier rule. Values end at a space or a quote.
const CHAR: &str = r#"(?:\[secret\x20removed:\x20[^\]]*\]|[^\s"'`])"#;
const MARKER: &str = "[secret removed: ";

/// Cleaning clean text changes nothing.
pub fn clean(text: &str) -> String {
    clean_secrets(&crate::pictures::unnamed(text))
}

/// For a text that leaves AgentMind as a file, once it is clean: also without the values of variables, as in
/// `API_URL=https://…`, and without home folders, which have the name of a person.
// shortcut: a web address of its own such as `/home/about` looks like such a folder too, tell them apart if that is missed.
pub fn outside(text: &str, home: Option<&Path>) -> String {
    static VALUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?m)(^|[\s;&|(`"'])((?:\$env:)?[A-Z][A-Z0-9_]*=)("[^"\n]*"|'[^'\n]*'|[^\s`"';&|)]+)"#)
            .expect("a valid pattern")
    });
    static HOME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?m)(^|[^\w.~-])(?:[A-Za-z]:|(?:/mnt)?/[a-z])?[\\/]{1,2}(?:Users|home)[\\/]{1,2}[^\\/\s"'`<>()\[\]{}:;,*?|]+"#,
        )
        .expect("a valid pattern")
    });
    let mut text = VALUE
        .replace_all(text, |c: &Captures| match &c[3] {
            // Another variable, a comparison, or already taken out.
            value if value.starts_with(['$', '=']) || value.starts_with("[secret") => c[0].to_string(),
            _ => format!("{}{}{MARKER}value]", &c[1], &c[2]),
        })
        .into_owned();
    // `/root` and `/` name nobody.
    if let Some(home) = home.filter(|home| home.components().count() > 2).and_then(Path::to_str) {
        text = text.replace(home, "~");
        // Claude Code names its folders this way.
        let flat = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
        text = text.replace(&home.chars().map(flat).collect::<String>(), "~");
    }
    HOME.replace_all(&text, "$1~").into_owned()
}

/// Whether the filter took something out of it.
pub fn removed(text: &str) -> bool {
    text.contains(MARKER)
}

/// Leaves the paths of our own copies.
pub(crate) fn clean_secrets(text: &str) -> String {
    let mut text = text.to_string();
    // A marker can bring a second secret into view, so go on until nothing changes.
    loop {
        let next = named(&urls(&key_lines(&shapes(&text))));
        if next == text {
            return next;
        }
        text = next;
    }
}

/// Or the position to go on from when the match is no secret.
type Verdict = Result<(Range<usize>, &'static str), usize>;

fn replace(re: &Regex, text: &str, judge: impl Fn(&Captures) -> Verdict) -> String {
    let (mut out, mut copied, mut at) = (String::with_capacity(text.len()), 0, 0);
    while let Some(found) = re.captures_at(text, at) {
        at = match judge(&found) {
            Ok((secret, kind)) => {
                out += &text[copied..secret.start];
                out += &format!("{MARKER}{kind}]");
                copied = secret.end;
                secret.end
            }
            Err(next) => next,
        };
    }
    out + &text[copied..]
}

fn shapes(text: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        let all: Vec<String> = SHAPES.iter().map(|(_, pattern)| format!("((?-u:{pattern}))")).collect();
        Regex::new(&all.join("|")).expect("a valid pattern")
    });
    replace(&RE, text, |c| {
        let (rule, found) = (1..c.len()).find_map(|i| Some((i - 1, c.get(i)?))).expect("a match is of one rule");
        let only_words =
            rule == SHAPES.len() - 1 && !c[0].contains(|x: char| x.is_ascii_digit() || x.is_ascii_uppercase());
        if only_words { Err(found.end()) } else { Ok((found.range(), SHAPES[rule].0)) }
    })
}

/// Lines from the middle of a key, which a diff can show without its BEGIN and END.
/// Checksums stay, because hexadecimal never has both upper and lower case.
fn key_lines(text: &str) -> String {
    let key = |s: &str| {
        s.len() >= 60
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
            && [u8::is_ascii_uppercase, u8::is_ascii_lowercase, u8::is_ascii_digit]
                .iter()
                .all(|class| s.bytes().any(|b| class(&b)))
    };
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let whole = line.trim();
        // A diff marks a line with + or -, and + can also begin the key itself.
        let marked = whole.strip_prefix(['+', '-']).map_or(whole, str::trim_start);
        match [marked, whole].into_iter().find(|s| key(s)) {
            Some(found) => out += &line.replacen(found, &format!("{MARKER}key material]"), 1),
            None => out += line,
        }
    }
    out
}

/// Passwords in addresses, such as `postgres://me:password@host`. A port stays.
fn urls(text: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        // Up to the last `@`, so a password that holds `@` or `/` goes whole.
        Regex::new(&format!(r#"(?i)(\b[a-z][a-z0-9+.-]*)?://(?:([^\s/:@"'`]*):({CHAR}*@|{CHAR}+)|([\w-]{{20,}})@)"#))
            .expect("a valid pattern")
    });
    replace(&RE, text, |c| {
        if let Some(token) = c.get(4) {
            return Ok((token.range(), "token"));
        }
        let (user, found) = (&c[2], c.get(3).expect("a match without a token has a password"));
        let scheme = c.get(1).map_or("", |m| m.as_str()).to_lowercase();
        let (value, login) = found.as_str().strip_suffix('@').map_or((found.as_str(), false), |v| (v, true));
        let digits = value.len() - value.trim_start_matches(|x: char| x.is_ascii_digit()).len();
        let web = ["", "http", "https", "ws", "wss"].contains(&scheme.as_str());
        let host = user.contains('.') || user.eq_ignore_ascii_case("localhost");
        let port_ends =
            value[digits..].chars().next().map_or(!login, |x| !x.is_alphanumeric() && !"@%_-+=!~$^:".contains(x));
        let port = (1..=5).contains(&digits) && port_ends && (!login || web || host);
        let placeholder = value.is_empty()
            || value.starts_with(['<', '{', '*'])
            || value.starts_with("${")
            || value.starts_with(MARKER);
        let too_vague = !login && (host || value.len() < 6 || value.to_lowercase().starts_with("port"));
        if port || placeholder || too_vague || user.starts_with('[') {
            return Err(found.start() + digits);
        }
        Ok((found.start()..found.start() + value.len(), "password"))
    })
}

/// A telling name with what stands between it and its value. Written for `(?ix)`.
const NAME: &str = r#"(?-u: # ASCII word boundaries, because Unicode ones are twenty times slower.
              (?: pass(?:word|wd|phrase|code) | pwd | secret | token | authorization | _auth
                | session_data | connect\.sid | phpsessid | jsessionid
                | (?:api|access|private|encryption|signing|auth|client|role|account|shared|master)[_\-\ ]?key
                | (?-i:_KEY|_PASS|_PW|_SALT) )
              (?:[_-]?(?:key|base|value|hash|\d))*
              \\?["'`]?\s*(?:=>|:=|[:=])\s*
              | [?&](?:x-(?:amz|goog)-)?sig(?:nature)?=
              | \bbearer\s+
              | \bpassword\s+is\s+
              | --[\w-]*(?:password|passwd|token|secret|key)\s+
              | \bsshpass\s+-p\s*
              | \s(?:-u|--user)\s+["']?(?u:[^\s:"'$])+:
            )"#;

/// Cleans text that is still being written. Its end is held back while it could be the beginning of a secret: the last
/// word, and the rest of a line in which a telling name stands. A key block is covered from its first line on.
// shortcut: text without spaces, such as Chinese, comes line by line, cut at letters no secret has if that is too slow.
pub fn unfinished(text: &str) -> String {
    static OPEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(r#"(?ix)(?:{NAME}|\bcookie["']?:\s*)([^\n]*)\z"#)).expect("a valid pattern")
    });
    let word = text.char_indices().rfind(|(_, c)| c.is_whitespace()).map_or(0, |(at, c)| at + c.len_utf8());
    let value = OPEN.captures(text).and_then(|found| found.get(1)).map_or(word, |value| value.start());
    clean(&text[..word.min(value)])
}

fn named(text: &str) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(&format!(
            r#"(?ix)({NAME})
            (?: \\?"([^"\n]+) | \\?'([^'\n]+) | \\?`([^`\n]+) | ((?:(?:bearer|basic|token|bot)\s+)?{CHAR}+) )"#
        ))
        .expect("a valid pattern")
    });
    replace(&RE, text, |c| {
        let found = (2..=5).find_map(|i| c.get(i)).expect("a match has a value");
        let scheme = found.as_str().split_once(' ').map_or("", |(first, _)| first);
        let skip = if ["bearer", "basic", "token", "bot"].contains(&scheme.to_lowercase().as_str()) {
            scheme.len() + 1
        } else {
            0
        };
        let (value, kind) = (&found.as_str()[skip..], kind(&c[1]));
        if harmless(&c[1], value, kind, c.get(5).is_none()) {
            return Err(found.start()); // A second name can hide inside, as in `token=$A&password=b`.
        }
        Ok((found.start() + skip..found.end(), kind))
    })
}

fn kind(name: &str) -> &'static str {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    match () {
        _ if name.starts_with(['?', '&']) => "signature",
        _ if has(&["pass", "pwd", "_pw", "-u"]) => "password",
        _ if has(&["session_data", "sid", "sessid"]) => "session cookie",
        _ if has(&["private"]) => "private key",
        _ if has(&["secret", "salt"]) => "secret value",
        _ if has(&["token", "bearer", "auth"]) => "token",
        _ => "API key",
    }
}

/// True for code, placeholders and plain words that stand where a secret could. When unsure, it is a secret.
fn harmless(name: &str, value: &str, kind: &str, quoted: bool) -> bool {
    static CODE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?x)^(?:
              (?i:string|str|number|bool(?:ean)?|undefined|null|none|nil|true|false|any|unknown|required|optional)\b\W*$
              | [A-Za-z_$][\w$]*(?:\(|\[|::|\?\.)                        # call(…), list[…], Type::name
              | [A-Za-z_$][A-Za-z_$]*(?:\.[A-Za-z_$]+)+\W*$              # config.token
              | (?:[a-z]+_)*(?:password|token|secret|key)\W*$            # token: access_token
              | [a-z]+(?:[A-Z][a-z]+)*(?:Password|Token|Secret|Key)\W*$  # token: accessToken
            )",
        )
        .expect("a valid pattern")
    });
    static WORDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z]?[a-z]+(?:[-_./][A-Za-z]?[a-z]+)*\W*$").expect("a valid pattern"));
    if let Some((_, rest)) = value.strip_prefix(MARKER).and_then(|v| v.split_once(']')) {
        return rest.starts_with('@') || !rest.contains(char::is_alphanumeric);
    }
    let password = kind == "password";
    let length = value.trim_end_matches(|c: char| !c.is_alphanumeric()).chars().count();
    if length < if password { 1 } else { 6 } || value.starts_with(['$', '{', '<', '*', '(', '|', '=']) {
        return true;
    }
    if name.to_lowercase().starts_with("pwd") && value.starts_with(['/', '~', '.']) {
        return true; // The shell's current folder.
    }
    if !password
        && value
            .trim_end_matches(|c: char| !c.is_alphanumeric())
            .chars()
            .all(|c| c.is_ascii_digit() || "._".contains(c))
    {
        return kind == "token" || kind == "API key"; // A count, as in max_token=4096.
    }
    if name.ends_with(char::is_whitespace) && name.to_lowercase().contains("password is") {
        return !value.contains(|c: char| c.is_ascii_digit()); // "the password is wrong"
    }
    if quoted {
        return !password && value.split_whitespace().count() > 2; // A description of the field.
    }
    let assigned = name.ends_with(|c: char| c.is_alphanumeric() || c == '=') && !name.contains(char::is_whitespace);
    let shell = assigned && !name.contains(|c: char| c.is_ascii_lowercase());
    (!shell && CODE.is_match(value)) || (!assigned && !password && value.len() < 24 && WORDS.is_match(value))
}

#[cfg(test)]
mod tests;
