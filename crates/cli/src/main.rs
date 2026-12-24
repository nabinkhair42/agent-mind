use agentmind::{ingest, mcp, store};
use agentmind_engine::{Folders, app::App};
use agentmind_messaging as messaging;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "agentmind: a shared knowledge graph for your coding agents

  agentmind run                       do all the work of the app without its window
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
    if !["run", "scan", "recent", "search", "mcp", "claude-next", "claude-done"].contains(&command) {
        println!("{HELP}");
        return Ok(());
    }
    let folders = Folders::find()?;
    if command == "run" {
        let (stop, stopped) = std::sync::mpsc::channel();
        ctrlc::set_handler(move || stop.send(()).unwrap_or_default())?;
        let engine = App::open(folders)?;
        engine.start(|| {});
        eprintln!("agentmind: running. Press Ctrl+C to stop.");
        stopped.recv()?;
        eprintln!("agentmind: stopping");
        engine.stop();
        return Ok(());
    }
    let mut store = store::Store::open(&folders.graph())?;
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();

    match command {
        "scan" => {
            let (mut ingester, mut updated) = (ingest::Ingester::new(), 0);
            for (agent, path) in ingest::transcripts(&folders.claude, &folders.codex) {
                match ingester.file(&mut store, agent, &path) {
                    Ok(changed) => updated += changed as u32,
                    Err(e) => eprintln!("agentmind: skipped {}: {e}", path.display()),
                }
            }
            eprintln!("agentmind: updated {updated} sessions");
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
