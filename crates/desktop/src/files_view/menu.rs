//! The menu of a file, of a folder and of the ground below the tree. Nothing here writes by itself: each row that writes
//! stands for a click or a key of the person (ADR 0053).

use super::FilesView;
use super::edit;
use super::name::What;
use crate::ui::folder as places;
use crate::ui::named::Wants;
use crate::ui::parts::{self, Toast, Tone};
use crate::ui::popup::{Item, Row};
use crate::ui::{Delete, Rename};
use agentmind_desktop::app::{Counted, MOST_COUNTED};
use agentmind_desktop::files::{Root, TRASH};
use agentmind_desktop::tree::Node;
use agentmind_desktop::words;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::input::{Copy, Cut, Paste};
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;
use std::path::PathBuf;

/// What the menu was opened on.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Of {
    File,
    Folder,
    /// The ground below the tree, for the folder of the session itself.
    Ground,
}

impl From<&Node> for Of {
    fn from(node: &Node) -> Self {
        if node.folder() { Self::Folder } else { Self::File }
    }
}

/// What can be made, and whether it is a folder.
pub(super) const NEW: [(&str, bool, Lucide); 2] =
    [("New file", false, Lucide::FilePlus), ("New folder", true, Lucide::FolderPlus)];

/// Where something goes that is put on this row: into the folder, or beside the file.
pub(super) fn folder_at(of: Of, path: &str) -> &str {
    if of == Of::File { path.rsplit_once('/').map_or("", |(within, _)| within) } else { path }
}

/// A program of this device cannot reach what lies on another one.
const AWAY: &str = "This session is on another device.";

