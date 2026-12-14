#!/bin/bash
# Package the desktop-enabled Presa bundle for distribution.
# Usage: dev/notarize-mac.sh [--build-only | --no-notary | --clean]
# SIGN_IDENTITY and NOTARY_PROFILE select distribution credentials.
# OUTPUT_DIR defaults to the Desktop.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$REPO_ROOT"

ENTITLEMENTS="$REPO_ROOT/dev/entitlements.plist"

APP_NAME="${APP_NAME:-Presa}"
OUTPUT_DIR="${OUTPUT_DIR:-$HOME/Desktop}"
NOTARY_PROFILE="${NOTARY_PROFILE:-PRESA_NOTARY}"


WORK_DIR=$(mktemp -d)
trap 'rm -rf "$WORK_DIR"' EXIT
APP_BUNDLE="$WORK_DIR/${APP_NAME}.app"
SUBMIT_ZIP="$WORK_DIR/${APP_NAME}-submit.zip"
DIST_ZIP="$OUTPUT_DIR/${APP_NAME}.zip"
DEST_APP="$OUTPUT_DIR/${APP_NAME}.app"

MODE=full
while [ $# -gt 0 ]; do
    case "$1" in
        --build-only)  MODE=build_only ;;
        --no-notary)   MODE=sign_only ;;
        --clean)       MODE=clean ;;
        --help|-h)     sed -n '2,/^$/p' "$0" | sed 's/^# *//'; exit 0 ;;
        *) echo "Unknown flag: $1" >&2; exit 1 ;;
    esac
    shift
done

if [ "$MODE" = clean ]; then
    rm -rf "$WORK_DIR" "$DIST_ZIP" "$DEST_APP"
    echo "Cleaned $WORK_DIR, $DEST_APP, $DIST_ZIP."
    exit 0
fi

AUTO_IDENT="$(security find-identity -v -p codesigning \
    | awk -F'"' '/Developer ID Application:/ {print $2; exit}' || true)"
SIGN_IDENTITY="${SIGN_IDENTITY:-${AUTO_IDENT:-}}"

if [ "$MODE" != build_only ] && [ -z "$SIGN_IDENTITY" ]; then
    cat >&2 <<MSG
Error: no 'Developer ID Application' code-signing identity in your
login keychain. Install one from developer.apple.com → Certificates
and re-run, or set SIGN_IDENTITY=... explicitly.
MSG
    exit 1
fi

packaging/macos-desktop/build.sh --release
if [ "$MODE" = build_only ]; then
    exit 0
fi
mkdir -p "$WORK_DIR" "$OUTPUT_DIR"
rm -rf "$APP_BUNDLE"
ditto target/desktop/Presa.app "$APP_BUNDLE"

echo "==> Signing app bundle"
codesign --force --options runtime --timestamp \
         --entitlements "$ENTITLEMENTS" \
         --sign "$SIGN_IDENTITY" \
         "$APP_BUNDLE"

echo "==> Verifying signature"
codesign --verify --strict --verbose=2 "$APP_BUNDLE"
echo "==> spctl pre-notary (Unnotarized = expected)"
spctl --assess --type execute --verbose=2 "$APP_BUNDLE" || true

if [ "$MODE" = sign_only ]; then
    echo
    echo "==> Skipping notarization (--no-notary). Copying signed bundle:"
    rm -rf "$DEST_APP"
    ditto "$APP_BUNDLE" "$DEST_APP"
    echo "    $DEST_APP"
    exit 0
fi

echo
echo "==> Packaging $SUBMIT_ZIP for upload"
rm -f "$SUBMIT_ZIP"
ditto -c -k --keepParent "$APP_BUNDLE" "$SUBMIT_ZIP"

echo "==> Submitting to notarytool (typically 1–5 min)"
xcrun notarytool submit "$SUBMIT_ZIP" \
      --keychain-profile "$NOTARY_PROFILE" \
      --wait

echo
echo "==> Stapling ticket"
xcrun stapler staple "$APP_BUNDLE"
xcrun stapler validate "$APP_BUNDLE"

echo "==> spctl post-notary (should now accept)"
spctl --assess --type execute --verbose=2 "$APP_BUNDLE"

echo
echo "==> Copying signed+stapled bundle to $DEST_APP"
rm -rf "$DEST_APP"
ditto "$APP_BUNDLE" "$DEST_APP"

echo "==> Building distribution zip $DIST_ZIP"
rm -f "$DIST_ZIP"
ditto -c -k --keepParent "$DEST_APP" "$DIST_ZIP"

echo
echo "==================================================================="
echo " Done."
echo "   App:  $DEST_APP"
echo "   Zip:  $DIST_ZIP"
echo "==================================================================="
codesign -dvv "$DEST_APP" 2>&1 | sed 's/^/  /'
