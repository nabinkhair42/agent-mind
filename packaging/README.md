# Packaging AgentMind

These scripts turn the finished programs into something a person can install and open with a double click. Each package holds the window, the `agentmind` command, the Claude Code mod and all license texts.

| System | Make it | Result |
|---|---|---|
| macOS | `packaging/macos/build.sh` | disk image with `AgentMind.app`, and the package for updates |
| Linux | `packaging/linux/build.sh` | `.deb` for Debian and Ubuntu, `.rpm` for Fedora and openSUSE, `.tar.gz` for all others |
| Linux, on any computer with Docker | `packaging/linux/in-container.sh <folder> [amd64 \| arm64]` | the same three |
| Windows | `packaging/windows/build.ps1` | installer |
| Windows, made on a Mac | `packaging/windows/on-mac.sh <folder of llvm-mingw>` | installer, and the package for updates |

Results go to the folder `macos`, `linux` or `windows` inside `target`, or inside `CARGO_TARGET_DIR` when that is set. Those for macOS, for Linux without Docker and for Windows without a Mac must run on their own system. The Linux script needs `dpkg-dev`, for `dpkg-shlibdeps`, and `rpm`; the Windows script needs PowerShell 7.4. Both ways to the Windows installer need [NSIS](https://nsis.sourceforge.io) 3, on a Mac from `brew install makensis`.

Each script first runs `packaging/licenses.sh`, which collects the licenses of everything inside the package. It needs one tool: `cargo install cargo-about --locked --features cli`. On Windows it also needs the `sh` of Git. It stops when a dependency brings a license that is not in `about.toml`.

`on-mac.sh` needs [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) and none of Microsoft's build tools, so nobody has to accept their license. The window library compiles its shaders with one of those tools. `windows/shaders-at-start.patch` changes a copy of that library, so that Windows compiles them when the app starts. When `Cargo.lock` brings another version of `gpui_renderer_d3d11`, the script stops, and the patch needs a look.

## Releasing a new version

The version stands in one place: `version` below `[workspace.package]` in `Cargo.toml`. The programs, `Info.plist`, the details of the Windows program and the names of all packages take it from there.

1. Change it, and run `cargo update --workspace`, because the scripts want a `Cargo.lock` that fits. Give the add-on the same version, in `crates/messaging/claude-mod/.claude-plugin/plugin.json`; a test fails until you do. Write what is new into `packaging/notes.md`, below a first line with the version; another test fails until that line fits. The window for updates, the signed list and the release all show this text.
2. Push `main`. Test it once on all three systems with `gh workflow run check.yml --ref main`; no push does that by itself. When it is green, start the workflow Packages (`.github/workflows/packages.yml`) for it, under Actions on GitHub. It runs the scripts above on their systems, for Windows `on-mac.sh` on a Mac as up to 0.8.9, and keeps the ten packages for seven days, with `SHA256SUMS` and their commit. A running AgentMind downloads two of them: `AgentMind-<version>-macos-aarch64.tar.gz` and `-windows-x86_64.tar.gz`. The workflow knows no key and no secret.
3. Run `packaging/release.sh <key file> <number of the run>` here. It compiles only the signing tool, `crates/release`. It downloads the packages and stops when one is missing or differs from the list of the run, when they come from another commit than `main`, or when one for updates or a `.tar.gz` lacks the key, is built for a test, or names the folder of who built it. Then it signs the list of the two for updates, with the notes, and makes a draft release, which only the maintainers see. It adds the disk image and the installer a second time without the version in their names, because the website links to them.
4. Look at the draft, then make it public with the command that the script prints. The packages and the list appear in the same moment. A running AgentMind looks 20 seconds after it starts and then every 6 hours.

A computer takes a version only when it is newer. So a bad release is repaired with a higher number, never by going back.

### The key

`KEY` in `crates/desktop/src/update.rs` is the public half of the owner's key. `cargo run -p agentmind-release -- agentmind.key` prints the public half of a key, and `release.sh` stops when the two do not fit. Never put the private half into the repository or on GitHub, also not as a secret of an action: whoever has it can send a program to every AgentMind. Keep a second copy elsewhere: without it, no update can be sent any more. A new one is made with `head -c 32 /dev/urandom > agentmind.key`, and then everybody installs one package by hand.

People who have 0.8.7 or older, which know no key, install one more package by hand. A fork with a private repository gets no updates this way, because its releases can be read only by people who are signed in.

### Trying an update

Build an old and a new version with `--features agentmind-desktop/driver`. Such an app never asks GitHub. `AGENTMIND_TEST_LIST` is the address of a list, also without https, and `AGENTMIND_TEST_KEY` the public half of a key made for the test. `release.sh` refuses packages of that kind.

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
| Linux, `.deb` and `.rpm` | `/usr/bin/agentmind` | `/usr/share/agentmind/claude-mod` |
| Linux, `.tar.gz` | `~/.local/bin/agentmind` | `~/.local/share/agentmind/claude-mod` |
| Windows | `%LOCALAPPDATA%\Programs\AgentMind\agentmind.exe` | `%LOCALAPPDATA%\Programs\AgentMind\claude-mod` |

On macOS the path is right only after the app is moved to Applications, and on Windows only for an app that the installer put there, with `uninstall.exe` beside it. AgentMind offers the add-on in no other place.

When Claude Code has the add-on of an AgentMind in another folder, or of an older version, the installed AgentMind moves it to itself when it starts (`move_mod` in `crates/messaging/src/agents/add_on.rs`). That covers a folder that was only unpacked and then deleted. It never adds the add-on for someone who does not have it. A session that AgentMind started in the background keeps the path it was started with.

## Why these formats

- **Linux: `.deb`, `.rpm` and `.tar.gz`.** An [AppImage](https://docs.appimage.org/reference/architecture.html) runs from a temporary folder, so the path of `agentmind` would not last. The `.deb` and the `.rpm` name the system libraries they need. The `.tar.gz` is for all other systems: its `install.sh` copies AgentMind into `~/.local` without root, says which libraries are missing, and takes it away again with `--remove`. A program runs only with the glibc it was built with or a newer one, so `in-container.sh` builds on Ubuntu 22.04, with glibc 2.35. That covers Ubuntu from 22.04, Debian from 12, current Fedora and openSUSE, and Arch. It leaves out RHEL 9 and its relatives, and systems with musl, such as Alpine.
- **Windows: [NSIS](https://nsis.sourceforge.io).** One short script makes the installer on Windows and on a Mac, it installs without an administrator, and may be used free of charge. Inno Setup runs only on Windows. [MSIX](https://learn.microsoft.com/en-us/windows/msix/desktop/desktop-to-uwp-behind-the-scenes) installs into a folder named after the full package name, which includes the version, and must be signed. [WiX 7](https://docs.firegiant.com/wix/osmf/) asks for a fee from projects that earn money.

## The Windows installer

`packaging/windows/agentmind.nsi` installs for one person: the programs in `%LOCALAPPDATA%\Programs\AgentMind`, an entry in the Start menu, and one in the list of installed apps, from where Windows removes it. A double click installs without a question and ends with "Open AgentMind". `/S` installs without a window.

- **A new version over an old one:** run the new installer. It does not have to stop AgentMind, or the `agentmind` beside an open session: it renames the programs that run and deletes them at the next install.
- **Removing it** asks the person to quit AgentMind first. It deletes only what was installed. The data in `.agentmind` stays, and so does the add-on in Claude Code; the first page says to take that away before.
- **`side.bmp`** is the picture on the last page: the icon on light grey, 328 x 628, twice the size that Windows shows at 100 %.
- An update that AgentMind installs by itself changes the version in Windows' list of apps when the new version starts for the first time (`list_version` in `crates/desktop/src/update.rs`). The size there stays the one of the installer.
- **The shortcut has the id `local.agentmind.desktop`**, by which Windows knows whose notifications and which button in the taskbar they are. The program says the same id. A shortcut from an installer up to 0.5.2 has none: notifications come all the same, but AgentMind pinned from it gets a second button in the taskbar until the new installer ran and it is pinned again.

## The window of the Mac disk image

`packaging/macos/image/` holds what Finder shows when the image is opened: `background.tiff`, drawn in `background.svg`, and `DS_Store`, which has the size of the window, the places of the two icons and the name of the picture. Both are stored finished, as Firefox and Chromium do it, so a build needs no more tools. They fit only a volume named `AgentMind`. The picture also says where Open Anyway is; take that out once the app is signed with a Developer ID.

- **Another picture:** turn the SVG into a PNG of 600 x 400 and one of 1200 x 800 at 144 dpi with `sips`, and join them with `tiffutil -cathidpicheck`.
- **Other places:** make an image with [dmgbuild](https://github.com/dmgbuild/dmgbuild) (window 600 x 400, icons of 96, centres at 160,156 and 440,156, all bars off) and take its `.DS_Store`.

## Check

`packaging/macos/check.sh <disk image>` installs the app in a temporary folder, opens it like Finder does, waits for the window, waits until the app has asked a stand-in agent, quits it the way the Dock does, and checks that a graph was written. It uses empty data folders and stand-in agents, and fails if a real `claude` or `codex` is on Finder's short `PATH`.

When you test by hand, know that `open` passes your terminal's environment to the app, including `PATH`. Finder does not. The script clears it.

Two things only a person can check, because they need the window's close button and the script uses no screen scripting: close the window and see in the Dock that AgentMind still runs, then click it in the Dock and see the window come back.

## Status

On 25 December 2026, on macOS 27.3 (Apple silicon), `build.sh` made the disk image from commit ab3d552 and `check.sh` passed on it: the window showed 0.3 seconds after launch, and Quit ended the app. Nobody has closed and reopened the window of the packaged app yet. In Wine, the app that `on-mac.sh` builds starts, compiles its shaders and creates its window, but Wine on a Mac cannot show it. `build.ps1` was read, but has not run on its system, and neither have the `.rpm` and the `.tar.gz` of Linux. There is no real signature.

On 26 December 2026 the Windows installer was tried in Wine 11.23: a first install, an install over programs that run, removing while the window's program runs (refused) and after it ended, and removing while only `agentmind` runs. Files that it did not install stayed. Nobody has run it on a real Windows PC yet.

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

Except in the Store, new files can still show a warning until enough people have downloaded them. The more expensive EV certificate no longer avoids that. Sign both programs, the installer and `uninstall.exe`. NSIS does the last two with [`!finalize` and `!uninstfinalize`](https://nsis.sourceforge.io/Docs/Chapter5.html).

SignPath fits this project best once the repository is public and a first release exists.

## Licenses

Nothing found stops AgentMind from being under the MIT License. No dependency is under the GPL alone. This is a technical check, not legal advice.

- **Notices must be shipped.** Nearly every license asks for it. `THIRD-PARTY-LICENSES.html`, which is made with the package and is not in the repository, holds them. Every package includes it, Rust's own notice for its standard library, and the two font licenses.
- **`option-ext` (all systems) is under MPL-2.0.** That is fine beside MIT. Its source must stay available, which the link in the notice file does. Changes to its own files would have to be published.
- **A KDE interface description in `wayland-protocols-plasma` (Linux only) is under LGPL-2.1.** GPUI uses code generated from it for blurred windows. The notice file includes the license text.
- **FreeType, when it is built into the Linux program, asks to be named.** The notice file does that.
- **`self_cell` and `r-efi` offer a choice** of licenses. We use Apache-2.0 or MIT, not the GPL or LGPL.
- **Agent logos are trademarks of their owners.** The notice file says that they did not make or endorse AgentMind.