pub(super) fn rows(view: &WeakEntity<FilesView>, of: Of, path: &str, cx: &App) -> Vec<Row> {
    let Some(entity) = view.upgrade() else { return Vec::new() };
    let this = entity.read(cx);
    let away = this.at.as_ref().and_then(Root::folder).is_none().then_some(AWAY);
    let writes = this.refuses_writing();
    let at = path.to_string();
    let line = Row::Rule;
    let mut rows = Vec::new();
    if of == Of::File {
        let open = at.clone();
        let item = does(view, "Open", Lucide::FileText, move |this, window, cx| {
            this.open(open.clone(), None, window, cx);
        });
        rows.push(Row::Item(item));
        let edited = at.clone();
        let edit = does(view, "Edit", Lucide::Pencil, move |this, window, cx| {
            this.edit_path(edited.clone(), window, cx);
        });
        rows.push(Row::Item(edit));
        rows.push(line.clone());
    }
    for (name, folder, icon) in NEW {
        let within = folder_at(of, &at).to_string();
        let item = does(view, name, icon, move |this, window, cx| {
            this.begin(What::New { within: within.clone(), folder }, window, cx);
        });
        rows.push(Row::Item(off(item, writes.clone())));
    }
    // The folder of the session is what every path is already counted from, so naming it says nothing.
    if of != Of::Ground {
        let named = at.clone();
        let add = does(view, "Add to message", Lucide::AtSign, move |this, _, cx| this.name_in_message(&named, cx));
        rows.push(Row::Item(add));
    }
    if of == Of::File {
        let opened = at.clone();
        let usual = does(view, "Open in your usual app", Lucide::ArrowUpRight, move |this, window, cx| {
            if let Some(file) = this.whole(&opened) {
                places::open_usual(file, window, cx);
            }
        });
        rows.push(Row::Item(off(usual, away)));
    }
    let shown = at.clone();
    let reveal = does(view, format!("Reveal in {}", places::FILES), IconName::FolderOpen, move |this, window, cx| {
        if let Some(place) = this.whole(&shown) {
            places::reveal(place, window, cx);
        }
    });
    rows.push(Row::Item(off(reveal, away)));
    rows.push(line.clone());
    let copies = this.cannot_copy.clone();
    if of != Of::Ground {
        for (name, icon, cut, why) in [("Cut", Lucide::Scissors, true, &writes), ("Copy", Lucide::Copy, false, &copies)]
        {
            let taken = at.clone();
            let item = does(view, name, icon, move |this, window, cx| this.take(taken.clone(), cut, window, cx));
            let keys = if cut { parts::keys(&Cut, cx) } else { parts::keys(&Copy, cx) };
            rows.push(Row::Item(Item { keys, ..off(item, why.clone()) }));
        }
    }
    let onto = at.clone();
    let paste = does(view, "Paste", Lucide::ClipboardPaste, move |this, window, cx| {
        this.paste(of, &onto, window, cx);
    });
    rows.push(Row::Item(Item { keys: parts::keys(&Paste, cx), ..off(paste, this.refuses_paste()) }));
    if of == Of::File {
        let twice = at.clone();
        let item = does(view, "Duplicate", Lucide::CopyPlus, move |this, window, cx| {
            this.copy(twice.clone(), folder_at(Of::File, &twice).into(), window, cx);
        });
        rows.push(Row::Item(off(item, copies)));
    }
    rows.push(line.clone());
    let copied = at.clone();
    let whole = does(view, "Copy path", IconName::Copy, move |this, _, cx| {
        if let Some(place) = this.whole(&copied) {
            cx.write_to_clipboard(ClipboardItem::new_string(place.to_string_lossy().into_owned()));
        }
    });
    rows.push(Row::Item(off(whole, away)));
    // The folder of the session is what every path below it is counted from, so it has none of its own.
    if of != Of::Ground {
        let copied = at.clone();
        let item = does(view, "Copy relative path", IconName::Copy, move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        });
        rows.push(Row::Item(item));
    }
    if of != Of::File {
        rows.push(line.clone());
        let below = at.clone();
        // Below the tree there is nothing else to open, so the row says what it does in two words there.
        let name = match of {
            Of::Ground => "Expand all",
            _ => "Expand all below",
        };
        let all = does(view, name, Lucide::ChevronsUpDown, move |this, window, cx| {
            this.change_rows(window, cx, |rows, _| rows.open_below(&below));
        });
        rows.push(Row::Item(all));
        let item = does(view, "Collapse all", Lucide::ChevronsDownUp, move |this, window, cx| {
            this.change_rows(window, cx, |rows, _| rows.collapse_all());
        });
        rows.push(Row::Item(item));
    }
    if of == Of::Ground {
        return rows;
    }
    rows.push(line);
    let named = at.clone();
    let rename = does(view, "Rename", Lucide::PenLine, move |this, window, cx| {
        this.begin(What::Rename { path: named.clone() }, window, cx);
    });
    let keys = Item { keys: parts::keys(&Rename, cx), ..off(rename, writes.clone()) };
    rows.push(Row::Item(keys));
    let trashed = at.clone();
    let folder = of == Of::Folder;
    let trash = does(view, format!("Move to {TRASH}"), Lucide::Trash, move |this, window, cx| {
        this.trash(trashed.clone(), folder, window, cx);
    });
    let trash = Item { loses: true, keys: parts::keys(&Delete, cx), ..off(trash, writes) };
    rows.push(Row::Item(trash));
    rows
}

fn does(
    view: &WeakEntity<FilesView>,
    name: impl Into<SharedString>,
    icon: impl Into<Icon>,
    act: impl Fn(&mut FilesView, &mut Window, &mut Context<FilesView>) + 'static,
) -> Item {
    let view = view.clone();
    Item::new(name, icon, move |window, cx| {
        let _ = view.update(cx, |this, cx| act(this, window, cx));
    })
}

/// A row that cannot be taken now is dimmed, and the line below its name says why.
fn off(item: Item, why: Option<impl Into<SharedString>>) -> Item {
    match why {
        Some(why) => Item { off: true, about: Some(why.into()), ..item },
        None => item,
    }
}

impl FilesView {
    /// The whole path of something in the tree, on this device. None for a session on another one.
    pub(super) fn whole(&self, path: &str) -> Option<PathBuf> {
        let folder = self.at.as_ref().and_then(Root::folder)?;
        // The parts anew, because Windows has its own separator.
        Some(folder.join(path).components().collect())
    }

