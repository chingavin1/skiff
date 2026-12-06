#!/usr/bin/env bash
# M1 spike: suppaftp against pyftpdlib (host venv, ports 2121 / passive 2122-2130).
# Usage: ./spikes/run_ftp.sh
set -euo pipefail
cd "$(dirname "$0")/.."

VENV=/tmp/skiff-ftpd-venv
[ -x "$VENV/bin/python" ] || { echo "missing $VENV — see spikes/ftp_server.py header"; exit 1; }

"$VENV/bin/python" spikes/ftp_server.py >/tmp/skiff-ftpd.log 2>&1 &
SRV=$!
trap 'kill $SRV 2>/dev/null || true; wait $SRV 2>/dev/null || true' EXIT

for _ in $(seq 1 20); do
  (exec 3<>/dev/tcp/127.0.0.1/2121) 2>/dev/null && { exec 3>&-; break; }
  sleep 0.5
done

cargo run -q -p ftp_probe -- 127.0.0.1 2121 skiffuser skiffpass
