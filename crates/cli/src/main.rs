use agentmind::{ingest, mcp, store};
use agentmind_messaging as messaging;
use std::path::{Path, PathBuf};
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "agentmind: a shared knowledge graph for your coding agents

  agentmind watch                     keep the graph up to date in the background
  agentmind scan                      update the graph once
  agentmind recent [project] [hours]  what agents worked on lately (default: 24 hours)
  agentmind search <words>            search every session
  agentmind mcp                       run as an MCP server for an agent

The graph is stored in ~/.agentmind. Set AGENTMIND_HOME to change that.";

fn main() {
    if let Err(e) = run() {
        eprintln!("agentmind: {e}");
        std::process::exit(1);
    }
}

fn run() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = args.first().map(String::as_str).unwrap_or("help");
    if !["watch", "scan", "recent", "search", "mcp", "claude-next", "claude-done"].contains(&command) {
        println!("{HELP}");
        return Ok(());
    }
    let home = std::env::home_dir().ok_or("cannot find your home folder")?;
    let folder = |var: &str, default: &str| std::env::var_os(var).map_or_else(|| home.join(default), PathBuf::from);
    let data = folder("AGENTMIND_HOME", ".agentmind");
    create_private(&data)?;
    let mut store = store::Store::open(&data.join("graph.db"))?;
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();

    match command {
        "watch" | "scan" => {
            let (claude, codex) = (folder("CLAUDE_CONFIG_DIR", ".claude"), folder("CODEX_HOME", ".codex"));
            let mut ingester = ingest::Ingester::new();
            loop {
                let mut updated = 0;
                for (agent, path) in ingest::transcripts(&claude, &codex) {
                    match ingester.file(&mut store, agent, &path) {
                        Ok(changed) => updated += changed as u32,
                        Err(e) => eprintln!("agentmind: skipped {}: {e}", path.display()),
                    }
                }
                if updated > 0 || command == "scan" {
                    eprintln!("agentmind: updated {updated} sessions");
                }
                if command == "scan" {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        }
        "recent" => {
            let hours = if arg(2).is_empty() { 24 } else { arg(2).parse().map_err(|_| "hours must be a number")? };
            println!("{}", store.recent(arg(1), hours)?)
        }
        "search" => println!("{}", store.search(&args[1..].join(" "), "")?),
        // The Claude Code plugin in crates/messaging/claude-mod calls these two.
        "claude-next" => print!("{}", messaging::claude_next(&store, arg(1))?.unwrap_or_default()),
        "claude-done" => {
            let id = arg(1).parse().map_err(|_| "the message id must be a number")?;
            print!("{}", if messaging::claude_done(&store, id, arg(2), arg(3))? { "wait" } else { "" })
        }
        _ => mcp::serve(&store, std::io::stdin().lock(), std::io::stdout().lock())?,
    }
    Ok(())
}

/// The graph holds conversations, so only this user may open the folder.
fn create_private(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(())
}
