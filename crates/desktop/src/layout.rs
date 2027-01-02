//! What is kept between launches.

use crate::kept;
use crate::task::Picked;
use agentmind_engine::Folders;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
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

/// Its corner counts from the same point as the area of its screen.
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
    /// All of it on its screen, which can be smaller now: `at` and `size` are what the menu bar and Dock leave of it.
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

pub const TABS: usize = 10;

/// Another version of AgentMind can have more or fewer of them.
fn tabs<'de, D: Deserializer<'de>>(from: D) -> Result<[bool; TABS], D::Error> {
    let kept = Vec::<bool>::deserialize(from)?;
    Ok(std::array::from_fn(|ix| kept.get(ix).copied().unwrap_or_default()))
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
    /// The person hid the column of the session panel, which stands there by itself where there is room. Its old name,
    /// `session_panel`, said no for people who had never chosen.
    pub session_panel_off: bool,
    /// The session panel as a card over the conversation, where there is no room for its column. Only for now.
    #[serde(skip)]
    pub session_card: bool,
    /// Its open tabs, by the number of `Tab` in `ui/session_view.rs`.
    #[serde(deserialize_with = "tabs")]
    pub tabs: [bool; TABS],
    pub changes_width: f32,
    pub side_by_side: bool,
    pub wrap: bool,
    pub file_list: bool,
    /// This device does not go to sleep by itself while an agent works.
    pub awake: bool,
    /// Since when sessions that run out of credit go on by themselves once they have some again, in seconds since 1970.
    pub after_reset: Option<i64>,
    /// While the agent works, Enter sends into its turn and does not put the message into the queue.
    pub enter_joins: bool,
    /// The agent hears by itself what a command of the button "Run" printed.
    pub tell_runs: bool,
    pub tell_finished: Tell,
    pub tell_needs: bool,
    /// The number on the app icon (issue 141).
    pub icon_number: bool,
    /// How many sessions that one began may work at the same time.
    pub at_once: u8,
    /// A task that another session began goes to the archive by itself once its work is over.
    pub put_away: bool,
    /// The page Usage shows what the tokens would cost.
    pub cost: bool,
    /// The status bar at the bottom of the window (issue 131).
    pub status_bar: bool,
    /// Which parts stand in it (issue 149): the limits, the sessions that need the person or work, the devices online.
    pub status_limits: bool,
    pub status_sessions: bool,
    pub status_devices: bool,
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
            session_panel_off: false,
            session_card: false,
            tabs: std::array::from_fn(|ix| ix == 0),
            changes_width: 480.,
            side_by_side: false,
            wrap: false,
            file_list: true,
            awake: false,
            after_reset: None,
            enter_joins: false,
            tell_runs: true,
            tell_finished: Tell::Behind,
            tell_needs: true,
            icon_number: true,
            at_once: 4,
            put_away: true,
            cost: false,
            status_bar: true,
            status_limits: true,
            status_sessions: true,
            status_devices: true,
            window: None,
        }
    }
}

impl Layout {
    pub fn load() -> Self {
        load("desktop.json")
    }

    pub fn save(&self) -> impl FnOnce() + Send + use<> {
        kept::later("desktop.json", self)
    }

    /// A bar switched on with its three parts off would show nothing, so they come on with it.
    pub fn toggle_status_bar(&mut self) {
        self.status_bar ^= true;
        if self.status_bar && !(self.status_limits || self.status_sessions || self.status_devices) {
            (self.status_limits, self.status_sessions, self.status_devices) = (true, true, true);
        }
    }

    /// `ix` in the order of the three fields. The last part switched off takes the bar with it.
    pub fn status_part(&mut self, ix: usize, on: bool) {
        *[&mut self.status_limits, &mut self.status_sessions, &mut self.status_devices][ix] = on;
        if !(self.status_limits || self.status_sessions || self.status_devices) {
            self.status_bar = false;
        }
    }
}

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

    pub fn save(&self) -> impl FnOnce() + Send + use<> {
        kept::later("new-task.json", self)
    }
}

/// Where the person left the window, so that it opens there again. Settings and dialogs are not in it.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WhereLeft {
    /// The sessions of the tabs, in their order.
    pub tabs: Vec<String>,
    pub front: Front,
}

#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub enum Front {
    /// Of one project, or of all.
    Board(Option<String>),
    /// With the tab in front of its right panel, by the number of `Tab` in `ui/session_view.rs`.
    Session(String, usize),
    Task,
    /// The board, as before AgentMind kept this.
    #[default]
    #[serde(other)]
    Nothing,
}

impl WhereLeft {
    pub fn load() -> Self {
        load("left.json")
    }

    pub fn save(&self) -> impl FnOnce() + Send + use<> {
        kept::later("left.json", self)
    }
}

/// By the name of the action: other keys, or None for no keys. Only what was changed, so new usual keys reach others.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
pub struct Shortcuts(pub BTreeMap<String, Option<String>>);

impl Shortcuts {
    pub fn load() -> Self {
        load("shortcuts.json")
    }

