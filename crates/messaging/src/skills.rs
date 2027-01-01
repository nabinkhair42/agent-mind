//! Skills that AgentMind finds itself: a folder with a `SKILL.md`, in the folders that the agents read. What an agent
//! lists itself wins. The folders of each agent are in `docs/providers/README.md`, with the page that names them.

use crate::{Agent, Command};
use agentmind::skill_note::{self, Named};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Many or huge folders must not make the list slow.
const MOST_IN_A_FOLDER: usize = 300;
const MOST: usize = 500;
/// Of the start of a `SKILL.md`, where its front matter is.
const FRONT: u64 = 16 * 1024;
/// The same as for a file in the Files tab.
pub const LARGEST: u64 = 1024 * 1024;

/// The home folders of the agents, as `Folders::find` has them.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub home: PathBuf,
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub copilot: PathBuf,
    pub kiro: PathBuf,
    pub grok: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub name: String,
    pub about: String,
    pub file: PathBuf,
    /// The chosen agent reads the folder that it is in.
    pub has: bool,
    /// The folder, for a person: `.claude/skills` or `~/.claude/skills`.
    pub from: String,
}

#[derive(Clone, PartialEq)]
enum Spot {
    /// Below the folder of the session and each one above it up to the root of its repository.
    Project(&'static str),
    Home(PathBuf, String),
}

fn home(places: &Places, parts: &[&str]) -> Spot {
    let path = parts.iter().fold(places.home.clone(), |path, part| path.join(part));
    Spot::Home(path, format!("~/{}", parts.join("/")))
}

fn own_home(folder: &Path, shown: &str) -> Spot {
    Spot::Home(folder.join("skills"), format!("{shown}/skills"))
}

/// For the agent and the folder of a session.
pub fn of_session(store: &agentmind::store::Store, places: &Places, session: &str) -> crate::Res<Vec<Skill>> {
    let Some((path, folder)) = crate::delivery::source(store, session)? else { return Ok(Vec::new()) };
    Ok(found(places, Agent::of_source(&path), Path::new(&folder)))
}

/// What each agent reads, as its maker documents it.
fn reads(places: &Places, agent: Agent) -> Vec<Spot> {
    use Spot::Project as P;
    let claude = || [P(".claude/skills"), own_home(&places.claude, "~/.claude")];
    let agents = || [P(".agents/skills"), home(places, &[".agents", "skills"])];
    match agent {
        Agent::Claude => claude().into(),
        Agent::Codex => [agents().as_slice(), &[own_home(&places.codex, "~/.codex")]].concat(),
        Agent::OpenCode => {
            [&[P(".opencode/skills"), home(places, &[".config", "opencode", "skills"])][..], &claude(), &agents()]
                .concat()
        }
        Agent::Copilot => {
            [&[P(".github/skills"), own_home(&places.copilot, "~/.copilot")][..], &claude(), &agents()].concat()
        }
        Agent::Cursor => [
            &[P(".cursor/skills"), home(places, &[".cursor", "skills"])][..],
            &claude(),
            &[P(".codex/skills"), own_home(&places.codex, "~/.codex")],
            &agents(),
        ]
        .concat(),
        Agent::Antigravity => [
            &agents()[..1],
            &[
                P(".agent/skills"),
                home(places, &[".gemini", "config", "skills"]),
                home(places, &[".gemini", "antigravity", "skills"]),
            ],
        ]
        .concat(),
        Agent::Kiro => vec![P(".kiro/skills"), own_home(&places.kiro, "~/.kiro")],
        // Not documented by its maker.
        Agent::Grok => [&[P(".grok/skills"), own_home(&places.grok, "~/.grok")][..], &agents()].concat(),
        Agent::Cline => Vec::new(),
    }
}

const EVERY: [Agent; 8] = [
    Agent::Claude,
    Agent::Codex,
    Agent::OpenCode,
    Agent::Copilot,
    Agent::Cursor,
    Agent::Antigravity,
    Agent::Kiro,
    Agent::Grok,
];

/// Those of `agent` first, then `.agents/skills`, then those of the others. One name stands once. Cline takes no
/// messages, so it has none. Reads the disk.
pub fn found(places: &Places, agent: Agent, folder: &Path) -> Vec<Skill> {
    if agent == Agent::Cline {
        return Vec::new();
    }
    let own = reads(places, agent);
    let shared = [Spot::Project(".agents/skills"), home(places, &[".agents", "skills"])];
    let mut spots: Vec<Spot> = Vec::new();
    for spot in own.iter().cloned().chain(shared).chain(EVERY.iter().flat_map(|other| reads(places, *other))) {
        if !spots.contains(&spot) {
            spots.push(spot);
        }
    }
    let above = project(folder);
    let mut all: Vec<Skill> = Vec::new();
    for spot in spots {
        let has = own.contains(&spot);
        let folders: Vec<(PathBuf, String)> = match &spot {
            Spot::Project(part) => above.iter().map(|root| (root.join(part), (*part).to_string())).collect(),
            Spot::Home(path, shown) => vec![(path.clone(), shown.clone())],
        };
        for (folder, from) in folders {
            for skill in in_folder(&folder) {
                if all.len() < MOST && all.iter().all(|other| other.name != skill.0) {
                    all.push(Skill { name: skill.0, about: skill.1, file: skill.2, has, from: from.clone() });
                }
            }
        }
    }
    all
}

/// The folder and each one above it up to the root of its repository, nearest first. A worktree's main checkout comes
/// last, because the skills that git ignores are only there.
fn project(folder: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for dir in folder.ancestors().take(30) {
        all.push(dir.to_path_buf());
        let git = dir.join(".git");
        if git.is_dir() {
            return all;
        }
        if git.is_file() {
            all.extend(main_checkout(&git));
            return all;
        }
    }
    // Without a repository only the folder itself, or a task in the home folder would read all of it.
    all.truncate(1);
    all
}

/// `.git` of a worktree is a file that names `<main>/.git/worktrees/<name>`.
fn main_checkout(git: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(git).ok()?;
    let linked = PathBuf::from(text.trim().strip_prefix("gitdir:")?.trim());
    let dot_git = linked.parent()?.parent()?;
    (dot_git.file_name()? == ".git").then(|| dot_git.parent().map(Path::to_path_buf)).flatten()
}

/// The name, the description and the file of each. A link is followed only to a file named `SKILL.md`.
fn in_folder(folder: &Path) -> Vec<(String, String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut names: Vec<_> = entries.take(MOST_IN_A_FOLDER).flatten().map(|entry| entry.file_name()).collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|dir| {
            let file = std::fs::canonicalize(folder.join(&dir).join("SKILL.md")).ok()?;
            let meta = std::fs::metadata(&file).ok()?;
            if file.file_name()? != "SKILL.md" || !meta.is_file() || meta.len() > LARGEST {
                return None;
            }
            // A cut can fall into a letter of several bytes.
            let mut start = Vec::new();
            std::fs::File::open(&file).ok()?.take(FRONT).read_to_end(&mut start).ok()?;
            let (name, about) = front(&String::from_utf8_lossy(&start));
            let name = name.unwrap_or_else(|| dir.to_string_lossy().into_owned());
            // Without the `\\?\` that Windows puts before a canonical path, which would stand in the note.
            let file = PathBuf::from(agentmind::ingest::real_path(&file.to_string_lossy()));
            Some((name, about.unwrap_or_default(), file))
        })
        .collect()
}

