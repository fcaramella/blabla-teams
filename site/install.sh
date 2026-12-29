#!/bin/sh
# Installer / updater 1-riga per BlaBla Teams su macOS (Apple Silicon e Intel).
# Uso:
#   curl -fsSL https://fcaramella.github.io/blabla-teams/install.sh | sh
#   curl -fsSL https://fcaramella.github.io/blabla-teams/install.sh | sh -s -- --version 0.12.0.5
#   curl -fsSL https://fcaramella.github.io/blabla-teams/install.sh | sh -s -- --prefix ~/Applications
set -eu

REPO="fcaramella/blabla-teams"
API="https://api.github.com/repos/$REPO/releases"
APP_NAME="BlaBla Teams.app"

version=""
prefix=""
work=""

usage() {
  cat <<'EOF'
Uso: install.sh [--version X.Y.Z.W] [--prefix DIR]

  --version TAG   installa una release specifica (es. 0.12.0.5 o v0.12.0.5)
  --prefix DIR    cartella di destinazione (default: /Applications)
  -h, --help      mostra questo aiuto
EOF
}

say() { printf '%s\n' "$*"; }
fail() {
  printf 'Errore: %s\n' "$*" >&2
  exit 1
}
has() { command -v "$1" >/dev/null 2>&1; }
fetch() { curl --proto '=https' --tlsv1.2 -fsSL --retry 3 "$@"; }

parse_args() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --version)
        [ $# -ge 2 ] || fail "--version richiede una versione, es. --version 0.12.0.5"
        version="${2#v}"
        shift
        ;;
      --prefix)
        [ $# -ge 2 ] || fail "--prefix richiede una cartella"
        case "$2" in
          /*) prefix="$2" ;;
          *) prefix="$PWD/$2" ;;
        esac
        shift
        ;;
      -h | --help)
        usage
        exit 0
        ;;
      *) fail "opzione sconosciuta: $1 (vedi --help)" ;;
    esac
    shift
  done
}

# Vera anche in un Terminale aperto sotto Rosetta, dove uname -m dice x86_64.
is_apple_silicon() {
  [ "$(uname -m)" = "arm64" ] || [ "$(sysctl -n hw.optional.arm64 2>/dev/null || true)" = "1" ]
}

releases_url() {
  if [ -n "$version" ]; then
    say "$API/tags/v$version"
  else
    say "$API/latest"
  fi
}

asset_urls() {
  grep -o '"browser_download_url": *"[^"]*"' | sed 's/.*"\(https:[^"]*\)"$/\1/'
}

pick_asset() {
  suffix="$1"
  urls="$2"
  for url in $urls; do
    case "$url" in
      *"$suffix")
        say "$url"
        return 0
        ;;
    esac
  done
  return 1
}

verify_sha256() {
  file="$1"
  sums_url="$2"
  sums_file="$work/SHA256SUMS"
  name="${file##*/}"
  if ! fetch "$sums_url" -o "$sums_file"; then
    fail "impossibile scaricare SHA256SUMS per verificare il file"
  fi
  expected="$(grep "  $name\$" "$sums_file" | awk '{print $1}' | head -n 1)"
  [ -n "$expected" ] || fail "checksum per $name non trovato in SHA256SUMS"
  actual="$(shasum -a 256 "$file" | awk '{print $1}')"
  if [ "$actual" != "$expected" ]; then
    fail "verifica SHA-256 fallita per $name (atteso $expected, ottenuto $actual)"
  fi
  say "✓ Verifica SHA-256 superata"
}

main() {
  parse_args "$@"
  [ "$(uname -s)" = "Darwin" ] || fail "questo script è solo per macOS. Su Windows usa il setup da https://fcaramella.github.io/blabla-teams/"
  has curl || fail "serve curl"
  has shasum || fail "serve shasum"

  if is_apple_silicon; then
    arch_label="arm64"
    asset_suffix="macos-arm64.zip"
  else
    arch_label="x86_64"
    asset_suffix="macos-x86_64.zip"
  fi

  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM HUP

  say "→ Cerco l'ultima release di BlaBla Teams per macOS ($arch_label)..."
  json="$(fetch -H "User-Agent: blabla-teams-installer" "$(releases_url)")" ||
    fail "impossibile contattare GitHub per leggere la release"
  urls="$(printf '%s\n' "$json" | asset_urls)"
  tag="$(printf '%s\n' "$json" | grep -o '"tag_name": *"[^"]*"' | head -n 1 | sed 's/.*"\([^"]*\)"$/\1/')"
  url="$(pick_asset "$asset_suffix" "$urls")" ||
    fail "nessun file '$asset_suffix' trovato in ${tag:-questa release}. Controlla https://github.com/$REPO/releases"
  sums_url="$(pick_asset "/SHA256SUMS" "$urls")" ||
    fail "file SHA256SUMS non trovato nella release ${tag:-corrente}"

  say "→ Trovata versione ${tag:-sconosciuta}"
  zip_path="$work/${url##*/}"
  say "→ Scarico $url..."
  curl --proto '=https' --tlsv1.2 -fL --progress-bar --retry 3 "$url" -o "$zip_path"

  verify_sha256 "$zip_path" "$sums_url"

  say "→ Decomprimo..."
  extract_dir="$work/extracted"
  mkdir -p "$extract_dir"
  ditto -x -k "$zip_path" "$extract_dir"
  app="$(find "$extract_dir" -maxdepth 1 -name '*.app' | head -n 1)"
  [ -n "$app" ] || fail "nessun bundle .app trovato nello zip scaricato"

  folder="${prefix:-/Applications}"
  mkdir -p "$folder"
  [ -w "$folder" ] || fail "$folder non è scrivibile; prova con --prefix ~/Applications"

  target="$folder/$APP_NAME"
  staged="$folder/.$APP_NAME.new"
  rm -rf "$staged"
  ditto "$app" "$staged"

  if pgrep -x "teams" >/dev/null 2>&1; then
    say "→ Chiudo l'istanza in esecuzione..."
    osascript -e 'tell application "BlaBla Teams" to quit' >/dev/null 2>&1 || true
    osascript -e 'tell application "Rusty Teams" to quit' >/dev/null 2>&1 || true
    i=0
    while [ "$i" -lt 5 ] && pgrep -x "teams" >/dev/null 2>&1; do
      sleep 1
      i=$((i + 1))
    done
  fi

  say "→ Installo in $target..."
  rm -rf "$target"
  mv "$staged" "$target"

  if xattr -p com.apple.quarantine "$target" >/dev/null 2>&1; then
    xattr -dr com.apple.quarantine "$target" 2>/dev/null || true
  fi

  say "✓ BlaBla Teams ${tag:-} installata in $target!"
  if [ -z "$prefix" ]; then
    say "→ Avvio BlaBla Teams..."
    open "$target" || true
  fi
}

main "$@"
