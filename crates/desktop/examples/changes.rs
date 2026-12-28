//! The changes panel alone, with a made-up project in a temporary folder.
//!
//! `cargo run -p agentmind-desktop --example changes [project|huge|empty|lost|no-git|gone|elsewhere] [still]`

#![expect(clippy::unwrap_used, reason = "it is only for trying things out")]
#![expect(dead_code, unused_imports, reason = "the panel needs only a part of each file")]

#[path = "../src/changes_view/mod.rs"]
mod changes_view;
#[path = "../src/ui/icons.rs"]
mod icons;
#[path = "../src/ui/panel.rs"]
mod panel;
#[path = "../src/ui/parts/mod.rs"]
mod parts;
#[path = "../src/ui/popup/mod.rs"]
mod popup;
#[path = "../src/ui/secret.rs"]
mod secret;
#[path = "../src/theme/mod.rs"]
mod theme;
mod ui {
    pub(crate) use crate::{StopEditing, panel, parts, popup, secret};
}

use agentmind::store::{Store, put_edge, put_node};
use agentmind_desktop::app::App as Backend;
use agentmind_desktop::layout::{Layout, Look};
use agentmind_engine::Folders;
use changes_view::{Changes, Of, Place, Source};
use gpui_kit::*;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

// `parts` names their keys.
actions!(changes, [Back, StopEditing]);

fn main() {
    let case = std::env::args().nth(1).unwrap_or("project".into());
    let root = std::env::temp_dir().join(format!("agentmind-changes-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    println!("{}", root.display());
    let (project, data) = (root.join("project"), root.join("data"));
    std::fs::create_dir_all(&project).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let source = make(&case, &project, &data);
    // Its commits are known, but git finds nothing of them.
    let lost = case == "lost";
    // It is not started, so it reads no sessions and asks no agents.
    let backend = Arc::new(
        Backend::open(Folders { data, claude: root.clone(), codex: root.clone(), ..Default::default() }).unwrap(),
    );
    gpui_kit::application().with_assets(icons::Icons).run(move |cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        theme::show(Look::System, None, cx);
        changes_view::bind_keys(cx);
        #[cfg(feature = "frame-times")]
        frame_times(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.on_app_quit(move |_| {
            let _ = std::fs::remove_dir_all(&root);
            async {}
        })
        .detach();
        let bounds = WindowBounds::centered(None, size(px(600.), px(800.)), cx);
        let options = WindowOptions { window_bounds: Some(bounds), ..Default::default() };
        let open = move |window: &mut Window, cx: &mut App| {
            let panel = cx.new(|cx| {
                let edited = ["cart.rs".to_string()];
                let mut panel = Changes::new(backend, Layout::default(), window, cx);
                panel.remember(if lost { &edited } else { &[] }, lost, cx);
                panel.show(source, window, cx);
                panel
            });
            panel.focus_handle(cx).focus(window, cx);
            #[cfg(feature = "frame-times")]
            cx.observe(&panel, |_, _| println!("changed {:.1}", since_start())).detach();
            // The session view does this whenever the session has done something. A second argument stops it.
            if std::env::args().nth(2).is_some() {
                return panel;
            }
            let refreshed = panel.downgrade();
            window
                .spawn(cx, async move |cx| {
                    loop {
                        cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                        if refreshed.update_in(cx, |panel, window, cx| panel.refresh(window, cx)).is_err() {
                            return;
                        }
                    }
                })
                .detach();
            panel
        };
        gpui_kit::open_window(options, cx, open).detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// Prints when the panel changed, when each frame was drawn and how long that took, all in milliseconds.
#[cfg(feature = "frame-times")]
fn frame_times(cx: &mut App) {
    use gpui_kit::profiler::{FrameEvent, FrameTimingCollector};
    since_start();
    gpui_kit::profiler::set_trace_enabled(true);
    let mut frames = FrameTimingCollector::new();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            for event in frames.collect_unseen() {
                if let FrameEvent::Draw(draw) = event {
                    let at = since_start() - draw.draw_end.elapsed().as_secs_f64() * 1000.;
                    println!("frame {at:.1} {:.2}", draw.draw_duration().as_secs_f64() * 1000.);
                }
            }
        }
    })
    .detach();
}

#[cfg(feature = "frame-times")]
fn since_start() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64() * 1000.
}

fn make(case: &str, root: &Path, data: &Path) -> Source {
    let (mut folder, mut edited) = (root.to_path_buf(), Vec::new());
    let mut source = Source { of: Of::Session("session:made-up".into()), place: Place::Here, commit: None };
    match case {
        "gone" => folder = root.join("gone"),
        "elsewhere" => {
            source.place =
                Place::Elsewhere { why: "Studio Mac is not connected.".into(), reconnect: Some("made up".into()) }
        }
        "no-git" => {}
        "huge" => {
            git(root, &["init", "-q", "-b", "main"]);
            let files: Vec<_> = (0..499)
                .map(|n| (format!("crates/part_{:02}/src/module_{n:03}.rs", n % 40), 100))
                .chain([("src/table.rs".into(), 40_000)])
                .collect();
            files.iter().for_each(|(path, lines)| put(root, path, many_lines(*lines, 1)));
            commit(root, "Start the shop");
            files.iter().for_each(|(path, lines)| put(root, path, many_lines(*lines, 2)));
            edited = files.into_iter().map(|(path, _)| path).collect();
        }
        _ => {
            git(root, &["init", "-q", "-b", "main"]);
            before(root);
            commit(root, "Start the shop");
            if case != "empty" && case != "lost" {
                git(root, &["checkout", "-q", "-b", "cents"]);
                put(root, "src/cart/total.rs", in_cents());
                commit(root, "Count money in cents");
                put(root, "README.md", "# Shop\n\nPrices are whole cents.\n");
                commit(root, "Explain why prices are whole numbers");
                edited = after(root);
            }
        }
    }
    remember(data, &folder, &edited);
    source
}

/// What the engine knows of the session.
fn remember(data: &Path, folder: &Path, edited: &[String]) {
    let mut store = Store::open(&data.join("graph.db")).unwrap();
    let tx = store.conn.transaction().unwrap();
    let row =
        "INSERT INTO source(path, offset, session, cwd, title, custom_title) VALUES ('', 0, 'made-up', ?1, '', 0)";
    tx.execute(row, [folder.to_str().unwrap()]).unwrap();
    for file in edited {
        put_node(&tx, file, "file", file, "", "").unwrap();
        put_edge(&tx, "session:made-up", "edited", file, "").unwrap();
    }
    tx.commit().unwrap();
}

fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Made Up", "-c", "user.email=made@up.invalid", "-c", "commit.gpgsign=false"])
        .args(args)
        .envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().into()
}

fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

fn put(root: &Path, path: &str, text: impl AsRef<[u8]>) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

const LONG: &str =
    "packages/storefront/src/components/checkout/payment/methods/card/validation/expiry-date-and-security-code.test.ts";

/// Every third line differs between two versions.
fn many_lines(count: u32, version: u32) -> String {
    let line = |n: u32| {
        let value = if n.is_multiple_of(3) { n * version } else { n };
        format!(
            "    pub fn step_{n}(&self, input: &str) -> Option<u32> {{ self.steps.get(input).map(|s| s + {value}) }}\n"
        )
    };
    (0..count).map(line).collect()
}

fn before(root: &Path) {
    put(
        root,
        "src/cart/total.rs",
        in_cents().replace("/// In cents.\n", "").replace("u64", "f64").replace("cents()", "0"),
    );
    put(
        root,
        "src/cart/old_rounding.rs",
        "/// Rounds half up.\npub fn round(value: f64) -> f64 {\n    (value * 100.0).round() / 100.0\n}\n",
    );
    put(root, "src/lib.rs", "pub mod cart;\n\nmod prices;\nmod stock;\nmod people;\n\npub use prices::Price;\n");
    put(
        root,
        "src/prices.rs",
        "pub struct Price(pub f64);\n\nimpl Price {\n    pub fn free() -> Self {\n        Self(0.0)\n    }\n}\n",
    );
    put(root, "src/generated.rs", many_lines(7_500, 1));
    put(root, "assets/logo.png", b"\x89PNG\x00\x01");
    put(root, "config/shop.toml", "name = \"Shop\"\ntimeout = 30\npassword = \"\"\n");
    put(root, "README.md", "# Shop\n");
    put(root, "deploy/run.sh", "export PORT=80\nserve --port $PORT\n");
    put(root, "deploy/short.pem", key(3, &[]));
    put(root, "deploy/long.pem", key(40, &[]));
    put(root, LONG, "test('expiry date', () => {\n  expect(valid('12/30')).toBe(true);\n});\n");
}

