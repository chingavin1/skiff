# M0 spikes

Each spike validates one architectural risk before M1 locks things in.
Run via the helper scripts; every finding is recorded in [RESULTS.md](RESULTS.md).

| Spike | Risk it de-risks | How to run |
|---|---|---|
| `sftp_probe` | russh + russh-sftp can do real SFTP ops (auth, list, put/get) | `cargo run -p sftp_probe` |
| `webdav_probe` | WebDAV semantics: PROPFIND, PUT, **Range GET** (download resume), **Range PUT** (upload resume — expected to fail) | `./spikes/run_webdav.sh` (needs rclone) |
| `smb_probe` | Pure-Rust SMB2/3 client against a real samba share | `./spikes/run_smb.sh` (needs podman) |
| Tauri macOS chrome | Vibrancy / overlay title bar can't be exercised on Linux | config skeleton + [TAURI-VIBRANCY.md](TAURI-VIBRANCY.md) |

Spikes are throwaway by design: they are workspace members so they compile in
CI, but nothing in `core/` depends on them.
