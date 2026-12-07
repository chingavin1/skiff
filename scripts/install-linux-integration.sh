#!/usr/bin/env bash
# M7.1: per-user Linux desktop integration for Skiff (no root required).
#
# Installs:
#   1. skiff:// protocol registration (desktop entry + icon + xdg-mime default)
#   2. KDE Dolphin service menus: "Skiff: Copy path", "Skiff: Open with Skiff"
#   3. GNOME Nautilus script-menu entries with the same two actions
#
# Usage:
#   scripts/install-linux-integration.sh              # install (per user)
#   scripts/install-linux-integration.sh --uninstall  # remove everything
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
APPS_DIR="$HOME/.local/share/applications"
ICONS_DIR="$HOME/.local/share/icons/hicolor/128x128/apps"
SERVICEMENUS_DIR="$HOME/.local/share/kio/servicemenus"
NAUTILUS_DIR="$HOME/.local/share/nautilus/scripts"
BIN_DIR="$HOME/.local/share/skiff"
HELPER="$BIN_DIR/skiff-shell-action.sh"

uninstall() {
  rm -f "$APPS_DIR/skiff.desktop" \
        "$ICONS_DIR/skiff.png" \
        "$SERVICEMENUS_DIR/skiff.desktop" \
        "$NAUTILUS_DIR/skiff-copy-path" \
        "$NAUTILUS_DIR/skiff-open-with-skiff" \
        "$HELPER"
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS_DIR" 2>/dev/null || true
  xdg-mime default '' x-scheme-handler/skiff 2>/dev/null || true
  echo "Skiff desktop integration removed."
}

if [ "${1:-}" = "--uninstall" ]; then
  uninstall
  exit 0
fi

mkdir -p "$APPS_DIR" "$ICONS_DIR" "$SERVICEMENUS_DIR" "$NAUTILUS_DIR" "$BIN_DIR" "$HOME/.config"

# 1. Protocol registration -------------------------------------------------
cp "$REPO/packaging/linux/skiff.desktop" "$APPS_DIR/skiff.desktop"
if [ -f "$REPO/app/src-tauri/icons/128x128.png" ]; then
  cp "$REPO/app/src-tauri/icons/128x128.png" "$ICONS_DIR/skiff.png"
fi
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS_DIR" 2>/dev/null || true
xdg-mime default skiff.desktop x-scheme-handler/skiff

# 2. Shared action helper ---------------------------------------------------
cp "$REPO/scripts/linux/skiff-shell-action.sh" "$HELPER"
chmod +x "$HELPER"

# 3. KDE Dolphin service menus ----------------------------------------------
cat > "$SERVICEMENUS_DIR/skiff.desktop" <<EOF
[Desktop Entry]
Type=Service
X-KDE-ServiceTypes=KonqPopupMenu/Plugin
MimeType=inode/directory;application/octet-stream;text/plain;
Actions=skiff-copy-path;skiff-open-with;

[Desktop Action skiff-copy-path]
Name=Skiff: Copy path
Icon=edit-copy
Exec=$HELPER copy-path %f

[Desktop Action skiff-open-with]
Name=Skiff: Open with Skiff
Icon=skiff
Exec=$HELPER open-local %f
EOF

# 4. GNOME Nautilus script-menu entries --------------------------------------
cat > "$NAUTILUS_DIR/skiff-copy-path" <<'EOF'
#!/usr/bin/env bash
# Nautilus: right-click -> Scripts -> Skiff: Copy path
helper="$HOME/.local/share/skiff/skiff-shell-action.sh"
args=()
while IFS= read -r p; do [ -n "$p" ] && args+=("$p"); done <<< "$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"
[ "${#args[@]}" -gt 0 ] && "$helper" copy-path "${args[@]}"
EOF
cat > "$NAUTILUS_DIR/skiff-open-with-skiff" <<'EOF'
#!/usr/bin/env bash
# Nautilus: right-click -> Scripts -> Skiff: Open with Skiff
helper="$HOME/.local/share/skiff/skiff-shell-action.sh"
args=()
while IFS= read -r p; do [ -n "$p" ] && args+=("$p"); done <<< "$NAUTILUS_SCRIPT_SELECTED_FILE_PATHS"
[ "${#args[@]}" -gt 0 ] && "$helper" open-local "${args[@]}"
EOF
chmod +x "$NAUTILUS_DIR/skiff-copy-path" "$NAUTILUS_DIR/skiff-open-with-skiff"

echo "Skiff desktop integration installed (per user):"
echo "  - skiff:// protocol  -> $APPS_DIR/skiff.desktop"
echo "  - KDE service menus  -> $SERVICEMENUS_DIR/skiff.desktop"
echo "  - Nautilus scripts   -> $NAUTILUS_DIR/skiff-{copy-path,open-with-skiff}"
echo "Remove with: scripts/install-linux-integration.sh --uninstall"