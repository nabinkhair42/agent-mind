#!/bin/sh
# Makes a .deb, an .rpm and a .tar.gz in <target folder>/linux. They run on systems with the same glibc or a newer one, so run
# it on an old Debian or Ubuntu; in-container.sh does. Needs dpkg-dev and rpm.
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
# Loaded while running, so dpkg-shlibdeps cannot see them: Vulkan, and GStreamer with the plugins that play the usual
# videos (crates/desktop/src/player/linux.rs). Ubuntu has the same names.
cat > "$root/DEBIAN/control" <<CONTROL
Package: agentmind
Version: $version
Architecture: $arch
Maintainer: AgentMind contributors
Section: devel
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: ${linked#shlibs:Depends=}, libvulkan1
Recommends: mesa-vulkan-drivers, git, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-base,
 gstreamer1.0-plugins-good, gstreamer1.0-libav
Description: Every coding agent session on one screen
CONTROL

deb=$out/agentmind_${version}_$arch.deb
dpkg-deb --root-owner-group --build "$root" "$deb" > /dev/null
rm -r "$root/DEBIAN"

# rpm names libraries and not packages in what it needs, so one file fits Fedora and openSUSE. It leaves the programs as they are.
machine=$(uname -m)
cat > "$out/agentmind.spec" <<SPEC
%global debug_package %{nil}
%global __os_install_post %{nil}
Name: agentmind
Version: $version
Release: 1
Summary: Every coding agent session on one screen
License: MIT
Requires: libvulkan.so.1()(64bit)
Recommends: git
Recommends: libgstreamer-1.0.so.0()(64bit), libgstapp-1.0.so.0()(64bit)
# Fedora's names, or openSUSE's.
Recommends: (gstreamer1-plugins-base or gstreamer-plugins-base)
Recommends: (gstreamer1-plugins-good or gstreamer-plugins-good)
Recommends: (gstreamer1-plugin-libav or gstreamer-plugins-libav)
%description
Every coding agent session on one screen.
%install
cp -a "$(cd "$root" && pwd)/usr" %{buildroot}/
%files
/usr/bin/*
/usr/share/agentmind
/usr/share/applications/agentmind.desktop
/usr/share/doc/agentmind
/usr/share/icons/hicolor/*/apps/agentmind.*
SPEC
rpmbuild -bb --quiet --define "_topdir $(cd "$out" && pwd)/rpm" --define "_build_id_links none" "$out/agentmind.spec"
rpm=$out/agentmind-$version-1.$machine.rpm
mv "$out/rpm/RPMS/$machine/agentmind-$version-1.$machine.rpm" "$rpm"

# For all other systems. Not named like a package for updates, because AgentMind does not update itself on Linux.
folder=agentmind-$version-linux-$machine
mv "$root/usr" "$out/$folder"
install -m755 packaging/linux/install.sh "$out/$folder/"
tar -czf "$out/$folder.tar.gz" --owner=0 --group=0 -C "$out" "$folder"
printf '%s\n' "$deb" "$rpm" "$out/$folder.tar.gz"
