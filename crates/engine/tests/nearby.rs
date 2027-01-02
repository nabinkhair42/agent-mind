//! What the window calls to connect two computers on one network. It sends small messages to everyone on the network, so it
//! runs only on demand: `cargo test -p agentmind-engine --test nearby -- --ignored --nocapture`

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind_engine::app::{App, HERE, Looking, Over, Step};
use agentmind_engine::{Folders, Network};
use iroh::endpoint::{PortmapperConfig, presets};
use iroh::{Endpoint, RelayMode};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn open(root: &Path, name: &str) -> App {
    let folder = |part: &str| root.join(name).join(part);
    let folders = Folders {
        data: folder("data"),
        home: folder("home"),
        claude: folder("claude"),
        codex: folder("codex"),
        opencode: folder("opencode"),
        opencode_state: folder("opencode-state"),
        copilot: folder("copilot"),
        gemini: folder("gemini"),
        kiro: folder("kiro"),
        cursor: folder("cursor"),
        grok: folder("grok"),
        cline: folder("cline"),
        cursor_editor: folder("cursor-editor"),
        vscode: folder("vscode"),
        documents: folder("documents"),
    };
    std::fs::create_dir_all(&folders.data).unwrap();
    let network: Network = Arc::new(|port| {
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        (builder.clear_ip_transports().bind_addr(("127.0.0.1", port)).unwrap(), RelayMode::Disabled)
    });
    let app = App::open_on(folders, network).unwrap();
    app.start(|| {});
    app.set_name(name).unwrap();
    app
}

fn until(what: &str, right: impl Fn() -> bool) {
    let begun = Instant::now();
    while !right() {
        assert!(begun.elapsed() < Duration::from_secs(20), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{:>8.2} s  {what}", begun.elapsed().as_secs_f32());
}

fn row(look: &Looking, name: &str) -> Option<String> {
    look.now().found.into_iter().find(|row| row.name == name).map(|row| row.id)
}

#[test]
#[ignore = "sends messages to everyone on the network"]
fn two_engines_find_and_join_each_other() {
    let root = std::env::temp_dir().join(format!("agentmind-nearby-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    // SAFETY: this is the only test in this program, and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        for name in [
            "PATH",
            "SHELL",
            "HOME",
            "USERPROFILE",
            "APPDATA",
            "LOCALAPPDATA",
            "AGENTMIND_HOME",
            "CLAUDE_CONFIG_DIR",
            "CODEX_HOME",
            "COPILOT_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_STATE_HOME",
            "KIRO_HOME",
            "GROK_HOME",
        ] {
            std::env::set_var(name, root.join("home"));
        }
        std::env::remove_var("CODEX_INSTALL_DIR");
    }
    let (ana, ben) = (open(&root, "Test ana 2026"), open(&root, "Test ben"));
    assert_eq!(ana.nearby_name().unwrap(), "Test ana ####");
    let (at_ana, at_ben) = (ana.look_nearby().unwrap(), ben.look_nearby().unwrap());
    until("both see each other", || row(&at_ana, "Test ben").is_some() && row(&at_ben, "Test ana ####").is_some());
    at_ana.connect(&row(&at_ana, "Test ben").unwrap());
    until("one asks for a code", || matches!(at_ana.now().step, Step::Typing { .. }));
    let Step::Showing { code, .. } = at_ben.now().step else { panic!("the other one shows none") };
    at_ana.code(&code);
    until("both are connected", || {
        matches!((at_ana.now().step, at_ben.now().step), (Step::Connected { .. }, Step::Connected { .. }))
    });
    let other = |app: &App| app.computers().into_iter().find(|c| c.id != HERE).map(|c| c.name);
    until("both list each other", || {
        other(&ana).as_deref() == Some("Test ben") && other(&ben).as_deref() == Some("Test ana 2026")
    });
    drop((ana, at_ben));
    until("it says so when the engine ended", || matches!(at_ana.now().over, Some(Over::Broken(_))));
    drop(ben);
    let _ = std::fs::remove_dir_all(&root);
}
