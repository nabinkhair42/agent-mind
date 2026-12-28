//! Code that somebody pastes into a message gets the fences that make it code, for the agent and for the eye.

use std::ops::Range;

/// What to put in place of `range` of `before` when this is pasted there. None when it stays as it is: prose, Markdown, one
/// line, or a place that is code already.
pub fn code(before: &str, range: Range<usize>, pasted: &str) -> Option<String> {
    let (start, rest) = (before.get(..range.start)?, before.get(range.end..)?);
    let inside = start.lines().filter(|line| fence(line)).count() % 2 == 1;
    // Nothing is changed in a very long text, which nobody reads in the box.
    if inside || pasted.len() > 200_000 || pasted.contains("```") {
        return None;
    }
    let pasted = pasted.replace("\r\n", "\n");
    let body = pasted.trim_matches('\n').trim_end();
    let language = language(body)?;
    let above = if start.is_empty() || start.ends_with('\n') { "" } else { "\n" };
    let below = if rest.starts_with('\n') { "" } else { "\n" };
    Some(format!("{above}```{language}\n{body}\n```{below}"))
}

/// Whether a block of code begins or ends with this line. One with all of its code between two fences is no block.
pub fn fence(line: &str) -> bool {
    let line = line.trim_start();
    line.starts_with("~~~") || line.starts_with("```") && !line.trim_start_matches('`').contains('`')
}

/// The name of the language, empty for code that nobody can name. None for what is surely or maybe no code.
fn language(text: &str) -> Option<&'static str> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    let first = *lines.first().filter(|_| lines.len() > 1)?;
    let low = first.to_ascii_lowercase();
    if first.starts_with(['{', '[']) && serde_json::from_str::<serde::de::IgnoredAny>(text).is_ok() {
        return Some("json");
    }
    match () {
        _ if low.starts_with("<!doctype html") || low.starts_with("<html") => return Some("html"),
        _ if first.starts_with("#!") => {
            return Some(if first.contains("python") {
                "python"
            } else if first.contains("node") {
                "javascript"
            } else {
                "bash"
            });
        }
        _ if first.starts_with("diff --git ") => return Some("diff"),
        _ => {}
    }
    let starts = |line: &str, words: &[&str]| words.iter().any(|word| line.starts_with(word));
    // Markdown and lists stay what they are, and so does a sentence that ends like code.
    let prose = |line: &&&str| {
        starts(line, &["# ", "## ", "### ", "- ", "* ", "> ", "| ", "1. "])
            || line.ends_with(['.', '?', '!']) && line.contains(' ')
    };
    let signs = |line: &&&str| {
        line.ends_with(['{', '}', ';', '(', ')', ',', '[', ']', '>'])
            || starts(line, &["//", "/*", "import ", "from ", "def ", "class ", "return ", "@"])
            || line.contains(" = ")
            || line.ends_with(':')
                && starts(line, &["if ", "for ", "while ", "else", "elif ", "try", "except", "with "])
    };
    if lines.iter().any(|line| prose(&line)) || lines.iter().filter(signs).count() * 10 < lines.len() * 6 {
        return None;
    }
    let any = |words: &[&str]| lines.iter().any(|line| starts(line, words));
    let has = |word: &str| text.contains(word);
    Some(match () {
        _ if any(&["fn ", "pub ", "impl ", "use ", "#[", "let mut "]) && !has("=>\n") && (has("fn ") || has("::")) => {
            "rust"
        }
        _ if any(&["package "]) && has("func ") => "go",
        _ if lines.iter().any(|line| starts(line, &["def ", "class ", "if ", "for "]) && line.ends_with(':')) => {
            "python"
        }
        _ if low.starts_with("select ") || low.starts_with("create table") || low.starts_with("insert into") => "sql",
        _ if any(&["const ", "let ", "export ", "import ", "function ", "async function "]) => {
            if has("</") || has("/>") { "tsx" } else { "typescript" }
        }
        _ if first.ends_with('{')
            && lines.iter().any(|line| line.ends_with(';') && line.contains(": "))
            && !has("(") =>
        {
            "css"
        }
        _ if first.starts_with('<') && lines.last().is_some_and(|line| line.ends_with('>')) => "html",
        // Lines with a comma or a bracket at the end alone can be anything.
        _ if lines.iter().any(|line| line.ends_with(['{', '}', ';'])) => "",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_named_and_prose_is_left_alone() {
        let names = |text| language(text);
        assert_eq!(names("{\n  \"total\": 1049\n}"), Some("json"));
        assert_eq!(names("use std::fs;\n\nfn main() {\n    let a = 1;\n}"), Some("rust"));
        assert_eq!(names("import { a } from 'b';\nexport const c = () => {\n  return a;\n};"), Some("typescript"));
        assert_eq!(names("export function Card() {\n  return <div className=\"a\" />;\n}"), Some("tsx"));
        assert_eq!(names("def total(cart):\n    sum = 0\n    return sum"), Some("python"));
        assert_eq!(names(".card {\n  color: red;\n}"), Some("css"));
        assert_eq!(names("#!/bin/sh\necho hi"), Some("bash"));
        assert_eq!(names("int main() {\n  return 0;\n}"), Some(""));
        for prose in [
            "one line;",
            "Fix the cart, please,\nand then the total.",
            "# Plan\n- first;\n- second;",
            "Milk,\nbread,\ncheese",
            "Dear Ana,\nthank you (again)\nBen",
            "| a | b |\n| - | - |",
        ] {
            assert_eq!(names(prose), None, "{prose}");
        }
    }

    #[test]
    fn fences_stand_on_lines_of_their_own_and_never_inside_others() {
        let json = "{\n\"a\": 1\n}\n";
        assert_eq!(code("", 0..0, json).as_deref(), Some("```json\n{\n\"a\": 1\n}\n```\n"));
        assert_eq!(code("Look: now\nend", 6..9, json).as_deref(), Some("\n```json\n{\n\"a\": 1\n}\n```"));
        assert_eq!(code("```\n\n```", 4..4, json), None);
        assert!(code("```npm test```\n", 15..15, json).is_some());
        assert_eq!(code("", 0..0, "```json\n{}\n```"), None);
    }
}
