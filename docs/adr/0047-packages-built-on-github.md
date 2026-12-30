# The packages are built on GitHub, and signed on the owner's computer

One version means five builds, and the owner's laptop gets too hot (31 December 2026, issue 84). Since then `.github/workflows/packages.yml` builds the ten packages, started by hand, and `packaging/release.sh` only downloads them, checks them, signs the list and makes the draft.

## How it works

- **The workflow knows no key and no secret.** It has only `contents: read`. Whoever has the key [can send a program to every AgentMind](0009-updates.md), and a secret of an action can be read by every change to a workflow that runs with it.
- **The same scripts as before, on the same kind of computer:** `macos/build.sh` and `check.sh` on a Mac, `windows/on-mac.sh` on a Mac with llvm-mingw, and `linux/in-container.sh` in its Ubuntu 22.04 container on GitHub's computers for both processors. So a person who updates from 0.8.9 gets the same names, the same files and the same kind of program.
- **The signing is a crate of its own,** `crates/release`, with ed25519 and JSON and nothing of the window. The tests of `crates/desktop/src/update.rs` read the lists it makes.
- **What is signed is what the run made from `main`:** `release.sh` compares the files with the hashes of the run, and its commit with `origin/main`.

## Considered options

- **The key as a secret on GitHub, and the whole release there:** rejected by the owner (`packaging/README.md`).
- **`build.ps1` on a Windows computer of GitHub:** not for now. It builds with Microsoft's tools and compiles the shaders while building, so an update would bring another kind of program than 0.8.9 has, and it makes no package for updates. It has never run.
- **Signing with the `openssl` of macOS:** it is LibreSSL 3.3, which cannot sign with ed25519, and the list would have to be written as JSON in a shell script byte for byte.
