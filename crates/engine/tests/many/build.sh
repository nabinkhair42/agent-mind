#!/bin/sh
# Builds the programs in Docker and puts them into the image agentmind-many. Three jobs, or as many as JOBS says.
set -eu
cd "$(dirname "$0")/../../../.."
out=$PWD/target/many
mkdir -p "$out"
docker run --rm --name agentmind-many-build -v "$PWD":/source:ro -v "$out":/out -v agentmind-many-cargo:/usr/local/cargo/registry \
    -v agentmind-many-target:/target -w /source -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS="${JOBS:-3}" rust:1-bookworm sh -euc '
# Apart, so that what only the tests need does not end up in the real program.
cargo build --release --locked -p agentmind-cli
cp /target/release/agentmind /out/
cargo build --release --locked -p agentmind-engine --example computer
cp /target/release/examples/computer /out/
version=$(cargo pkgid iroh | sed "s/.*[#@]//")
[ -x /target/relay/bin/iroh-relay ] || cargo install iroh-relay --version "=$version" --features server --locked --root /target/relay
cp /target/relay/bin/iroh-relay /out/'
docker build -q -t agentmind-many -f "$PWD/crates/engine/tests/many/Dockerfile" "$out"
