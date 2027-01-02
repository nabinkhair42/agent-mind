//! Change the look here and nowhere else.

mod accents;
mod code;
mod colors;
mod sizes;
mod terminal;

pub use accents::{sample, swatch};
use agentmind_desktop::layout::{Accent, Look};
use colors::config;
pub use colors::*;
use gpui_kit::base::Edges;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::{Anchor, App, FontFeatures, Window, WindowAppearance};
pub use sizes::*;
use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;
pub use terminal::terminal;

/// Call `show` next.
pub fn paint(accent: Accent, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.light_theme = Rc::new(config(&accents::colors(accent, false), ThemeMode::Light));
        theme.dark_theme = Rc::new(config(&accents::colors(accent, true), ThemeMode::Dark));
    });
}

/// Call it before `gpui_kit::init`, which otherwise looks for a font of the system and ends the app where none that it
/// knows is installed, as on a small Linux. Call `show` next.
pub fn apply(cx: &mut App) {
    if !cx.has_global::<Theme>() {
        cx.set_global(Theme::default());
    }
    let fonts = [
        include_bytes!("../../fonts/Geist-Regular.ttf").as_slice(),
        include_bytes!("../../fonts/Geist-Medium.ttf"),
        include_bytes!("../../fonts/Geist-SemiBold.ttf"),
        include_bytes!("../../fonts/PaperMono-Regular.ttf"),
    ];
    if let Err(e) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).into()) {
        eprintln!("agentmind: the system's own font is used: {e}");
    }
    paint(Accent::default(), cx);
    Theme::update(cx, |theme| {
        // The kit has this one time for its dialogs, and shares it only with what fills a ring.
        theme.motion.duration_normal = DIALOG_MOVE;
        let toasts = &mut theme.notification;
        toasts.placement = Anchor::BottomRight;
        toasts.max_items = 3;
        toasts.width = TOAST;
        toasts.margins = Edges::all(TOAST_EDGE);
    });
}

/// Switches off what a Mac does to light text on dark: it thickens every letter by about a tenth. Dark text on
/// light, Windows and Linux do not have this. Whoever has set it for the whole computer keeps their choice.
#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the kit has no name for this setting of a Mac")]
pub fn thin_letters() {
    use std::ffi::{CStr, c_char, c_void};
    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFPreferencesCurrentApplication: Ref;
        fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
        fn CFNumberCreate(allocator: Ref, kind: isize, value: *const c_void) -> Ref;
        fn CFPreferencesCopyAppValue(key: Ref, app: Ref) -> Ref;
        fn CFPreferencesSetAppValue(key: Ref, value: Ref, app: Ref);
        fn CFRelease(object: Ref);
    }
    const NAME: &CStr = c"AppleFontSmoothing";
    const UTF8: u32 = 0x0800_0100;
    const INT32: isize = 3;
    static OFF: i32 = 0;
    // SAFETY: each object is checked for null and released once, and the number is read before the call returns.
    unsafe {
        let key = CFStringCreateWithCString(std::ptr::null(), NAME.as_ptr(), UTF8);
        if key.is_null() {
            return;
        }
        let mut value = CFPreferencesCopyAppValue(key, kCFPreferencesCurrentApplication);
        if value.is_null() {
            value = CFNumberCreate(std::ptr::null(), INT32, (&raw const OFF).cast());
            CFPreferencesSetAppValue(key, value, kCFPreferencesCurrentApplication);
        }
        if !value.is_null() {
            CFRelease(value);
        }
        CFRelease(key);
    }
}

/// Without a window this uses what the computer said at launch. Linux says light then, and the truth a moment later.
pub fn show(look: Look, window: Option<&mut Window>, cx: &mut App) {
    let fixed = match look {
        Look::System => None,
        Look::Light => Some(WindowAppearance::Light),
        Look::Dark => Some(WindowAppearance::Dark),
    };
    // Only a Mac draws something of its own here: the window's frame and menus.
    cx.set_window_appearance(fixed);
    match fixed {
        Some(look) => Theme::change(look, window, cx),
        None => Theme::sync_system_appearance(window, cx),
    }
    code::color(cx);
}

/// Digits of one width, for times and counts.
pub fn numbers() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}
