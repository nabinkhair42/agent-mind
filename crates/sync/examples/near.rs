//! Tries on a real network what "Look for computers" does, without a window and with nobody in it: one of two computers
//! runs `near ana`, the other one `near ben call`. The first one prints a code, and the other one
//! asks for it. They print how long each step took.
//!
//! Everything it keeps is made up, in a temporary folder.

use agentmind::store::Store;
use agentmind_sync::{Network, Res, Step, Team, set_name};
use iroh::RelayMode;
use iroh::endpoint::{Endpoint, PortmapperConfig, presets};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, rest @ ..] = &args[..] else { return Err("near <name> [call]".into()) };
    let calls = rest.iter().any(|arg| arg == "call");
    let folder = std::env::temp_dir().join(format!("agentmind-near-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let store = Store::open(&folder.join("graph.db"))?;
    store.conn.execute_batch(&format!(
        "INSERT OR REPLACE INTO meta VALUES ('secret_rules', '{}')",
        agentmind::secrets::RULES
    ))?;
    set_name(&store, name)?;
    // No public server.
    let network: Network = Arc::new(|port| {
        let builder = Endpoint::builder(presets::Minimal).portmapper_config(PortmapperConfig::Disabled);
        (builder.bind_addr((std::net::Ipv4Addr::UNSPECIFIED, port)).expect("a valid address"), RelayMode::Disabled)
    });
    let team = Team::open(&folder, Arc::new(Mutex::new(store)), (), network);
    let running = tokio::spawn(team.clone().run());
    let (look, begun, mut last) = (team.look_nearby().await?, Instant::now(), None);
    let done = loop {
        let now = look.now();
        if last.as_ref() != Some(&now) {
            println!(
                "{:>6.2} s  {:?}  sees {:?}  {:?}",
                begun.elapsed().as_secs_f32(),
                now.step,
                now.found.iter().map(|row| &row.name).collect::<Vec<_>>(),
                now.over
            );
        }
        match &now.step {
            Step::Looking => match now.found.first() {
                Some(row) if calls => look.connect(&row.id),
                _ => {}
            },
            Step::Typing { .. } if last.as_ref().is_none_or(|last| last.step != now.step) => {
                println!("The code that the other computer shows:");
                let mut code = String::new();
                std::io::stdin().read_line(&mut code)?;
                look.code(&code);
            }
            Step::Connected { .. } => break true,
            Step::Failed(_) => break false,
            _ => {}
        }
        if begun.elapsed() > Duration::from_secs(60) {
            break false;
        }
        last = Some(now);
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    tokio::time::sleep(Duration::from_secs(3)).await;
    println!(
        "{:>6.2} s  the team: {:?}",
        begun.elapsed().as_secs_f32(),
        team.computers().await?.iter().map(|near| (&near.peer.name, &near.link)).collect::<Vec<_>>()
    );
    team.close().await;
    running.await?;
    std::fs::remove_dir_all(&folder)?;
    if done { Ok(()) } else { Err("they did not connect".into()) }
}
