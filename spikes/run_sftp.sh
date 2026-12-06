#!/usr/bin/env bash
# M0 spike: russh/russh-sftp client against a real OpenSSH sshd (atmoz/sftp, podman).
# Usage: ./spikes/run_sftp.sh
set -euo pipefail
cd "$(dirname "$0")/.."

command -v podman >/dev/null || { echo "podman required"; exit 1; }

SHARE=$(mktemp -d /tmp/skiff-sftp.XXXXXX)
podman rm -f skiff-sftp >/dev/null 2>&1 || true
podman run -d --name skiff-sftp \
  -p 127.0.0.1:2222:22 \
  -v "$SHARE:/home/skiffuser/share:z" \
  docker.io/atmoz/sftp skiffuser:skiffpass:1001

trap 'podman rm -f skiff-sftp >/dev/null 2>&1 || true; rm -rf "$SHARE"' EXIT

# The forwarded port accepts TCP before sshd is ready (ECONNRESET otherwise),
# so wait for the sshd process itself, then give it a beat.
for _ in $(seq 1 30); do
  podman exec skiff-sftp pgrep -x sshd >/dev/null 2>&1 && break
  sleep 1
done
sleep 1

# atmoz chroots the user to a root-owned home; make the mounted share writable
podman exec skiff-sftp chmod 777 /home/skiffuser/share

for attempt in 1 2; do
  if cargo run -q -p sftp_probe -- 127.0.0.1 2222 skiffuser skiffpass share; then
    exit 0
  fi
  if [ "$attempt" = 1 ]; then echo "(retrying after startup race...)"; sleep 2; fi
done
exit 1
