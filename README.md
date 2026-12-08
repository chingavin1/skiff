# Skiff

<img src="branding/png/icon-128.png" width="96" alt="Skiff logo" />

![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)

A modern, open-source dual-pane file client for **FTP/FTPS, SFTP, WebDAV,
SMB2/3 and S3** — Windows, macOS and Linux, on x86_64 and arm64.

WinSCP/FileZilla ergonomics with macOS-grade looks: two panes, a transfer
queue you can actually read, and a UI that feels at home on a Mac.

![Skiff — dual-pane file client](docs/screenshots/hero.png)

> **Status: the 1.x roadmap is complete** (M0–M8). Newest: **S3 object
> storage** — hand-rolled SigV4 (no SDK), multipart uploads, resumable
> downloads, custom endpoints + path-style addressing for
> MinIO/Ceph/Wasabi/R2; **UI in 59 languages**; **OS integration** —
> `skiff://` URIs, KDE service menus, Nautilus scripts; **customizable
> UI** — accent color, rebindable shortcuts, toolbar toggles; and
> **skiff-cli**, a headless binary on the same protocol core. Under
> it all: global speed limiting, SHA-256 verification, quick-look
> previews, remote editing with conflict checks, proxies (SOCKS5 /
> HTTP CONNECT), auto-reconnect with resume, GPG-signed Linux RPMs —
> built **locally**; this repo uses no GitHub Actions (no cloud-build
> billing). See [docs/PARITY-PLAN.md](docs/PARITY-PLAN.md),
> [docs/USER-GUIDE.md](docs/USER-GUIDE.md) and [docs/FAQ.md](docs/FAQ.md).

## Transfers you can control

![Transfer queue with live progress](docs/screenshots/transfers.png)

- **Recursive folder transfers** with symlink-safe walking
- **Parallel job pool** (1–8 concurrent), per-item **pause / resume / cancel / retry**
- Live **speed, ETA and progress** for every transfer
- **Conflict dialog** (skip / overwrite / rename) before anything is replaced
- **Drag & drop** between panes, plus clipboard copy/move/paste (F5/F6/Ctrl+V)
- Resumable downloads where the protocol supports it (FTP REST, SFTP
  seek, WebDAV Range-GET, SMB ranged reads)
- **Global speed limit** — token-bucket pacing, KB/s in the panel header
- **Opt-in SHA-256 verification** — re-reads the remote side after the
  transfer and fails loudly on any size/hash mismatch
- **Auto-reconnect** — connection loss holds the transfer, re-dials the
  session and resumes downloads from the partial file (capped retries)

## Multiple sessions, one window

![Tabs with independent panes](docs/screenshots/tabs.png)

- **Tabs** — each tab is its own pane pair with independent navigation
  history and path drafts, bound to its own server session
- Connect from the sidebar or the dialog; **Ctrl+T** new connection,
  **Ctrl+W** close tab
- The transfer queue is global, so in-flight transfers keep running
  (and stay resumable) while you switch tabs

## Connect once, reuse forever

![New connection dialog](docs/screenshots/connect-dialog.png)

- **Saved sessions** — host, user and start directory in plain config;
  passwords go to the **OS keychain** (macOS Keychain / Windows
  Credential Manager / Secret Service), never to disk
- **Host-key fingerprint prompting** for SFTP — unknown keys are refused
  until you verify and trust them; trusted keys are stored per session
- Per-session **start directories** (remote and local)
- SSH **key authentication** for SFTP
- **Proxy support** for SFTP & WebDAV — SOCKS5 or HTTP CONNECT, saved
  with the session (FTP deliberately excluded — see the FAQ)

## Right-click everything

![Context menu](docs/screenshots/context-menu.png)

Full WinSCP-style context menus on every row: download, copy, move,
rename, delete, new folder, paste, select all — plus quick-look,
edit-in-editor, open-with, permissions (chmod/chown), symlink operations, bulk
rename, directory compare and **folder sync/mirror** — one-way mirrors
or a two-way update (newer file wins, never deletes), always behind a
dry-run preview. A **built-in text editor** for remote files (line
numbers, Ctrl+S, conflict-checked save, timestamped `.bak` backups
before overwrites). Recursive **remote find** in glob or regex mode
(regex matches name and path), progress and cancel. Global **file
masks** (`*.log;!.git*` include/exclude) with per-session overrides
filter listings, sync walks and find. Unfinished transfers survive a
restart — Skiff offers to **resume the queue** on next launch
(downloads resume where possible, uploads restart). Saved sessions
organize into **sidebar groups** and reorder by drag. SFTP can
authenticate through **ssh-agent / Pageant**, and FTP sessions pick a
**character set** (UTF-8, Latin-1, CP1250/1252, Shift-JIS, GBK…) for
commands and listings. The transfers panel carries a live **speed
sparkline**, and completed transfers raise an **OS notification**
(toggleable).

**`skiff-cli`** ships alongside the GUI: a headless binary reusing the
same protocol core — `ls`, `get`, `put` and `sync` (two-way / mirror,
with `--dry-run`) against session profiles shared with the GUI
(config dir + OS keyring), so scripts can use the same servers without
re-entering credentials.

**Customizable UI**: accent color (picker + presets, applied via the
`--accent` token), rebindable keyboard shortcuts (record-then-press,
per-action reset), toolbar toggles for the Synchronize button and
status bar, and a **59-language UI** — the Settings picker lists every
language in its native script (English, Deutsch, Français, 日本語,
中文, العربية, …), the choice persists in settings.json, and missing
strings fall back to English gracefully.

## Features at a glance

