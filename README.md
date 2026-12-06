# Skiff

A modern, open-source dual-pane file client for **FTP/FTPS, SFTP, WebDAV and
SMB/CIFS** — Windows, macOS and Linux, on x86_64 and arm64.

WinSCP/FileZilla ergonomics with macOS-grade looks: two panes, a transfer
queue you can actually read, and a UI that feels at home on a Mac.

> **Status: M0 (spikes).** Architecture bets are being validated before M1.
> See [ROADMAP.md](ROADMAP.md) and [spikes/RESULTS.md](spikes/RESULTS.md).

## Stack

- **Shell:** Tauri 2 — small binaries, one codebase, native arm64 on all three OSes.
- **UI:** Svelte + plain CSS design tokens (Mac-style: vibrancy sidebar, overlay
  title bar, system dark mode).
- **Engine:** Rust core (`core/`) — pure-Rust protocol stacks (russh for SFTP,
  suppaftp for FTP/FTPS, reqwest-based WebDAV, smb-rs for SMB2/3). No C
  dependencies, so cross-compiling for arm64 stays boring.

## Layout

| Path | What |
|---|---|
| `core/` | Protocol-agnostic engine: `proto` trait, capabilities, transfer queue, sessions |
| `app/` | Tauri 2 + Svelte desktop shell |
| `spikes/` | M0 validation probes — each spike is a runnable binary or script |
| `docs/` | Architecture notes and the UI direction mock (`docs/ui-mock.html`) |

## Building

Prereqs: Rust stable, Node 22. On Linux you also need `webkit2gtk-4.1` dev
packages (Fedora: `webkit2gtk4.1-devel`, Debian/Ubuntu: `libwebkit2gtk-4.1-dev`);
on macOS: Xcode Command Line Tools.

```sh
cargo check -p skiff-core                  # engine only (works anywhere)
./spikes/run_webdav.sh                     # spikes, see spikes/README.md
cd app && npm install && npm run tauri dev # desktop app
```

## License

MIT — see [LICENSE](LICENSE).
