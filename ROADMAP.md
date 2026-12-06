# Roadmap

## 1.0 scope (agreed)

One app, one codebase: **Windows, macOS, Linux** × **x86_64, arm64**.
Protocols: **FTP/FTPS, SFTP, WebDAV(S), SMB/CIFS (SMB2/3)**.

- Dual-pane browse / copy / move / delete / rename
- Transfer queue: progress, pause/resume (where the protocol allows),
  checksum verification, speed cap, retry
- Bookmarks & saved sessions, tabs
- Remote find, quick-look preview (text, images, PDF)
- Remote edit = temp file + external editor, re-upload on save
- OS keychain credential storage; host-key verification UI
- Auto-update; signed + notarized installers

**Out of scope for 1.0 (fenced off, revisit in 1.x):** two-way sync,
directory mount / VFS, multi-cloud storage backends.

## Milestones

**Current status (2026-12-06):** M0 complete. M1 substantially complete —
SFTP + FTP adapters live-green, byte-level transfer progress with resume in
the queue, saved sessions with OS-keychain storage, directory trees per pane,
macOS RC builds shipping via GitHub Actions (private repo). The full
WinSCP/FileZilla feature-parity plan lives in **docs/PARITY-PLAN.md**; next
phase is M1.5 (daily-driver ergonomics: folder transfer, parallel queue,
drag & drop, multi-select, FTPS, host-key UI).

| Phase | Scope | Acceptance | Est. |
|---|---|---|---|
| **M0** | Spikes: SMB via smb-rs, WebDAV resume semantics, russh SFTP, Tauri macOS chrome | RESULTS.md documents pass/fail per risk; SMB fallback decided | 1–2 wks |
| **M1** | MVP: SFTP + FTP — dual-pane browse, up/down, queue, bookmarks, keychain | Copy a 2 GB file SFTP both ways with progress; reconnect after drop | 3–4 wks |
| **M2** | WebDAV + SMB, tabs, remote search, drag-drop both ways | All four protocols at parity for list/copy/move/delete | 3 wks |
| **M3** | Resume, checksums, speed caps, quick-look, remote edit | Resume a killed 2 GB transfer; edit remote file in $EDITOR | 3 wks |
| **M4** | Packaging, signing, notarization, auto-update, settings, 1.0 | Signed installers on all 3 OSes × 2 arches; updater works | 2–3 wks |

## Risks

1. **smb-rs maturity** (young pure-Rust SMB2/3 client) → M0 spike; fallback:
   vendored fork or `smbclient` shell-out behind the same `proto` trait.
2. **WebDAV upload resume** is not universally supported → probe real servers
   in M0; UI disables resume honestly when the backend can't.
3. **macOS notarization / Windows signing** lead time → start in M4 but buy
   certs in M2.
4. **arm64 Linux CI runners** → verify in M4 CI matrix.
5. Scope creep into sync/mount → fence enforced by this document.
