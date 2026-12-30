#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ $# -gt 1 ]]; then
  echo "Usage: ./scripts/build-app.sh [--universal]" >&2
  exit 1
fi
case "${1:-}" in
  "") target="" ;;
  --universal) target="universal-apple-darwin" ;;
  *) echo "Usage: ./scripts/build-app.sh [--universal]" >&2; exit 1 ;;
esac
output="$PWD/build/Release"
mkdir -p "$output"
app="$output/Traday.app"
(
  cd apps/desktop
  cargo fetch --locked --manifest-path src-tauri/Cargo.toml --target aarch64-apple-darwin --target x86_64-apple-darwin
  pnpm notices --check
  build_args=(--bundles app --no-sign)
  [[ -n "$target" ]] && build_args=(--target "$target" "${build_args[@]}")
  pnpm tauri build "${build_args[@]}"
)
source_app="apps/desktop/src-tauri/target/${target:+$target/}release/bundle/macos/Traday.app"
stage=$(mktemp -d "$output/.stage.XXXXXX")
trap 'rm -rf "$stage"' EXIT
bundle="$stage/Traday.app"
/usr/bin/ditto "$source_app" "$bundle"
if [[ -n "$target" ]]; then
  archs=$(/usr/bin/lipo -archs "$bundle/Contents/MacOS/traday-desktop")
  for required in arm64 x86_64; do
    if [[ " $archs " != *" $required "* ]]; then
      echo "Universal app missing $required ($archs)" >&2
      exit 1
    fi
  done
fi
cmp apps/desktop/src-tauri/THIRD_PARTY_NOTICES.txt "$bundle/Contents/Resources/THIRD_PARTY_NOTICES.txt"
/usr/bin/codesign --force --sign - "$bundle"
/usr/bin/codesign --verify --strict --deep "$bundle"
if [[ -e "$app" ]]; then mv "$app" "$stage/previous.app"; fi
if ! mv "$bundle" "$app"; then
  if [[ -e "$stage/previous.app" ]]; then mv "$stage/previous.app" "$app"; fi
  exit 1
fi
printf 'Built %s (local ad hoc signature)\n' "$app"
