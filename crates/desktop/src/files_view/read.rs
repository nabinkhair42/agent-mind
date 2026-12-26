//! Reads the chosen file in the background and gets it ready to show.

use super::FilesView;
use crate::ui::secret::{self, Cover};
use agentmind_desktop::files::{Root, Stamp};
use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

/// The lines wait this long for their colors, so that a file does not flash black first.
const COLORING: Duration = Duration::from_millis(80);
/// A longer Markdown text is shown as its source, because the window lays out each paragraph.
const PROSE: usize = 256 << 10;
/// So many lines stand above the one that was asked for.
const ABOVE: usize = 5;

pub(super) struct Shown {
    pub(super) path: String,
    stamp: Stamp,
    pub(super) body: Body,
}

pub(super) enum Body {
    Lines(Lines),
    Picture(Arc<RenderImage>),
    /// Why there is nothing to see.
    Nothing(SharedString),
}

pub(super) struct Lines {
    /// The kit's view of a diff, in which nothing changed: it has line numbers, colors, a selection, and room for the bars
    /// over the secrets.
    pub(super) diff: Entity<DiffState>,
    pub(super) covers: Vec<Cover>,
    pub(super) digits: usize,
    pub(super) cut: bool,
    /// The same as text, when it is Markdown.
    pub(super) prose: Option<(Entity<TextViewState>, SharedString)>,
    /// The kit learns the width and the colors only while it draws, and then has to be drawn again.
    _drawn: Subscription,
}

/// What was read in the background.
pub(super) enum Ready {
    Lines { file: DiffFile, covers: Vec<Cover>, digits: usize, cut: bool, prose: Option<String> },
    Picture(Arc<RenderImage>),
    Nothing(String),
}

impl FilesView {
    /// Reads the chosen file, when it is another one or changed since. An answer about an earlier one is never shown.
    pub(super) fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some((path, _))) = (self.at.clone(), self.wanted.clone()) else { return };
        if let Some((reading, again)) = &mut self.reading
            && *reading == path
        {
            *again = true;
            return;
        }
        self.reading = Some((path.clone(), false));
        let known =
            self.next.as_ref().or(self.shown.as_ref()).filter(|shown| shown.path == path).map(|shown| shown.stamp);
        self.file_task = cx.spawn_in(window, async move |this, cx| {
            let of = path.clone();
            let ready = cx.background_spawn(async move { ready(&at, &of, known) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let again = this.reading.take().is_some_and(|(_, again)| again);
                match ready {
                    Some((stamp, ready)) => this.prepare(path, stamp, ready, window, cx),
                    // The person came back to it before another one was there.
                    None if this.next.as_ref().is_some_and(|next| next.path != path) => {
                        (this.next, this.colored) = (None, None)
                    }
                    None => {}
                }
                if again {
                    this.read(window, cx);
                }
            });
        });
    }

    /// Gives new lines their colors before they are seen.
    fn prepare(&mut self, path: String, stamp: Stamp, ready: Ready, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.shown.as_ref().filter(|shown| shown.path == path);
        let place = before.and_then(|shown| {
            if let Body::Lines(lines) = &shown.body {
                lines.diff.read(cx).top_visible_line(DiffSide::Modified)
            } else {
                None
            }
        });
        let (line, same) = (self.wanted.as_ref().and_then(|(_, line)| *line), before.is_some());
        let body = match ready {
            Ready::Nothing(why) => Body::Nothing(why.into()),
            Ready::Picture(picture) => Body::Picture(picture),
            Ready::Lines { file, covers, digits, cut, prose } => {
                let diff = cx.new(|cx| {
                    let mut diff = DiffState::new([], cx).with_context_lines(None);
                    diff.set_files([file], cx);
                    match (place, line) {
                        (Some(place), _) => diff.scroll_to_line(
                            DiffLinePosition::new(diff.files()[0].path().clone(), DiffSide::Modified, place.line()),
                            cx,
                        ),
                        (None, Some(line)) if !same => go_to(&mut diff, line as usize, cx),
                        _ => {}
                    }
                    diff
                });
                let prose = prose.map(|text| {
                    self.rich.files.update(cx, |files, cx| files.within(self.at.clone(), path.clone(), cx));
                    (cx.new(|cx| TextViewState::markdown(&text, cx).hit_testable(true)), SharedString::from(text))
                });
                self.colored = Some(cx.observe_in(&diff, window, |this, _, window, cx| this.arrive(window, cx)));
                let _drawn = cx.observe(&diff, |_, _, cx| cx.notify());
                Body::Lines(Lines { diff, covers, digits, cut, prose, _drawn })
            }
        };
        let waits = matches!(body, Body::Lines(_));
        self.next = Some(Shown { path, stamp, body });
        if !waits {
            return self.arrive(window, cx);
        }
        self.next_task = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(COLORING).await;
            let _ = this.update_in(cx, |this, window, cx| this.arrive(window, cx));
        });
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(next) = self.next.take() else { return };
        let focused = self.focus.is_focused(window) || !self.in_place() && self.focus_handle(cx).is_focused(window);
        self.put(Some(next), cx);
        if focused {
            self.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn put(&mut self, shown: Option<Shown>, cx: &mut Context<Self>) {
        self.next = None;
        self.colored = None;
        self.next_task = Task::ready(());
        if let Some(Shown { body: Body::Picture(picture), .. }) = std::mem::replace(&mut self.shown, shown) {
            cx.drop_image(picture, None);
        }
    }
}

/// Scrolls to a line and marks it.
pub(super) fn go_to(diff: &mut DiffState, line: usize, cx: &mut Context<DiffState>) {
    let path = diff.files()[0].path().clone();
    diff.scroll_to_line(DiffLinePosition::new(path.clone(), DiffSide::Modified, line.saturating_sub(ABOVE).max(1)), cx);
    diff.set_selected_lines(Some(DiffLineRange::new(path, DiffSide::Modified, line, line)), cx);
}

/// None when it is as it was. Not on the window's thread.
pub(super) fn ready(at: &Root, path: &str, known: Option<Stamp>) -> Option<(Stamp, Ready)> {
    let (stamp, shown) = at.read(path, known)?;
    let ready = match shown {
        agentmind_desktop::files::Shown::Nothing(why) => Ready::Nothing(why),
        agentmind_desktop::files::Shown::Picture(picture) => Ready::Picture(picture),
        agentmind_desktop::files::Shown::Text(diff) => {
            let markdown = [".md", ".mdx", ".markdown"].iter().any(|end| path.to_ascii_lowercase().ends_with(end))
                && diff.text.len() <= PROSE
                && !diff.cut;
            // Behind the three lines of a diff, each line begins with a space.
            let words = |diff: &str| {
                diff.split_inclusive('\n').skip(3).map(|line| line.get(1..).unwrap_or_default()).collect::<String>()
            };
            let prose = markdown.then(|| secret::markdown(&words(&diff.text)));
            let name = diff.text.lines().next().and_then(|line| line.strip_prefix("--- a/")).unwrap_or_default();
            let (text, mut covers) = secret::in_diff(name, &diff.text);
            covers.retain(|cover| cover.at.side() == DiffSide::Modified);
            let words = words(&text);
            let file = DiffFile::unchanged(name.to_string(), &words);
            let digits = words.lines().count().max(1).ilog10() as usize + 1;
            Ready::Lines { file, covers, digits, cut: diff.cut, prose }
        }
    };
    Some((stamp, ready))
}
