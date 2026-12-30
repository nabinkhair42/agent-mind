#!/bin/sh
# Makes the Linux packages with Docker, on any computer. Usage: in-container.sh <empty folder for them> [amd64 | arm64]
# What was built before stays in the Docker volume agentmind-linux-<processor>, so the next time is faster, or in the
# folder AGENTMIND_LINUX_CACHE, as a full path, which GitHub keeps between runs.
set -eu
mkdir -p "$1"
to=$(cd "$1" && pwd)
arch=${2:-amd64}
cd "$(dirname "$0")/../.."
# RUSTUP_TOOLCHAIN on GitHub, which has no Rust of its own on every computer.
rust=${RUSTUP_TOOLCHAIN:-$(rustc --version | cut -d' ' -f2)}
cache=${AGENTMIND_LINUX_CACHE:-agentmind-linux-$arch}

docker build --platform "linux/$arch" -t "agentmind-linux-$arch" - <<DOCKERFILE
FROM ubuntu:22.04
RUN apt-get update && apt-get install -y --no-install-recommends \\
    ca-certificates curl gcc g++ pkg-config libfontconfig-dev libxkbcommon-x11-dev dpkg-dev rpm
RUN curl -fsS https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain $rust
ENV PATH=/root/.cargo/bin:/usr/sbin:/usr/bin:/sbin:/bin
RUN cargo install cargo-about --locked --features cli
DOCKERFILE

# Only what is committed, and nothing in the container can write into this folder.
git archive HEAD | docker run --rm -i --platform "linux/$arch" -v "$cache:/target" -v "$to:/out" \
    -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS "agentmind-linux-$arch" sh -euc '
        mkdir /work; tar -x -C /work
        sh /work/packaging/linux/build.sh
        cp /target/linux/*.deb /target/linux/*.rpm /target/linux/*.tar.gz /out/'
ls -lh "$to"
