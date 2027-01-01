//! The files that a person names in a question on the side. The copy that answers has no tools, so it gets what stands in
//! them.

use crate::Res;
use crate::skills::{self, Skill};
use agentmind::{attached, pictures, secrets};
use std::io::Read;
use std::path::{Path, PathBuf};

/// In bytes, of all files together.
const ROOM: usize = 200_000;

/// `sender` is the computer that asks, and nobody there reads a file here by naming it: only what came along counts. A
/// skill of `skills` that stands with `/` goes along with its words, because the copy cannot read its `SKILL.md`.
pub(super) fn with_files(
    folder: &Path,
    data: &Path,
    sender: Option<&str>,
    question: &str,
    skills: &[Skill],
) -> Res<String> {
    let place = |name: &str| -> Option<PathBuf> {
        let path = match sender {
            None => folder.join(name),
            Some(sender) => {
                let theirs = attached::theirs(&attached::folder(data), sender);
                pictures::copy(data, name).filter(|copy| copy.starts_with(theirs))?
            }
        };
        path.is_file().then_some(path)
    };
    let (mut out, mut room, mut known) = (question.to_string(), ROOM, Vec::new());
    for name in named(question) {
        // A sentence can go on right behind it.
        let bare = name.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
        let Some((name, path)) = [name, bare].into_iter().find_map(|name| Some((name, place(name)?))) else { continue };
        if known.contains(&path) {
            continue;
        }
        let called = attached::shown(name).unwrap_or(name);
        let mut bytes = Vec::new();
        std::fs::File::open(&path)?.take(room as u64 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > room {
            return Err(format!("{called} is too long for a question on the side. Name it in a follow-up.").into());
        }
        room -= bytes.len();
        let text = String::from_utf8(bytes).ok().filter(|text| !text.contains('\0')).ok_or_else(|| {
            format!("A copy of the session has no tools, so it gets only pictures and text files. Name {called} in a follow-up.")
        })?;
        out += &format!("\n\nThe file {called}:\n{}", secrets::clean(&text));
        known.push(path);
    }
    let mut told: Vec<&str> = Vec::new();
    for name in called(question) {
        let Some((_, text)) = skills::page(skills, name)?.filter(|_| !told.contains(&name)) else { continue };
        if text.len() > room {
            return Err(
                format!("The skill {name} is too long for a question on the side. Use it in a follow-up.").into()
            );
        }
        room -= text.len();
        out += &format!(
            "\n\nThe skill {name}, which you cannot run here but can follow in your answer:\n{}",
            secrets::clean(&text)
        );
        told.push(name);
    }
    Ok(out)
}

/// Behind each `/` where a word begins, as the prompt box writes a skill.
fn called(text: &str) -> impl Iterator<Item = &str> {
    let begins = |at: &usize| *at == 0 || text[..*at].ends_with(char::is_whitespace);
    text.match_indices('/').map(|(at, _)| at).filter(begins).filter_map(|at| {
        let word = text[at + 1..].split(char::is_whitespace).next()?;
        Some(word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')'])).filter(|name| !name.is_empty())
    })
}

/// Behind each `@` where a word begins, as the prompt box writes them.
fn named(text: &str) -> impl Iterator<Item = &str> {
    let begins = |at: &usize| *at == 0 || text[..*at].ends_with(char::is_whitespace);
    text.match_indices('@').map(|(at, _)| at).filter(begins).filter_map(|at| {
        let rest = &text[at + 1..];
        let name = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next(),
            None => rest.split(char::is_whitespace).next(),
        };
        name.filter(|name| !name.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_file_goes_along_and_nobody_elsewhere_reads_one_by_its_name() {
        let root = std::env::temp_dir().join(format!("agentmind-aside-files-{}", std::process::id()));
        let (shop, data, ben) = (root.join("shop"), root.join("data"), "b".repeat(32));
        std::fs::create_dir_all(&shop).unwrap();
        std::fs::write(shop.join("my plan.md"), "Round in cents. password=zebrafish1").unwrap();
        std::fs::write(shop.join("plan.pdf"), b"%PDF\0\xff").unwrap();
        std::fs::write(shop.join("long.txt"), "x".repeat(ROOM + 1)).unwrap();
        let ask = |sender: Option<&str>, text: &str| {
            with_files(&shop, &data, sender, text, &[]).map_err(|why| why.to_string())
        };
        let twice = "Does @\"my plan.md\" fit ana@shop.test, @gone.md and @\"my plan.md\"?";
        let told = "\n\nThe file my plan.md:\nRound in cents. password=[secret removed: password]";
        assert_eq!(ask(None, twice), Ok(format!("{twice}{told}")));
        assert_eq!(ask(Some(&ben), twice), Ok(twice.into()));
        let copy = attached::keep(&data, &shop.join("my plan.md")).unwrap();
        assert!(ask(None, &format!("Why @{copy}?")).unwrap().contains("The file my_plan.md:\nRound"));
        assert!(!ask(Some(&ben), &format!("Why @{copy}?")).unwrap().contains("Round"), "a copy of this person");
        assert!(ask(None, "Is @plan.pdf right?").unwrap_err().contains("Name plan.pdf in a follow-up"));
        assert!(ask(None, "Is @long.txt, right?").unwrap_err().contains("too long"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_named_skill_goes_along_with_its_words_once() {
        let root = std::env::temp_dir().join(format!("agentmind-aside-skills-{}", std::process::id()));
        let file = root.join("tidy/SKILL.md");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "---\nname: tidy\n---\nSort the cart. password=zebrafish1\n").unwrap();
        let skill = Skill { name: "tidy".into(), about: String::new(), file, has: true, from: String::new() };
        let ask = |text: &str| with_files(&root, &root, None, text, std::slice::from_ref(&skill)).unwrap();
        let said = ask("/tidy the cart, then /tidy. And and/or /compact?");
        assert_eq!(said.matches("The skill tidy").count(), 1);
        assert!(said.ends_with(":\nSort the cart. password=[secret removed: password]\n"), "{said}");
        assert_eq!(ask("Why a/tidy?"), "Why a/tidy?");
        std::fs::remove_dir_all(root).unwrap();
    }
}
