#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/src-tauri"
cargo build --release
echo "Output: $(pwd)/target/release/musicdownload"
