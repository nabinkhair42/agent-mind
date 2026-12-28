//! What can be done with one picture: look at it larger, copy it, save it, or find its file. Its bytes are read again for
//! that, because only a small one is kept.

use super::files::{Spot, Which};
use super::folder;
use super::gallery::Gallery;
use super::parts::{Toast, Tone};
use super::popup::{At, Item, Row};
use crate::theme;
use agentmind_desktop::files::LONGEST;
use agentmind_desktop::pictures::{self, Sent};
use gpui_kit::base::ElementExt;
use gpui_kit::component::dialog::DialogEntrance;
use gpui_kit::component::menu::ShowContextMenu;
use gpui_kit::component::{Icon, IconName, WindowExt as _};
use gpui_kit::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

/// Reads the disk or asks another device.
type Fetch = Arc<dyn Fn() -> Result<Sent, String> + Send + Sync>;

#[derive(Clone)]
pub struct Shot {
    pub name: SharedString,
    /// It is a file of the project on this device.
    pub here: bool,
    fetch: Fetch,
    /// Where it stands in a conversation, whose other pictures are then beside the large one.
    among: Option<(Spot, Which)>,
}

const GONE: &str = "It is no longer there, or is of a kind that AgentMind cannot read.";

/// A picture on its way to a file, and what the dialog offers for it.
struct Save {
    name: String,
    folder: PathBuf,
    bytes: Vec<u8>,
}

impl Shot {
    pub fn new(
        name: impl Into<SharedString>,
        here: bool,
        fetch: impl Fn() -> Result<Sent, String> + Send + Sync + 'static,
    ) -> Self {
        Self { name: name.into(), here, fetch: Arc::new(fetch), among: None }
    }

    pub fn among(self, spot: &Spot, which: Which) -> Self {
        Self { among: Some((spot.clone(), which)), ..self }
    }

    /// Reads it for the large view, in the background.
    pub fn load(&self) -> impl FnOnce() -> Result<Arc<RenderImage>, String> + Send + use<> {
        let fetch = self.fetch.clone();
        move || pictures::load(&fetch()?, [LONGEST; 2]).ok_or_else(|| GONE.into())
    }

