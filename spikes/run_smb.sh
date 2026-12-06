#!/usr/bin/env bash
# M0 spike: SMB2/3 against dperson/samba in podman (rootless, high port).
# Usage: ./spikes/run_smb.sh
set -euo pipefail
cd "$(dirname "$0")/.."

command -v podman >/dev/null || { echo "podman required"; exit 1; }

podman rm -f skiff-smb >/dev/null 2>&1 || true
# -s format (from the image's own usage): "<name>;/path>[;browse;readonly;guest;users;...]"
# users are created with -u "user;password"; -p fixes share ownership/permissions
podman run -d --name skiff-smb \
  -p 127.0.0.1:1445:445 \
  -v skiffshare:/share \
  docker.io/dperson/samba \
  -p \
  -u "skiffuser;skiffpass" \
  -s "skiff;/share;yes;no;no;skiffuser"

trap 'podman rm -f skiff-smb >/dev/null 2>&1 || true' EXIT

# Wait for smbd to be actually ready — the forwarded port opens before
# smbd finishes starting, and connecting too early gets ECONNRESET.
for _ in $(seq 1 30); do
  podman logs skiff-smb 2>&1 | grep -q "daemon_ready" && break
  sleep 1
done

cd spikes/smb_probe && cargo run -q -- 127.0.0.1 1445 skiffuser skiffpass skiff