    pub fn trash(&mut self, path: String, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        if folder {
            return self.ask_to_trash(path, window, cx);
        }
        // What the person typed into the file and did not save would go with it, so it is asked for first.
        if !self.unsaved_under(&path, cx).is_empty() {
            let name = name_of(&path);
            let about = format!("“{name}” goes to the {TRASH}. What you typed into it and did not save is lost.");
            return self.asking_to_trash(path, format!("Move this file to the {TRASH}?"), about, window, cx);
        }
        let (backend, session) = (self.shared.backend.clone(), self.session.clone());
        let asked = path.clone();
        let gone = cx.background_spawn(async move { backend.trash_file(&session, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let gone = gone.await;
            let _ = this.update_in(cx, |this, window, cx| this.went(&path, gone, true, window, cx));
        })
        .detach();
    }

    /// The paths at this one or below it whose text is being changed in this window and is not saved.
    fn unsaved_under(&self, path: &str, cx: &App) -> Vec<String> {
        let Some(at) = self.at.clone() else { return Vec::new() };
        let unsaved = edit::unsaved(cx);
        edit::under(&at, path, cx).into_iter().filter(|(one, _)| unsaved.contains(one)).map(|(_, at)| at).collect()
    }

    /// The note says where it went. `tells` is false while a dialog is open, which says itself why it did not work.
    pub(super) fn went(
        &mut self,
        path: &str,
        gone: Result<String, String>,
        tells: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match gone {
            Ok(trash) => {
                let name = name_of(path);
                Toast::new("trash", Tone::Good, format!("{name} is in the {trash}")).show(window, cx);
                // Nothing can be typed into a file that is gone, and nothing of it may be written back. The page holds
                // the one it shows itself, so it looks for it again once the drafts are gone.
                if let Some(at) = self.at.clone() {
                    edit::under(&at, path, cx).iter().for_each(|(one, _)| edit::forget(one, cx));
                    self.follow_edit(cx);
                }
                self.forget(path, cx);
                self.refresh(window, cx);
            }
            Err(why) if tells => {
                Toast::new("trash", Tone::Bad, "It did not go to the trash").about(why).show(window, cx);
            }
            Err(_) => {}
        }
    }
}

impl FilesView {
    /// Why nothing of this session can be written. The last list asked for it.
    pub(super) fn refuses_writing(&self) -> Option<SharedString> {
        self.cannot_write.clone()
    }

    /// A folder is asked for first, because it takes everything in it along.
    fn ask_to_trash(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let (backend, session, asked) = (self.shared.backend.clone(), self.session.clone(), path.clone());
        let counted = cx.background_spawn(async move { backend.count_files(&session, &asked) });
        cx.spawn_in(window, async move |this, cx| {
            let counted = counted.await;
            let _ = this.update_in(cx, |this, window, cx| this.asks_to_trash(path, counted, window, cx));
        })
        .detach();
    }

    fn asks_to_trash(
        &mut self,
        path: String,
        counted: Result<Counted, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let counted = match counted {
            Ok(counted) => counted,
            // Without the count nobody can say what would be lost, so nothing is asked and nothing goes.
            Err(why) => {
                return Toast::new("trash", Tone::Bad, "The folder cannot be read").about(why).show(window, cx);
            }
        };
        let about = holds(&name_of(&path), counted) + &also_lost(&self.unsaved_under(&path, cx));
        self.asking_to_trash(path, format!("Move this folder to the {TRASH}?"), about, window, cx);
    }

    /// The question before something goes, and what it says. Only the person's answer sends it to the trash.
    fn asking_to_trash(
        &mut self,
        path: String,
        title: String,
        about: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, gone) = (cx.weak_entity(), path);
        parts::asking_to_lose(title, about, format!("Move to {TRASH}")).open(window, cx, move |window, cx| {
            let gone = gone.clone();
            this.update(cx, |this, cx| {
                let (backend, session, asked) = (this.shared.backend.clone(), this.session.clone(), gone.clone());
                let trashed = cx.background_spawn(async move { backend.trash_file(&session, &asked) });
                cx.spawn_in(window, async move |this, cx| {
                    let trashed = trashed.await;
                    let said = trashed.clone().map(drop);
                    // The dialog stays open with the reason, so no toast says it a second time.
                    let _ = this.update_in(cx, |this, window, cx| this.went(&gone, trashed, false, window, cx));
                    said
                })
            })
            .unwrap_or_else(|_| Task::ready(Ok(())))
        });
    }

