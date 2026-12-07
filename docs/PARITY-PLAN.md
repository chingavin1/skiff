# Skiff ↔ WinSCP / FileZilla parity plan

Goal: make Skiff a credible daily driver next to WinSCP and FileZilla for
FTP/FTPS/SFTP/WebDAV/SMB work on Windows, Linux and macOS (x86_64 + arm64).

This document is the gap analysis and the phased plan to close it. It extends
`ROADMAP.md` (M1–M4) with concrete feature work. The original 1.0 fence
(two-way sync, VFS/mount, multi-cloud backends) was revised for 1.x:
two-way sync shipped in M5.1, cloud backends are planned for M8 — see
`ROADMAP-1.x.md` / `GAP-ANALYSIS.md`; VFS/mount remains out of scope.

Status baseline: RC build 4 — SFTP + FTP live-green, dual-pane UI with
directory trees, saved sessions (OS keychain), transfer queue with byte-level
progress and resume (both directions), rename/delete/mkdir, local FS ops.

---

## 1. What "parity" means here

WinSCP and FileZilla converge on a common feature set. We target that common
set, not every niche feature of either. A user should be able to switch from
either tool to Skiff for day-to-day work without missing a core affordance.

Explicitly **post-1.0 (fence)**: WinSCP-style scripting/automation engine,
generic SSH tunnel manager, "keep remote up to date", plugin/extension API,
full i18n (English-only for 1.0; string table extracted so translation is
cheap later).

Deliberately **out of scope** (decided, not missing): SCP — legacy
protocol deprecated upstream in favour of SFTP; Skiff supports SFTP only
(rationale in `docs/FAQ.md`). SMB1 — legacy and insecure, SMB2/3 only.

## 2. Gap analysis

Legend: ✅ done · 🔶 partial · ❌ missing. Milestone = where it lands.

### 2.1 Transfers

| Feature | WinSCP | FileZilla | Skiff | Land in |
|---|---|---|---|---|
| Single-file up/down with progress | ✅ | ✅ | ✅ | — |
| Resume (interrupted transfers) | ✅ | ✅ | ✅ both protocols | — |
| Recursive folder transfer | ✅ | ✅ | ❌ | M1.5 |
| Parallel transfers (N files at once) | ✅ (jobs) | ✅ (up to 10) | ❌ | M1.5 |
| Pause / resume / cancel / retry per item | ✅ | ✅ | ❌ (only auto-retry) | M1.5 |
| Persistent queue across restarts | ✅ | ✅ | ❌ | M1.5 |
| Conflict dialog (overwrite/rename/skip) | ✅ | ✅ | ❌ (silent overwrite) | M1.5 |
| Speed limit | ✅ | ✅ | ❌ | M3 |
| Checksum verification | ✅ (hash dialog) | ✅ | ❌ | M3 |
| Transfer log window | ✅ | ✅ | ❌ | M1.5 |
| Drag & drop between panes | ✅ | ✅ | ❌ | M1.5 |
| Speed shown in queue | ✅ | ✅ | ❌ | M1.5 (cheap once progress exists) |

### 2.2 File operations

| Feature | WinSCP | FileZilla | Skiff | Land in |
|---|---|---|---|---|
| Multi-select (ctrl/shift, select all) | ✅ | ✅ | ❌ (single) | M1.5 |
| Clipboard copy / move / paste | ✅ | ✅ | ❌ | M1.5 |
| Context (right-click) menus | ✅ | ✅ | ❌ | M1.5 |
| Keyboard shortcuts (F2/F5/F6/F7/Del/Enter/Bksp) | ✅ | ✅ | ❌ | M1.5 |
| Permissions editor (chmod) | ✅ | ✅ | ❌ | M2 |
| Ownership (chown, SFTP) | ✅ | ✅ | ❌ | M2 |
| Symlinks (SFTP) | ✅ | ✅ | ❌ (listed, not operable) | M2 |
| Remote find / search | ✅ | ✅ (server-dep.) | ❌ | M2 |
| Directory comparison / 1-way sync view | ✅ (sync) | ✅ (compare) | ❌ | M2 |
| Bulk rename (regex) | ✅ | ✅ | ❌ | M2 |
| Recursive delete of folders | ✅ | ✅ | 🔶 (rmdir only) | M1.5 |

