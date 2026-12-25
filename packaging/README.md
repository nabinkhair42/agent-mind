# Packaging AgentMind

These scripts turn the finished programs into something a person can install and open with a double click. Each package holds the window, the `agentmind` command, the Claude Code mod and all license texts.

| System | Make it | Result |
|---|---|---|
| macOS | `packaging/macos/build.sh` | disk image with `AgentMind.app`, and the package for updates |
| Linux | `packaging/linux/build.sh` | `.deb` for Debian and Ubuntu |
| Windows | `packaging/windows/build.ps1` | installer |
| Windows, for a test, made on a Mac | `packaging/windows/on-mac.sh <folder of llvm-mingw>` | zip, and the package for updates |

Results go to the folder `macos`, `linux` or `windows` inside `target`, or inside `CARGO_TARGET_DIR` when that is set. The first three must run on their own system. The Linux script needs `dpkg-dev`, for `dpkg-shlibdeps`; the Windows script needs PowerShell 7.4 and Inno Setup.

Before a release, and whenever `Cargo.lock` changes, run `packaging/licenses.sh`. It needs one tool: `cargo install cargo-about --locked --features cli`. It stops when a dependency brings a license that is not in `about.toml`.

`on-mac.sh` needs [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) and none of Microsoft's build tools, so nobody has to accept their license. The window library compiles its shaders with one of those tools. `windows/shaders-at-start.patch` changes a copy of that library, so that Windows compiles them when the app starts. When `Cargo.lock` brings another version of `gpui_renderer_d3d11`, the script stops, and the patch needs a look.

## Releasing a new version

The version stands in one place: `version` below `[workspace.package]` in `Cargo.toml`. The programs, `Info.plist`, the details of the Windows program and the names of all packages take it from there.

1. Change it, and run `cargo update --workspace`, because the scripts want a `Cargo.lock` that fits.
2. Build the packages with the scripts above, on their systems. Besides what a person installs, `build.sh` and `on-mac.sh` make `AgentMind-<version>-<system>-<processor>.tar.gz`. That is what a running AgentMind downloads. `build.ps1` does not make one yet.
3. Make the signed list. The address is the folder on the server where the packages will lie:
   `cargo run --release -p agentmind-desktop --example release -- <key file> <version> <address> <packages for updates> > versions`
4. Put the packages on the server first, and `versions` last. A running AgentMind looks 20 seconds after it starts and then every 6 hours.

A computer takes a version only when it is newer. So a bad release is repaired with a higher number, never by going back.

### Before the first release with updates

`LIST` and `KEY` in `crates/desktop/src/update.rs` are empty, so AgentMind asks nobody. Two steps switch it on:

1. Make the key on a computer that is safe: `head -c 32 /dev/urandom > agentmind.key`. Never put it into the repository or on the server. Keep a second copy elsewhere: without it, no update can be sent any more. `cargo run --example release -p agentmind-desktop -- agentmind.key` prints the public half. Put that into `KEY`.
2. Put the https address of `versions` into `LIST`.

People who have an AgentMind from before that install one more package by hand.

### Installing over an old one

Drag the app to Applications, or run the installer. A newer AgentMind that starts asks the running one to end, and takes its place. An older one never does that. Finder does not replace an app that runs; quit it first. If it was replaced in another way, the running one notices that when it comes to the front, and offers a restart. The 0.1.0 packages from before 25 December 2026 know nothing of this: quit them by hand, and the new one, which waits, goes on by itself.

An installer that a person starts can put an older version in place of a newer one. That works, because both can read the same data.

### What "signed ad hoc" means for updates

An update is checked with our own key, so it works without a certificate from Apple or Microsoft. But a Mac knows an app that is signed ad hoc only by its exact contents. After each update it can treat it as another app, and ask again for permissions that a person gave, such as for the local network or a folder. An app named by a Developer ID keeps them. A file that AgentMind downloads itself does not get the mark of a download, so the warning of the first install does not come again.

## Where the command is

The Claude Code mod and MCP settings store the full path of `agentmind`, so it must stay the same after an update.

| System | Command | Mod |
|---|---|---|
| macOS | `/Applications/AgentMind.app/Contents/MacOS/agentmind` | `/Applications/AgentMind.app/Contents/Resources/claude-mod` |
| Linux | `/usr/bin/agentmind` | `/usr/share/agentmind/claude-mod` |
| Windows | `%LOCALAPPDATA%\Programs\AgentMind\agentmind.exe` | `%LOCALAPPDATA%\Programs\AgentMind\claude-mod` |

On macOS the path is right only after the app is moved to Applications. Do not store the path of an app that still runs from the disk image or from Downloads.

## Why these formats

