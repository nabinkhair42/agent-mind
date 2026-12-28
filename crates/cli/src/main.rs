use agentmind::ingest::Agent;
use agentmind::store::{self, Store};
use agentmind::{accounts, mcp};
use agentmind_engine::Folders;
use agentmind_engine::app::{App, only_nearby};
use agentmind_messaging as messaging;
use std::path::Path;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const HELP: &str = "agentmind: a shared knowledge graph for your coding agents

  agentmind run                       do all the work of the app without its window
  agentmind team                      list the other computers of your team
  agentmind invite                    like run, and make an invite for one other computer
  agentmind join <invite>             like run, and join the team that made the invite
  agentmind remove <computer>         remove a computer from the team for good, by its name or id
  agentmind scan                      update the graph once
  agentmind recent [project] [hours]  what agents worked on lately (default: 24 hours)
  agentmind search <words>            search every session
  agentmind sessions [words]          find a session by its name or words from it (default: the newest)
  agentmind read <session> [messages] what is known about a session now, and its last messages: free
  agentmind ask <session> <question>  ask a session: it answers itself, or else a copy of it or the graph does within
                                      two minutes, and its own answer comes later by itself
  agentmind tell <session> <text>     give a session work or news, which gets a number: for a question use ask,
                                      because one in tell is answered late or never. You hear by itself what came of it
  agentmind tell --quiet <session> <text>  the same without that
  agentmind reply <ask:57> <text>     write in an exchange of your session: an answer, a question back, how far it is
  agentmind read <ask:57>             how far a question or work is, and what both said
  agentmind log [session]             what AgentMind did for your sessions, and what came of it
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
    if ![
        "run",
        "invite",
        "join",
        "team",
        "remove",
        "scan",
        "recent",
        "search",
        "sessions",
        "read",
        "ask",
        "tell",
        "reply",
        "log",
        "mcp",
        "claude-follow",
        "claude-answer",
        "claude-next",
        "claude-done",
        "claude-ended",
        "claude-window",
        "claude-limits",
    ]
    .contains(&command)
    {
        println!("{HELP}");
        return Ok(());
    }
    let folders = Folders::find()?;
    let words = args[1..].join(" ");
    // An invite only works while its computer runs, and a new member has everything only after a while.
    if ["run", "invite", "join"].contains(&command) {
        return work(folders, command, &words);
    }
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
    // One runs beside each open Claude Code session, so it opens no graph.
    if command == "claude-follow" {
        return Ok(messaging::claude_follow(&folders.data, arg(1), std::io::stdout().lock())?);
    }
    if command == "claude-answer" {
        return Ok(messaging::wait_for_answer(&folders.data, arg(1), arg(2), arg(3).is_empty())?);
    }
    let mut store = Store::open(&folders.graph())?;

    match command {
        "scan" => scan(&folders, &mut store)?,
        "team" => team(&store)?,
        "remove" => remove(&mut store, &words)?,
        "recent" => {
            let hours = if arg(2).is_empty() { 24 } else { arg(2).parse().map_err(|_| "hours must be a number")? };
            println!("{}", store.recent(arg(1), hours)?)
        }
        "search" => println!("{}", store.search(&words, "")?),
        "sessions" => println!(
            "{}\n\n{}",
            mcp::QUOTES,
            store.find(&words, &mcp::asker().unwrap_or_default(), &messaging::in_shell())?
        ),
        "read" => read(&store, &args[1..])?,
        "ask" => {
            let question = args.get(2..).unwrap_or_default().join(" ");
            let me = mcp::asker();
            let homes = folders.homes();
            print!("{}", messaging::ask_session(&store, &homes, me.as_deref(), arg(1), &question, &messaging::COMMAND)?)
        }
        "tell" => {
            let to = 1 + usize::from(["--notify", "--quiet"].contains(&arg(1)));
            let text = args.get(to + 1..).unwrap_or_default().join(" ");
            println!("{}", tell(&store, &folders, mcp::asker().as_deref(), arg(to), &text, arg(1) != "--quiet")?)
        }
        "reply" => {
            let words = args.get(2..).unwrap_or_default().join(" ");
            println!("{}", messaging::reply(&store, &folders.homes(), mcp::asker().as_deref(), arg(1), &words)?)
        }
        "log" => log(&store, &words)?,
        // The Claude Code plugin in crates/messaging/claude-mod calls these five, and the two above.
        "claude-next" => print!("{}", messaging::claude_next(&store, arg(1), arg(2) == "busy")?.unwrap_or_default()),
        "claude-done" => {
            let id = arg(1).parse().map_err(|_| "the message id must be a number")?;
            print!("{}", if messaging::claude_done(&store, id, arg(2), arg(3))? { "wait" } else { "" })
        }
        "claude-ended" => messaging::claude_ended(&store, arg(1), arg(2))?,
        "claude-window" => messaging::claude_window(&store, arg(1), arg(2).parse()?)?,
        "claude-limits" => {
            // Claude Code gives its own folder to what it starts.
            let folder = accounts::variable(Agent::Claude).and_then(std::env::var_os);
            agentmind::usage::claude_limits(&mut store.conn, folder.as_deref().map(Path::new), &args[1..])?
        }
        _ => {
            let act = |name: &str, args: &mcp::Value, me: Option<&str>| {
                act(&folders, name, args, me).map_err(|e| e.to_string())
            };
            mcp::serve(&store, &messaging::in_shell(), &act, std::io::stdin().lock(), std::io::stdout())?
        }
    }
    Ok(())
}