| | |
|---|---|
| **Navigation** | Dual panes with directory trees, breadcrumb path bars, back/forward/up, editable paths, sort toggles, hidden-file toggle |
| **Selection** | Click, Ctrl+click, Shift+range, Ctrl+A; selection size shown live in the status bar |
| **File ops** | Upload, download, mkdir, rename, recursive delete (deepest-first), copy/move with progress |
| **Sync** | Folder synchronize: mirror either direction or two-way update (newer wins, never deletes); dry-run preview; copies run through the transfer queue |
| **Editor** | Built-in remote text editor: line-number gutter, Ctrl+S save with size+mtime conflict check, dirty-guarded discard; open-with system app; `.bak` backups before overwrites (setting, default on) |
| **Keyboard** | F2 rename · F5 copy · F6 move · F7 new folder · Ctrl+V paste · Delete · Enter open · Backspace up · Ctrl+A select all |
| **Sessions** | Saved connections, keychain-stored passwords, reconnect-on-startup, host-key trust store |
| **Protocols** | SFTP, FTP/FTPS, WebDAV, SMB2/3, S3 — all live, one `Proto` trait |
| **Languages** | 59 UI translations, native-script picker, per-install persistence; English baseline with graceful fallback |

## Protocol support

| Protocol | Status | Engine |
|---|---|---|
| SFTP | ✅ stable | [russh](https://github.com/Eugeny/russh) + russh-sftp (seek resume, proxy tunnel) |
| FTP | ✅ stable | [suppaftp](https://crates.io/crates/suppaftp) (REST resume both directions, active mode, keep-alive) |
| FTPS (explicit TLS) | ✅ stable | suppaftp TLS + certificate fingerprint prompting |
| WebDAV | ✅ stable | reqwest + PROPFIND/Range-GET (resume on download, proxy) |
| SMB2/3 | ✅ stable | [smb2](https://crates.io/crates/smb2) (pure Rust, NTLM; SMB1 deliberately absent) |
| S3 | ✅ new | hand-rolled SigV4 (no SDK) — multipart uploads, Range-resume downloads, path-style for MinIO/Ceph/Wasabi/R2 |

![S3 connection dialog](docs/screenshots/s3-connect.png)

All protocols implement one `Proto` trait in `skiff-core` — the UI never
talks to a protocol directly, and capabilities (resume, mkdir, symlinks…)
are reported per adapter.

## Stack

- **Shell:** Tauri 2 — small binaries, one codebase, native arm64 on all three OSes.
- **UI:** Svelte 5 + plain CSS design tokens (Mac-style dark UI, vibrancy
  sidebar, overlay title bar, system font stack).
- **Engine:** Rust core (`core/`) — pure-Rust protocol stacks. No C
  dependencies, so cross-compiling for arm64 stays boring.

## Layout

| Path | What |
|---|---|
| `core/` | Protocol-agnostic engine: `Proto` trait, capabilities, transfer I/O, adapters |
| `app/` | Tauri 2 + Svelte desktop shell (commands, sessions, keychain) |
| `spikes/` | M0 validation probes — each spike is a runnable binary or script |
| `docs/` | [PARITY-PLAN.md](docs/PARITY-PLAN.md) (scope fence & parity status), [ROADMAP-1.x.md](docs/ROADMAP-1.x.md) (1.x roadmap — complete), [GAP-ANALYSIS.md](docs/GAP-ANALYSIS.md) (vs WinSCP/FileZilla/Cyberduck), [USER-GUIDE.md](docs/USER-GUIDE.md), [FAQ.md](docs/FAQ.md), [SIGNING.md](docs/SIGNING.md), [UPDATER.md](docs/UPDATER.md), GPG public key, screenshots |
| `scripts/` | Build & QA tooling: `build-appimage.sh` (container recipe), `shots.mjs` (mock-UI screenshot driver) |

## Building & releases

Prereqs: Rust stable, Node 22. On Linux you also need `webkit2gtk-4.1` dev
packages (Fedora: `webkit2gtk4.1-devel`, Debian/Ubuntu: `libwebkit2gtk-4.1-dev`);
on macOS: Xcode Command Line Tools.

```sh
cargo check -p skiff-core                  # engine only (works anywhere)
cd app && npm install && npm run tauri dev # desktop app
```

**Linux RPMs** are the current test vehicle: built in a Fedora container
(recipe in [docs/PARITY-PLAN.md](docs/PARITY-PLAN.md)) and **GPG-signed**.
Import [docs/skiff-public.key](docs/skiff-public.key) once
(`sudo rpm --import skiff-public.key`) and dnf verifies every install;
key handling is documented in [docs/SIGNING.md](docs/SIGNING.md).

**No GitHub Actions** — this repo runs no CI by maintainer decision
(no cloud-build billing). Everything is built and tested locally: the
Fedora container produces the GPG-signed RPM and the AppImage
(`scripts/build-appimage.sh`), and `cargo test` covers the core.
Release artifacts + SHA256SUMS go onto GitHub Releases manually. A
complete 3-OS × 2-arch release workflow (dmg, deb, rpm, AppImage, msi,
nsis + signature-checked update bundles) is archived at
[docs/workflows/](docs/workflows/) — inert there, ready to restore if
self-hosted runners are ever used.

### Beyond 1.x (by design)

VFS/mount, scripting engine, generic tunnel manager, plugin API. Two-way
sync **is** in (newer-file-wins, never deletes). See
[docs/PARITY-PLAN.md](docs/PARITY-PLAN.md) for the full scope fence.

## License

MIT — see [LICENSE](LICENSE).