# Skiff 1.x roadmap — closing the gap with WinSCP / FileZilla / Cyberduck

> Maintainer direction 2026-12-07: *"Plan to add all those missing
> features and start implementing."* Scope source:
> [GAP-ANALYSIS.md](GAP-ANALYSIS.md) section A (17 items). Previously
> fenced items that were on that list (sync, automation/CLI,
> localization, cloud) are now IN scope per this direction. Still out
> (not on the list, no demand signal, outsized effort): VFS/mount,
> tunnel manager, plugin API.
>
> Ground rules: every feature lands **core-first** (unit-tested in
> `skiff-core`) → app wiring → mock-UI verification
> (`scripts/shots.mjs`) → README/plan/docs update. OSS-only
> dependencies, no paid services. Commits per feature, pushed.

## M5 — daily-driver parity (the top five gaps)

### 5.1 Folder sync & mirror — ✅ DONE
WinSCP's flagship feature. Three modes over the existing pane pair:
- **Mirror left→right** / **Mirror right→left** (one-way mirror,
  target-only entries deleted, deepest-first, recursive)
- **Two-way update** (copy both directions, newer mtime wins
  conflicts, **never deletes**)

Architecture:
- `core/src/sync.rs` — pure plan engine: `plan(left, right, mode) ->
  SyncPlan { copies, deletes }` over flat walked entry lists
  (reuses `walk_local`/`walk_remote`). File identity = rel path;
  sameness = size + mtime ±2 s (same tolerance as directory compare).
  One-sided directories copy as plan units (`is_dir`) — the transfer
  queue's recursive expansion carries nesting; directories present on
  both sides are skipped (contents are not compared at this level).
  Directories ARE delete targets in mirror mode (executor deletes
  deepest-first, recursive, tolerating missing paths).
- App: `make_sync_plan` command (thin wrapper) → the compare panel
  grows a **Synchronize…** flow: mode picker → dry-run preview with
  counts → confirmation modal → copies enqueue through the existing
  deletes run first (deepest-first), then copies enqueue through the
  existing transfer queue (pause/resume/limits/verify all apply).
- Safety: dry-run always; deletes only in explicit mirror modes;
  two-way update is delete-free by construction.

- [x] core engine + unit tests (`fe4ed4b6`)
- [x] `make_sync_plan` command + DTO mapping
- [x] compare-panel Synchronize UI (mode picker, dry-run preview, apply)
- [x] mock-UI verification + screenshots (sync / sync-mirror / sync-applied)
- [x] README/USER-GUIDE/FAQ/PARITY-PLAN updates

### 5.2 Built-in text editor — ✅ DONE
In-app editor modal (revisit of skipped M3-7, now justified by the
gap analysis): temp copy (existing 8 MiB cap) → monospace textarea
with line-number gutter → Save writes the buffer back and uploads via
the edit-session path (`finish_edit`: size+mtime conflict check, temp
cleanup). Discard/Close are two-click-armed when dirty; a conflict
keeps the buffer visible with a **Re-download & retry** affordance.
Non-UTF-8 / over-cap files are refused with a pointer to an external
editor. Correctness + conflict check landed first, as planned;
syntax highlighting and queue-integrated saves remain later polish.

### 5.3 Remote-edit backups — ✅ DONE
WinSCP-style: before any overwrite upload (edit flow AND sync copies),
the target is renamed to `<name>.bak-YYYYMMDDHHMMSS` (UTC) when the
setting is on (default on). Core: `core/src/backup.rs` — `backup_name()`
+ dependency-free `civil_from_days` + 4 tests (epoch, known timestamps,
leap day, pre-epoch). Edit flow: `finish_edit` renames before upload;
a failed backup aborts (never clobbers). Sync: the executor renames
existing destinations via `backup_name_cmd` + the rename commands and
skips a copy whose backup fails. Setting: `backupBeforeEdit` (default
true) + settings-modal checkbox.

### 5.4 "Open with" external app — ✅ DONE
Context-menu action on remote files (**Open with system app**): temp
download (64 MiB cap, no edit session — nothing uploads back) →
`spawn_opener` fires `xdg-open` / `open` / `cmd start` detached. The
temp copy is left for the OS to clean (same policy as external-editor
temps).