fn work(folders: Folders, command: &str, words: &str) -> Res<()> {
    let (stop, stopped) = std::sync::mpsc::channel();
    let give_way = stop.clone();
    ctrlc::set_handler(move || stop.send(()).unwrap_or_default())?;
    let team = Store::open(&folders.graph())?.peers()?;
    let engine = App::open(folders)?;
    engine.start(|| {});
    engine.renew_claude_mods();
    // It has no window to show, so an AgentMind that is not newer waits.
    engine.on_start(move |newer| newer && give_way.send(()).is_ok());
    match command {
        "invite" => {
            let invite = engine.invite()?;
            println!("{invite}");
            if let Some(limit) = only_nearby(&invite) {
                eprintln!("agentmind: {limit}");
            }
            eprintln!("agentmind: use this invite on one other computer within ten minutes: agentmind join <invite>");
        }
        "join" => match engine.join(words)? {
            name if team.iter().any(|peer| peer.name == name) => {
                eprintln!("agentmind: found {name} again, which is in your team already")
            }
            name => eprintln!("agentmind: joined the team of {name}"),
        },
        _ => {}
    }
    eprintln!("agentmind: running. Press Ctrl+C to stop.");
    stopped.recv()?;
    eprintln!("agentmind: stopping");
    engine.stop();
    Ok(())
}

fn scan(folders: &Folders, store: &mut Store) -> Res<()> {
    let (mut ingester, mut updated) = (folders.reader(), 0);
    let db = folders.opencode.join("opencode.db");
    match agentmind::opencode::read(&mut ingester, store, &db) {
        Ok(changed) => updated += changed as u32,
        Err(e) => eprintln!("agentmind: skipped {}: {e}", db.display()),
    }
    for (agent, path) in folders.transcripts() {
        match ingester.file(store, agent, &path) {
            Ok(changed) => updated += changed as u32,
            Err(e) => eprintln!("agentmind: skipped {}: {e}", path.display()),
        }
    }
    eprintln!("agentmind: updated {updated} sessions");
    Ok(())
}

fn team(store: &Store) -> Res<()> {
    let peers = store.peers()?;
    if peers.is_empty() {
        println!("No other computer is in your team. Start one with: agentmind invite");
    }
    for peer in peers {
        let synced = if peer.synced_at.is_empty() { "never" } else { &peer.synced_at };
        let refused =
            if store.refused_by(&peer.id)? { "  no longer knows this computer: ask for a new invite" } else { "" };
        println!("{}  {}  last synced: {synced}{refused}", &peer.id[..8], peer.name);
    }
    Ok(())
}

/// Works beside a running engine too, which looks at the list again for every connection.
fn remove(store: &mut Store, name: &str) -> Res<()> {
    let peers = store.peers()?;
    let mut found = peers.iter().filter(|p| p.name == name || name.len() >= 8 && p.id.starts_with(name));
    let (Some(peer), None) = (found.next(), found.next()) else {
        return Err("name one computer as agentmind team lists it, by its name or its id".into());
    };
    store.update_team(&[], std::slice::from_ref(&peer.id))?;
    eprintln!("agentmind: removed {}. It keeps what it already has.", peer.name);
    Ok(())
}

fn read(store: &Store, args: &[String]) -> Res<()> {
    // A name can have several words, and a number behind it says how many messages.
    let (name, messages) = match args
        .split_last()
        .map(|(last, name)| (name.join(" "), last.parse().ok().filter(|n| (1..=200).contains(n))))
    {
        Some((name, Some(messages))) if !name.is_empty() => (name, Some(messages)),
        _ => (args.join(" "), None),
    };
    println!(
        "{}\n\n{}",
        mcp::QUOTES,
        store.read(&name, messages, &mcp::asker().unwrap_or_default(), &messaging::in_shell())?
    );
    Ok(())
}

/// The tools that write to a session. Each has the graph open for itself, because one can wait while others go on.
fn act(folders: &Folders, name: &str, args: &mcp::Value, me: Option<&str>) -> Res<String> {
    let store = Store::open(&folders.graph())?;
    let text = |key| mcp::text(args, key, true);
    Ok(match name {
        mcp::ASK => {
            messaging::ask_session(&store, &folders.homes(), me, text("session")?, text("question")?, &messaging::TOOL)?
        }
        mcp::TELL => tell(&store, folders, me, text("session")?, text("work")?, args["quiet"] != true)?,
        _ => messaging::reply(&store, &folders.homes(), me, text("exchange")?, text("words")?)?,
    })
}

/// The newest last, because the end is what stays on screen.
fn log(store: &Store, session: &str) -> Res<()> {
    let node = if session.is_empty() { None } else { Some(store.meant(session, "")??) };
    let bare = node.as_deref().map(|node| node.trim_start_matches("session:"));
    for event in messaging::events(store, bare, 0)?.iter().rev() {
        let title = store
            .about(&format!("session:{}", event.session))?
            // In one line, and nothing that steers a terminal.
            .map(|(_, title, _)| title.replace(|c: char| c.is_control(), " "));
        let why = if event.why.is_empty() { String::new() } else { format!(" ({})", event.why) };
        println!("{}  {}{why}", event.at, event.line(title.as_deref()));
    }
    Ok(())
}

fn tell(store: &Store, folders: &Folders, me: Option<&str>, session: &str, text: &str, back: bool) -> Res<String> {
    let folder = std::env::current_dir()?.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (number, node) = messaging::tell(store, &folders.homes(), me, &folder, session, text, back)?;
    let title = store.about(&node)?.unwrap_or_default().1;
    Ok(format!(
        "{}\n\nTold {node}:\n{}{}",
        mcp::QUOTES,
        store::quote(&format!("title: {title}")),
        store.tell_begins(number, &messaging::in_shell())?
    ))
}
