#!/usr/bin/env bash
# Installer / updater 1-riga per BlaBla Teams su macOS (Apple Silicon e Intel).
# Uso:
#   curl -fsSL https://fcaramella.github.io/blabla-teams/install.sh | bash
set -euo pipefail

REPO="fcaramella/blabla-teams"
APP_NAME="BlaBla Teams.app"
DEST="/Applications/$APP_NAME"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Errore: questo script è solo per macOS." >&2
  exit 1
fi

ARCH="$(uname -m)"
case "$ARCH" in
  arm64) ASSET_PATTERN="macos-arm64.zip" ;;
  x86_64) ASSET_PATTERN="macos-x86_64.zip" ;;
  *)
    echo "Errore: architettura non supportata: $ARCH" >&2
    exit 1
    ;;
esac

echo "→ Cerco l'ultima release di BlaBla Teams per macOS ($ARCH)..."
DOWNLOAD_INFO="$(python3 - "$REPO" "$ASSET_PATTERN" <<'PY'
import json, sys, urllib.request
repo, pattern = sys.argv[1], sys.argv[2]
req = urllib.request.Request(
    f"https://api.github.com/repos/{repo}/releases/latest",
    headers={"User-Agent": "blabla-teams-installer"},
)
with urllib.request.urlopen(req, timeout=20) as resp:
    data = json.load(resp)
tag = data.get("tag_name", "unknown")
for asset in data.get("assets", []):
    if asset.get("name", "").endswith(pattern):
        print(tag)
        print(asset["browser_download_url"])
        sys.exit(0)
sys.exit(1)
PY
)" || {
  echo "Errore: nessun file '$ASSET_PATTERN' trovato nell'ultima release." >&2
  echo "Controlla manualmente: https://github.com/$REPO/releases/latest" >&2
  exit 1
}

TAG="$(echo "$DOWNLOAD_INFO" | sed -n '1p')"
URL="$(echo "$DOWNLOAD_INFO" | sed -n '2p')"
echo "→ Trovata versione $TAG"

TMPDIR_WORK="$(mktemp -d)"
trap 'rm -rf "$TMPDIR_WORK"' EXIT
ZIP_PATH="$TMPDIR_WORK/blabla-teams.zip"
EXTRACT_DIR="$TMPDIR_WORK/extracted"
mkdir -p "$EXTRACT_DIR"

echo "→ Scarico $URL..."
curl -fL --progress-bar "$URL" -o "$ZIP_PATH"

echo "→ Decomprimo..."
ditto -x -k "$ZIP_PATH" "$EXTRACT_DIR"

EXTRACTED_APP=""
if [[ -d "$EXTRACT_DIR/$APP_NAME" ]]; then
  EXTRACTED_APP="$EXTRACT_DIR/$APP_NAME"
elif [[ -d "$EXTRACT_DIR/Rusty Teams.app" ]]; then
  EXTRACTED_APP="$EXTRACT_DIR/Rusty Teams.app"
else
  echo "Errore: bundle .app non trovato nello zip scaricato." >&2
  exit 1
fi

if pgrep -x "teams" >/dev/null 2>&1; then
  echo "→ Chiudo l'istanza in esecuzione..."
  osascript -e 'tell application "BlaBla Teams" to quit' >/dev/null 2>&1 || true
  osascript -e 'tell application "Rusty Teams" to quit' >/dev/null 2>&1 || true
  for _ in 1 2 3 4 5; do
    pgrep -x "teams" >/dev/null 2>&1 || break
    sleep 1
  done
fi

echo "→ Installo in $DEST..."
rm -rf "$DEST"
ditto "$EXTRACTED_APP" "$DEST"
xattr -cr "$DEST" 2>/dev/null || true

echo "✓ BlaBla Teams $TAG installata in $DEST!"
echo "→ Avvio BlaBla Teams..."
open "$DEST" || true