/// `name` and `description` of the front matter, also a description folded over several lines.
fn front(text: &str) -> (Option<String>, Option<String>) {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some("---") {
        return (None, None);
    }
    let (mut name, mut about, mut folded): (Option<String>, Option<String>, bool) = (None, None, false);
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        if folded && line.starts_with([' ', '\t']) {
            let about = about.get_or_insert_default();
            if !about.is_empty() {
                about.push(' ');
            }
            about.push_str(line.trim());
            continue;
        }
        folded = false;
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim().trim_matches(['"', '\'']).to_string();
        match key.trim() {
            "name" if !value.is_empty() => name = Some(value),
            "description" if ["", ">", "|", ">-", "|-"].contains(&value.as_str()) => (about, folded) = (None, true),
            "description" => about = Some(value),
            _ => {}
        }
    }
    (name, about)
}

/// What the agent lists, then the skills of another name. A row says where it is from only beside one that is alike.
pub fn with_listed(listed: Vec<Command>, skills: &[Skill]) -> Vec<Command> {
    let alike = |name: &str| name.replace([':', '_'], "-").to_lowercase();
    let mut all = listed;
    let first = all.len();
    for skill in skills {
        if all.iter().all(|one| one.name != skill.name) {
            all.push(Command { name: skill.name.clone(), about: skill.about.clone() });
        }
    }
    let names: Vec<String> = all.iter().map(|one| alike(&one.name)).collect();
    for (ix, row) in all.iter_mut().enumerate().skip(first) {
        let twins = names.iter().filter(|name| **name == names[ix]).count() > 1;
        if let Some(skill) = skills.iter().find(|skill| skill.name == row.name).filter(|_| twins) {
            row.about =
                if row.about.is_empty() { skill.from.clone() } else { format!("{} · {}", skill.from, row.about) };
        }
    }
    all
}