### 2.3 Sessions & protocols

| Feature | WinSCP | FileZilla | Skiff | Land in |
|---|---|---|---|---|
| SFTP (key + password) | ✅ | ✅ | ✅ | — |
| FTP + FTPS (explicit TLS) | ✅ FTPES | ✅ | 🔶 FTP only | M1.5 |
| WebDAV / WebDAVS | ✅ | ✅ | ✅ full (6 live tests) | M2 ✅ |
| SMB2/3 | ❌ (FTP-family tool) | ❌ | ✅ full (6 live tests) | M2 ✅ |
| Saved sessions + keychain storage | ✅ | ✅ (site manager) | ✅ | — |
| Per-session start dirs (local + remote) | ✅ | ✅ | ❌ | M1.5 |
| Host-key verification UI | ✅ | ✅ | ❌ (TOFU silent) | M1.5 |
| Passive/active mode + IPv6 | ✅ | ✅ | 🔶 passive only | M2 |
| Proxy (SOCKS/HTTP) | ✅ | ✅ | ❌ | M3 |
| Anti-idle keep-alive + auto-reconnect | ✅ | ✅ | ❌ | M3 |
| SSH agent / Pageant | ✅ | ❌ | ❌ | post-1.0 |
| Tabs (multiple pairs per window) | ✅ | ✅ | ❌ | M2 |

### 2.4 Editing & preview

| Feature | WinSCP | FileZilla | Skiff | Land in |
|---|---|---|---|---|
| Remote edit (temp file + $EDITOR, re-upload) | ✅ | ✅ | ❌ | M3 |
| Quick-look preview (text/image/PDF) | ✅ | ❌ | ❌ | M3 |
| Open with external app (download→open) | ✅ | ✅ | ❌ | M3 |
| Internal editor with save-back | ✅ | ✅ | ❌ | M3 (stretch) |

### 2.5 UX & polish

| Feature | WinSCP | FileZilla | Skiff | Land in |
|---|---|---|---|---|
| Directory trees per pane | ✅ | ✅ | ✅ | — |
| Sort options + hidden-files toggle | ✅ | ✅ | 🔶 (fixed sort) | M1.5 |
| Selection summary (count/size in status) | ✅ | ✅ | 🔶 | M1.5 |
| Dark mode / Mac chrome | ✅ | ✅ | ✅ | — |
| Settings/preferences window | ✅ | ✅ | ❌ | M4 |
| Auto-update | ✅ | ✅ | ❌ | M4 |
| Signed + notarized installers | ✅ | ✅ | ❌ | M4 |
| Windows (msi/nsis) + Linux (deb/rpm/AppImage) packages | ✅ | ✅ | ❌ | M4 |

## 3. Phased plan

Each phase ends with a testable RC on macOS (same CI path as today) plus the
Linux/Windows matrices once M4 starts.

### M1.5 — daily-driver ergonomics (next ~2 weeks)
The table-stakes layer; nothing else matters if these are missing.
1. Recursive folder transfer (walk + per-file items in the queue).
2. Parallel transfer engine: N concurrent jobs (default 2, cap 8), per-job
   cancel; queue items pause/resume/retry; queue persisted to config dir.
3. Conflict dialog on existing targets: overwrite / keep both / skip / apply
   to all.
4. Multi-select (click, ctrl-click, shift-range, Ctrl+A) driving all bulk ops.
5. Clipboard copy/move/paste between panes (same-protocol copy = server-side
   where possible: SFTP `rename`-based move, FTP RNFR/RNTO; cross-pane copy =
   download+upload).
