# Archived GitHub Actions workflows

This repo **does not use GitHub Actions** (maintainer decision — no
cloud-build billing). GitHub only executes files under `.github/workflows/`,
so these archived copies are inert. They are kept because the machinery
is fully written and validated:

- `release.yml` — 3-OS × 2-arch release matrix (macOS arm64/x86_64,
  Linux x86_64/aarch64, Windows x86_64) with conditional code-signing
  env and an updater-manifest signing job.
- `ci.yml` — core checks (fmt + clippy + tests) across three OSes.
- `macos-build.yml` — manual macOS DMG builder (paused earlier).

To ever use them again: move a file back to `.github/workflows/` (e.g.
alongside a self-hosted runner installation). Builds meanwhile run
locally: Fedora container (RPM/AppImage — `scripts/build-appimage.sh`)
+ `cargo test` + `scripts/shots.mjs` mock-UI checks.