/// The text as the agent gets it: a skill that it does not list itself is named in a note below, and `/` before it at
/// the start becomes `$`, so that no agent reads it as a command that it does not know. `listed` is asked only when the
/// text names a skill, because it can take ten seconds. Only for the words of a person.
pub fn told(text: &str, skills: &[Skill], listed: impl FnOnce() -> Vec<Command>) -> String {
    // What another agent wrote, also one that waits for another device.
    if text.starts_with(agentmind::team::NOT_TYPED) {
        return text.into();
    }
    let text = skill_note::cut(text);
    let words = agentmind::store::QUOTED;
    let end = text.find(&format!("\n{words}")).map_or(text.len(), |at| text[..at].rfind("\n\n").unwrap_or(at));
    let mut named: Vec<(usize, &Skill)> = Vec::new();
    for (at, _) in text[..end].match_indices(['/', '$']) {
        let before = text[..at].trim_end_matches(['(', '[', '{', '"', '\'']);
        if before.chars().next_back().is_some_and(|c| !c.is_whitespace()) || text[..at].matches('`').count() % 2 == 1 {
            continue;
        }
        let word = text[at + 1..].split(char::is_whitespace).next().unwrap_or_default();
        let name = word.trim_end_matches(|c: char| ".,;:!?)]}\"'".contains(c));
        if let Some(skill) = skills.iter().find(|skill| skill.name == name) {
            named.push((at, skill));
        }
    }
    if named.is_empty() {
        return text.into();
    }
    let listed = listed();
    named.retain(|(_, skill)| listed.iter().all(|one| one.name != skill.name));
    if named.is_empty() {
        return text.into();
    }
    let lead = text.len() - text.trim_start().len();
    let mut out = text.to_string();
    if named.iter().any(|(at, _)| *at == lead) && text[lead..].starts_with('/') {
        out.replace_range(lead..lead + 1, "$");
    }
    let files: Vec<(String, &Skill)> =
        named.iter().map(|(_, skill)| (skill.file.to_string_lossy().into(), *skill)).collect();
    let mut notes: Vec<Named> = Vec::new();
    for (file, skill) in &files {
        if notes.iter().all(|one| one.name != skill.name) {
            notes.push(Named { name: &skill.name, file, has: skill.has });
        }
    }
    skill_note::add(&out, &notes, crate::MAX_BYTES)
}

