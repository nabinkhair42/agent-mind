//! The look and the sizes the user chose, and what the last task was for, kept between launches.

use crate::task::Picked;
use agentmind_engine::Folders;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Light,
    Dark,
    /// Follows the computer. Also what a value from a later version means here.
    #[default]
    #[serde(other)]
    System,
}

impl Look {
    pub const ALL: [(&str, Self); 3] = [("System", Self::System), ("Light", Self::Light), ("Dark", Self::Dark)];
}

/// The one color beside the greys.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    Violet,
    Pink,
    Orange,
    Teal,
    Graphite,
    /// Also what a value from a later version means here.
    #[default]
    #[serde(other)]
    Blue,
}

impl Accent {
    pub const ALL: [(&str, Self); 6] = [
        ("Blue", Self::Blue),
        ("Violet", Self::Violet),
        ("Pink", Self::Pink),
        ("Orange", Self::Orange),
        ("Teal", Self::Teal),
        ("Graphite", Self::Graphite),
    ];
}

/// When the system tells that a session finished.
#[derive(Clone, Copy, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tell {
    Never,
    Always,
    /// Only while the person is in another app. Also what a value from a later version means here.
    #[default]
    #[serde(other)]
    Behind,
}

impl Tell {
    pub const ALL: [(&str, Self); 3] =
        [("Never", Self::Never), ("In the background", Self::Behind), ("Always", Self::Always)];

    pub fn name(self) -> &'static str {
        Self::ALL.into_iter().find(|(_, tell)| *tell == self).map_or("", |(name, _)| name)
    }
}

/// Where the window was. Its corner counts from the same point as the area of its screen.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Place {
    /// None where the system does not name its screens.
    pub screen: Option<[u8; 16]>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
}

impl Place {
    /// All of it on its screen, which can have become smaller: `at` and `size` are what the menu bar and the Dock leave of it.
    pub fn within(self, at: (f32, f32), size: (f32, f32)) -> Self {
        let (width, height) = (self.width.min(size.0), self.height.min(size.1));
        Self {
            x: self.x.min(at.0 + size.0 - width).max(at.0),
            y: self.y.min(at.1 + size.1 - height).max(at.1),
            width,
            height,
            ..self
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub look: Look,
    pub accent: Accent,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    /// The side panel. Its old name, `changes_shown`, said yes for people who had never chosen.
    pub panel_open: bool,
    /// Its open tabs, by the number of `Tab` in `ui/session_view.rs`.
    pub tabs: [bool; 7],
    pub changes_width: f32,
    pub side_by_side: bool,
    /// Long lines of a diff go on below instead of to the right.
    pub wrap: bool,
    /// The list of changed files beside their lines, where there is room for it.
    pub file_list: bool,
    /// AgentMind looks for new versions by itself.
    pub updates: bool,
    /// This device does not go to sleep by itself while an agent works.
    pub awake: bool,
    /// Since when sessions that run out of credit go on by themselves once they have some again, in seconds since 1970.
    pub after_reset: Option<i64>,
    /// When a notification of the system comes for a session that finished.
    pub tell_finished: Tell,
    /// One also comes for a session that needs the person.
    pub tell_needs: bool,
    /// The page Usage shows what the tokens would cost.
    pub cost: bool,
    /// None until the window was moved or got another size.
    pub window: Option<Place>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            look: Look::System,
            accent: Accent::Blue,
            sidebar_open: true,
            sidebar_width: 257.,
            panel_open: false,
            tabs: [true, false, false, false, false, false, false],
            changes_width: 480.,
            side_by_side: false,
            wrap: false,
            file_list: true,
            updates: true,
            awake: false,
            after_reset: None,
            tell_finished: Tell::Behind,
            tell_needs: true,
            cost: false,
            window: None,
        }
    }
}

impl Layout {
    pub fn load() -> Self {
        load("desktop.json")
    }

    pub fn save(&self) {
        save("desktop.json", self)
    }
}