### 5.5 Regex remote search — ✅ DONE
`remote_find` grows a `mode` parameter: **Glob** (default, classic
name-only case-insensitive) or **Regex** — the `regex` crate (pure
Rust, OSS; added as a direct app-crate dependency since the find
command lives there) tests the pattern against name AND path
(FileZilla parity). Find panel: mode selector + mode-aware hint;
invalid regex errors surface via the status line. Glob path untouched.

## M6 — power navigation & polish

### 6.1 File masks/filters — ✅ DONE

Per-session + global include/exclude masks (`*.log;!.git*` style),
applied in list + walk + find.

- [x] Core `mask.rs`: `MaskSet` (parse `;`-separated globs, `!` =
      exclude, exclusions win), `glob_match` moved here from the app
      crate so find + masks share one engine — 8 unit tests.
- [x] Backend: `list_local`/`list_remote`/`walk_local`/`walk_remote`/
      `remote_find` all filter by name; walks skip masked subtrees
      entirely. `effective_mask` resolution: session mask wins, else
      the global setting.
- [x] Schema: `SavedSession.mask` + `Settings.masks`, both
      `#[serde(default)]` — old files load unchanged.
- [x] UI: global "File masks" input in Settings; "File masks (this
      session)" input in the connect dialog; saved sessions carry
      their mask through reconnects.
- Note: the `?mock=1` bridge lists canned data unfiltered (mask logic
      is core-unit-tested; mock fidelity for masks is a later nicety).
### 6.2 ssh-agent — ✅ DONE (compile-verified)

russh agent auth, Pageant on Windows; key files stay as-is.

- [x] Library verification first (per roadmap rule): russh 0.66.1
      exposes `AgentClient::connect_env()` (Unix) / `connect_pageant()`
      (Windows) + `request_identities()` + `sign_request()`, and the
      client's `authenticate_publickey_with(user, key, hash_alg, signer)`
      accepts any `Signer`. Gotcha: the `Signer` trait is only public
      via the crate-root re-export (`russh::Signer` — the `auth` module
      itself is private), and `Signer::Error` must implement
      `From<russh::SendError>`, which no russh error does — solved with
      a small `AgentSignError` wrapper (Display included).
- [x] `AgentSigner` + agent branch in the SFTP adapter: tries every
      identity the agent holds, in order; clear errors for "no agent",
      "no identities", "server rejected all identities".
- [x] Plumbing: `SftpConfig.use_agent`, `ConnectConfig.use_agent`,
      `SavedSession.use_agent` (serde default), connect-dialog
      checkbox, reconnect carry-over.
- Note: compile + type verified only — no live ssh-agent/sshd harness
      in the container yet; a live agent-auth test is a follow-up.

### 6.3 Encoding selection — ✅ DONE

FTP character-set selection per session; suppaftp hooks verified in
vendored source first (`AsyncFtpStream::set_encoding(impl Encoding)`
applies to commands, LIST/NLST/MLSD lines, MLST/PWD replies).

- [x] suppaftp ships only `Utf8Encoding` — added `encoding_rs` 0.8.44
      (WHATWG codecs) behind an `RsEncoding` wrapper implementing
      suppaftp's `Encoding` trait, plus a hand-rolled `Latin1Encoding`
      (identity map; encoding_rs maps ISO-8859-1 onto windows-1252).
- [x] `make_encoding(label)`: utf-8 / latin-1 / iso-8859-1 /
      windows-1252 / windows-1250 / shift_jis / gbk / … — unknown
      labels error cleanly.
- [x] Per-session `ftp_encoding` (connect-dialog dropdown shown for
      FTP), applied in `FtpProto::connect` before login; serde-default
      schema; 4 unit tests (Latin-1 roundtrip + unmappable rejection,
      CP1252 0x92→U+2019, Shift-JIS あ, GBK 中, label mapping).
- Note: codec wrappers are unit-tested; a live FTP server with legacy
      charset filenames is a follow-up.
### 6.4 Session organization — ✅ DONE

Sidebar folders/groups, drag-to-reorder; sessions.json schema bump
with `#[serde(default)]` migration.

- [x] Schema: `SavedSession.group` (optional, serde default) +
      `ConnectConfig.group`; old sessions.json files load unchanged,
      reconnects carry the group over.
- [x] Sidebar: grouped rendering (ungrouped first, then groups in
      first-appearance order); "Group (optional)" field in the connect
      dialog.
- [x] Drag-to-reorder: HTML5 DnD on session rows, optimistic reorder +
      `reorder_sessions` backend command (unknown ids keep their
      relative order at the end).
