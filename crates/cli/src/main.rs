use agentmind::ingest::Agent;
use agentmind::ingest::session_of;
use agentmind::models::Choice;
use agentmind::store::{self, Act, Store};
use agentmind::{accounts, mcp};
use agentmind_engine::app::{App, WHOLE, only_nearby};
use agentmind_engine::{Folders, import};
use agentmind_messaging::{self as messaging, Caller, Wanted};
use std::path::Path;
use std::time::Duration;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// For what a control room wants of a session: below the 60 seconds that Codex gives a tool.
const LIMIT: Duration = Duration::from_secs(45);
/// For a click of the person, as long as a tool may wait. A command waits twice as long.
const ASKED: Duration = Duration::from_secs(45);

const HELP: &str = "agentmind: a shared knowledge graph for your coding agents

  agentmind run                       do all the work of the app without its window
  agentmind team                      list the other computers of your team
  agentmind invite                    like run, and make an invite for one other computer
  agentmind join <invite>             like run, and join the team that made the invite
  agentmind remove <computer>         remove a computer from the team for good, by its name or id
  agentmind scan                      update the graph once, with the agents chosen in the window
  agentmind recent [project] [hours]  what agents worked on lately (default: 24 hours)
  agentmind search <words>            search every session
  agentmind sessions [words]          find a session by its name or words from it (default: the newest)
  agentmind read <session> [messages] what is known about a session now, and its last messages: free
  agentmind ask <session> <question>  ask a session: it answers itself, or else a copy of it or the graph does within
                                      two minutes, and its own answer comes later by itself
  agentmind tell <session> <text>     give a session work or news, which gets a number: for a question use ask,
                                      because one in tell is answered late or never. You hear by itself what came of it
  agentmind tell --quiet <session> <text>  the same without that. A control room can also give --mode, --model and
                                      --effort, each with its value, before the session
  agentmind tell --from <tell:42> <session> <text>  give that work again to another session, with what was done so far
  agentmind tasks                     all work that your session gave, with its state and last words: free
  agentmind reply <ask:57> <text>     write in an exchange of your session: an answer, a question back, how far it is
  agentmind read <ask:57>             how far a question or work is, and what both said
  agentmind start [options] <task>    begin a new session. It asks first unless your person already allowed that start
                                      or your control room can start it. Options use the last choice when left out
                                      --provider, --account, --model, --effort, --mode, --folder or --project,
                                      --worktree <name>, --device
  agentmind mode <session> <mode>     only a control room can change a mode, model or effort, or stop a turn
  agentmind model <session> <model> [effort]
  agentmind model <session> --effort <effort>   keep the current model
  agentmind stop <session>            stop the turn that it works on
  agentmind archive <session>         put away a finished session that yours began or leads: nothing is deleted
  agentmind wish <words>              put an idea on the wish list of your session: it starts after your person allowed it
  agentmind wishes [project]          the wish list of your session, or of all sessions of a project, the next one first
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
        "tasks",
        "reply",
        "start",
        "mode",
        "model",
        "stop",
        "archive",
        "wish",
        "wishes",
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
    let (me, key) = (mcp::asker(), std::env::var(messaging::RUN).ok());
    let folder =
        std::env::current_dir().ok().and_then(|folder| Some(folder.file_name()?.to_string_lossy().into_owned()));
    let folder = folder.unwrap_or_default();
    let caller = Caller { session: me.as_deref(), folder: &folder, key: key.as_deref(), waits: 2 * ASKED };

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
            let homes = folders.homes();
            print!("{}", messaging::ask_session(&store, &homes, &caller, arg(1), &question, &messaging::COMMAND)?)
        }
        "tell" => {
            let (mut at, mut back, mut choice, mut from) = (1, true, Choice::default(), String::new());
            loop {
                let value = || Some(arg(at + 1).to_string());
                at += match arg(at) {
                    "--notify" => 1,
                    "--quiet" => {
                        back = false;
                        1
                    }
                    "--mode" => {
                        choice.mode = value();
                        2
                    }
                    "--from" => {
                        from = arg(at + 1).into();
                        2
                    }
                    "--model" => {
                        choice.model = value();
                        2
                    }
                    "--effort" => {
                        choice.effort = value();
                        2
                    }
                    _ => break,
                };
            }
            let text = args.get(at + 1..).unwrap_or_default().join(" ");
            let text = handed(&store, &caller, &text, &from)?;
            println!("{}", tell(&store, &folders, &caller, arg(at), &text, back, &choice)?)
        }
        "tasks" => {
            println!("{}\n\n{}", mcp::QUOTES, store.tasks(me.as_deref().unwrap_or_default(), &messaging::in_shell())?)
        }
        "start" => {
            let (mut at, mut wanted) = (1, Wanted::default());
            while let Some(option) = arg(at).strip_prefix("--") {
                let place = wants(&mut wanted, option).ok_or(format!("start knows no option --{option}"))?;
                *place = Some(arg(at + 1).to_string()).filter(|value| !value.is_empty());
                at += 2;
            }
            wanted.task = args.get(at..).unwrap_or_default().join(" ");
            println!("{}", messaging::start_session(&store, &caller, &wanted)?)
        }
        "mode" | "model" | "stop" => {
            let effort = Some(arg(3).to_string()).filter(|effort| !effort.is_empty());
            let act = match command {
                "stop" => Act::Stop,
                _ if arg(2).is_empty() => {
                    return Err(format!("name the {command}, as in: agentmind {command} <session> <{command}>").into());
                }
                "mode" => Act::Mode(args[2..].join(" ")),
                _ => model_change(arg(2), effort).ok_or("Give an effort after --effort.")?,
            };
            println!("{}", messaging::direct(&store, &caller, arg(1), &act, LIMIT)?)
        }
        "archive" => println!("{}", messaging::archive(&store, &caller, &words, LIMIT)?),
        "reply" => {
            let words = args.get(2..).unwrap_or_default().join(" ");
            println!("{}", messaging::reply_with(&store, &folders.homes(), &caller, arg(1), &words)?)
        }
        "wish" => println!("{}", store.wish_of_agent(&words, me.as_deref().unwrap_or_default())?),
        "wishes" => println!("{}\n\n{}", mcp::QUOTES, store.read_wishes(me.as_deref().unwrap_or_default(), &words)?),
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
            // Nobody else knows this one, so a yes of the person is for this server alone.
            let key = key.map_or_else(messaging::fresh, Ok)?;
            let act = |name: &str, args: &mcp::Value, me: Option<&str>| {
                let caller = Caller { session: me, folder: &folder, key: Some(&key), waits: ASKED };
                act(&folders, name, args, &caller).map_err(|e| e.to_string())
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
    let engine = std::sync::Arc::new(App::open(folders)?);
    engine.on_archive();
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
            eprintln!("agentmind: {WHOLE}");
        }
        "join" => match engine.join(words)? {
            name if team.iter().any(|peer| peer.name == name) => {
                eprintln!("agentmind: found {name} again, which is in your team already")
            }
            name => eprintln!("agentmind: joined the team of {name}. {WHOLE}"),
        },
        _ => {}
    }
    eprintln!("agentmind: running. Press Ctrl+C to stop.");
    stopped.recv()?;
    eprintln!("agentmind: stopping");
    engine.stop();
    Ok(())
}

