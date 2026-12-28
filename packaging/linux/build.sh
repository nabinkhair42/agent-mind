#!/bin/sh
# Makes a .deb in <target folder>/linux. Run it on the oldest Debian or Ubuntu that must be supported.
set -eu
cd "$(dirname "$0")/../.."
target=${CARGO_TARGET_DIR:-target}
out=$target/linux
root=$out/root

sh packaging/licenses.sh
cargo build --release --locked -p agentmind-desktop -p agentmind-cli
version=$(cargo pkgid -p agentmind-desktop)
version=${version##*[#@]}
arch=$(dpkg --print-architecture)

rm -rf "$out"
install -Dm755 -t "$root/usr/bin" "$target/release/agentmind-desktop" "$target/release/agentmind"
install -Dm644 -t "$root/usr/share/applications" packaging/linux/agentmind.desktop
install -Dm644 -t "$root/usr/share/icons/hicolor/scalable/apps" packaging/icon/agentmind.svg
install -Dm644 -t "$root/usr/share/icons/hicolor/512x512/apps" packaging/icon/agentmind.png
install -Dm644 LICENSE "$root/usr/share/doc/agentmind/copyright"
install -Dm644 -t "$root/usr/share/doc/agentmind" "$target/THIRD-PARTY-LICENSES.html" crates/desktop/fonts/*-OFL.txt \
    "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html"
mkdir -p "$root/usr/share/agentmind/claude-mod" "$root/DEBIAN" "$out/debian"
cp -R crates/messaging/claude-mod/.claude-plugin crates/messaging/claude-mod/hooks crates/messaging/claude-mod/skills "$root/usr/share/agentmind/claude-mod/"

# dpkg-shlibdeps reads which system libraries the programs link to. It insists on a debian/control file.
touch "$out/debian/control"
programs=$(cd "$root/usr/bin" && pwd)
linked=$(cd "$out" && dpkg-shlibdeps -O "$programs/agentmind-desktop" "$programs/agentmind")
# Loaded while running, so dpkg-shlibdeps cannot see it.
cat > "$root/DEBIAN/control" <<CONTROL
Package: agentmind
Version: $version
Architecture: $arch
Maintainer: AgentMind contributors
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${linked#shlibs:Depends=}, libvulkan1
Recommends: mesa-vulkan-drivers, git
Description: Every coding agent session on one screen
CONTROL

deb=$out/agentmind_${version}_$arch.deb
dpkg-deb --root-owner-group --build "$root" "$deb" > /dev/null
echo "$deb"