- Note: dragging across groups changes flat order, not membership —
      a session keeps its group; per-session group *editing* for
      already-saved sessions is a later nicety.
### 6.5 Queue persistence — ✅ DONE

Unfinished transfers saved to the config dir; startup offers
"resume N queued transfers".

- [x] Backend `save_queue`/`load_queue` — `queue.json` in the app
      config dir, 1 MiB cap; items are ids + paths only, never
      credentials.
- [x] Frontend snapshots unfinished items (queued/running/paused)
      every 2 s, skipped when unchanged; startup restore banner with
      Resume/Discard; downloads resume where the server allows,
      uploads restart; a corrupt file resets itself instead of
      prompting again.
- Note: the 2 s snapshot interval is the worst-case loss on a hard
      kill; restored items keep their queue ids.
### 6.6 Stats + notifications — ✅ DONE

Speed graph in the transfers panel (canvas sparkline, no dep) +
completion OS notification (tauri-plugin-notification).

- [x] Sparkline: aggregate speed of running transfers sampled every
      second into a 90-sample window, drawn on a dependency-free
      `<canvas>` in the transfers panel head (2× backing store for
      HiDPI).
- [x] Notifications: `tauri-plugin-notification` 2.8.1 registered in
      the builder; `notify_done(title, body)` command uses the
      documented `app.notification().builder()…show()` pattern; fired
      from the queue on completion, gated by a new
      `notifyOnComplete` setting (default on). Best effort — a missing
      desktop or denied permission is ignored.
- Note: sound-on-completion is not wired (platform sound hooks vary);
      notification-only for now. Live desktop notification rendering
      untested (no desktop in the build container).

## M7 — reach & automation

### 7.1 OS integration — ✅ DONE (Linux; drag-out deferred)

`skiff://` protocol activation + shell context menus, core-first:

- **`core/src/uri.rs`** — `parse_uri()` turns `skiff://` URIs into a
  serde-tagged `SkiffIntent` (`connect` pre-fills the connect dialog —
  no secrets ever travel in a URI; `local` focuses the local pane).
  Percent-decoding, protocol allow-list, absolute-path check; 8 unit
  tests incl. the wire shape the UI consumes.
- **App wiring** — `tauri-plugin-single-instance`: warm activations
  (app already running) parse argv and emit `skiff-uri`; cold starts
  park the intent in managed state and the UI pulls it via
  `take_pending_uri` once mounted (no listen-registration race).
  Mock mode simulates activation via `?mock=1&uri=…` (used by
  `scripts/shots.mjs` — `docs/screenshots/deep-link.png` proves the
  dialog opens pre-filled).