    /// Runs in the background, and what comes of it goes on in the window. A failure is told.
    fn then<T: Send + 'static>(
        &self,
        title: &'static str,
        work: impl FnOnce(Sent) -> Result<T, String> + Send + 'static,
        done: impl AsyncFnOnce(T, &mut AsyncWindowContext) -> Result<(), String> + 'static,
        window: &Window,
        cx: &App,
    ) {
        let fetch = self.fetch.clone();
        let read = cx.background_spawn(async move { work(fetch()?) });
        let task = window.spawn(cx, async move |cx| {
            let done = match read.await {
                Ok(found) => done(found, cx).await,
                Err(why) => Err(why),
            };
            if let Err(why) = done {
                let _ = cx.update(|window, cx| Toast::new("picture", Tone::Bad, title).about(why).show(window, cx));
            }
        });
        task.detach();
    }

    pub fn enlarge(&self, window: &mut Window, cx: &mut App) {
        let shot = self.clone();
        if let Some((spot, which)) = self.among.clone() {
            Gallery::open(shot, spot, which, window, cx);
            return;
        }
        let read = |sent| pictures::load(&sent, [LONGEST; 2]).ok_or_else(|| GONE.into());
        self.then(
            "The picture cannot be shown",
            read,
            async move |image, cx| {
                let _ = cx.update(|window, cx| enlarge(image, shot, window, cx));
                Ok(())
            },
            window,
            cx,
        );
    }

    fn copy(&self, window: &mut Window, cx: &mut App) {
        // Few programs take another kind from the clipboard.
        let read = |sent| pictures::png(&pictures::bytes(sent).ok_or(GONE)?).ok_or_else(|| GONE.into());
        self.then(
            "The picture cannot be copied",
            read,
            async |png, cx| {
                if cfg!(target_os = "linux") {
                    return cx.background_spawn(async move { copy_on_linux(&png) }).await;
                }
                let _ = cx.update(|_, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, png)))
                });
                Ok(())
            },
            window,
            cx,
        );
    }

    fn save(&self, window: &mut Window, cx: &mut App) {
        let name = self.name.clone();
        let read = move |sent| {
            let bytes = pictures::bytes(sent).ok_or(GONE)?;
            let home = std::env::home_dir().unwrap_or_default();
            let folder = Some(home.join("Downloads")).filter(|folder| folder.is_dir()).unwrap_or(home);
            Ok(Save { name: file_name(&name, &bytes), folder, bytes })
        };
        self.then(
            "The picture cannot be saved",
            read,
            async |Save { name, folder, bytes }, cx| {
                let Ok(chosen) = cx.update(|_, cx| cx.prompt_for_new_path(&folder, Some(&name))) else { return Ok(()) };
                match chosen.await {
                    Ok(Ok(Some(path))) => {
                        cx.background_spawn(async move { std::fs::write(path, bytes).map_err(|e| e.to_string()) }).await
                    }
                    Ok(Err(_)) => Err("The file dialog did not open.".into()),
                    _ => Ok(()),
                }
            },
            window,
            cx,
        );
    }

    fn reveal(&self, window: &mut Window, cx: &mut App) {
        let read = |sent| if let Sent::File(path) = sent { Ok(path) } else { Err(GONE.to_string()) };
        self.then(
            "The picture cannot be found",
            read,
            async |path: PathBuf, cx| {
                // Windows finds nothing by a path with `/` in it.
                let _ = cx.update(|_, cx| cx.reveal_path(&path.components().collect::<PathBuf>()));
                Ok(())
            },
            window,
            cx,
        );
    }

    fn rows(&self, open: bool) -> Vec<Row> {
        type Act = fn(&Shot, &mut Window, &mut App);
        let item = |name: SharedString, icon: Icon, act: Act| {
            let shot = self.clone();
            Row::Item(Item::new(name, icon, move |window, cx| act(&shot, window, cx)))
        };
        let mut rows = vec![
            item("Copy picture".into(), IconName::Copy.into(), Self::copy),
            item("Save as…".into(), assets::IconName::Download.into(), Self::save),
        ];
        if open {
            rows.insert(0, item("Open".into(), IconName::Maximize.into(), Self::enlarge));
        }
        if self.here {
            rows.push(item(format!("Show in {}", folder::FILES).into(), IconName::FolderOpen.into(), Self::reveal));
        }
        rows
    }

    /// The menu of a right click. `at` is where it is drawn, and None for the one of the window.
    pub fn menu<E: InteractiveElement + ElementExt>(self, on: E, at: Option<Entity<At>>) -> E {
        let open = at.is_none();
        with_menu(on, "Picture", at, move || self.rows(open))
    }
}

/// A menu on a right click, and below it by the keys for the menu of a session.
pub fn with_menu<E: InteractiveElement + ElementExt>(
    on: E,
    name: &'static str,
    at: Option<Entity<At>>,
    rows: impl Fn() -> Vec<Row> + 'static,
) -> E {
    let show = Rc::new(move |place_of: Point<Pixels>, window: &mut Window, cx: &mut App| {
        let at = at.clone().unwrap_or_else(|| place(cx));
        let owner = cx.new(|_| ());
        let rows = rows();
        At::show(&at, place_of, name, &owner, move |_, _| rows.clone(), window, cx);
    });
    let (stands, keyed) = (Rc::new(Cell::new(Bounds::default())), show.clone());
    let now = stands.clone();
    on.on_prepaint(move |bounds, _, _| now.set(bounds))
        .on_action(move |_: &ShowContextMenu, window, cx| keyed(stands.get().bottom_left(), window, cx))
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            show(event.position, window, cx);
        })
}

struct Place(Entity<At>);

impl Global for Place {}

/// Where the window draws these menus. A dialog lies above it and has a place of its own.
pub fn place(cx: &mut App) -> Entity<At> {
    if !cx.has_global::<Place>() {
        let at = cx.new(|_| At::default());
        cx.set_global(Place(at));
    }
    cx.global::<Place>().0.clone()
}

