#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export DEVELOPER_DIR="${DEVELOPER_DIR:-/Applications/Xcode.app/Contents/Developer}"
if command -v rustup >/dev/null; then
  export PATH="$(dirname "$(rustup which cargo)"):$PATH"
fi
# Cargo uses a profile-specific .cargo-lock. Check every active profile in
# this target directory, including builds launched from another checkout.
target_dir=$(cargo metadata --no-deps --format-version 1 | python3 -c 'import json, os, sys; print(os.path.realpath(json.load(sys.stdin)["target_directory"]))')
while IFS= read -r field; do
  case "$field" in
    "n$target_dir/"*/.cargo-lock)
      echo "A Cargo build is using $target_dir. Wait for it to finish." >&2
      exit 1 ;;
  esac
done < <(/usr/sbin/lsof -a -c cargo -Fn 2>/dev/null)
platform="${1:-simulator}"
configuration="${2:-Debug}"
case "$platform" in
  simulator) target=aarch64-apple-ios-sim; sdk=iphonesimulator ;;
  device) target=aarch64-apple-ios; sdk=iphoneos ;;
  *) echo "Usage: ios/build.sh [simulator|device] [Debug|Release]" >&2; exit 1 ;;
esac
case "$configuration" in
  Debug) cargo build -p presa-ios --target "$target" ;;
  Release) cargo build -p presa-ios --target "$target" --release ;;
  *) echo "Configuration must be Debug or Release" >&2; exit 1 ;;
esac
xcodegen generate --spec ios/project.yml
xcodebuild -project ios/Presa.xcodeproj -scheme Presa -configuration "$configuration" -sdk "$sdk" -derivedDataPath target/ios-xcode CODE_SIGNING_ALLOWED=NO build