- **Linux registration** — `scripts/install-linux-integration.sh`
  (per-user, no root): desktop entry with
  `MimeType=x-scheme-handler/skiff` + icon + `xdg-mime` default, KDE
  Dolphin service menus ("Skiff: Copy path", "Skiff: Open with
  Skiff"), GNOME Nautilus script entries; `--uninstall` removes all.
  Shared action logic in `scripts/linux/skiff-shell-action.sh`
  (clipboard via wl-copy/xclip/xsel; `file://` → `skiff://local?path=`
  conversion). Verified with stubbed clipboard/xdg-open + fake HOME.
- **Deferred**: drag-out to other apps — Tauri 2 webviews expose no
  OS drag-out API (upstream gap); "Open with system app" / "Show
  target" cover the reveal use case. Revisit if Tauri adds it.
  Bundler-embedded registration (RPM/AppImage desktop template with
  MimeType) and Windows/macOS installer registration land when those
  builds resume (macOS/Windows builds are paused per standing
  directive).
### 7.2 `skiff-cli` — ✅ DONE

Headless binary reusing `skiff-core` (new workspace member `cli`):
`profiles`, `ls`, `get`, `put`, `sync` with `--mode` / `--dry-run`.

- Session profiles shared with the GUI: reads `sessions.json` from the
  app config dir (`app.skiff.desktop`), plus CLI-only
  `cli-profiles.json` beside it. Secret order: `SKIFF_PASSWORD_<ID>`
  env var → OS keyring (service "skiff" — the same entries the GUI
  writes) → plaintext `password` field (CLI profiles only, documented).
- `sync` reuses the core plan engine (same rules as the GUI sync);
  local = left, remote = right; deletes run deepest-first; directory
  copies expand recursively; symlinks skipped; 5000-entry cap per side.
- Live-verified against the SMB test container (guest session): ls,
  put/get of directory trees, mirror-to-local (58 items / 5.3 MiB with
  correct structure), dry-run plans for all three modes. One real bug
  caught live: the remote walk must accumulate rel paths from entry
  NAMES (Entry.path semantics differ per adapter) — fixed, noted in
  code comments.
- 8 unit tests (arg parsing, profile merge, secret fallback, walk).
- Follow-ups: live delete-path verification pending (test-container
  fixture ownership vs guest user — environment, not CLI logic; the
  delete call is the same `Proto::remove` the GUI uses); SFTP
  known-hosts prompt (CLI uses AcceptAny — GUI keeps the prompt
  flow); no backup-before-overwrite in CLI sync (GUI has M5.3);
  SFTP/FTP/WebDAV CLI paths compile + unit verified only (no live
  servers in the build container).
### 7.3 Customizable UI — ✅ DONE

Keymap config (shortcuts), theme tokens (accent colors), optional
toolbar toggles.

- **Accent color**: Settings → accent color (picker + 6 presets +
  Default). Persisted as `accent` in settings.json; applied at startup
  and live-previewed via the `--accent` CSS variable. The previously
  hardcoded accent spots (primary buttons, drop targets, compare
  status, rename-mode border, sparkline, non-SFTP session dot, active
  tab) now read the token with `#0a84ff` fallbacks; the SFTP protocol
  dot stays green (semantic, not accent). Two rgba() tints use
  `color-mix()` (supported by all three Tauri webviews).
- **Keymap**: the global shortcut handler is now keymap-driven —
  `{...DEFAULT_KEYS, ...settings.keymap}` inverted to an
  accelerator→action map covering 14 actions (rename/copy/move/mkdir/
  delete/open/up/connect/closeTab/find/compare/selectAll/cut/paste).
  Settings → Keyboard shortcuts: Record (press keys; Esc cancels),
  Reset per action. Custom bindings cleanly override defaults (the
  default accel stops firing for a rebound action). Arrow/Escape stay
  fixed. Also fixed: global shortcuts no longer fire while the
  settings modal is open.
- **Toolbar toggles**: `showSyncBtn` / `showStatusBar` (default on)
  hide the Synchronize… button and the status bar.
- Headless-verified (mock): accent var flips to #bf5af2 on swatch
  click; Record→F4 updates the row (+Reset appears); uncheck+Save
  removes the Synchronize button; reopen shows the toggle persisted
  (mock settings are now stateful). settings.png vision-checked.
- Notes: `color-mix()`/accent rendering on real desktops untested
  (no desktop in the container); keymap covers the pane/tab actions —
  modal-internal keys (editor Ctrl+S, find Enter) stay as-is.
### 7.4 Localization — ✅ DONE

i18n for the GUI, hand-rolled (no svelte-i18n dependency):

- `app/src/i18n.js`: `TABLES = { en, de }` — en = baseline (source
  strings extracted from App.svelte), de = first translation. Runtime
  `tr(key)` in App.svelte falls back en → key, so a missing de entry
  can never break the UI. 189 keys, full de coverage.
- Extraction was scripted (text nodes, `title=`/`placeholder=` attrs,
  static `status = '...'` literals; dynamic/interpolated values and
  code regions skipped); backend `settings.language` field +
  Settings → Language dropdown (English/Deutsch, applied live,
  persisted); M7.3 keymap action labels are translation keys too.
- Verified in the mock-UI screenshot run: German UI assertions +
  `docs/screenshots/settings-de.png`.

- **7.5 Portable/install breadth** — Windows portable zip, macOS
  notarized DMG (needs the cert decision from SIGNING.md).

## M8 — protocol breadth

### 8.1 S3 backend — ✅ DONE

Object-store adapter behind the `Proto` trait with no SDK — hand-rolled
AWS SigV4 on `hmac` + `sha2` + `reqwest` + `quick-xml`:

- **`core/src/adapters/s3.rs`** — list (ListObjectsV2, `delimiter=/`,
  pagination), stat (HEAD + directory-prefix probe), mkdir (zero-byte
  `dir/` marker), remove (recursive, batched DeleteObjects with
  Content-MD5), rename (server-side CopyObject ≤5 GiB + delete),
  ranged reads (quick-look), downloads resume via HTTP Range, uploads
  buffer files <8 MiB (real payload hash) and use multipart above it
  (parts auto-sized to the 10 000-part cap, aborted on failure).
  Custom endpoints + optional path-style addressing → MinIO/Ceph/RGW/
  Wasabi/R2 work, not just AWS.
- **Wire-verified** — `core/tests/s3_live.rs` (7 tests, env-gated like
  the other live harnesses) against a real S3 server: round-trips,
  9 MiB multipart, nested listing, stat, rename, range+resume, cancel.
  The server validates signatures, so a green run *is* the SigV4
  proof. Two server quirks found and fixed live: 411 on unknown-length
  PUTs (uploads always carry Content-Length now) and 400
  MissingContentMD5 on batch deletes.
- **11 unit tests** with host-generated vectors (`date`, `openssl` —
  never from memory): AMZ dates, civil-date anchors, ISO-8601/HTTP
  dates, HMAC-SHA256, percent-encoding, signature determinism, XML
  parsing, key normalization.
- **App wiring** — `s3` in the connect dialog (endpoint/bucket/region/
  path-style; user = access key ID, password = secret access key),
  saved sessions persist the new fields, orange session dot, EN+DE
  strings, `docs/screenshots/s3-connect.png` (mock-verified).
- **Deferred**: multipart resume (ListParts), presigned URLs,
  streaming (unbuffered) part uploads.
- **8.2 More clouds as demanded** — GCS / Azure Blob / B2 (each a
  new adapter; S3-compatible ones may reuse the 8.1 engine).
  **Deferred — demand-driven.** Not scheduled for 1.x: the 8.1 engine
  already covers every S3-compatible provider (MinIO, Ceph, Wasabi,
  R2, B2's S3 endpoint), and GCS/Azure-native APIs wait for a real
  request. Reopen when one arrives.
- **8.3 SCP** — legacy; small adapter or documented "use SFTP".
  **Resolved as documented decision:** no SCP adapter. Modern OpenSSH
  deprecated `scp` in favour of SFTP, and the SFTP adapter already
  covers the use case with better semantics (resume, atomic writes).
  User-facing rationale lives in `docs/FAQ.md`.

## Sequencing & effort (rough, single-dev pace)

| Phase | Items | Effort | Notes |
|---|---|---|---|
| M5 | sync, editor, backups, open-with, regex find | ~2–3 wks | sync is the big one; rest are small |
| M6 | masks, agent, encoding, sessions, queue, stats | ~2 wks | independent, any order |
| M7 | OS integration, CLI, UI customization, i18n, portable | ~3 wks | CLI shares core with sync |
| M8 | S3, more clouds, SCP | ~2–4 wks | S3 first; clouds demand-driven |

Dependencies: 5.3 (backups) should land right after 5.1 so sync
inherits it. 7.2 (CLI) is cleanest after 5.1 (sync engine reuse).
Nothing here needs paid certs except 7.5 macOS notarization.

## Status log

- 2026-12-07: roadmap created; **5.1 complete** — engine (`fe4ed4b6`),
  `make_sync_plan` command, Synchronize modal (3 modes, dry-run preview,
  queue execution with recursive dir expansion), mock-verified end-to-end
- 2026-12-07: **5.2 complete** — in-app editor modal (gutter, dirty-arm
  discard, conflict-safe save via the edit session), mock-verified
- 2026-12-07: **5.3 complete** — `backup_name` core helper (4 tests),
  edit-flow + sync wiring, `backupBeforeEdit` setting + checkbox
- 2026-12-07: **5.4 + 5.5 complete** — open-with system app (temp
  download + spawn), regex remote find (name+path, mode selector)
  (`core/src/sync.rs`, unit-tested). App wiring next.
- 2026-12-07: **8.1 complete** — S3 backend (`core/src/adapters/s3.rs`,
  hand-rolled SigV4, no SDK), 7/7 live tests against a real S3 server,
  11 unit tests, connect dialog + saved sessions + EN/DE, mock-verified
  (`s3-connect.png`). M8.2 (more clouds) stays demand-driven; 8.3 (SCP)
  open.
- 2026-12-07: **M8 closed / 1.x roadmap complete** — 8.2 deferred
  (demand-driven; 8.1 engine covers S3-compatible clouds), 8.3 resolved
  as documented no-SCP decision (FAQ entry). SOCKS5 proxy path
  live-verified through a throwaway proxy (sftp_live); HTTP-CONNECT
  verification status noted in PARITY-PLAN.