/// The window library puts only text on the clipboard of Linux. One of these two is on almost every desktop there.
fn copy_on_linux(png: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let tools: [(&str, &[&str]); 2] =
        [("wl-copy", &["--type", "image/png"]), ("xclip", &["-selection", "clipboard", "-t", "image/png"])];
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    for (tool, args) in tools.into_iter().filter(|(tool, _)| wayland || *tool == "xclip") {
        // Both go on without us to serve the picture, so their output must not hold us.
        let Ok(mut child) =
            Command::new(tool).args(args).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        else {
            continue;
        };
        let written = child.stdin.take().is_some_and(|mut to| to.write_all(png).is_ok());
        if child.wait().is_ok_and(|status| status.success()) && written {
            return Ok(());
        }
    }
    Err("Install wl-clipboard or xclip to copy pictures, or save it instead.".into())
}

/// A name that every system takes, with the ending that fits what the file holds.
fn file_name(name: &str, bytes: &[u8]) -> String {
    let end = pictures::ending(bytes).unwrap_or("png");
    let plain: String =
        name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).take(80).collect();
    let stem = match plain.rsplit_once('.') {
        Some((stem, old)) if pictures::is_ending(old) => stem,
        _ => &plain,
    };
    let stem = stem.trim_matches([' ', '.']);
    format!("{}.{end}", if stem.is_empty() { "Picture" } else { stem })
}

/// As large as it is, or as the room allows.
pub fn fit(size: Size<Pixels>, room: Size<Pixels>) -> Size<Pixels> {
    let part = (room.width / size.width).min(room.height / size.height).min(1.);
    size.map(|side| side * part)
}

pub fn enlarge(image: Arc<RenderImage>, shot: Shot, window: &mut Window, cx: &mut App) {
    let size = image.size(0).map(|side| px(side.0 as f32));
    let at = cx.new(|_| At::default());
    window.open_dialog(cx, move |dialog, window, _| {
        let around = theme::HEADER * 2.;
        let fits = fit(size, window.viewport_size().map(|side| (side - around).max(px(1.))));
        let shown = div()
            .id("larger")
            .role(Role::Image)
            .aria_label(shot.name.clone())
            .test_support()
            .w(fits.width)
            .h(fits.height);
        let shown = shot
            .clone()
            .menu(shown, Some(at.clone()))
            .child(img(image.clone()).size_full().rounded(theme::SURFACE_RADIUS))
            .on_click(|_, window, cx| window.close_dialog(cx));
        let shown = div().child(shown).child(at.clone());
        dialog
            .entrance(DialogEntrance::Fade)
            .w(fits.width)
            .p_0()
            .border_0()
            .rounded(theme::SURFACE_RADIUS)
            .centered()
            .close_button(false)
            .child(shown)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use gpui_kit::component::Root;

    struct Empty;

    impl Render for Empty {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[gpui_kit::test]
    fn a_picture_is_copied_as_png_and_saved_as_it_is(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("agentmind-shot-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(4, 2).write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
        let (jpeg, to) = (jpeg.into_inner(), folder.join("mine.jpg"));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let empty = cx.new(|_| Empty);
            Root::new(empty, window, cx)
        });
        let bytes = jpeg.clone();
        let shot = Shot::new("Shop", false, move || Ok(Sent::Bytes(bytes.clone())));
        cx.update(|window, cx| shot.copy(window, cx));
        cx.run_until_parked();
        if !cfg!(target_os = "linux") {
            let copied = cx.read_from_clipboard().unwrap();
            let ClipboardEntry::Image(copied) = &copied.entries()[0] else { panic!("no picture") };
            assert_eq!((copied.format, image::load_from_memory(&copied.bytes).unwrap().width()), (ImageFormat::Png, 4));
        }
        cx.update(|window, cx| shot.save(window, cx));
        cx.run_until_parked();
        cx.simulate_new_path_selection(|_| Some(to.clone()));
        cx.run_until_parked();
        assert_eq!(std::fs::read(&to).unwrap(), jpeg);
        // What is gone is told, and changes nothing.
        let gone = Shot::new("Shop", false, || Ok(Sent::Gone));
        cx.update(|window, cx| gone.enlarge(window, cx));
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.update(|window, cx| shot.enlarge(window, cx));
        cx.run_until_parked();
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(
            ["../a:b.png", "Shop. The end", "", "x.jpeg"].map(|name| file_name(name, &jpeg)),
            ["a b.jpg", "Shop. The end.jpg", "Picture.jpg", "x.jpg"]
        );
        std::fs::remove_dir_all(folder).unwrap();
    }
}
