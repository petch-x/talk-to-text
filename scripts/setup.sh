#!/usr/bin/env bash
# Downloads the Lomasub-open 4-bit model (about 103 MB) and checks its SHA-256.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODEL_DIR="$ROOT/models"
MODEL_FILE="ggml-lomasub-open-q4_0.bin"
MODEL="$MODEL_DIR/$MODEL_FILE"
EXPECTED_SHA="1f49ca324ccb0cd37fbcee1d3a14f84e77c66bcea3199165d8bf8d8e8a95a4dc"
URL="https://huggingface.co/lomasub/lomasub-open/resolve/a72b343410d960b3cc9698b517345ccd0eefc13c/$MODEL_FILE"

mkdir -p "$MODEL_DIR"
if [ -f "$MODEL" ] && [ "$(shasum -a 256 "$MODEL" | awk '{print $1}')" = "$EXPECTED_SHA" ]; then
  echo "Lomasub-open model already present: $MODEL"
  exit 0
fi

echo "Downloading Lomasub-open q4_0 model (103 MB)..."
if ! curl -fL --retry 3 --progress-bar "$URL" -o "$MODEL.part"; then
  rm -f "$MODEL.part"
  echo "Download failed. Check your connection and run ./scripts/setup.sh again." >&2
  exit 1
fi
ACTUAL_SHA="$(shasum -a 256 "$MODEL.part" | awk '{print $1}')"
if [ "$ACTUAL_SHA" != "$EXPECTED_SHA" ]; then
  rm -f "$MODEL.part"
  echo "Checksum mismatch; the download was not saved." >&2
  exit 1
fi
mv "$MODEL.part" "$MODEL"
echo "Saved verified model to $MODEL"
