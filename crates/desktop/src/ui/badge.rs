//! The number on the app icon (issue 141), on the window's thread. The window library has nothing for it.

use super::Shared;
use agentmind_desktop::badge::count;
use agentmind_desktop::graph::Session;
use gpui_kit::{App, Window};
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    /// The sessions as the sidebar lists them, which the shell gives at every change.
    static LISTED: RefCell<Vec<Arc<Session>>> = RefCell::default();
    /// None until the first number, which also takes away one that a crash left.
    static SHOWN: Cell<Option<usize>> = const { Cell::new(None) };
}

impl Shared {
    /// Asks the system only when the number changed.
    pub fn show_badge(&self, cx: &App) {
        let on = self.layout.get().icon_number;
        let now = LISTED.with_borrow(|listed| count(listed, &self.kept().unread, on));
        if now > 0 {
            ask_right(cx);
        }
        if SHOWN.replace(Some(now)) != Some(now) && !cfg!(test) {
            system::show(now, cx);
        }
    }
}

/// macOS hides the number of an app that has no right to badges, and the window library asks for alerts and sounds
/// only. So AgentMind asks once for all three, before the library asks. Apple says only that a later request does not
/// ask the person again; that it then adds the new options without a question is what a scratch app saw (badge
/// setting from notSupported to enabled, with no question), not what Apple writes. The first number or the first
/// message is the moment, not the start.
pub fn ask_right(cx: &App) {
    #[cfg(target_os = "macos")]
    system::ask_right(cx);
    #[cfg(not(target_os = "macos"))]
    let _ = cx;
}

/// The number was set while the question was open, and Apple does not say that the Dock draws an old label after a
/// later yes, so it is set once more when the answer is in.
#[cfg(target_os = "macos")]
fn again(cx: &App) {
    if let Some(now) = SHOWN.get() {
        system::show(now, cx);
    }
}

/// Reads in the background whether the person has the number off in the system's settings. Windows and Linux have
/// no such right.
pub fn look_at_right() {
    #[cfg(target_os = "macos")]
    system::look_at_right();
}

/// True when the system has the number off for AgentMind: the last look of `look_at_right`.
pub fn off_in_system() -> bool {
    cfg!(target_os = "macos") && !cfg!(test) && OFF.load(Ordering::Relaxed)
}

static OFF: AtomicBool = AtomicBool::new(false);

pub fn listed(sessions: Vec<Arc<Session>>) {
    LISTED.set(sessions);
}

/// A new window: on Windows its taskbar button has no number yet.
pub fn opened(window: &Window) {
    SHOWN.set(None);
    if !cfg!(test) {
        system::opened(window);
    }
}

/// When AgentMind ends the number goes with it.
pub fn at_quit(cx: &App) {
    cx.on_app_quit(|cx| {
        system::show(0, cx);
        async {}
    })
    .detach();
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the settings of the system come as a pointer in a block")]
mod system {
    use agentmind_desktop::badge::label;
    use block2::RcBlock;
    use gpui_kit::{App, Window};
    use objc2::MainThreadMarker;
    use objc2::runtime::Bool;
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNAuthorizationStatus, UNNotificationSetting, UNNotificationSettings,
        UNUserNotificationCenter,
    };
    use std::ptr::NonNull;
    use std::sync::Once;

    /// `UNUserNotificationCenter` ends the program when it has no bundle to belong to, as in `cargo run`.
    fn in_bundle() -> bool {
        NSBundle::mainBundle().bundlePath().to_string().ends_with(".app")
    }

    pub fn ask_right(cx: &App) {
        static ONCE: Once = Once::new();
        if !in_bundle() {
            return;
        }
        ONCE.call_once(|| {
            // The handler comes on a queue of the system and touches nothing of the app: it only wakes the window's
            // thread. A no is read by `look_at_right`.
            let (tell, told) = async_channel::bounded::<()>(1);
            cx.spawn(async move |cx| {
                if told.recv().await.is_ok() {
                    cx.update(|cx| super::again(cx));
                }
            })
            .detach();
            let done = RcBlock::new(move |_: Bool, _: *mut NSError| {
                let _ = tell.try_send(());
            });
            UNUserNotificationCenter::currentNotificationCenter().requestAuthorizationWithOptions_completionHandler(
                UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge,
                &done,
            );
        });
    }

    /// The handler comes on a queue of the system, so it only sets a flag.
    pub fn look_at_right() {
        if !in_bundle() {
            return;
        }
        let done = RcBlock::new(|settings: NonNull<UNNotificationSettings>| {
            // SAFETY: the system gives a live object for the length of the call.
            let settings = unsafe { settings.as_ref() };
            // Asking for badges can be answered with "no" while `badgeSetting` still says enabled, so both count.
            let off = settings.authorizationStatus() == UNAuthorizationStatus::Denied
                || settings.badgeSetting() == UNNotificationSetting::Disabled;
            super::OFF.store(off, std::sync::atomic::Ordering::Relaxed);
        });
        UNUserNotificationCenter::currentNotificationCenter().getNotificationSettingsWithCompletionHandler(&done);
    }

    pub fn show(count: usize, _: &App) {
        let Some(main) = MainThreadMarker::new() else { return };
        let label = label(count).map(|label| NSString::from_str(&label));
        NSApplication::sharedApplication(main).dockTile().setBadgeLabel(label.as_deref());
    }

    pub fn opened(_: &Window) {}
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "the taskbar of the system has no safe name")]
mod system {
    use agentmind_desktop::badge::{dot, words};
    use gpui_kit::{App, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::Cell;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateIcon, DestroyIcon, HICON, RegisterWindowMessageW, WM_NCDESTROY,
    };
    use windows::core::{HSTRING, PCWSTR, w};