    /// What the menu of a path outside of the tree chose: in Changes, or in a text of the conversation.
    pub fn wants(&mut self, wants: Wants, window: &mut Window, cx: &mut Context<Self>) {
        let path = wants.path().to_string();
        match wants {
            // The prompt box takes it, not the tree.
            Wants::Named(_) => {}
            Wants::Edited(_) => self.edit_path(path, window, cx),
            Wants::WholePath(_) => {
                if let Some(place) = self.whole(&path) {
                    cx.write_to_clipboard(ClipboardItem::new_string(place.to_string_lossy().into_owned()));
                }
            }
            Wants::Revealed(_) => {
                if let Some(place) = self.whole(&path) {
                    places::reveal(place, window, cx);
                }
            }
            Wants::OpenedUsual(_) => {
                if let Some(file) = self.whole(&path) {
                    places::open_usual(file, window, cx);
                }
            }
            Wants::Renamed(_) => self.rename(path, window, cx),
            // Only a file of the session stands in Changes or in a text as a path below its folder.
            Wants::Trashed(_) => self.trash(path, false, window, cx),
        }
    }

    /// The new name is written in the row of the tree, so the row is brought into sight first.
    pub fn rename(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.browsing = true;
        self.point_at(&path, window, cx);
        self.begin(What::Rename { path }, window, cx);
    }

    /// The person wants the path in the prompt box, as the chip after `@`. Nothing is sent.
    pub(super) fn name_in_message(&mut self, path: &str, cx: &mut Context<Self>) {
        self.rich.files.update(cx, |_, cx| cx.emit(Wants::Named(path.into())));
    }

    /// A folder that the person made stays in the tree until the list names something in it.
    pub(super) fn keep_made(&mut self, path: String) {
        if !self.made.contains(&path) {
            self.made.push(path);
        }
    }

    /// It is gone or has another name now, so the tree need not keep it.
    pub(super) fn forget(&mut self, path: &str, cx: &mut Context<Self>) {
        let within = format!("{path}/");
        self.made.retain(|made| made != path && !made.starts_with(&within));
        cx.notify();
    }
}

/// Whether the list already names something in this folder.
pub(super) fn in_tree(paths: &[String], folder: &str) -> bool {
    let within = format!("{folder}/");
    paths.iter().any(|path| path.starts_with(&within))
}

/// What is being changed in the window and is not saved, after what `holds` says. Nothing while there is none.
fn also_lost(paths: &[String]) -> String {
    match paths {
        [] => String::new(),
        [one] => format!(" What you typed into “{one}” and did not save is lost."),
        many => {
            let names = many.join(", ");
            format!(" What you typed into {} files in it and did not save is lost: {names}.", many.len())
        }
    }
}

/// What goes to the trash with a folder, and where it lies then.
fn holds(name: &str, counted: Counted) -> String {
    match (counted.files, counted.more) {
        (_, true) => {
            let most = words::number(MOST_COUNTED);
            format!("“{name}” goes to the {TRASH} with more than {most} files. You find them there.")
        }
        (0, _) => format!("“{name}” is empty. You find it in the {TRASH}."),
        (1, _) => format!("“{name}” and the 1 file in it go to the {TRASH}. You find them there."),
        (files, _) => {
            format!("“{name}” and the {files} files in it go to the {TRASH}. You find them there.")
        }
    }
}

