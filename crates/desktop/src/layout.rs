//! The look and the sizes the user chose, kept between launches.

use agentmind_engine::Folders;
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub look: Look,
    /// The sidebar in full, and not as a strip of icons.
    pub sidebar_open: bool,
    /// The side panel. Its old name, `changes_shown`, said yes for people who had never chosen.
    pub panel_open: bool,
    pub changes_width: f32,
    pub files_height: f32,
    pub side_by_side: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            look: Look::System,
            sidebar_open: true,
            panel_open: false,
            changes_width: 480.,
            files_height: 180.,
            side_by_side: false,
        }
    }
}

impl Layout {
    /// A missing or damaged file gives the default layout: losing these sizes costs nothing.
    pub fn load() -> Self {
        let read = || serde_json::from_slice(&std::fs::read(Folders::find().ok()?.data.join("desktop.json")).ok()?).ok();
        read().unwrap_or_default()
    }

    pub fn save(&self) {
        let write = || Ok::<_, Box<dyn std::error::Error>>(std::fs::write(Folders::find()?.data.join("desktop.json"), serde_json::to_vec(self)?)?);
        if let Err(e) = write() {
            eprintln!("agentmind: could not save the window layout: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
