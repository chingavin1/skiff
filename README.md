# Skiff

![CI](https://github.com/chingavin1/skiff/actions/workflows/ci.yml/badge.svg)
![macOS build](https://github.com/chingavin1/skiff/actions/workflows/macos-build.yml/badge.svg)
![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)

A modern, open-source dual-pane file client for **FTP/FTPS, SFTP, WebDAV and
SMB2/3** — Windows, macOS and Linux, on x86_64 and arm64.

WinSCP/FileZilla ergonomics with macOS-grade looks: two panes, a transfer
queue you can actually read, and a UI that feels at home on a Mac.

![Skiff — dual-pane file client](docs/screenshots/hero.png)

> **Status: M2 complete — protocol parity.** The daily-driver transfer engine is in:
> recursive folder transfers, parallel jobs with pause/resume/cancel,
> drag & drop, multi-select, clipboard, saved sessions with OS-keychain
> passwords, and host-key fingerprint prompting. Plus: tabs for multiple
> sessions, remote search, directory compare with one-way apply, a
> permissions editor (chmod/chown), symlink operations, and bulk rename.
> macOS release candidates are built automatically (see [Building](#building--releases)).
> Next up: transfer maturity — speed limits, checksum verification,
> quick-look, and remote editing; see [docs/PARITY-PLAN.md](docs/PARITY-PLAN.md).

## Transfers you can control

![Transfer queue with live progress](docs/screenshots/transfers.png)

- **Recursive folder transfers** with symlink-safe walking
- **Parallel job pool** (1–8 concurrent), per-item **pause / resume / cancel / retry**
- Live **speed, ETA and progress** for every transfer
- **Conflict dialog** (skip / overwrite / rename) before anything is replaced
- **Drag & drop** between panes, plus clipboard copy/move/paste (F5/F6/Ctrl+V)
- Resumable downloads where the protocol supports it (FTP REST, SFTP)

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

## Right-click everything

![Context menu](docs/screenshots/context-menu.png)

Full WinSCP-style context menus on every row: download, copy, move,
rename, delete, new folder, paste, select all.

## Features at a glance

| | |
|---|---|
| **Navigation** | Dual panes with directory trees, breadcrumb path bars, back/forward/up, editable paths, sort toggles, hidden-file toggle |
| **Selection** | Click, Ctrl+click, Shift+range, Ctrl+A; selection size shown live in the status bar |
| **File ops** | Upload, download, mkdir, rename, recursive delete (deepest-first), copy/move with progress |
| **Keyboard** | F2 rename · F5 copy · F6 move · F7 new folder · Ctrl+V paste · Delete · Enter open · Backspace up · Ctrl+A select all |
| **Sessions** | Saved connections, keychain-stored passwords, reconnect-on-startup, host-key trust store |
| **Protocols** | SFTP (russh), FTP (suppaftp) today; WebDAV and SMB2/3 landing in M2 |

## Protocol support

| Protocol | Status | Engine |
|---|---|---|
| SFTP | ✅ stable | [russh](https://github.com/Eugeny/russh) + russh-sftp |
| FTP | ✅ stable | [suppaftp](https://crates.io/crates/suppaftp) (REST resume, both directions) |
| FTPS (explicit TLS) | 🔜 M2 | suppaftp TLS |
| WebDAV | 🔜 M2 | reqwest + PROPFIND/Range-GET (resume on download) |
| SMB2/3 | 🔜 M2 | [smb2](https://crates.io/crates/smb2) (pure Rust, NTLM) |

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
| `docs/` | [PARITY-PLAN.md](docs/PARITY-PLAN.md) (the 1.0 roadmap), UI mock, screenshots |

## Building & releases

Prereqs: Rust stable, Node 22. On Linux you also need `webkit2gtk-4.1` dev
packages (Fedora: `webkit2gtk4.1-devel`, Debian/Ubuntu: `libwebkit2gtk-4.1-dev`);
on macOS: Xcode Command Line Tools.

```sh
cargo check -p skiff-core                  # engine only (works anywhere)
cd app && npm install && npm run tauri dev # desktop app
```

macOS release candidates (arm64 + x86_64 DMGs) are produced by the
`macos-build` GitHub Actions workflow — run it manually from the *Actions*
tab and download the `skiff-0.1.0-macos-*` artifacts. Every push also runs
the CI matrix (fmt + clippy-free check + tests) on Linux, macOS and Windows.

### Not in 1.0 (by design)

Two-way sync, VFS/mount, scripting engine, tunnel manager, plugin API.
See [docs/PARITY-PLAN.md](docs/PARITY-PLAN.md) for the full scope fence.

## License

MIT — see [LICENSE](LICENSE).