#!/bin/sh
# Build the UI, then the release binary that carries it, and install both for this user.
set -e
cd "$(dirname "$0")"
PATH="$PATH:$HOME/.cargo/bin" # where rustup puts cargo; not every shell knows
for t in npm cargo git; do
    command -v "$t" >/dev/null || { echo "Thiếu $t. Hãy cài rồi chạy lại." >&2; exit 1; }
done
(cd ui && npm ci --no-audit --no-fund && npm run build)
cargo build --release --locked
./target/release/rolica install # as a command and in the list of applications
