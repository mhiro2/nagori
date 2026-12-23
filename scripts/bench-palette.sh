#!/usr/bin/env bash
# Time the palette's own work (search store, rendering, layout) in WKWebView
# against a synthetic history. macOS only; reads no real clipboard or database.
#
#   scripts/bench-palette.sh [sizes] [samples]
#
#   sizes    comma-separated row counts to put on screen (default 50,200,1000)
#   samples  timed samples per measurement (default 30)
set -euo pipefail

if [ "$(uname -s)" != "Darwin" ]; then
  echo "bench-palette needs macOS (WKWebView)" >&2
  exit 2
fi

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
sizes="${1:-50,200,1000}"
samples="${2:-30}"
work="$(mktemp -d -t nagori-bench-palette)"
server=""
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

cd "$root/apps/desktop"
pnpm exec vite build --config vite.bench.config.ts --logLevel warn
swiftc -O -o "$work/bench-palette" "$root/scripts/bench-palette.swift"

node node_modules/vite/bin/vite.js preview --config vite.bench.config.ts --logLevel warn &
server=$!
url="http://127.0.0.1:1430/"
for _ in $(seq 50); do
  curl -fs -o /dev/null "$url" && break
  sleep 0.1
done

"$work/bench-palette" "$url?sizes=$sizes&samples=$samples"
