#!/usr/bin/env bash
# M7.1 shell-integration action helper for Skiff.
#
# Used by the KDE Dolphin service menus and the GNOME Nautilus script
# entries installed by scripts/install-linux-integration.sh.
#
# Usage: skiff-shell-action.sh copy-path|open-local <path-or-file-url>...
#
#   copy-path   copy the selected path(s) to the clipboard (newline-separated)
#   open-local  hand the selection to Skiff via skiff://local?path=...
#               (files resolve to their parent directory — Skiff's panes
#               browse directories)
set -euo pipefail

action="${1:-}"
shift || true

to_path() {
  # Accept file:/// URLs or plain paths; print a plain path.
  local a="$1"
  case "$a" in
    file://*) printf '%s' "${a#file://}" | sed 's/%20/ /g' ;;
    *) printf '%s' "$a" ;;
  esac
}

# Percent-encode the characters that would break a query parameter.
uri_encode() {
  printf '%s' "$1" | sed 's/ /%20/g; s/?/%3F/g; s/#/%23/g; s/&/%26/g; s/=/%3D/g'
}

copy_to_clipboard() {
  local text="$1"
  if command -v wl-copy >/dev/null 2>&1; then
    printf '%s' "$text" | wl-copy
  elif command -v xclip >/dev/null 2>&1; then
    printf '%s' "$text" | xclip -selection clipboard
  elif command -v xsel >/dev/null 2>&1; then
    printf '%s' "$text" | xsel --clipboard --input
  else
    printf '%s\n' "$text"
    echo "(no clipboard tool found — path printed above)" >&2
  fi
}

case "$action" in
  copy-path)
    [ "$#" -gt 0 ] || { echo "copy-path: no selection" >&2; exit 2; }
    paths=()
    for a in "$@"; do paths+=("$(to_path "$a")"); done
    copy_to_clipboard "$(printf '%s\n' "${paths[@]}")"
    ;;
  open-local)
    [ "$#" -gt 0 ] || { echo "open-local: no selection" >&2; exit 2; }
    for a in "$@"; do
      p="$(to_path "$a")"
      # Skiff's panes browse directories: a file selection opens its parent.
      if [ ! -d "$p" ]; then p="$(dirname "$p")"; fi
      enc="$(uri_encode "$p")"
      if ! xdg-open "skiff://local?path=${enc}" >/dev/null 2>&1; then
        echo "skiff:// protocol not registered — run scripts/install-linux-integration.sh" >&2
        exit 1
      fi
    done
    ;;
  *)
    echo "usage: $0 copy-path|open-local <path-or-url>..." >&2
    exit 2
    ;;
esac