/// Only the agents that the person said yes to in the window, and the sessions that they began or went on with there.
fn scan(folders: &Folders, store: &mut Store) -> Res<()> {
    if import::asks(&store.conn)? == Some(import::Ask::First) {
        eprintln!(
            "agentmind: nothing was read. Open AgentMind and choose which agents it may read, or later in Settings, Import."
        );
        return Ok(());
    }
    let files = folders.transcripts();
    let found: Vec<Agent> = folders.found(&files).into_iter().map(|(agent, _)| agent).collect();
    let (allowed, ours) = (import::allowed(&store.conn, &found)?, messaging::begun_here(store)?);
    let (mut ingester, mut updated) = (folders.reader(), 0);
    let db = folders.opencode.join("opencode.db");
    // shortcut: OpenCode's sessions that were begun in AgentMind are read only by the app while it is off.
    match allowed.contains(&Agent::OpenCode).then(|| agentmind::opencode::read(&mut ingester, store, &db)) {
        Some(Ok(changed)) => updated += changed as u32,
        Some(Err(e)) => eprintln!("agentmind: skipped {}: {e}", db.display()),
        None => {}
    }
    let wanted = |(agent, path): &(Agent, std::path::PathBuf)| {
        allowed.contains(agent) || ours.contains(&session_of(*agent, path))
    };
    for (agent, path) in files.into_iter().filter(wanted) {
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
fn act(folders: &Folders, name: &str, args: &mcp::Value, caller: &Caller) -> Res<String> {
    let store = Store::open(&folders.graph())?;
    let text = |key| mcp::text(args, key, true);
    Ok(match name {
        mcp::ASK => messaging::ask_session(
            &store,
            &folders.homes(),
            caller,
            text("session")?,
            text("question")?,
            &messaging::TOOL,
        )?,
        mcp::TELL => {
            let back = args["quiet"] != true;
            let from = mcp::text(args, "from", false)?;
            let work = handed(&store, caller, text("work")?, from)?;
            tell(&store, folders, caller, text("session")?, &work, back, &chosen(args)?)?
        }
        mcp::START => {
            let mut wanted = Wanted { task: text("task")?.into(), ..Wanted::default() };
            for option in OPTIONS {
                let value = mcp::text(args, option, false)?;
                if let Some(place) = wants(&mut wanted, option).filter(|_| !value.is_empty()) {
                    *place = Some(value.into());
                }
            }
            messaging::start_session(&store, caller, &wanted)?
        }
        mcp::STOP => messaging::direct(&store, caller, text("session")?, &Act::Stop, LIMIT)?,
        mcp::ARCHIVE => messaging::archive(&store, caller, text("session")?, LIMIT)?,
        mcp::CHANGE => {
            let Choice { mode, model, effort } = chosen(args)?;
            let change = model_change(model.as_deref().unwrap_or_default(), effort);
            let acts = mode.map(Act::Mode).into_iter().chain(change);
            let to = text("session")?;
            let done: Vec<_> = acts
                .map(|act| messaging::direct(&store, caller, to, &act, LIMIT / 2).unwrap_or_else(|e| e.to_string()))
                .collect();
            if done.is_empty() {
                return Err("Name a mode, a model or an effort.".into());
            }
            done.join("\n")
        }
        _ => messaging::reply_with(&store, &folders.homes(), caller, text("exchange")?, text("words")?)?,
    })
}

const OPTIONS: [&str; 9] =
    ["provider", "account", "model", "effort", "mode", "folder", "project", "worktree", "device"];

fn wants<'a>(wanted: &'a mut Wanted, option: &str) -> Option<&'a mut Option<String>> {
    Some(match option {
        "provider" => &mut wanted.provider,
        "account" => &mut wanted.account,
        "model" => &mut wanted.model,
        "effort" => &mut wanted.effort,
        "mode" => &mut wanted.mode,
        "folder" => &mut wanted.folder,
        "project" => &mut wanted.project,
        "worktree" => &mut wanted.worktree,
        "device" => &mut wanted.device,
        _ => return None,
    })
}

