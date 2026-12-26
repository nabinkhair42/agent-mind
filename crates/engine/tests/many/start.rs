//! Starts computer.rs, which needs Unix. The containers have it, and Windows only has to build this.

#[cfg(unix)]
#[expect(clippy::unwrap_used, reason = "a test ends where something fails")]
#[path = "computer.rs"]
mod computer;

fn main() {
    #[cfg(unix)]
    computer::main();
    #[cfg(not(unix))]
    eprintln!("computer: this runs on macOS and Linux only");
}