6. Drag & drop between panes (HTML5 DnD over the file lists).
7. Context menus on rows + panes; keyboard shortcuts (F2 rename, F5 copy,
   F6 move, F7 mkdir, Del, Enter, Backspace, Ctrl+A, Ctrl+L focus path bar).
8. Recursive folder delete (confirm with item count).
9. FTPS: suppaftp TLS feature, explicit AUTH TLS option in the connect
   dialog; cert-validation UI (accept/reject + remember) — folds into #10.
10. Host-key UI: first-connect prompt (fingerprint, accept/reject), known
    hosts store per session, replace silent TOFU.
11. Sort/hidden toggles + selection summary in the status bar.
12. Per-session start directories (saved in the session entry).
13. Transfer log view (append-only, per-session, saveable).
Acceptance: move a 5 GB tree SFTP both ways with parallel jobs, pause one,
cancel another, resume the queue after restart; FTPS to a pyftpdlib-TLS
server; drag a folder across panes.

### M2 — protocol parity + power navigation (~3 weeks) — ✅ COMPLETE
1. ✅ WebDAV adapter (reqwest; PROPFIND listing, PUT/GET, MKCOL, MOVE,
   Range resume on download; upload resume stays whole-file PUT — documented.
   Landed with 6 live tests against ephemeral rclone; also fixed the transfer
   cancellation signal — count_io now aborts with BrokenPipe, since tokio
   retries Interrupted forever).
2. ✅ SMB2/3 adapter (crate: `smb2` 0.43.4 — pure Rust, NTLM, no sspi/pkcs1,
   so no lockfile conflict with russh). Offset reads via `FileReader::read_at`
   give download resume; streaming `FileWriter` for uploads (upload resume
   deferred to M3 — crate has `open_file_writer_resume`, needs version checks
   first). `auto_reconnect` on: the crate replays idempotent ops across
   reconnects. Live tests: `core/tests/smb_live.rs` (6 tests) runs against a
   throwaway Samba in podman (`dperson/samba`; note its default share is
   READ-ONLY — share spec `name;/path;browsable;ro;guest` needs an explicit
   `no`); env-gated via SKIFF_SMB_ADDR, recipe in the test header. First run
   caught a real bug: resume overwrote the prefix (missing seek to offset
   before write_all) — fixed. The crate's own `TestServers` hardcodes the
   `docker` CLI, hence podman directly.
3. ✅ Tabs: per-tab pane pair + navigation history + session binding;
   tab bar with close/＋ buttons, Ctrl+T (connect) / Ctrl+W (close). The
   transfer queue stays global — items capture their session id, so
   mid-flight transfers survive tab switches. Verified in mock mode: two
   sessions in separate tabs keep independent remote paths across
   switches; closing the last session tab resets to a fresh "New tab".
4. ✅ Remote find: recursive walk over the Proto trait (all four protocols),
   case-insensitive glob (* and ?), progress events + a cancel registry
   (mirrors transfers), 2000-result cap with truncation notice; results
   panel with reveal-in-pane (navigates + selects). 3 glob unit tests;
   verified end-to-end in mock mode (search, reveal, no-match).
5. ✅ Directory comparison: the two panes (local ⇄ remote) snapshot-diffed
   by name; directories by existence, files by size + mtime (±2s). Statuses:
   same / differs / local-only / remote-only, differences-only filter,
   Ctrl+D or the ⇄ pane button. One-way "Make left like right" apply:
   confirmation modal (in-app, counts shown), copies right→left through the
   transfer queue (folders expand recursively, overwrites), deletes left-only
   items. Read-only compare + explicit one-way apply — NOT two-way sync;
   fence respected. Remote-vs-remote compare deferred (needs cross-session
   picker). Verified in mock mode: classification, modal counts, queue
   enqueue, cancel.