fn model_change(model: &str, effort: Option<String>) -> Option<Act> {
    let model = if model == "--effort" { "" } else { model };
    (!model.is_empty() || effort.is_some()).then(|| Act::Model(model.into(), effort))
}

#[test]
fn an_effort_alone_keeps_the_model_in_the_command_and_the_tool() {
    let high = Some("high".to_string());
    for model in ["--effort", ""] {
        assert_eq!(model_change(model, high.clone()), Some(Act::Model(String::new(), high.clone())));
        assert_eq!(model_change(model, None), None);
    }
    assert_eq!(model_change("small", high.clone()), Some(Act::Model("small".into(), high)));
}

fn chosen(args: &mcp::Value) -> Res<Choice> {
    let one = |key| mcp::text(args, key, false).map(|text| Some(text.to_string()).filter(|text| !text.is_empty()));
    Ok(Choice { mode: one("mode")?, model: one("model")?, effort: one("effort")? })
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

/// The words, and what was done so far in the work `from` that another session began, such as `tell:42`.
fn handed(store: &Store, caller: &Caller, text: &str, from: &str) -> Res<String> {
    Ok(match from {
        "" => text.into(),
        from => format!("{text}\n\n{}", store.task_so_far(from, caller.session.unwrap_or_default())??),
    })
}

fn tell(
    store: &Store,
    folders: &Folders,
    caller: &Caller,
    session: &str,
    text: &str,
    back: bool,
    choice: &Choice,
) -> Res<String> {
    let (number, node) = messaging::tell_with(store, &folders.homes(), caller, session, text, back, choice)?;
    let title = store.about(&node)?.unwrap_or_default().1;
    Ok(format!(
        "{}\n\nTold {node}:\n{}{}",
        mcp::QUOTES,
        store::quote(&format!("title: {title}")),
        store.tell_begins(number, &messaging::in_shell())?
    ))
}
