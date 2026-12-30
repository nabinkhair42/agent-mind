//! Plays a video or a sound file with what the system brings. A file is read while it plays, never as a whole.

#[cfg(not(target_os = "macos"))]
mod apart;
#[cfg(target_os = "linux")]
#[path = "player/linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "player/mac.rs"]
mod system;
#[cfg(windows)]
#[path = "player/windows.rs"]
mod system;

#[cfg(not(target_os = "macos"))]
pub use apart::Player;
#[cfg(target_os = "macos")]
pub use system::Player;

/// On a Mac the window draws what the system decoded. The renderers of the other systems have nothing for that, so there
/// each frame goes to them as a picture.
#[cfg(target_os = "macos")]
pub type Frame = objc2_core_foundation::CFRetained<objc2_core_video::CVPixelBuffer>;
#[cfg(not(target_os = "macos"))]
pub type Frame = std::sync::Arc<gpui_kit::RenderImage>;

/// All times are in seconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Play,
    Pause,
    Jump(f64),
    Mute(bool),
}

pub struct Now {
    pub at: f64,
    pub whole: f64,
    pub ended: bool,
    /// Width and height as they are shown. None for a sound.
    pub size: Option<(f32, f32)>,
    /// Only one that was not given before.
    pub frame: Option<Frame>,
}

/// "0:07", "12:30" and "1:02:03".
pub fn time(seconds: f64) -> String {
    let seconds = seconds.max(0.) as u64;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

/// Where a jump ends. Right at the end nothing would be left to see.
pub fn jumped(at: f64, by: f64, whole: f64) -> f64 {
    (at + by).clamp(0., (whole - 0.1).max(0.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_as_short_as_it_can_be() {
        assert_eq!([0.9, 67., 750., 3723., -1.].map(time), ["0:00", "1:07", "12:30", "1:02:03", "0:00"]);
    }

    #[test]
    fn a_jump_stays_within_the_file() {
        assert_eq!(jumped(3., -5., 60.), 0.);
        assert_eq!(jumped(20., 5., 60.), 25.);
        assert_eq!(jumped(58., 5., 60.), 59.9);
        assert_eq!(jumped(0., 5., 0.05), 0.);
    }
}