    const ID: usize = 141;

    thread_local! {
        /// The window with the taskbar button. None while AgentMind is only in the tray.
        static WINDOW: Cell<Option<isize>> = const { Cell::new(None) };
        static COUNT: Cell<usize> = const { Cell::new(0) };
    }

    pub fn show(count: usize, _: &App) {
        COUNT.set(count);
        if let Some(window) = WINDOW.get() {
            overlay(HWND(window as _), count);
        }
    }

    /// Listens for the taskbar that Explorer made anew, which has forgotten the picture.
    pub fn opened(window: &Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else { return };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else { return };
        WINDOW.set(Some(handle.hwnd.get()));
        // SAFETY: the window is alive, and `listen` takes itself away before it goes.
        unsafe {
            let _ = SetWindowSubclass(HWND(handle.hwnd.get() as _), Some(listen), ID, 0);
        }
    }

    unsafe extern "system" fn listen(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        // SAFETY: a constant string.
        let created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        if message == created && created != 0 {
            overlay(hwnd, COUNT.get());
        }
        if message == WM_NCDESTROY {
            WINDOW.set(None);
            // SAFETY: the same window, procedure and id as in `opened`.
            unsafe {
                let _ = RemoveWindowSubclass(hwnd, Some(listen), ID);
            }
        }
        // SAFETY: the arguments that came.
        unsafe { DefSubclassProc(hwnd, message, w, l) }
    }

    fn overlay(hwnd: HWND, count: usize) {
        // SAFETY: COM on the window's thread, which already has it. The taskbar keeps a copy of the icon, so it is
        // freed at once.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let Ok(bar) = CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER) else {
                return;
            };
            if bar.HrInit().is_err() {
                return;
            }
            if count == 0 {
                let _ = bar.SetOverlayIcon(hwnd, HICON::default(), PCWSTR::null());
                return;
            }
            // 16 pixels at 96 dots per inch. 0 when the window is gone.
            let size = (16 * GetDpiForWindow(hwnd) as usize / 96).max(16);
            let mut pixels = dot(count, size);
            pixels.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
            // Each pixel has its alpha, so the mask of one bit per pixel stays empty.
            let mask = vec![0u8; size * size];
            let Ok(icon) = CreateIcon(None, size as i32, size as i32, 1, 32, mask.as_ptr(), pixels.as_ptr()) else {
                return;
            };
            let _ = bar.SetOverlayIcon(hwnd, icon, &HSTRING::from(words(count)));
            let _ = DestroyIcon(icon);
        }
    }
}

#[cfg(target_os = "linux")]
mod system {
    use gpui_kit::{App, AppContext as _, Window};
    use std::cell::OnceCell;
    use std::collections::HashMap;
    use zbus::zvariant::Value;

    thread_local! {
        /// One task sends them all, so that they come in their order.
        static TELL: OnceCell<async_channel::Sender<usize>> = const { OnceCell::new() };
    }

    /// Only docks that know Unity's launcher entries show it, such as Ubuntu's and KDE's.
    pub fn show(count: usize, cx: &App) {
        TELL.with(|tell| {
            let tell = tell.get_or_init(|| {
                let (tell, told) = async_channel::unbounded::<usize>();
                cx.background_spawn(async move {
                    let Ok(bus) = zbus::Connection::session().await else { return };
                    while let Ok(count) = told.recv().await {
                        let properties = HashMap::from([
                            ("count", Value::from(count as i64)),
                            ("count-visible", Value::from(count > 0)),
                        ]);
                        // The name of packaging/linux/agentmind.desktop.
                        let body = ("application://agentmind.desktop", properties);
                        let signal = bus.emit_signal(
                            None::<&str>,
                            "/com/agentmind/badge",
                            "com.canonical.Unity.LauncherEntry",
                            "Update",
                            &body,
                        );
                        let _ = signal.await;
                    }
                })
                .detach();
                tell
            });
            let _ = tell.try_send(count);
        });
    }

    pub fn opened(_: &Window) {}
}
