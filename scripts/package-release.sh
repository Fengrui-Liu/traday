#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ $# -ne 1 ]]; then
  echo "Usage: ./scripts/package-release.sh vMAJOR.MINOR.PATCH" >&2
  exit 1
fi
tag="$1"
node scripts/check-version.mjs "$tag"

cd build/Release
image="Traday-$tag-macos-universal.dmg"
stage=$(mktemp -d "$PWD/.package.XXXXXX")
mountpoint="$stage/check"
mounted=false
cleanup() {
  if [[ "$mounted" == true ]]; then
    hdiutil detach "$mountpoint" -quiet || return 1
  fi
  rm -rf "$stage"
}
trap cleanup EXIT

# Stage only the signed app and the drag-to-install shortcut.
mkdir "$stage/root"
ditto --norsrc Traday.app "$stage/root/Traday.app"
ln -s /Applications "$stage/root/Applications"
hdiutil create -volname Traday -fs HFS+ -format UDZO -nospotlight \
  -srcfolder "$stage/root" "$stage/$image"

# Inspect the finished image without opening a Finder window.
hdiutil attach -verify -readonly -nobrowse -noautoopen -quiet \
  -mountpoint "$mountpoint" "$stage/$image"
mounted=true
if [[ "$(readlink "$mountpoint/Applications")" != /Applications ]]; then
  echo "Missing Applications shortcut in $image" >&2
  exit 1
fi
app="$mountpoint/Traday.app"
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
if [[ "v$version" != "$tag" ]]; then
  echo "Built app version $version does not match $tag" >&2
  exit 1
fi
for arch in arm64 x86_64; do
  if ! lipo -verify_arch "$arch" "$app/Contents/MacOS/traday-desktop"; then
    echo "Missing $arch. Run ./scripts/build-app.sh --universal first." >&2
    exit 1
  fi
done
codesign --verify --strict --deep "$app"
hdiutil detach "$mountpoint" -quiet
mounted=false
(
  cd "$stage"
  shasum -a 256 "$image" > SHA256SUMS
)
mv "$stage/$image" "$stage/SHA256SUMS" .
shasum -a 256 -c SHA256SUMS