6. ✅ Permissions editor: right-click → Permissions… (remote pane) opens an
   rwx checkbox grid (owner/group/other) with live octal + symbolic preview;
   bulk-applies to the whole selection (right-click inside a multi-selection
   now preserves it). SFTP: mode-only setstat + chown (UID/GID fields, shown
   for SFTP sessions, server-permitted only). FTP: SITE CHMOD (capability
   flipped on; 5xx from unsupporting servers surfaces). WebDAV/SMB: clean
   Unsupported. Local listings now carry real Unix modes too. Live test
   chmod_roundtrip added (env-gated). Mock-verified: single + bulk apply,
   bit toggling, chown row gating.
7. ✅ Symlink operations: SFTP readlink/create/delete via the Proto trait
   (symlink/readlink with Unsupported defaults; delete reuses remove).
   Rows carry a ↳ badge + "(symlink)" tooltip (is_symlink on every DTO;
   local listings detect via DirEntry::file_type, which doesn't follow).
   Context menu: "Show target" on symlink entries, "New symlink…" on blank
   remote area (link name + target dialog). FTP: detection flows through
   MLSD facts; following is server-side (paths just work). WebDAV/SMB:
   clean Unsupported. Live test symlink_roundtrip added (env-gated).
   Mock-verified: badge, show-target, create flow.
8. ✅ Bulk rename: select 2+ items in either pane → right-click → Bulk
   rename… — two modes with a live old→new preview: regex find & replace
   (case-insensitive option) and numbering (prefix + start + padding +
   suffix, extension kept, numbers follow sort order). Invalid results,
   duplicates, and collisions with unselected names are flagged red and
   excluded; "unchanged" rows are muted. Apply button counts real changes
   only, then reloads the pane. Frontend-only (reuses rename_local /
   rename_remote). Mock-verified: regex preview, numbering, apply count.
9. ✅ FTP active mode + IPv6 + keep-alive: connect-dialog "Active mode"
   checkbox (FTP/FTPS only) → FtpConfig.active → suppaftp active_mode()
   (secure ControlPeer default kept — anti-bounce). IPv6: bare literals get
   brackets for ToSocketAddrs (normalize_host, unit-tested). Keep-alive:
   NOOP every 30s on a spawned task sharing the control mutex, stopped via
   Drop flag. LIVE-VERIFIED: active_mode_round_trip passes against real
   pyftpdlib (ftp_live 3/3). Note: the active-mode choice isn't persisted
   with saved sessions yet (reconnects default to passive).
Acceptance: all four protocol families browse/copy/move/delete/rename at
parity in one build; compare-view resolves a 1000-file drift in < 5 s.

### M3 — transfer maturity + editing (~3 weeks)
1. ✅ Speed limiter — token-bucket (`core/src/throttle.rs`): debt model so large
   chunks pace correctly instead of deadlocking; chained per-job + global
   buckets; gates `CountingWriter`/`CountingReader` polls (Pending +
   scheduled wakeup) and SMB's manual chunk loops (`wait().await`).
   App-wide limit set from the Transfers panel header (KiB/s); 5 unit tests.
2. ✅ Checksum verification — opt-in "Verify" toggle in the Transfers panel:
   completed transfers re-fetch the remote side into a temp file and compare
   size + SHA-256 of both sides (protocol-agnostic; cancel-aware; honours the
   global speed limit). Per-protocol streamed ranged re-reads (no temp file)
   and per-transfer checkboxes are follow-ups; verify-phase progress is not
   yet reported in the queue UI.
3. ✅ Quick-look — context menu on remote files: text (256 KiB head via
   `Proto::read_range`, truncation flagged), images (10 MiB cap, blob URL),
   PDFs (32 MiB cap, webview blob), binary fallback with size. Escape closes;
   keyboard paging through a multi-selection is a follow-up. Local-pane
   previews use `quick_look_local` (same classification, local reads).
4. ✅ Remote edit — context "Edit in editor": temp download (8 MiB cap) →
   $VISUAL/$EDITOR (whitespace-split; vim/notepad fallback) launched in a
   terminal (konsole/gnome-terminal/xterm; Terminal.app via osascript;
   cmd start on Windows) → Done/Discard dialog → conflict check (size+mtime
   vs download time) → re-upload, temp always cleaned. "Open with" external
   app and editor-exit auto-detection are follow-ups.
5. ✅ Proxy support — SOCKS5 (tokio-socks) + hand-rolled HTTP CONNECT, 15s setup timeout;
   SFTP via russh connect_stream(tunnel), WebDAV via reqwest Proxy (socks feature);
   connect-dialog field persists with saved sessions. FTP deliberately excluded:
   suppaftp has no data-channel hook, so a control-only tunnel would bypass the proxy
   for transfer bytes. Live-proxy verification **done** (2026-12-07): SOCKS5 → SFTP 3/4 live
   tests through a throwaway SOCKS5 proxy; HTTP proxy → WebDAV 6/6 through
   a throwaway HTTP proxy (absolute-form forwarding — plain HTTP through a
   proxy is not CONNECT). The 4th SFTP test (symlink) fails against
   atmoz/sftp with or without the proxy; documented in `sftp_live.rs`.
6. ✅ Auto-reconnect — connection-loss errors (keyword classifier, capped at 6
   attempts) hold the transfer, re-dial the session from its stored connect
   config (SessionRec), cancel-aware 2s pause, then retry: downloads resume
   from the partial file, uploads restart (no append in adapters). 'transfer-
   retry' event emitted; frontend tracks attempt count. Follow-ups: visible
   retry badge on the transfer card, re-list after reconnect, live kill-test.
7. Internal editor (stretch; only if external-editor flow feels weak).
Acceptance: edit a remote config in $EDITOR and see it updated server-side;
throttle a transfer to 5 MB/s; verify a 2 GB download by hash.

### M4 — packaging, trust, 1.0 (~2–3 weeks)
1. 🔶 Code signing — Linux GPG/RPM signing DONE (free: key generated,
   RPMs signed + verified, pubkey docs/skiff-public.key, install/verify
   steps in USER-GUIDE/FAQ/SIGNING). macOS/Windows scaffolded
   (docs/SIGNING.md: purchases, secret names, plug-in points; the
   archived release workflow wires them conditionally) — BLOCKED on
   user procurement; until then, signing steps run locally.
   Unsigned first-run steps documented in the FAQ.
2. ✅ (scaffold) Tauri updater — plugin + registration, signing keypair
   generated (private key in ~/skiff-rc/keys/, never the repo), pubkey in
   tauri.conf.json, Settings 'Check for updates' button (mock-verified).
   Remaining: real endpoint (placeholder updates.invalid), signed 0.2.0
   artifact, install-and-relaunch (tauri-plugin-process). Procedure in
   docs/UPDATER.md.
3. 🔶 Installers — rpm built+tested locally (current RPM vehicle);
   AppImage built locally via scripts/build-appimage.sh (FUSE-less
   container workaround; 112 MB artifact, sha in SHA256SUMS-linux.txt).
   Full cross-platform set (dmg/app, deb, nsis/msi) would need the
   archived release workflow on self-hosted runners or manual per-OS
   builds; linux-arm64 cross is noted in the archived workflow.
4. ✅ Settings window — gear button in the tab bar; settings.json in the config
   dir (same pattern as sessions.json). Wired: editor command (overrides
   $VISUAL/$EDITOR for remote edit), global speed limit (KB/s, applied at
   startup + on save), verify-by-default, default proxy (stored; dialog
   pre-fill is a follow-up). Keys/logs sections land with those features.
5. ❌ CI retired — the repo uses NO GitHub Actions (maintainer
   decision: no cloud-build billing). release.yml, ci.yml and
   macos-build.yml are archived at docs/workflows/ (inert — GitHub only
   executes .github/workflows/). Local verification instead: cargo test
   (core) + container builds + headless-Chromium mock-UI checks
   (scripts/shots.mjs).
6. ✅ Docs — docs/USER-GUIDE.md (install, connect incl. proxy/host-key,
   navigation, transfers incl. limits/verify/auto-reconnect, editing,
   settings) + docs/FAQ.md (12 questions: FTP proxy exclusion, WebDAV
   upload resume, SMB1, encodings, keychain, reconnect, sync fence,
   verification, speed limits, edits, endpoint status, platforms)
   + docs/GAP-ANALYSIS.md (WinSCP/FileZilla/Cyberduck comparison,
   missing-feature list, suggested 1.x order).
Acceptance: signed+notarized installs on all 3 OSes × 2 arches; updater
moves 0.1 → 0.2 cleanly.

## 4. Risks & mitigations

1. **SMB pkcs1 pin conflict** (sspi pins pkcs1 0.8.0-rc.x; russh wants
   ^0.8): spike proved smb-rs works standalone. Mitigation: keep the SMB
   adapter in a crate with its own pinned lockfile (sidecar process or
   vendored patch) — decided before M2 starts.
2. **WebDAV upload resume**: Content-Range PUT silently overwrites on some
   servers (spike-verified). Mitigation: whole-file PUT via temp file; UI
   never offers upload resume for WebDAV (capabilities-driven, honest).
3. **FTPS server variety** (self-signed certs, old TLS): mitigation = cert
   prompt UI with fingerprint + remember; test against pyftpdlib-TLS and
   vsftpd in CI.
4. **Keychain on Linux** (headless → no Secret Service): sessions still
   save; password prompts each connect (already the designed fallback).
5. **Signing lead time**: Apple/Windows cert procurement is calendar time,
   not code — start in M2 even though it lands in M4.
6. **Scope creep into sync**: the compare view is one-way-apply only;
   two-way sync stays fenced per ROADMAP.

## 5. Effort summary

| Phase | Theme | Est. | RC deliverable |
|---|---|---|---|
| M1.5 | Ergonomics (drag, multi-select, queue, FTPS, host keys) | ~2 wks | macOS RC 0.2 |
| M2 | WebDAV + SMB + tabs + search + compare + permissions | ~3 wks | RC 0.3 |
| M3 | Speed limits, checksums, quick-look, remote edit, proxies | ~3 wks | RC 0.4 |
| M4 | Signing, notarization, updater, installers, settings | ~2–3 wks | **1.0** |

Total to 1.0 parity: ~10–11 weeks of focused work, assuming the SMB crate
decision and cert procurement don't stall.

---

## Linux RPM build recipe (container, no macOS CI needed)

The host lacks webkit2gtk dev libs and agent sudo, so Linux bundles are
built in the `skiff-dev` podman container (root there, dnf works):

```
podman exec skiff-dev bash -c "dnf -y install webkit2gtk4.1-devel pkgconf-pkg-config nodejs"   # once
podman exec skiff-dev bash -c "export CARGO_HOME=/work/.cargo-c CARGO_TARGET_DIR=/work/target-c \
  && cd /work/app && npm run tauri build -- --bundles rpm"
```

Output: `target-c/release/bundle/rpm/Skiff-0.1.0-1.x86_64.rpm` (~7 MiB,
installs `/usr/bin/skiff` + desktop file + icons). Runtime deps on the
target host: `webkit2gtk4.1`, `gtk3` — `sudo dnf install ./Skiff-*.rpm`
resolves both automatically. Verified 2026-12-07: release build 3m38s,
RPM contents + requires checked with rpm -qpl/-qpR.

macOS builds are paused per user instruction (no GitHub Actions —
the maintainer will not pay for cloud builds); this recipe is the
stopgap for testable artifacts.