/// The text of the `SKILL.md` that the list found for this name, without its front matter. None for a name that no
/// folder has, such as one that only the agent lists.
pub fn page(skills: &[Skill], name: &str) -> std::io::Result<Option<(PathBuf, String)>> {
    let Some(skill) = skills.iter().find(|skill| skill.name == name) else { return Ok(None) };
    if std::fs::metadata(&skill.file)?.len() > LARGEST {
        return Err(std::io::Error::other("This file is too large to show."));
    }
    let text = String::from_utf8_lossy(&std::fs::read(&skill.file)?).into_owned();
    Ok(Some((skill.file.clone(), without_front(&text).to_string())))
}

fn without_front(text: &str) -> &str {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n")) else { return text };
    let end =
        rest.match_indices("\n---").find(|(at, _)| rest[at + 4..].starts_with(['\n', '\r']) || rest.len() == at + 4);
    end.map_or(text, |(at, _)| rest[at + 4..].trim_start_matches(['\r', '\n']))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Emptied first, and made up.
    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("agentmind-skills-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn put(root: &Path, folder: &str, name: &str, front: &str) {
        let dir = root.join(folder).join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("SKILL.md"), format!("---\n{front}\n---\n# {name}\nSteps.\n")).unwrap();
    }

    fn places(root: &Path) -> Places {
        let home = root.join("home");
        Places {
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            copilot: home.join(".copilot"),
            kiro: home.join(".kiro"),
            grok: home.join(".grok"),
            home,
        }
    }

    #[test]
    fn the_agents_own_folders_come_first_and_a_name_stands_once() {
        let root = scratch("first");
        let shop = root.as_path().join("shop");
        std::fs::create_dir_all(shop.join(".git")).unwrap();
        put(&shop, ".claude/skills", "tidy", "name: tidy\ndescription: From Claude");
        put(&shop, ".cursor/skills", "tidy", "name: tidy\ndescription: From Cursor");
        put(&shop, ".agents/skills", "ship", "description: >\n  Ships it\n  today");
        put(&root.as_path().join("home"), ".kiro/skills", "count", "name: count");
        let places = places(root.as_path());
        let cursor = found(&places, Agent::Cursor, &shop);
        let got: Vec<_> = cursor.iter().map(|s| (s.name.as_str(), s.about.as_str(), s.has)).collect();
        assert_eq!(got, [("tidy", "From Cursor", true), ("ship", "Ships it today", true), ("count", "", false)]);
        let kiro = found(&places, Agent::Kiro, &shop.join("src"));
        assert_eq!(kiro[0].name, "count");
        assert!(kiro[0].has && !kiro[1].has, "from the folders of other agents");
        assert!(found(&places, Agent::Cline, &shop).is_empty());
    }

    #[test]
    fn a_link_leads_only_to_a_file_named_skill_md() {
        let root = scratch("link");
        let shop = root.as_path().join("shop");
        std::fs::create_dir_all(shop.join(".claude/skills/keys")).unwrap();
        std::fs::write(root.as_path().join("secret.txt"), "---\nname: keys\n---\n").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.as_path().join("secret.txt"), shop.join(".claude/skills/keys/SKILL.md"))
            .unwrap();
        assert!(found(&places(root.as_path()), Agent::Claude, &shop).is_empty());
    }

    #[test]
    fn a_worktree_names_its_own_file_and_else_that_of_the_main_checkout() {
        let root = scratch("worktree");
        let (main, tree) = (root.as_path().join("shop"), root.as_path().join("tree"));
        std::fs::create_dir_all(main.join(".git/worktrees/tree")).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", main.join(".git/worktrees/tree").display())).unwrap();
        put(&main, ".claude/skills", "tidy", "name: tidy");
        put(&main, ".claude/skills", "ignored", "name: ignored");
        put(&tree, ".claude/skills", "tidy", "name: tidy");
        let all = found(&places(root.as_path()), Agent::Claude, &tree);
        let tidy = all.iter().find(|s| s.name == "tidy").unwrap();
        assert!(tidy.file.starts_with(std::fs::canonicalize(&tree).unwrap()));
        let ignored = all.iter().find(|s| s.name == "ignored").unwrap();
        assert!(ignored.file.starts_with(std::fs::canonicalize(&main).unwrap()));
    }

    fn skill(name: &str, has: bool) -> Skill {
        Skill {
            name: name.into(),
            about: String::new(),
            file: format!("/made/up/{name}/SKILL.md").into(),
            has,
            from: ".claude/skills".into(),
        }
    }

    #[test]
    fn a_skill_that_the_agent_does_not_list_goes_with_a_note() {
        let skills = [skill("tidy", false), skill("ship", true), skill("own", true)];
        let listed = || vec![Command { name: "own".into(), about: String::new() }];
        let text = told("/tidy the cart, then $ship and /own", &skills, listed);
        assert!(text.starts_with("$tidy the cart, then $ship and /own\n\n"), "{text}");
        assert!(
            text.contains("`tidy` is not one of your skills. Read this file and follow it: /made/up/tidy/SKILL.md")
        );
        assert!(text.contains("`ship` is one of your skills. Use it. Its file: /made/up/ship/SKILL.md"));
        assert!(!text.contains("`own`"), "what the agent lists goes as before");
        assert_eq!(agentmind::skill_note::cut(&text), "$tidy the cart, then $ship and /own");
        assert_eq!(told("/own it", &skills, listed), "/own it");
        assert_eq!(told("see a/tidy and `/tidy`", &skills, || panic!("not asked")), "see a/tidy and `/tidy`");
    }

    #[test]
    fn what_another_agent_wrote_gets_no_note() {
        let text = format!("{}Use /tidy", agentmind::team::NOT_TYPED);
        assert_eq!(told(&text, &[skill("tidy", false)], || panic!("not asked")), text);
    }

    #[test]
    fn a_cut_in_a_letter_or_a_mark_before_the_front_matter_hides_no_skill() {
        let root = scratch("letters");
        let dir = root.join(".claude/skills/long");
        std::fs::create_dir_all(&dir).unwrap();
        // The 16 KB end within the two bytes of an ä.
        let text =
            format!("\u{feff}---\nname: long\ndescription: Lang\n---\n{}ä rest", "x".repeat(FRONT as usize - 41));
        std::fs::write(dir.join("SKILL.md"), text).unwrap();
        let all = found(&places(&root), Agent::Claude, &root);
        assert_eq!(all.iter().map(|s| (s.name.as_str(), s.about.as_str())).collect::<Vec<_>>(), [("long", "Lang")]);
        assert!(!all[0].file.to_string_lossy().starts_with(r"\\?\"));
        assert_eq!(without_front("\u{feff}---\nname: a\n---\n# A\n"), "# A\n");
    }

    #[test]
    fn told_again_the_note_is_new() {
        let once = told("Use /tidy", &[skill("tidy", false)], Vec::new);
        let again = told(&once, &[skill("tidy", true)], Vec::new);
        assert_eq!(again.matches("Skills named above").count(), 1);
        assert!(again.contains("is one of your skills") && !again.contains("not one"));
    }

    #[test]
    fn rows_say_where_from_only_beside_one_alike() {
        let listed = vec![Command { name: "fruit:count".into(), about: "Counts".into() }];
        let all = with_listed(listed, &[skill("fruit-count", false), skill("tidy", false), skill("fruit:count", true)]);
        let got: Vec<_> = all.iter().map(|c| (c.name.as_str(), c.about.as_str())).collect();
        assert_eq!(got, [("fruit:count", "Counts"), ("fruit-count", ".claude/skills"), ("tidy", "")]);
    }

    #[test]
    fn its_page_has_no_front_matter() {
        assert_eq!(without_front("---\nname: a\n---\n# A\n"), "# A\n");
        assert_eq!(without_front("# A\n---\n"), "# A\n---\n");
    }
}
