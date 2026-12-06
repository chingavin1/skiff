#!/usr/bin/env bash
# Loop the adapter live test N times against ONE persistent container to
# measure connection stability. (Key-based auth; see note in run_sftp_live.sh.)
set -uo pipefail
cd "$(dirname "$0")/.."
NAME=skiff-sftp-loop
PORT=2225
SKIFF_USER=skiffuser
IDENTITY=/tmp/skiff-live-ed25519
ITERS=${1:-6}
cleanup() { podman rm -f "$NAME" >/dev/null 2>&1 || true; rm -f "$IDENTITY" "$IDENTITY.pub"; }
trap cleanup EXIT
rm -f "$IDENTITY" "$IDENTITY.pub"
ssh-keygen -q -t ed25519 -N '' -f "$IDENTITY"
podman rm -f "$NAME" >/dev/null 2>&1 || true
podman run -d --name "$NAME" -p "127.0.0.1:$PORT:22" docker.io/atmoz/sftp \
  "$SKIFF_USER:$(od -An -tx1 -N8 /dev/urandom | tr -d ' \n'):1001" >/dev/null
for _ in $(seq 1 30); do podman exec "$NAME" pgrep -x sshd >/dev/null 2>&1 && break; sleep 1; done
for _ in $(seq 1 30); do
  if timeout 2 bash -c 'exec 3<>/dev/tcp/127.0.0.1/'"$PORT"' && head -c 12 <&3' 2>/dev/null | grep -q '^SSH-'; then break; fi
  sleep 1
done
sleep 1
# chroot home must stay root-owned 755; writable workspace is a subdir.
podman exec "$NAME" sh -c "mkdir -p /home/$SKIFF_USER/skiff_live && chown $SKIFF_USER: /home/$SKIFF_USER/skiff_live"
podman exec -i "$NAME" sh -c "umask 077; mkdir -p /home/$SKIFF_USER/.ssh; cat > /home/$SKIFF_USER/.ssh/authorized_keys; chown -R $SKIFF_USER: /home/$SKIFF_USER/.ssh" < "$IDENTITY.pub"
export SKIFF_SFTP_HOST=127.0.0.1 SKIFF_SFTP_PORT="$PORT" SKIFF_SFTP_USER="$SKIFF_USER"
OKC=0
BADC=0
for i in $(seq 1 "$ITERS"); do
  if cargo test -q -p skiff-core --test sftp_live full_round_trip >/dev/null 2>&1; then
    OKC=$((OKC+1))
  else
    BADC=$((BADC+1))
  fi
done
echo "RESULT: ok=$OKC bad=$BADC of $ITERS"
echo "--- sshd log tail:"
podman logs "$NAME" 2>&1 | tail -6