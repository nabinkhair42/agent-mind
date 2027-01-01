//! A name that the person writes in the row of the tree, for a new file, a new folder or one that is renamed. Enter
//! keeps it, Escape leaves it, and what cannot be taken stands below the field at once.

use super::FilesView;
use super::edit;
use super::list::Rows;
use crate::theme;
use crate::ui::StopEditing;
use crate::ui::parts::{Toast, Tone};
use agentmind_desktop::tree::{Tree, above};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::list::ListState;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::*;

/// The row of the list that the field of a new name stands in. A node of the tree never has it.
pub(super) const FIELD: usize = usize::MAX;

#[derive(Clone, PartialEq)]
pub(super) enum What {
    /// The folder it goes in, below the folder of the session, and empty for that folder itself.
    New {
        within: String,
        folder: bool,
    },
    Rename {
        path: String,
    },
}

impl What {
    /// What the whole path would be, with `/`, for a name that the person wrote.
    pub(super) fn path(&self, name: &str) -> String {
        let within = match self {
            Self::New { within, .. } => within.as_str(),
            Self::Rename { path } => path.rsplit_once('/').map_or("", |(within, _)| within),
        };
        if within.is_empty() { name.into() } else { format!("{within}/{name}") }
    }

    fn folder(&self) -> bool {
        matches!(self, Self::New { folder: true, .. })
    }
}

pub(super) struct Naming {
    pub(super) what: What,
    pub(super) input: Entity<InputState>,
    /// Why the name that stands there cannot be taken.
    pub(super) why: Option<SharedString>,
    /// The name is being written to the disk, and nothing else may happen to the field.
    pub(super) saving: bool,
    _watch: Subscription,
}

impl FilesView {
    /// Opens the field in the tree. Nothing is written before Enter.
    pub(super) fn begin(&mut self, what: What, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(why) = self.refuses_writing() {
            return Toast::new("files", Tone::Bad, "This session cannot be changed").about(why).show(window, cx);
        }
        let now = match &what {
            What::New { .. } => String::new(),
            What::Rename { path } => path.rsplit('/').next().unwrap_or(path).to_string(),
        };
        let hint = if what.folder() { "Name of the folder" } else { "Name of the file" };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(now.clone()));
        let watch = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.look_at_name(cx),
            InputEvent::PressEnter { .. } => this.keep_name(window, cx),
            _ => {}
        });
        let naming = Naming { what: what.clone(), input: input.clone(), why: None, saving: false, _watch: watch };
        self.change_rows(window, cx, |rows, cx| {
            rows.name(Some(naming));
            if let What::New { within, .. } = &what
                && !within.is_empty()
            {
                rows.open_row(within);
            }
            rows.fill(cx).detach();
        });
        self.scroll_to_field(window, cx);
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            // The ending stays, because it says what the file is.
            let stem =
                now.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or(now.len(), |(stem, _)| stem.len());
            input.set_selected_range(0..stem, cx);
        });
        cx.notify();
    }

    pub(super) fn leave_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = self.list.0.update(cx, |list, cx| Rows::leave(list, window, cx));
        if !left {
            return cx.propagate();
        }
        cx.notify();
    }

    /// While the person writes: what the name would be, or why it cannot be taken.
    fn look_at_name(&mut self, cx: &mut Context<Self>) {
        self.list.0.update(cx, |list, cx| {
            let rows = list.delegate_mut();
            let Some(naming) = &rows.naming else { return };
            let name = naming.input.read(cx).value().to_string();
            let why = rows.why_not(&name);
            if let Some(naming) = &mut rows.naming {
                naming.why = why;
            }
            cx.notify();
        });
        cx.notify();
    }

    fn keep_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (what, name, why) = {
            let rows = self.list.0.read(cx).delegate();
            let Some(naming) = &rows.naming else { return };
            if naming.saving {
                return;
            }
            let name = naming.input.read(cx).value().trim().to_string();
            (naming.what.clone(), name.clone(), rows.why_not(&name).or(none(&name)))
        };
        if let Some(why) = why {
            return self.say_why(Some(why), cx);
        }
        let path = what.path(&name);
        // Nothing changed, so nothing is written.
        if what == (What::Rename { path: path.clone() }) {
            return self.leave_name(window, cx);
        }
        self.list.0.update(cx, |list, cx| {
            if let Some(naming) = &mut list.delegate_mut().naming {
                naming.saving = true;
            }
            cx.notify();
        });
        let (backend, session, asked) = (self.shared.backend.clone(), self.session.clone(), path.clone());
        let what_now = what.clone();
        let written = cx.background_spawn(async move {
            match &what_now {
                What::New { folder: false, .. } => backend.make_file(&session, &asked),
                What::New { folder: true, .. } => backend.make_folder(&session, &asked),
                What::Rename { path: from } => backend.move_file(&session, from, &asked),
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let written = written.await;
            let _ = this.update_in(cx, |this, window, cx| this.named(what, path, written, window, cx));
        })
        .detach();
    }

    fn named(
        &mut self,
        what: What,
        path: String,
        written: Result<(), String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list.0.update(cx, |list, cx| {
            if let Some(naming) = &mut list.delegate_mut().naming {
                naming.saving = false;
            }
            cx.notify();
        });
        if let Err(why) = written {
            return self.say_why(Some(why.into()), cx);
        }
        // Before the file opens under its new name: what the person typed into it, or into one below the folder that was
        // renamed, follows the name.
        if let (What::Rename { path: from }, Some(at)) = (&what, self.at.clone()) {
            edit::renamed(&at, from, &path, cx);
        }
        match &what {
            // `session_files` comes from git, which names no folder that holds no file, so the tree keeps this one.
            What::New { folder: true, .. } => self.keep_made(path.clone()),
            What::Rename { path: from } if self.wanted.as_ref().is_some_and(|(open, _)| *open == *from) => {
                self.open(path.clone(), None, window, cx);
            }
            _ => {}
        }
        if let What::Rename { path: from } = &what {
            self.forget(from, cx);
        }
        self.leave_name(window, cx);
        self.refresh(window, cx);
        self.point_at(&path, window, cx);
        // The person can write in a new file at once. A new folder has nothing to show.
        if matches!(what, What::New { folder: false, .. }) {
            self.edit_path(path, window, cx);
        }
    }

    fn say_why(&mut self, why: Option<SharedString>, cx: &mut Context<Self>) {
        self.list.0.update(cx, |list, cx| {
            if let Some(naming) = &mut list.delegate_mut().naming {
                naming.why = why;
            }
            cx.notify();
        });
        cx.notify();
    }
}

