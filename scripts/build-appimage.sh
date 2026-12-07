#!/usr/bin/env bash
# Build the Skiff AppImage inside the skiff-dev Fedora container.
#
# Why this exists: tauri's AppImage bundler runs linuxdeploy, which is
# itself an AppImage — running it needs /dev/fuse, which containers
# usually lack (symptom: "failed to run linuxdeploy"). This script
# works around it by EXTRACTING the AppImages (extraction needs no
# FUSE) and driving linuxdeploy manually. The gtk plugin bundles the
# GTK runtime libs, so the result is self-contained (~112 MB).
#
# Prereqs (one-time, inside the container):
#   dnf install -y squashfs-tools file
#   npm run tauri build -- --bundles appimage   # let it fail at the
#     linuxdeploy step — the AppDir + tools/ it leaves behind are the
#     input for this script
#
# Output: /tmp/ld/Skiff-x86_64.AppImage (in the container). Copy out:
#   podman cp skiff-dev:/tmp/ld/Skiff-x86_64.AppImage ~/skiff-rc/linux/
set -euo pipefail
B=/work/target-c/release/bundle/appimage
rm -rf /tmp/ld && mkdir -p /tmp/ld/bin && cd /tmp/ld
cp "$B/tools/"linuxdeploy-*-x86_64.AppImage ld.AppImage
cp "$B/tools/linuxdeploy-plugin-appimage.AppImage" plugin.AppImage
chmod +x ld.AppImage plugin.AppImage
mkdir x-ld x-pl x-at
(cd x-ld && ../ld.AppImage --appimage-extract >/dev/null)
(cd x-pl && ../plugin.AppImage --appimage-extract >/dev/null)
curl -sfL -o at.AppImage https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage
chmod +x at.AppImage && (cd x-at && ../at.AppImage --appimage-extract >/dev/null)
# appimagetool wrapper so the appimage plugin finds it on PATH (the
# downloaded one would hit the same FUSE wall)
printf '#!/bin/bash\nexec /tmp/ld/x-at/squashfs-root/AppRun "$@"\n' > bin/appimagetool
chmod +x bin/appimagetool
cp "$B/tools/linuxdeploy-plugin-gtk.sh" bin/linuxdeploy-plugin-gtk
chmod +x bin/linuxdeploy-plugin-gtk
export PATH=/tmp/ld/bin:$PATH
export LINUXDEPLOY_PLUGIN_PATH=/tmp/ld/x-pl/squashfs-root/usr/bin:/tmp/ld/bin
x-ld/squashfs-root/AppRun --appdir "$B/Skiff.AppDir" --plugin gtk --output appimage
ls -la /tmp/ld/Skiff-x86_64.AppImage