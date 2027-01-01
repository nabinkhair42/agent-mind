use super::FilesView;
use crate::ui::secret::{self, Cover};
use agentmind_desktop::files::{Root, Stamp};
use gpui_kit::component::diff::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide, DiffState};
use gpui_kit::component::text::TextViewState;
use gpui_kit::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// The lines wait this long for their colors, so that a file does not flash black first.
const COLORING: Duration = Duration::from_millis(80);
/// A longer Markdown text is shown as its source, because the window lays out each paragraph.
const PROSE: usize = 256 << 10;
const ABOVE: usize = 5;

pub(super) struct Shown {
    pub(super) path: String,
    pub(super) stamp: Stamp,
    /// With the values that are covered at first.
    pub(super) uncovered: bool,
    pub(super) body: Body,
}

pub(super) enum Body {
    Lines(Lines),
    Picture(Arc<RenderImage>),
    Plays(PathBuf),
    /// There is nothing in it, so it can be written in.
    Empty {
        why: SharedString,
        keys: bool,
    },
    Nothing(SharedString),
}

pub(super) struct Lines {
    /// The kit's view of a diff, in which nothing changed. It has numbers, colors, a selection, and room for the bars.
    pub(super) diff: Entity<DiffState>,
    pub(super) covers: Vec<Cover>,
    pub(super) digits: usize,
    pub(super) cut: bool,
    pub(super) can_uncover: bool,
    /// The same as text, when it is Markdown.
    pub(super) prose: Option<(Entity<TextViewState>, SharedString)>,
    /// The kit learns the width and the colors only while it draws, and then has to be drawn again.
    _drawn: Subscription,
}

pub(super) enum Ready {
    Lines { file: DiffFile, covers: Vec<Cover>, digits: usize, cut: bool, can_uncover: bool, prose: Option<String> },
    Picture(Arc<RenderImage>),
    Plays(PathBuf),
    Empty { why: String, keys: bool },
    Nothing(String),
}

impl FilesView {
    /// Only when it is another file or changed since. An answer about an earlier one is never shown.
    pub(super) fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some((path, _))) = (self.at.clone(), self.wanted.clone()) else { return };
        if let Some((reading, again)) = &mut self.reading
            && *reading == path
        {
            *again = true;
            return;
        }
        self.reading = Some((path.clone(), false));
        let uncovered = self.uncovered;
        let same = |shown: &&Shown| shown.path == path && shown.uncovered == uncovered;
        let known = self.next.as_ref().or(self.shown.as_ref()).filter(same).map(|shown| shown.stamp);
        self.file_task = cx.spawn_in(window, async move |this, cx| {
            let of = path.clone();
            let ready = cx.background_spawn(async move { ready(&at, &of, known, uncovered) }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let again = this.reading.take().is_some_and(|(_, again)| again);
                match ready {
                    // It was covered or uncovered since, and `again` says so too.
                    _ if this.uncovered != uncovered => {}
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
            Ready::Empty { why, keys } => Body::Empty { why: why.into(), keys },
            Ready::Picture(picture) => Body::Picture(picture),
            Ready::Plays(file) => Body::Plays(file),
            Ready::Lines { file, covers, digits, cut, can_uncover, prose } => {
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
                Body::Lines(Lines { diff, covers, digits, cut, can_uncover, prose, _drawn })
            }
        };
        let waits = matches!(body, Body::Lines(_));
        if same {
            self.changed_there(&path, window, cx);
        }
        self.next = Some(Shown { path, stamp, uncovered: self.uncovered, body });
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
        self.edit_once_read(window, cx);
        cx.notify();
    }

    /// Shows the values of a file that can hold keys, or covers them again.
    pub(super) fn uncover(&mut self, uncovered: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.uncovered == uncovered {
            return;
        }
        self.uncovered = uncovered;
        if !uncovered {
            self.put(None, cx);
            self.cover_edit(cx);
        }
        self.read(window, cx);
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

pub(super) fn go_to(diff: &mut DiffState, line: usize, cx: &mut Context<DiffState>) {
    let path = diff.files()[0].path().clone();
    diff.scroll_to_line(DiffLinePosition::new(path.clone(), DiffSide::Modified, line.saturating_sub(ABOVE).max(1)), cx);
    diff.set_selected_lines(Some(DiffLineRange::new(path, DiffSide::Modified, line, line)), cx);
}

/// None when it is as it was. Not on the window's thread.
pub(super) fn ready(at: &Root, path: &str, known: Option<Stamp>, uncovered: bool) -> Option<(Stamp, Ready)> {
    let (stamp, shown) = if uncovered { at.read_uncovered(path, known)? } else { at.read(path, known)? };
    let ready = match shown {
        agentmind_desktop::files::Shown::Nothing(why) if stamp.is_some_and(|(_, size)| size == 0) => {
            Ready::Empty { why, keys: at.can_hold_keys(path) }
        }
        agentmind_desktop::files::Shown::Nothing(why) => Ready::Nothing(why),
        agentmind_desktop::files::Shown::Picture(picture) => Ready::Picture(picture),
        agentmind_desktop::files::Shown::Plays(file) => Ready::Plays(file),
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
            Ready::Lines { file, covers, digits, cut: diff.cut, can_uncover: at.can_uncover(path), prose }
        }
    };
    Some((stamp, ready))
}
