//! The window's own buttons, which are in the page itself on Linux.

use crate::theme;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::*;

/// The width that the kit gives a window button at the right.
pub const WINDOW_BUTTON: Pixels = px(34.);

/// The window's buttons at the left and at the right that are in the page itself on Linux, where people choose the side. Both are empty when the desktop draws them, and on other systems.
pub fn window_buttons(window: &Window, cx: &App) -> [Vec<WindowButton>; 2] {
    let ours = cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. });
    cx.button_layout().filter(|_| ours).map(|layout| possible(layout, window.window_controls())).unwrap_or_default()
}

/// A desktop may be able to do less than its setting names.
fn possible(layout: WindowButtonLayout, can: WindowControls) -> [Vec<WindowButton>; 2] {
    let can = |button: &WindowButton| match button {
        WindowButton::Minimize => can.minimize,
        WindowButton::Maximize => can.maximize,
        WindowButton::Close => true,
    };
    [layout.left, layout.right].map(|side| side.into_iter().flatten().filter(can).collect())
}

/// Looks and works as the kit's own. The kit cannot draw one side alone.
pub fn window_button(button: WindowButton, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let (name, icon) = match button {
        WindowButton::Minimize => ("Minimize", IconName::WindowMinimize),
        WindowButton::Maximize if window.is_maximized() => ("Restore", IconName::WindowRestore),
        WindowButton::Maximize => ("Maximize", IconName::WindowMaximize),
        WindowButton::Close => ("Close", IconName::WindowClose),
    };
    let theme = cx.theme();
    let closes = matches!(button, WindowButton::Close);
    let words = if closes { theme.danger_foreground } else { theme.secondary_foreground };
    let hovered = if closes { theme.danger } else { theme.secondary_hover };
    let pressed = if closes { theme.danger_active } else { theme.secondary_active };
    div()
        .id(name)
        .role(Role::Button)
        .aria_label(name)
        .flex()
        .items_center()
        .justify_center()
        .w(WINDOW_BUTTON)
        .h(theme::HEADER)
        .hover(|d| d.bg(hovered).text_color(words))
        .active(|d| d.bg(pressed).text_color(words))
        // A press here does not move the window.
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, window, _| match button {
            WindowButton::Minimize => window.minimize_window(),
            WindowButton::Maximize => window.zoom_window(),
            WindowButton::Close => window.remove_window(),
        })
        .child(Icon::new(icon).small())
        .test_support()
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod tests {
    use super::possible;
    use gpui_kit::{WindowButton, WindowButtonLayout, WindowControls};

    #[test]
    fn window_buttons_keep_their_side_and_only_those_that_work_are_shown() {
        let shown = |setting: &str, can| possible(WindowButtonLayout::parse(setting).unwrap(), can);
        let all = WindowControls::default();
        assert_eq!(
            shown("close,minimize:maximize", all),
            [vec![WindowButton::Close, WindowButton::Minimize], vec![WindowButton::Maximize]]
        );
        assert_eq!(shown("appmenu:close", all), [vec![], vec![WindowButton::Close]]);
        assert_eq!(
            shown("close,minimize,maximize:", WindowControls { minimize: false, maximize: false, ..all }),
            [vec![WindowButton::Close], vec![]]
        );
    }
}
