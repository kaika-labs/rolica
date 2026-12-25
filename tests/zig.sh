#!/bin/sh
# For CI: what builds the Linux program that needs nothing from the system it runs on.
set -eu
rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
python3 -m venv "$HOME/zig"
"$HOME/zig/bin/pip" install -q ziglang==0.15.2 cargo-zigbuild
echo "$HOME/zig/bin" >>"$GITHUB_PATH"