/// What the tree itself can say about a name. Nothing while it is empty: the person may still be writing.
pub(super) fn why_not(tree: &Tree, what: &What, name: &str) -> Option<SharedString> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    // In the name of something new a `/` makes the folders on the way.
    let (signs, says) = match what {
        What::New { .. } => (r#"\:*?"<>|"#, r#"A name cannot have \ : * ? " < > or | in it."#),
        What::Rename { .. } => (r#"/\:*?"<>|"#, r#"A name cannot have / \ : * ? " < > or | in it."#),
    };
    if name.contains(|c: char| c.is_control() || signs.contains(c)) {
        return Some(says.into());
    }
    // After a `/` at the end the person is still writing.
    for part in name.strip_suffix('/').unwrap_or(name).split('/') {
        // Windows takes a name with dots or spaces at its end for the one without them.
        let bare = part.trim_end_matches(['.', ' ']);
        if bare.eq_ignore_ascii_case(".git") {
            return Some("This is git's own folder.".into());
        }
        if bare.is_empty() {
            return Some("This is no name.".into());
        }
    }
    let path = what.path(name);
    let is_file = |up: &str| tree.nodes.iter().any(|node| !node.folder() && node.path.eq_ignore_ascii_case(up));
    if let Some(up) = above(&path).find(|up| is_file(up)) {
        return Some(format!("“{up}” is a file, so nothing can go into it.").into());
    }
    // A file system that is blind to upper and lower case takes two such names for one.
    let itself = matches!(what, What::Rename { path: from } if from.eq_ignore_ascii_case(&path));
    (!itself && tree.nodes.iter().any(|node| node.path.eq_ignore_ascii_case(&path)))
        .then(|| "There is already something with that name.".into())
}

fn none(name: &str) -> Option<SharedString> {
    (name.is_empty() || name.ends_with('/')).then(|| "Write a name.".into())
}

impl Rows {
    pub(super) fn name(&mut self, naming: Option<Naming>) {
        self.naming = naming;
    }

    /// The field goes and the list takes the keys again. False while nothing is written there, or while the name is
    /// going to the disk. It takes the list itself, because Escape is heard inside the list's own update, and reading
    /// the list from the view there would end the program.
    pub(super) fn leave(list: &mut ListState<Self>, window: &mut Window, cx: &mut Context<ListState<Self>>) -> bool {
        if list.delegate().naming.as_ref().is_none_or(|naming| naming.saving) {
            return false;
        }
        let rows = list.delegate_mut();
        rows.name(None);
        rows.fill(cx).detach();
        Self::choose_again(list, window, cx);
        list.focus(window, cx);
        cx.notify();
        true
    }

    /// Why this name cannot be taken, by what the tree knows. The engine refuses the rest with its own reason.
    pub(super) fn why_not(&self, name: &str) -> Option<SharedString> {
        why_not(&self.tree, &self.naming.as_ref()?.what, name)
    }

    /// What stands against the name now, and where the field was drawn in the window.
    pub(super) fn said(&self) -> Option<(SharedString, Bounds<Pixels>)> {
        let why = self.naming.as_ref()?.why.clone()?;
        let spot = self.spot.get();
        (spot.size.height > px(0.)).then_some((why, spot))
    }

    /// The field in the row of the tree, with the reason below it.
    pub(super) fn field(&self, cx: &mut Context<ListState<Self>>) -> Option<impl IntoElement + use<>> {
        let naming = self.naming.as_ref()?;
        let depth = match &naming.what {
            What::New { .. } if self.filtered() => 0,
            What::New { within, .. } if within.is_empty() => 0,
            What::New { within, .. } => within.matches('/').count() + 1,
            What::Rename { path } => path.matches('/').count(),
        };
        let quiet = cx.theme().muted_foreground;
        let icon = match &naming.what {
            What::New { folder: true, .. } => Icon::new(IconName::ChevronRight),
            What::New { .. } => Icon::new(gpui_kit::assets::IconName::File),
            What::Rename { path } => self.icon_of(path),
        };
        let field = Input::new(&naming.input)
            .appearance(false)
            // Its own padding would push the name to the right of where it stood in the row.
            .px_0()
            .text_size(theme::BODY)
            .aria_label("Name")
            .disabled(naming.saving);
        // The thin ring of the other fields of the app. It lies over the row, so the name does not move for it, and
        // inside it, which cuts off what stands out: the field is higher than the row.
        let ring = div()
            .id("name-ring")
            .test_support()
            .absolute()
            .top(theme::TIGHT / 2.)
            .bottom(theme::TIGHT / 2.)
            .left(-theme::TIGHT)
            .right(-theme::TIGHT)
            .rounded(theme::SURFACE_RADIUS - theme::TIGHT)
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().ring);
        let spot = self.spot.clone();
        let within = h_flex()
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .gap(theme::CLOSE)
            // A row of the list is cut off at its own edges, so the list draws the reason where the field stood.
            .on_prepaint(move |bounds, _, _| spot.set(bounds))
            .child(ring)
            .child(icon.with_size(theme::SMALL_ICON).flex_none().text_color(quiet))
            .child(div().flex_1().min_w_0().child(field));
        let row = h_flex().w_full().min_w_0().h(theme::FILE_ROW).pl(theme::APART * depth as f32).child(within);
        let whole = div()
            .id("name-row")
            .test_support()
            .relative()
            .w_full()
            .px(theme::CLOSE)
            .key_context("Editing")
            .on_action(cx.listener(|list, _: &StopEditing, window, cx| {
                if !Rows::leave(list, window, cx) {
                    cx.propagate();
                }
            }))
            .child(row);
        Some(whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::Shared;
    use crate::ui::links::Rich;
    use crate::ui::transcript::Transcript;
    // The kit has a `test` of its own.
    use core::prelude::v1::test;
    use gpui_kit::{KeyBinding, ListAlignment, TestAppContext, VisualTestContext, px};

    fn tree() -> Tree {
        let paths = ["src/cart.rs", "README.md"].map(String::from).to_vec();
        Tree::new(paths, Vec::new(), Vec::new())
    }

    #[test]
    fn a_name_that_is_taken_or_not_possible_says_so() {
        let new = What::New { within: "src".into(), folder: false };
        let says = |what: &What, name: &str| why_not(&tree(), what, name).map(|why| why.to_string());
        assert_eq!(says(&new, ""), None, "the person may still be writing");
        assert_eq!(says(&new, "basket.rs"), None);
        assert_eq!(says(&new, "cart.rs").as_deref(), Some("There is already something with that name."));
        // The same file for a file system that is blind to upper and lower case.
        assert_eq!(says(&new, "CART.RS").as_deref(), Some("There is already something with that name."));
        for name in ["a/b.rs", "a/", "deep/new/a.rs"] {
            assert_eq!(says(&new, name), None, "{name}: the folders on the way are made");
        }
        for name in ["/a.rs", "a//b.rs", "a/../b.rs", "a/./b.rs", "a/.. /b.rs", "/"] {
            assert_eq!(says(&new, name).as_deref(), Some("This is no name."), "{name}");
        }
        assert_eq!(says(&new, "a/.GIT/hooks").as_deref(), Some("This is git's own folder."));
        assert!(says(&new, r"a\b.rs").is_some_and(|why| why.starts_with(r"A name cannot have \")));
        assert!(says(&new, "cart.rs/b.rs").is_some_and(|why| why.contains("src/cart.rs” is a file")));
        assert_eq!(says(&new, ".git.").as_deref(), Some("This is git's own folder."));
        assert_eq!(says(&new, "..").as_deref(), Some("This is no name."));
        let rename = What::Rename { path: "src/cart.rs".into() };
        assert_eq!(says(&rename, "cart.rs"), None, "its own name is no name that is taken");
        assert_eq!(says(&rename, "Cart.rs"), None, "only the letters change");
        assert!(says(&rename, "a/b.rs").is_some_and(|why| why.starts_with("A name cannot have /")));
        let root = What::New { within: String::new(), folder: true };
        assert_eq!(says(&root, "README.md").as_deref(), Some("There is already something with that name."));
        assert_eq!(says(&root, "docs"), None);
    }

    /// The field hears Escape inside the list's own update, where reading the list from the view ended the program.
    #[gpui_kit::test]
    fn the_field_says_why_a_name_fails_and_escape_leaves_it(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-escape-{}", std::process::id()));
        let shared = Shared::made_up(root.join("data"), cx);
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "made up\n").unwrap();
        std::fs::write(folder.join("plan.txt"), "made up\n").unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
            cx.bind_keys([KeyBinding::new("escape", StopEditing, Some("Editing"))]);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        view.update_in(cx, |view, window, cx| {
            view.width = px(900.); // It is measured with the next frame, which never comes in a test.
            view.show(Some(super::super::Root::Here(folder.clone())), "made-up-session", window, cx);
            view.refresh(window, cx);
        });
        cx.run_until_parked();
        let named = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| view.list.0.read(cx).delegate().naming.is_some())
        };
        view.update_in(cx, |view, window, cx| {
            // The made-up session is in no record, so nothing says that this device cannot write.
            view.cannot_write = None;
            view.begin(What::Rename { path: "notes.txt".into() }, window, cx);
        });
        cx.run_until_parked();
        assert!(named(cx), "the name stands in the row of the tree");
        let said = |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.list.0.read(cx).delegate().said());
        assert!(said(cx).is_none(), "its own name is no name that is taken");
        view.update(cx, |view, cx| {
            let input = view.list.0.read(cx).delegate().naming.as_ref().map(|naming| naming.input.clone());
            // The whole name, so that what is typed stands there alone.
            input.unwrap().update(cx, |input, cx| input.set_selected_range(0.."notes.txt".len(), cx));
        });
        cx.simulate_input("plan.txt");
        cx.run_until_parked();
        let (why, spot) = said(cx).expect("the reason and where the field stood");
        assert_eq!(why.to_string(), "There is already something with that name.");
        assert!(spot.size.width > px(0.), "the list draws it over the rows from there");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!named(cx), "Escape leaves the field");
        assert!(folder.join("notes.txt").is_file(), "and nothing was written");
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    /// Part C moves the text; the tree has to ask it to, before the file opens under its new name.
    #[gpui_kit::test]
    fn what_was_typed_into_a_file_follows_the_new_name(cx: &mut TestAppContext) {
        let root = std::env::temp_dir().join(format!("agentmind-followed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "made up\n").unwrap();
        let shared = Shared::made_up(root.join("data"), cx);
        // The made-up session `session:a` works in that folder, so the engine hands its file to the editor.
        let store = agentmind::store::Store::open(&root.join("data/graph.db")).unwrap();
        let mut shop = folder.to_string_lossy().replace('\\', "/");
        shop[..1].make_ascii_lowercase(); // As the reader writes a path on Windows: `c:/app`.
        let sql = "INSERT INTO source(path, offset, session, cwd, title, custom_title) \
                   VALUES ('/none/a.jsonl', 0, 'a', ?1, '', 0)";
        store.conn.execute(sql, [shop]).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        let at = super::super::Root::Here(folder.clone());
        view.update_in(cx, |view, window, cx| {
            view.show(Some(at.clone()), "session:a", window, cx);
            view.refresh(window, cx);
            view.edit_path("notes.txt".into(), window, cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|_, cx| edit::find(&at, "notes.txt", cx)).is_some(), "the file is being changed");
        // What the engine answers for the session of a test, without the disk: the name was written.
        view.update_in(cx, |view, window, cx| {
            view.named(What::Rename { path: "notes.txt".into() }, "plan.txt".into(), Ok(()), window, cx);
        });
        cx.run_until_parked();
        assert!(cx.update(|_, cx| edit::find(&at, "plan.txt", cx)).is_some(), "and under its new name");
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    /// A row of the list is cut off at its own edges: the ring stands inside it, so that all four of its edges are seen.
    #[gpui_kit::test]
    fn the_ring_of_the_field_is_whole_inside_its_row(cx: &mut TestAppContext) {
        use gpui_kit::test::TestWindowExt as _;
        let root = std::env::temp_dir().join(format!("agentmind-ring-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("shop");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "made up\n").unwrap();
        let shared = Shared::made_up(root.join("data"), cx);
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let rich = Rich::new(cx);
            let talk = cx.new(|cx| Transcript::new(shared.clone(), rich, ListAlignment::Top, cx));
            FilesView::new(shared, talk, window, cx)
        });
        view.update_in(cx, |view, window, cx| {
            view.width = px(900.); // It is measured with the next frame, which never comes in a test.
            view.show(Some(super::super::Root::Here(folder.clone())), "made-up-session", window, cx);
            view.refresh(window, cx);
        });
        cx.run_until_parked();
        view.update_in(cx, |view, window, cx| {
            view.cannot_write = None;
            view.begin(What::Rename { path: "notes.txt".into() }, window, cx);
        });
        cx.run_until_parked();
        let (ring, row) = cx.update(|window, cx| {
            window.render_frame(cx);
            (window.find("name-ring").bounds(), window.find("name-row").bounds())
        });
        assert_eq!(row.size.height, theme::FILE_ROW);
        assert!(ring.top() > row.top() && ring.bottom() < row.bottom(), "{ring:?} in {row:?}");
        assert_eq!(ring.center().y, row.center().y, "the name stays in the middle of the row");
        let _ = std::fs::remove_dir_all(root); // Windows does not delete an open file.
    }

    #[test]
    fn the_path_follows_the_folder_that_the_name_is_written_in() {
        assert_eq!(What::New { within: "src".into(), folder: false }.path("a.rs"), "src/a.rs");
        assert_eq!(What::New { within: String::new(), folder: true }.path("docs"), "docs");
        assert_eq!(What::Rename { path: "src/ui/a.rs".into() }.path("b.rs"), "src/ui/b.rs");
        assert_eq!(What::Rename { path: "a.rs".into() }.path("b.rs"), "b.rs");
    }
}
