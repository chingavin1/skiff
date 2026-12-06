#!/usr/bin/env bash
# M0 spike: WebDAV semantics against `rclone serve webdav` (local, disposable).
# Usage: ./spikes/run_webdav.sh
set -euo pipefail
cd "$(dirname "$0")/.."

command -v rclone >/dev/null || { echo "rclone required"; exit 1; }

ROOT=$(mktemp -d /tmp/skiff-webdav.XXXXXX)
trap 'kill $SRV 2>/dev/null || true; rm -rf "$ROOT"' EXIT

echo "hello skiff webdav" > "$ROOT/hello.txt"
head -c 1048576 /dev/urandom > "$ROOT/blob.bin"

rclone serve webdav "$ROOT" --addr 127.0.0.1:18081 --user skiff --pass skiffpass \
  > /tmp/skiff-webdav.log 2>&1 &
SRV=$!
sleep 1.5

cargo run -q -p webdav_probe -- http://127.0.0.1:18081 skiff skiffpass
