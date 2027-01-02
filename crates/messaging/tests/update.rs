//! The update of an agent against stand-ins: copies of this program as `codex` in npm's folder, and as `npm`, which
//! writes down what it was asked and what version the stand-in Codex has next.

#![expect(clippy::unwrap_used, reason = "a test ends where something fails")]

use agentmind_messaging::{Agent, HowToUpdate, UpdateStep, how_to_update, update_agent};
use std::path::PathBuf;
use std::{env, fs};

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let fake = || PathBuf::from(env::var("FAKE").unwrap());
    match env::current_exe().unwrap().file_stem().unwrap().to_str().unwrap() {
        "codex" => println!("codex-cli {}", fs::read_to_string(fake().join("version")).unwrap()),
        "npm" => {
            fs::write(fake().join("npm-args"), args.join(" ")).unwrap();
            if fake().join("refuse").exists() {
                eprintln!("npm error code EACCES");
                std::process::exit(243);
            }
            fs::write(fake().join("version"), "0.180.0").unwrap();
            // A real update replaces files, and the version of a program is asked again only when they changed.
            let package = fake().join("home/.npm-global/lib/node_modules/@openai/codex/bin");
            fs::write(package.join("updated"), "0.180.0").unwrap();
        }
        _ if args.iter().any(|a| a == "--list") => println!("an_update_runs_the_command_of_its_place: test"),
        _ => an_update_runs_the_command_of_its_place(),
    }
}

#[cfg(unix)]
fn an_update_runs_the_command_of_its_place() {
    let root = env::temp_dir().join(format!("agentmind-update-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (home, bin) = (root.join("home"), root.join("bin"));
    let package = home.join(".npm-global/lib/node_modules/@openai/codex/bin");
    fs::create_dir_all(&package).unwrap();
    fs::create_dir_all(&bin).unwrap();
    let me = env::current_exe().unwrap();
    fs::copy(&me, package.join("codex")).unwrap();
    fs::copy(&me, bin.join("npm")).unwrap();
    std::os::unix::fs::symlink(package.join("codex"), bin.join("codex")).unwrap();
    fs::write(root.join("version"), "0.146.1").unwrap();
    // SAFETY: this is the only test in this program and no thread is running yet.
    #[expect(unsafe_code, reason = "no safe way to change what the agents are found by")]
    unsafe {
        env::set_var("FAKE", &root);
        env::set_var("HOME", &home);
        for name in ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "CODEX_HOME", "CLAUDE_CONFIG_DIR"] {
            env::remove_var(name);
        }
        env::set_var("PATH", &bin); // So a real agent or npm can never be found.
        env::set_var("SHELL", bin.join("none"));
    }

    assert_eq!(how_to_update(Agent::Codex), HowToUpdate::Runs(UpdateStep::Npm("@openai/codex")));
    assert_eq!(update_agent(Agent::Codex).unwrap().version, "0.180.0");
    assert_eq!(fs::read_to_string(root.join("npm-args")).unwrap(), "install -g @openai/codex@latest");

    fs::write(root.join("version"), "0.146.1").unwrap();
    fs::write(root.join("refuse"), "").unwrap();
    let failed = update_agent(Agent::Codex).unwrap_err();
    assert!(failed.why.contains("administrator"), "{}", failed.why);
    assert_eq!(failed.command.as_deref(), Some("npm install -g @openai/codex@latest"));
    assert!(failed.said.contains("EACCES"));

    // Claude Code is nowhere here, so nothing runs.
    fs::remove_file(root.join("npm-args")).unwrap();
    assert!(update_agent(Agent::Claude).is_err());
    assert!(!root.join("npm-args").exists());
    fs::remove_dir_all(&root).unwrap();
    println!("an_update_runs_the_command_of_its_place: ok");
}

/// npm's `.cmd` cannot be a copy of this program.
#[cfg(windows)]
fn an_update_runs_the_command_of_its_place() {
    println!("an_update_runs_the_command_of_its_place: not on Windows");
}