fn after(root: &Path) -> Vec<String> {
    put(root, "src/cart/total.rs", TOTAL);
    std::fs::remove_file(root.join("src/cart/old_rounding.rs")).unwrap();
    put(root, "src/cart/discount.rs", DISCOUNT);
    git(root, &["mv", "src/prices.rs", "src/cents.rs"]);
    put(root, "src/lib.rs", "pub mod cart;\n\nmod cents;\nmod stock;\nmod people;\n\npub use cents::Price;\n");
    put(root, "src/generated.rs", many_lines(7_500, 2));
    put(root, "assets/logo.png", b"\x89PNG\x00\x02");
    put(
        root,
        "config/shop.toml",
        "name = \"Shop\"\ntimeout = 60\npassword = \"made-up-value-1234\"\nregion = \"eu\"\n",
    );
    put(
        root,
        "deploy/run.sh",
        "export PORT=80\nexport API_KEY=made-up-value-1234 # for the bank\nserve --port $PORT --password=made-up-value-5678\n",
    );
    put(root, "deploy/short.pem", key(3, &[1]));
    put(root, "deploy/long.pem", key(40, &[1, 20, 38]));
    put(root, "notes/empty.md", "");
    put(
        root,
        "notes/tricks.txt",
        "\u{1b}[2J looks empty\nuser\u{202e}nimda\u{202c} reads backwards\nring\u{7}the bell\n\ttabs stay tabs\n",
    );
    put(
        root,
        LONG,
        "test('expiry date', () => {\n  expect(valid('12/30')).toBe(true);\n  expect(valid('13/30')).toBe(false);\n});\n",
    );
    #[cfg(unix)]
    std::fs::set_permissions(root.join("src/lib.rs"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mine = "README.md src/cart/total.rs src/cart/old_rounding.rs src/cart/discount.rs src/cents.rs src/lib.rs src/generated.rs \
        assets/logo.png config/shop.toml deploy/run.sh deploy/short.pem deploy/long.pem notes/empty.md notes/tricks.txt";
    mine.split_whitespace().chain([LONG]).map(String::from).collect()
}

/// Not a key: the lines only have the shape of one. `new` replaces the line at each of these places.
fn key(lines: usize, new: &[usize]) -> String {
    let line = |n| format!("MADEUP{}{n:02}\n", if new.contains(&n) { "new" } else { "old" }.repeat(18));
    format!("-----BEGIN PRIVATE KEY-----\n{}-----END PRIVATE KEY-----\n", (0..lines).map(line).collect::<String>())
}

/// The cart before discounts.
fn in_cents() -> String {
    let start = TOTAL.find("    #[test]\n    fn a_discount").unwrap();
    format!("{}}}\n", TOTAL[..start].trim_end().to_string() + "\n")
        .replace("crate::cents", "crate::prices")
        .replace("BTreeMap", "HashMap")
        .replace("use super::discount::Discount;\n\n", "")
        .replace("    discount: Option<Discount>,\n", "")
        .replace("        self.discount = None;\n", "")
        .replace(", after the discount", "")
        .replace("        self.discount.as_ref().map_or(total, |discount| discount.apply(total))\n", "        total\n")
}

const TOTAL: &str = r#"use crate::cents::Price;
use std::collections::BTreeMap;

use super::discount::Discount;

/// What one person wants to buy.
#[derive(Default)]
pub struct Cart {
    lines: BTreeMap<String, (Price, u32)>,
    discount: Option<Discount>,
}

impl Cart {
    pub fn add(&mut self, name: &str, price: Price, count: u32) {
        self.lines.insert(name.to_string(), (price, count));
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// In cents, after the discount.
    pub fn total(&self) -> u64 {
        let total = self.lines.values().map(|(price, count)| price.cents() * u64::from(*count)).sum();
        self.discount.as_ref().map_or(total, |discount| discount.apply(total))
    }

    pub fn clear(&mut self) {
        self.lines.clear();
        self.discount = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_cart_costs_nothing() {
        assert_eq!(Cart::default().total(), 0);
    }

    #[test]
    fn a_discount_never_makes_the_total_negative() {
        let cart = Cart { discount: Some(Discount::Amount(500)), ..Cart::default() };
        assert_eq!(cart.total(), 0);
    }
}
"#;

const DISCOUNT: &str = r#"/// Takes money off a cart.
pub enum Discount {
    Percent(u8),
    /// In cents.
    Amount(u64),
}

impl Discount {
    pub fn apply(&self, total: u64) -> u64 {
        match self {
            Self::Percent(percent) => total - total * u64::from(*percent).min(100) / 100,
            Self::Amount(amount) => total.saturating_sub(*amount),
        }
    }
}
"#;
