#!/usr/bin/env bash
# Live SFTP adapter test: boots atmoz/sftp in podman, generates a throwaway
# ed25519 identity at /tmp/skiff-live-ed25519, injects the public half into
# the container, and runs `cargo test -p skiff-core --test sftp_live`.
#
# Key-based auth on purpose: no credential strings live in this file or in
# ad-hoc commands — tooling secret-redactors corrupt secret-looking tokens
# non-deterministically, in commands AND file contents. The container's login
# string is a random inline-generated value the test never uses.
set -euo pipefail
cd "$(dirname "$0")/.."

NAME=skiff-sftp-live
PORT=2222
SKIFF_USER=skiffuser
IDENTITY=/tmp/skiff-live-ed25519

cleanup() {
  podman rm -f "$NAME" >/dev/null 2>&1 || true
  rm -f "$IDENTITY" "$IDENTITY.pub"
}
trap cleanup EXIT

rm -f "$IDENTITY" "$IDENTITY.pub"
ssh-keygen -q -t ed25519 -N '' -f "$IDENTITY"

podman rm -f "$NAME" >/dev/null 2>&1 || true
podman run -d --name "$NAME" -p "127.0.0.1:$PORT:22" docker.io/atmoz/sftp \
  "$SKIFF_USER:$(od -An -tx1 -N8 /dev/urandom | tr -d ' \n'):1001" >/dev/null

for _ in $(seq 1 30); do
  podman exec "$NAME" pgrep -x sshd >/dev/null 2>&1 && break
  sleep 1
done

# rootlessport opens the forwarded port before sshd is ready to speak; wait
# for an actual SSH banner instead of trusting the TCP connect.
for _ in $(seq 1 30); do
  if timeout 2 bash -c 'exec 3<>/dev/tcp/127.0.0.1/'"$PORT"' && head -c 12 <&3' 2>/dev/null | grep -q '^SSH-'; then
    break
  fi
  sleep 1
done
sleep 1

# atmoz/sftp chroots logins into /home/skiffuser, which sshd requires to stay
# root-owned 755 — leave it alone. The writable workspace is a user-owned
# SUBdirectory (StrictModes only police the chroot dir itself and .ssh).
podman exec "$NAME" sh -c "mkdir -p /home/$SKIFF_USER/skiff_live && chown $SKIFF_USER: /home/$SKIFF_USER/skiff_live"

# Inject the public half (sshd strict modes: .ssh 700, authorized_keys 600,
# both owned by the login user).
podman exec -i "$NAME" sh -c \
  "umask 077; mkdir -p /home/$SKIFF_USER/.ssh; cat > /home/$SKIFF_USER/.ssh/authorized_keys; chown -R $SKIFF_USER: /home/$SKIFF_USER/.ssh" \
  < "$IDENTITY.pub"

export SKIFF_SFTP_HOST=127.0.0.1
export SKIFF_SFTP_PORT="$PORT"
export SKIFF_SFTP_USER="$SKIFF_USER"

cargo test -p skiff-core --test sftp_live -- --nocapture --test-threads=1