    pub fn save(&self) -> impl FnOnce() + Send + use<> {
        kept::later("shortcuts.json", self)
    }
}

/// A missing or damaged file gives the default: losing these choices costs nothing.
fn load<T: DeserializeOwned + Default>(file: &str) -> T {
    let read = || serde_json::from_slice(&std::fs::read(Folders::find().ok()?.data.join(file)).ok()?).ok();
    read().unwrap_or_default()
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
    fn where_the_window_was_left_is_kept_and_an_old_or_later_file_means_the_board() {
        let left = WhereLeft {
            tabs: vec!["session:a".into(), "session:b".into()],
            front: Front::Session("session:b".into(), 3),
        };
        assert_eq!(serde_json::from_slice::<WhereLeft>(&serde_json::to_vec(&left).unwrap()).unwrap(), left);
        for file in ["{}", r#"{"tabs":["session:a"],"front":"Somewhere"}"#] {
            assert_eq!(serde_json::from_str::<WhereLeft>(file).unwrap().front, Front::Nothing, "{file}");
        }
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
    fn the_status_bar_is_on_for_a_file_of_0_9_1_and_stays_off_for_who_switched_it_off() {
        let read = |file: &str| serde_json::from_str::<Layout>(file).unwrap().status_bar;
        assert!(read(r#"{"sidebar_open":true}"#));
        assert!(!read(r#"{"status_bar":false}"#));
    }

    #[test]
    fn no_switch_of_the_status_bar_stands_on_with_nothing_to_show() {
        let parts = |l: &Layout| (l.status_bar, l.status_limits, l.status_sessions, l.status_devices);
        let mut l = Layout::default();
        l.status_part(0, false);
        l.status_part(1, false);
        assert_eq!(parts(&l), (true, false, false, true));
        l.status_part(2, false);
        assert_eq!(parts(&l), (false, false, false, false));
        l.toggle_status_bar();
        assert_eq!(parts(&l), (true, true, true, true));
        l.status_part(1, false);
        l.toggle_status_bar();
        l.toggle_status_bar();
        assert_eq!(parts(&l), (true, true, false, true), "a part that is off stays off when another is on");
    }

    #[test]
    fn a_file_without_the_parts_of_the_status_bar_has_them_all_on() {
        let l = serde_json::from_str::<Layout>(r#"{"status_bar":true}"#).unwrap();
        assert!([l.status_limits, l.status_sessions, l.status_devices].iter().all(|on| *on));
        let l = serde_json::from_str::<Layout>(r#"{"status_devices":false}"#).unwrap();
        assert_eq!((l.status_limits, l.status_sessions, l.status_devices), (true, true, false));
    }

    #[test]
    fn an_old_file_that_switched_updates_off_still_opens() {
        assert!(serde_json::from_str::<Layout>(r#"{"updates":false,"wrap":true}"#).unwrap().wrap);
    }

    #[test]
    fn the_session_panel_is_there_also_for_one_whose_old_file_says_no() {
        let read = |file: &str| serde_json::from_str::<Layout>(file).map(|l| (l.session_panel_off, l.session_card));
        assert_eq!(read(r#"{"session_panel":false}"#).unwrap(), (false, false));
        let hidden =
            serde_json::to_string(&Layout { session_panel_off: true, session_card: true, ..Layout::default() });
        assert_eq!(read(&hidden.unwrap()).unwrap(), (true, false), "hidden stays hidden, and a card is only for now");
    }

    #[test]
    fn the_look_is_kept_and_anything_else_means_system() {
        for look in [Look::System, Look::Light, Look::Dark] {
            let saved = serde_json::to_vec(&Layout { look, ..Layout::default() }).unwrap();
            assert_eq!(serde_json::from_slice::<Layout>(&saved).unwrap().look, look);
        }
        for (file, width) in [
            (r#"{"changes_width":300}"#, 300.),
            (r#"{"look":"sepia","changes_width":310}"#, 310.),
            (r#"{"tabs":[true],"changes_width":320}"#, 320.),
            (r#"{"tabs":[true,true,true,true,true,true,true,true],"changes_width":330}"#, 330.),
        ] {
            let layout: Layout = serde_json::from_str(file).unwrap();
            assert_eq!((layout.look, layout.changes_width), (Look::System, width));
        }
        // Version 0.8.7 had nine tabs, before Wishes.
        let old: Layout =
            serde_json::from_str(r#"{"tabs":[true,false,false,false,false,false,false,true,true]}"#).unwrap();
        assert_eq!(old.tabs, [true, false, false, false, false, false, false, true, true, false]);
        for (name, accent) in Accent::ALL {
            let saved = serde_json::to_string(&Layout { accent, ..Layout::default() }).unwrap();
            assert!(saved.contains(&format!("\"accent\":\"{}\"", name.to_lowercase())), "{saved}");
            assert_eq!(serde_json::from_str::<Layout>(&saved).unwrap().accent, accent);
        }
    }
}