/// What the menus of the New task page start with.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct LastTask {
    pub computer: String,
    pub agent: String,
    /// By computer: the project and its folder there.
    pub folders: BTreeMap<String, (String, String)>,
    /// By agent: its model and effort.
    pub picked: BTreeMap<String, Picked>,
    /// By agent: the id of its mode.
    pub modes: BTreeMap<String, String>,
    /// By agent: the id of an account that the person added. None is the usual one.
    pub accounts: BTreeMap<String, String>,
}

impl LastTask {
    pub fn load() -> Self {
        load("new-task.json")
    }

    pub fn save(&self) {
        save("new-task.json", self)
    }
}

/// The shortcuts that the person changed, by the name of the action: other keys, or None for no keys. Only what was changed, so
/// new first keys reach everybody else.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Shortcuts(pub BTreeMap<String, Option<String>>);

impl Shortcuts {
    pub fn load() -> Self {
        load("shortcuts.json")
    }

    pub fn save(&self) {
        save("shortcuts.json", self)
    }
}

/// A missing or damaged file gives the default: losing these choices costs nothing.
fn load<T: DeserializeOwned + Default>(file: &str) -> T {
    let read = || serde_json::from_slice(&std::fs::read(Folders::find().ok()?.data.join(file)).ok()?).ok();
    read().unwrap_or_default()
}

fn save(file: &str, what: &impl Serialize) {
    let write = || {
        Ok::<_, Box<dyn std::error::Error>>(std::fs::write(
            Folders::find()?.data.join(file),
            serde_json::to_vec(what)?,
        )?)
    };
    if let Err(e) = write() {
        eprintln!("agentmind: could not save {file}: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_where_all_of_it_can_be_seen() {
        let was = |x, y, width, height| Place { screen: None, x, y, width, height, maximized: false };
        let on = |place: Place| place.within((0., 25.), (1440., 800.));
        assert_eq!(on(was(100., 60., 900., 700.)), was(100., 60., 900., 700.));
        assert_eq!(on(was(2000., -300., 900., 700.)), was(540., 25., 900., 700.), "the screen was larger");
        assert_eq!(on(was(-50., 60., 3000., 2000.)), was(0., 25., 1440., 800.));
        let kept: Layout = serde_json::from_slice(
            &serde_json::to_vec(&Layout { window: Some(was(1., 2., 3., 4.)), ..Layout::default() }).unwrap(),
        )
        .unwrap();
        assert_eq!(kept.window, Some(was(1., 2., 3., 4.)));
    }

    #[test]
    fn what_the_system_tells_is_kept_and_begins_with_the_quiet_choice() {
        let read = |file: &str| serde_json::from_str::<Layout>(file).map(|l| (l.tell_finished, l.tell_needs)).unwrap();
        assert_eq!(read("{}"), (Tell::Behind, true));
        assert_eq!(read(r#"{"tell_finished":"sometimes","tell_needs":false}"#), (Tell::Behind, false));
        for (_, tell_finished) in Tell::ALL {
            let saved = serde_json::to_string(&Layout { tell_finished, ..Layout::default() }).unwrap();
            assert_eq!(read(&saved), (tell_finished, true));
        }
    }

    #[test]
    fn the_look_is_kept_and_anything_else_means_system() {
        for look in [Look::System, Look::Light, Look::Dark] {
            let saved = serde_json::to_vec(&Layout { look, ..Layout::default() }).unwrap();
            assert_eq!(serde_json::from_slice::<Layout>(&saved).unwrap().look, look);
        }
        for (file, width) in [(r#"{"changes_width":300}"#, 300.), (r#"{"look":"sepia","changes_width":310}"#, 310.)] {
            let layout: Layout = serde_json::from_str(file).unwrap();
            assert_eq!((layout.look, layout.changes_width), (Look::System, width));
        }
        for (name, accent) in Accent::ALL {
            let saved = serde_json::to_string(&Layout { accent, ..Layout::default() }).unwrap();
            assert!(saved.contains(&format!("\"accent\":\"{}\"", name.to_lowercase())), "{saved}");
            assert_eq!(serde_json::from_str::<Layout>(&saved).unwrap().accent, accent);
        }
    }
}
