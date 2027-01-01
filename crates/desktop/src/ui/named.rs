//! The menu of a path that stands outside of the tree of the Files tab: a file in Changes, or one that a text names. The
//! rows are those of the tree, as far as they fit, and the tree does what they ask (ADR 0053).

use super::folder;
use super::popup::{Item, Row};
use agentmind_desktop::files::TRASH;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, IconName};
use gpui_kit::*;

/// What the person chose. The session page hands it to the tree of the Files tab, so that one file behaves the same
/// wherever it is named.
#[derive(Clone)]
pub enum Wants {
    /// In the prompt box, as the chip after `@`. Nothing is sent.
    Named(String),
    /// In the editor of the right panel, which is where a file of the session is changed.
    Edited(String),
    WholePath(String),
    Revealed(String),
    OpenedUsual(String),
    Renamed(String),
    Trashed(String),
}

impl Wants {
    pub fn path(&self) -> &str {
        match self {
            Self::Named(path)
            | Self::Edited(path)
            | Self::WholePath(path)
            | Self::Revealed(path)
            | Self::OpenedUsual(path)
            | Self::Renamed(path)
            | Self::Trashed(path) => path,
        }
    }
}

/// `here` says that the session is on this device, where a program can reach its files. `below` says that the path is
/// known to be a file of the session's folder: only such a one can be renamed or moved to the trash.
pub fn outside(
    path: String,
    here: bool,
    below: bool,
    wants: impl Fn(Wants, &mut Window, &mut App) + Clone + 'static,
) -> Vec<Row> {
    let away = (!here).then(|| SharedString::from("This session is on another device."));
    let asks = |name: &str, icon: Icon, what: fn(String) -> Wants, off: Option<SharedString>| {
        let (wants, path) = (wants.clone(), path.clone());
        let item = Item::new(name.to_string(), icon, move |window, cx| wants(what(path.clone()), window, cx));
        Row::Item(Item { off: off.is_some(), about: off, ..item })
    };
    let copied = path.clone();
    let relative = Item::new("Copy relative path", IconName::Copy, move |_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
    });
    let mut rows = Vec::new();
    // Only a file below the folder of the session can be read and written from here.
    if below {
        rows.push(asks("Edit", Lucide::Pencil.into(), Wants::Edited, None));
    }
    rows.extend([
        asks("Add to message", Lucide::AtSign.into(), Wants::Named, None),
        asks("Open in your usual app", Lucide::ArrowUpRight.into(), Wants::OpenedUsual, away.clone()),
        asks(&format!("Reveal in {}", folder::FILES), IconName::FolderOpen.into(), Wants::Revealed, away.clone()),
        Row::Rule,
        asks("Copy path", IconName::Copy.into(), Wants::WholePath, away),
        Row::Item(relative),
    ]);
    if below {
        rows.push(Row::Rule);
        rows.push(asks("Rename", Lucide::PenLine.into(), Wants::Renamed, None));
        rows.push(match asks(&format!("Move to {TRASH}"), Lucide::Trash.into(), Wants::Trashed, None) {
            Row::Item(trash) => Row::Item(Item { loses: true, ..trash }),
            row => row,
        });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// Each row, and a dimmed one in brackets.
    fn names(here: bool, below: bool) -> Vec<String> {
        outside("src/cart.rs".into(), here, below, |_, _, _| ())
            .iter()
            .filter_map(|row| row.item())
            .map(|item| match item.off {
                true => format!("({})", item.name),
                false => item.name.to_string(),
            })
            .collect()
    }

    #[test]
    fn only_a_file_of_the_session_is_renamed_or_trashed_and_only_this_device_reaches_it() {
        let reveal = format!("Reveal in {}", folder::FILES);
        assert_eq!(
            names(true, false),
            ["Add to message", "Open in your usual app", &reveal, "Copy path", "Copy relative path"]
        );
        let in_changes = names(true, true);
        assert_eq!(in_changes.first().map(String::as_str), Some("Edit"), "a file of the session is changed here");
        assert_eq!(&in_changes[6..], ["Rename", &format!("Move to {TRASH}")]);
        // A program of this device cannot reach what lies on another one.
        let away = names(false, true);
        let dimmed: Vec<&String> = away.iter().filter(|name| name.starts_with('(')).collect();
        assert_eq!(dimmed, ["(Open in your usual app)", &format!("({reveal})"), "(Copy path)"]);
    }
}
