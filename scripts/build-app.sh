#!/usr/bin/env bash
# Builds a self-contained macOS app bundle with the Lomasub-open model inside.
# Usage: ./scripts/build-app.sh [release|debug]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

PROFILE="${1:-release}"
case "$PROFILE" in
  release) CARGO_FLAGS=(--release) ;;
  debug) CARGO_FLAGS=() ;;
  *) echo "usage: $0 [release|debug]" >&2; exit 2 ;;
esac

MODEL_FILE="ggml-lomasub-open-q4_0.bin"
MODEL="$ROOT/models/$MODEL_FILE"
EXPECTED_SHA="1f49ca324ccb0cd37fbcee1d3a14f84e77c66bcea3199165d8bf8d8e8a95a4dc"

if [ ! -f "$MODEL" ]; then
  echo "Model missing. Run ./scripts/setup.sh first." >&2
  exit 1
fi
ACTUAL_SHA="$(shasum -a 256 "$MODEL" | awk '{print $1}')"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  echo "Model checksum mismatch: $ACTUAL_SHA" >&2
  exit 1
fi

# Build inside the project so the bundle is reproducible on any machine.
# (An explicit branch avoids empty-array expansion bugs in macOS's bash 3.2.)
if [ "$PROFILE" = "release" ]; then
  cargo build --release --bin talk-to-text
else
  cargo build --bin talk-to-text
fi
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BINARY="$TARGET_DIR/$PROFILE/talk-to-text"

APP="$ROOT/dist/TalkToText.app"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/models"
cp "$BINARY" "$APP/Contents/MacOS/talk-to-text"
cp "$ROOT/packaging/Info.plist" "$APP/Contents/Info.plist"
cp "$ROOT/assets/AppIcon.icns" "$APP/Contents/Resources/AppIcon.icns"
cp "$MODEL" "$APP/Contents/Resources/models/$MODEL_FILE"
mkdir -p "$APP/Contents/Resources/licenses"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$APP/Contents/Resources/THIRD_PARTY_NOTICES.md"
cp "$ROOT/licenses/Lomasub-open-LICENSE" "$APP/Contents/Resources/licenses/Lomasub-open-LICENSE"
cp "$ROOT/assets/fonts/OFL.txt" "$APP/Contents/Resources/licenses/NotoSansThai-OFL.txt"
mkdir -p "$APP/Contents/Resources/assets/fonts"
cp "$ROOT/assets/fonts/OFL.txt" "$APP/Contents/Resources/assets/fonts/OFL.txt"
cp "$ROOT/Cargo.lock" "$APP/Contents/Resources/Cargo.lock"
chmod +x "$APP/Contents/MacOS/talk-to-text"

# Ad-hoc signing is enough for a locally built app and lets macOS attach the
# microphone permission to this bundle identifier.
codesign --force --sign - "$APP" >/dev/null
codesign --verify --strict "$APP"
echo "Built $APP ($(du -sh "$APP" | awk '{print $1}'))"
