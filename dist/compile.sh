#!/bin/sh
# Compiles target/package/build/release/ratNative for the AppImage and the .deb, and collects the licences of
# everything in it in target/package/THIRD-PARTY-LICENCES.txt. Needs Docker.
# Compiles on Debian 11, so the result runs on systems with glibc 2.31 or newer.
set -eu
cd "$(dirname "$0")/.."
out=target/package
mkdir -p "$out/cargo" "$out/build"
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/src:ro" -v "$PWD/$out:/out" -w /src \
    -e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out/build \
    rust:1.89-bullseye sh -ec "cargo build --release --locked; python3 -I dist/licences.py /out/THIRD-PARTY-LICENCES.txt"
