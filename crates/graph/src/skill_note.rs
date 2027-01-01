//! The lines below a person's message that tell the agent where a skill named in it is. The person never sees them, so
//! only this exact form at the very end is cut off again: words that somebody typed themselves stay.

const HEAD: &str = "Skills named above, as AgentMind found them:";
const HAS: &str = "` is one of your skills. Use it. Its file: ";
const NOT: &str = "` is not one of your skills. Read this file and follow it: ";

/// A skill named in a message, and whether the agent reads the folder that it is in.
pub struct Named<'a> {
    pub name: &'a str,
    pub file: &'a str,
    pub has: bool,
}

/// A name and a path are text of a project: one with other signs would break the form, or could say something else.
pub fn fits(name: &str, file: &str) -> bool {
    let name_ok =
        !name.is_empty() && name.len() <= 100 && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:".contains(c));
    name_ok && !file.is_empty() && !file.contains(char::is_control)
}

/// The text without an earlier note, then a new one with as many skills as fit into `most` bytes.
pub fn add(text: &str, skills: &[Named], most: usize) -> String {
    let mut out = cut(text).to_string();
    let lines: Vec<String> = skills
        .iter()
        .filter(|skill| fits(skill.name, skill.file))
        .map(|skill| format!("\n- `{}{}{}", skill.name, if skill.has { HAS } else { NOT }, skill.file))
        .collect();
    let head = format!("\n\n{HEAD}");
    let mut room = most.saturating_sub(out.len() + head.len());
    let kept: Vec<&String> =
        lines.iter().take_while(|line| room.checked_sub(line.len()).inspect(|left| room = *left).is_some()).collect();
    if !kept.is_empty() {
        out += &head;
        kept.into_iter().for_each(|line| out += line);
    }
    out
}

/// Without a note at its end in exactly the form of `add`.
pub fn cut(text: &str) -> &str {
    let Some(at) = text.rfind(&format!("\n\n{HEAD}")) else { return text };
    let lines = &text[at + 2 + HEAD.len()..];
    let line_ok = |line: &str| {
        let Some(rest) = line.strip_prefix("- `") else { return false };
        [HAS, NOT].iter().any(|tail| rest.split_once(tail).is_some_and(|(name, file)| fits(name, file)))
    };
    let all = lines.strip_prefix('\n').map(|lines| lines.split('\n').all(line_ok)).unwrap_or(false);
    if all { &text[..at] } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named<'a>(name: &'a str, file: &'a str, has: bool) -> Named<'a> {
        Named { name, file, has }
    }

    #[test]
    fn a_note_comes_off_again_and_only_in_its_own_form() {
        let text = add("Use $tidy now", &[named("tidy", "/made/up/.claude/skills/tidy/SKILL.md", false)], 30_000);
        assert!(text.contains("is not one of your skills") && text.ends_with("tidy/SKILL.md"));
        assert_eq!(cut(&text), "Use $tidy now");
        let typed = format!("My own words\n\n{HEAD}\nand more of mine");
        assert_eq!(cut(&typed), typed, "what a person typed stays");
        let inside = format!("{text}\nmore words");
        assert_eq!(cut(&inside), inside, "only at the very end");
    }

    #[test]
    fn a_new_note_takes_the_place_of_the_old_one() {
        let once = add("Go", &[named("tidy", "/a/SKILL.md", false)], 30_000);
        let twice = add(&once, &[named("tidy", "/b/SKILL.md", true)], 30_000);
        assert_eq!(twice.matches(HEAD).count(), 1);
        assert!(twice.contains("is one of your skills") && twice.ends_with("/b/SKILL.md") && !twice.contains("/a/"));
    }

    #[test]
    fn only_plain_names_and_paths_get_a_note() {
        for (name, file) in [
            ("two words", "/a/SKILL.md"),
            ("`x", "/a/SKILL.md"),
            ("ok", "/a\n- `x` is/SKILL.md"),
            ("ok", "/a\u{7}/SKILL.md"),
        ] {
            assert_eq!(add("Go", &[named(name, file, false)], 30_000), "Go", "{name:?} {file:?}");
        }
        assert!(add("Go", &[named("fruit:count_2.x-y", "/a/SKILL.md", true)], 30_000).len() > 2);
    }

    #[test]
    fn the_note_never_makes_a_message_too_long() {
        let text = "x".repeat(29_990);
        assert_eq!(add(&text, &[named("tidy", "/a/SKILL.md", false)], 30_000), text);
        let all = add("Go", &[named("a", "/a/SKILL.md", false), named("b", "/b/SKILL.md", false)], 130);
        assert!(all.len() <= 130 && all.contains("`a`") && !all.contains("`b`"));
    }
}
