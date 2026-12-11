#!/usr/bin/env bash
# Make the universal Sprigphora.app (issue #57, F-1, F-2, TDD §13.8).
#   scripts/build-app.sh              release build for both architectures,
#                                     lipo, then the bundle
#   scripts/build-app.sh --no-build   use the binaries in target/<triple>/release
# Output: target/bundle/Sprigphora.app and target/bundle/Sprigphora.app.zip.
# Needs: macOS with Xcode Command Line Tools (lipo, plutil, codesign, ditto),
# and the two Rust targets (rustup toolchain install).
set -euo pipefail
cd "$(dirname "$0")/.."

bin=sprigphora
app_name=Sprigphora
targets=(aarch64-apple-darwin x86_64-apple-darwin)
plist=bundle/Info.plist
icon=bundle/Sprigphora.icns
# Compiled from bundle/icon/Sprigphora.icon (#92); see bundle/icon/README.md.
assets=bundle/Assets.car
out=target/bundle
app="$out/$app_name.app"

build=1
case "${1:-}" in
  "") ;;
  --no-build) build=0 ;;
  *) echo "usage: $0 [--no-build]" >&2; exit 2 ;;
esac

plutil -lint "$plist"
# One place for the minimum macOS version: the deployment target of the
# build is LSMinimumSystemVersion of the Info.plist.
MACOSX_DEPLOYMENT_TARGET=$(plutil -extract LSMinimumSystemVersion raw "$plist")
export MACOSX_DEPLOYMENT_TARGET
# `cargo pkgid` ends with `#<version>` (or `#<name>@<version>`).
version=$(cargo pkgid -p "$bin")
version=${version##*[#@]}

if [[ $build == 1 ]]; then
  for target in "${targets[@]}"; do
    cargo build --release --locked -p "$bin" --target "$target"
  done
fi

mkdir -p target/universal
slices=()
for target in "${targets[@]}"; do
  slices+=("target/$target/release/$bin")
done
lipo -create -output "target/universal/$bin" "${slices[@]}"
# One architecture per check: some lipo versions take only one.
for arch in arm64 x86_64; do
  lipo "target/universal/$bin" -verify_arch "$arch"
done

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "target/universal/$bin" "$app/Contents/MacOS/$bin"
cp "$icon" "$assets" "$app/Contents/Resources/"
cp "$plist" "$app/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
printf 'APPL????' > "$app/Contents/PkgInfo"

# Ad-hoc signature (no Developer ID in v1.0, PRD §5): it seals the bundle,
# so that macOS reads the Info.plist with the binary.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

# A zip keeps the file modes and the signature (an upload of the folder
# does not).
rm -f "$app.zip"
ditto -c -k --keepParent "$app" "$app.zip"

lipo -info "$app/Contents/MacOS/$bin"
echo "made $app ($version, macOS $MACOSX_DEPLOYMENT_TARGET+)"
