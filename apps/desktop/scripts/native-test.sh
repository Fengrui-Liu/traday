#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
pnpm run build:validator
pnpm exec vite build --mode native --outDir dist-native --logLevel error
TAURI_CONFIG='{"identifier":"app.traday.desktop.native-tests","build":{"frontendDist":"../dist-native"}}' \
  cargo run --manifest-path src-tauri/Cargo.toml --release --locked --features native-test,tauri/custom-protocol
