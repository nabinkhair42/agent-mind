//! The pictures of a text that the person wrote and that is in no conversation yet: small in one row, large after a click.

use super::composer::chooser::shot;
use super::gallery::Gallery;
use super::parts;
use crate::theme;
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::pictures::{self, taken, with};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex};
use gpui_kit::*;
use std::collections::HashMap;
use std::sync::Arc;

/// The longest side in memory. It fills its place also when it is not square.
const SMALL: u32 = 120;
/// The words beside them need the rest of the row. The viewer has all.
const SHOWN: usize = 3;

pub struct Small {
    backend: Arc<Backend>,
    /// By the path of the copy. None for one that is still read, or gone.
    images: HashMap<String, Option<Arc<RenderImage>>>,
}

impl Small {
    pub fn new(backend: Arc<Backend>) -> Self {
        Self { backend, images: HashMap::new() }
    }

    /// Reads those that are new in these texts, and lets go of the others.
    pub fn show<'a>(&mut self, texts: impl Iterator<Item = &'a str>, cx: &mut Context<Self>) {
        let now: Vec<String> = texts.flat_map(|text| taken(text).1).collect();
        for (_, image) in self.images.extract_if(|path, _| !now.contains(path)) {
            image.into_iter().for_each(|image| cx.drop_image(image, None));
        }
        let new: Vec<String> = now.into_iter().filter(|path| !self.images.contains_key(path)).collect();
        if new.is_empty() {
            return;
        }
        self.images.extend(new.iter().map(|path| (path.clone(), None)));
        let backend = self.backend.clone();
        let read = cx.background_spawn(async move {
            let copies = backend.copies(&with("", &new)).into_iter();
            copies.map(|(path, copy)| (path, copy.and_then(|copy| pictures::read(&copy, SMALL)))).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            let _ = this.update(cx, |this, cx| {
                for (path, image) in read {
                    if let Some(small) = this.images.get_mut(&path) {
                        *small = image;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// None for a text without pictures.
    pub fn row(&self, text: &str, cx: &App) -> Option<Div> {
        let paths = taken(text).1;
        let (count, theme) = (paths.len(), cx.theme());
        let name = |ix: usize| match count {
            1 => SharedString::from("Picture"),
            _ => format!("Picture {} of {count}", ix + 1).into(),
        };
        let shots: Vec<_> = paths.iter().enumerate().map(|(ix, path)| shot(&self.backend, path, name(ix))).collect();
        let tile = |ix: usize| {
            let shots = shots.clone();
            let tile = h_flex()
                .id(("small", ix))
                .role(Role::Button)
                .aria_label(name(ix))
                .test_support()
                .flex_none()
                .justify_center()
                .size(theme::WIDE)
                .rounded(theme::SMALL_RADIUS)
                .overflow_hidden()
                .cursor_pointer()
                .bg(theme::idle(theme))
                .text_size(theme::SMALL)
                .text_color(theme.muted_foreground);
            parts::reached(tile, cx).on_click(move |_, window, cx| {
                // Not also what stands around it.
                cx.stop_propagation();
                Gallery::of(shots.clone(), ix, window, cx);
            })
        };
        // The rest behind one number, when that saves more than one.
        let shown = if count > SHOWN + 1 { SHOWN } else { count };
        let pictures = paths.iter().take(shown).enumerate().map(|(ix, path)| {
            let tile = shots[ix].clone().menu(tile(ix), None);
            let tile = match self.images.get(path).cloned().flatten() {
                Some(image) => {
                    tile.child(img(image).size_full().object_fit(ObjectFit::Cover).rounded(theme::SMALL_RADIUS))
                }
                None => tile.child(Icon::new(assets::IconName::Image).with_size(theme::SMALL_ICON)),
            };
            tile.into_any_element()
        });
        let more = (count > shown).then(|| tile(shown).child(format!("+{}", count - shown)).into_any_element());
        let all: Vec<_> = pictures.chain(more).collect();
        (count > 0).then(|| h_flex().flex_none().gap(theme::TIGHT).children(all))
    }
}
