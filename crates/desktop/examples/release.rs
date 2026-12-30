//! Makes the signed list of versions. packaging/README.md, "Releasing a new version", says how to use it.
//!
//! release <key file>                                      prints the public half of the key
//! release <key file> <version> <address> <package>...     prints the list, for packages that will be below that address

use agentmind_desktop::update::{Built, list, notes, public};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let key = std::fs::read(args.first().ok_or("name the file with the key")?)?;
    let key: [u8; 32] = key.try_into().map_err(|_| "the key must have 32 bytes")?;
    let [_, version, address, files @ ..] = &args[..] else {
        println!("{}", public(&key));
        return Ok(());
    };
    let mut packages = Vec::new();
    for file in files {
        // AgentMind-0.2.0-macos-aarch64.tar.gz is for "macos-aarch64".
        let name =
            std::path::Path::new(file).file_name().and_then(|name| name.to_str()).ok_or("a package has no name")?;
        let system = name.strip_prefix(&format!("AgentMind-{version}-")).and_then(|rest| rest.strip_suffix(".tar.gz"));
        let system = system.ok_or(format!("{name} is no package of {version}"))?;
        packages.push(Built {
            name: system.to_string(),
            url: format!("{address}/{name}"),
            bytes: std::fs::read(file)?,
        });
    }
    print!("{}", list(&key, version, notes(), &packages));
    Ok(())
}
