#!/usr/bin/env bash
# Live FTP adapter test: starts pyftpdlib (anonymous auth), runs
# `cargo test -p skiff-core --test ftp_live`.
#
# No credentials anywhere: the test logs in anonymously (see ftp_live.rs
# header) — pyftpdlib never checks the anonymous password.
set -euo pipefail
cd "$(dirname "$0")/.."

VENV=/tmp/skiff-ftpd-venv
PORT=2121

if [ ! -x "$VENV/bin/python" ]; then
  /usr/bin/python3 -m venv "$VENV"
  "$VENV/bin/pip" -q install pyftpdlib
fi

"$VENV/bin/python" spikes/ftp_server.py >/tmp/skiff-ftpd.log 2>&1 &
SRV=$!
cleanup() { kill "$SRV" 2>/dev/null || true; wait "$SRV" 2>/dev/null || true; }
trap cleanup EXIT

for _ in $(seq 1 30); do
  if timeout 2 bash -c "exec 3<>/dev/tcp/127.0.0.1/$PORT" 2>/dev/null; then break; fi
  sleep 1
done
if ! timeout 2 bash -c "exec 3<>/dev/tcp/127.0.0.1/$PORT" 2>/dev/null; then
  echo "ftp server did not come up on :$PORT" >&2
  tail -5 /tmp/skiff-ftpd.log >&2 || true
  exit 1
fi

export SKIFF_FTP_HOST=127.0.0.1
export SKIFF_FTP_PORT="$PORT"

cargo test -p skiff-core --test ftp_live -- --nocapture --test-threads=1