pub(super) fn name_of(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Shared;
    use crate::ui::links::Rich;
    use crate::ui::transcript::Transcript;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use gpui_kit::{ListAlignment, TestAppContext};

    /// Each row, and a dimmed one in brackets.
    fn names(view: &Entity<FilesView>, of: Of, path: &str, cx: &mut TestAppContext) -> Vec<String> {
        let asked = view.downgrade();
        cx.update(|cx| {
            rows(&asked, of, path, cx)
                .iter()
                .filter_map(|row| row.item())
                .map(|item| match item.off {
                    true => format!("({})", item.name),
                    false => item.name.to_string(),
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn a_file_a_folder_and_the_ground_each_have_their_rows(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-menu-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let folder = root.join("shop");
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src").join("cart.rs"), "fn main() {}\n").unwrap();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        view.update_in(cx, |view, window, cx| {
            view.show(Some(Root::Here(folder.clone())), "made-up-session", window, cx);
            // The made-up session is in no record, so nothing says that this device cannot write.
            view.cannot_write = None;
        });
        let file = names(&view, Of::File, "src/cart.rs", cx);
        assert_eq!(
            file,
            [
                "Open",
                "Edit",
                "New file",
                "New folder",
                "Add to message",
                "Open in your usual app",
                &format!("Reveal in {}", places::FILES),
                "Cut",
                "Copy",
                "(Paste)",
                "Duplicate",
                "Copy path",
                "Copy relative path",
                "Rename",
                &format!("Move to {TRASH}"),
            ]
        );
        let within = names(&view, Of::Folder, "src", cx);
        assert_eq!(&within[..2], ["New file", "New folder"]);
        assert!(within.contains(&"Expand all below".to_string()) && within.contains(&"Collapse all".to_string()));
        assert!(!within.contains(&"Open in your usual app".to_string()), "a folder is not opened with a program");
        assert_eq!(within.last().unwrap(), &format!("Move to {TRASH}"));
        let ground = names(&view, Of::Ground, "", cx);
        assert_eq!(&ground[..2], ["New file", "New folder"]);
        assert!(!ground.iter().any(|name| name.contains("Add to message")), "every file of the session lies in it");
        assert!(ground.contains(&"Expand all".to_string()), "below the tree there is nothing else to open");
        assert!(!ground.iter().any(|name| name.contains("Rename") || name.contains(TRASH)), "not the session's folder");
        assert!(!ground.contains(&"Copy relative path".to_string()), "every path below it is counted from it");
        // Nothing of another device can be reached by a program of this one.
        view.update_in(cx, |view, _, _| view.at = Some(Root::There(view.shared.backend.clone(), "there".into())));
        let away = names(&view, Of::File, "src/cart.rs", cx);
        let dimmed: Vec<&String> = away.iter().filter(|name| name.starts_with('(')).collect();
        let reveal = format!("(Reveal in {})", places::FILES);
        assert_eq!(dimmed, ["(Open in your usual app)", &reveal, "(Paste)", "(Copy path)"]);
        // An older AgentMind there changes files and does not copy them yet.
        view.update_in(cx, |view, _, _| view.cannot_copy = Some("made up".into()));
        let older = names(&view, Of::File, "src/cart.rs", cx);
        assert!(["Cut", "(Copy)", "(Duplicate)"].iter().all(|name| older.contains(&(*name).to_string())), "{older:?}");
        assert!(away.contains(&"Copy relative path".to_string()), "that path is the same on every device");
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    #[test]
    fn what_the_trash_takes_along_is_said_before_it_goes() {
        let lost = |paths: &[&str]| also_lost(&paths.iter().map(|path| (*path).to_string()).collect::<Vec<_>>());
        assert_eq!(lost(&[]), "", "nothing is said while every text is saved");
        assert_eq!(lost(&["docs/a.md"]), " What you typed into “docs/a.md” and did not save is lost.");
        let two = lost(&["docs/a.md", "docs/b.md"]);
        assert!(two.contains("2 files in it") && two.ends_with("docs/a.md, docs/b.md."), "{two}");
        let says = |files, more| holds("docs", Counted { files, more });
        assert_eq!(says(0, false), format!("“docs” is empty. You find it in the {TRASH}."));
        assert!(says(1, false).contains("the 1 file in it go"), "{}", says(1, false));
        assert!(says(3, false).contains("the 3 files in it go"), "{}", says(3, false));
        assert!(says(MOST_COUNTED, true).contains("more than 10,000 files"), "{}", says(MOST_COUNTED, true));
    }

    #[test]
    fn a_folder_that_was_made_stays_until_the_list_names_a_file_in_it() {
        let paths = ["docs/a.md".to_string(), "src/ui/b.rs".to_string()];
        assert!(in_tree(&paths, "docs"), "git names a folder that holds a file");
        assert!(in_tree(&paths, "src/ui"));
        assert!(!in_tree(&paths, "src/ui/deep"), "a folder that holds nothing is named by nobody");
        assert!(!in_tree(&paths, "doc"), "not by the first letters of another one");
    }
}