- **Linux: `.deb`.** An [AppImage](https://docs.appimage.org/reference/architecture.html) runs from a temporary folder, so the path of `agentmind` would not last. The `.deb` needs only tools that Debian already has, and it names the system libraries it needs. Other systems, such as Fedora, are not covered yet.
- **Windows: [Inno Setup](https://jrsoftware.org/isinfo.php).** It is one short file, installs without an administrator, and may be used free of charge. [MSIX](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes) installs into a folder named after the full package name, which includes the version, and must be signed. [WiX 7](https://docs.firegiant.com/wix/osmf/) asks for a fee from projects that earn money.

## The window of the Mac disk image

`packaging/macos/image/` holds what Finder shows when the image is opened: `background.tiff`, drawn in `background.svg`, and `DS_Store`, which has the size of the window, the places of the two icons and the name of the picture. Both are stored finished, as Firefox and Chromium do it, so a build needs no more tools. They fit only a volume named `AgentMind`.

- **Another picture:** turn the SVG into a PNG of 600 x 400 and one of 1200 x 800 at 144 dpi with `sips`, and join them with `tiffutil -cathidpicheck`.
- **Other places:** make an image with [dmgbuild](https://github.com/dmgbuild/dmgbuild) (window 600 x 400, icons of 96, centres at 160,156 and 440,156, all bars off) and take its `.DS_Store`.

## Check

`packaging/macos/check.sh <disk image>` installs the app in a temporary folder, opens it like Finder does, waits for the window, waits until the app has asked a stand-in agent, quits it the way the Dock does, and checks that a graph was written. It uses empty data folders and stand-in agents, and fails if a real `claude` or `codex` is on Finder's short `PATH`.

When you test by hand, know that `open` passes your terminal's environment to the app, including `PATH`. Finder does not. The script clears it.

Two things only a person can check, because they need the window's close button and the script uses no screen scripting: close the window and see in the Dock that AgentMind still runs, then click it in the Dock and see the window come back.

## Status

On 25 December 2026, on macOS 27.3 (Apple silicon), `build.sh` made the disk image from commit ab3d552 and `check.sh` passed on it: the window showed 0.3 seconds after launch, and Quit ended the app. Nobody has closed and reopened the window of the packaged app yet. `on-mac.sh` made the zip for Windows. In Wine, that app starts, compiles its shaders and creates its window, but Wine on a Mac cannot show it. `packaging/linux/build.sh` and `build.ps1` were read, but have not run on their systems. There is no real signature.

Since then the Windows program also carries its name and version, which `crates/desktop/build.rs` writes. That and the packages for updates were not built for Windows yet.

## Icon

The mark is two sessions that overlap, with what they both know in the part they share. `crates/desktop/icons/agentmind.svg` is the mark alone, in one color. The files here were made from it and are put into the packages:

| System | File |
|---|---|
| macOS | `icon/agentmind.icns`, 16 to 1024 pixels, with the margin that macOS expects |
| Windows | `icon/agentmind.ico`, 16 to 256 pixels |
| Linux | `icon/agentmind.svg` and `icon/agentmind.png`, 512 pixels |

macOS 26 and later can also show a light, a dark and a tinted version. That needs a file from Apple's [Icon Composer](https://developer.apple.com/design/human-interface-guidelines/app-icons), which does not exist yet. On Windows, `crates/desktop/build.rs` puts the icon into the program file too; it was not seen in a real taskbar. The Mac package has it.

## Signing a release

Today the Mac app is signed "ad hoc", which means only that it was not changed since it was built. It names no maker. Prices were read on the linked pages on 24 December 2026.

| System | Without it, people see | What is needed | Cost |
|---|---|---|---|
| macOS | A refusal. They must open System Settings, Privacy & Security, and choose [Open Anyway](https://support.apple.com/en-us/102445) | [Apple Developer Program](https://developer.apple.com/programs/whats-included/) | 99 USD a year |
| Windows | A strong SmartScreen warning | [One of the options below](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options) | free to about 300 USD a year |
| Linux | Nothing for a downloaded `.deb` | Nothing. An own package repository would need a GPG key, which is free | free |

### macOS

1. Enroll [as a person or as an organization](https://developer.apple.com/support/enrollment/). A person's legal name is shown as the maker. An organization needs a legal entity, a D-U-N-S number and a website.
2. Create a "Developer ID Application" certificate.
3. Choose the final app id in `Info.plist`. Changing it later resets the permissions people gave.
4. In `build.sh`, replace `--sign -` with the name of the certificate and add `--timestamp`. The hardened runtime that Apple asks for is already on.
5. Sign the disk image the same way.
6. Send the disk image to Apple with `xcrun notarytool submit --wait`, then attach the answer with `xcrun stapler staple`. [Only the outermost file](https://developer.apple.com/documentation/xcode/packaging-mac-software-for-distribution) has to be sent. [Apple's rules](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution).

### Windows

| Option | Cost | Who can use it |
|---|---|---|
| [SignPath Foundation](https://signpath.org/terms.html) | free | open source projects that already have a release, are built automatically from their repository, and publish a signing policy |
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/faq) | about 10 USD a month, with a paid Azure account | people in the USA and Canada; organizations there, in the EU and in the UK |
| OV certificate from a certificate company | 150 to 300 USD a year | everywhere; the key must be on a hardware token or in the company's cloud |
| Microsoft Store, as MSIX | free | everywhere, but it needs a second package format |

Except in the Store, new files can still show a warning until enough people have downloaded them. The more expensive EV certificate no longer avoids that. Sign both programs and the installer. Inno Setup does it with its [`SignTool`](https://jrsoftware.org/ishelp/topic_setup_signtool.htm) setting.

SignPath fits this project best once the repository is public and a first release exists.

## Licenses

Nothing found stops AgentMind from being under the MIT License. No dependency is under the GPL alone. This is a technical check, not legal advice.

- **Notices must be shipped.** Nearly every license asks for it. `THIRD-PARTY-LICENSES.html` holds them, and every package includes it, Rust's own notice for its standard library, and the two font licenses.
- **`option-ext` (all systems) is under MPL-2.0.** That is fine beside MIT. Its source must stay available, which the link in the notice file does. Changes to its own files would have to be published.
- **A KDE interface description in `wayland-protocols-plasma` (Linux only) is under LGPL-2.1.** GPUI uses code generated from it for blurred windows. The notice file includes the license text.
- **FreeType, when it is built into the Linux program, asks to be named.** The notice file does that.
- **`self_cell` and `r-efi` offer a choice** of licenses. We use Apache-2.0 or MIT, not the GPL or LGPL.
- **Agent logos are trademarks of their owners.** The notice file says that they did not make or endorse AgentMind.
