# Skiff vs WinSCP · FileZilla · Cyberduck — gap analysis

> Compiled 2026-12-08 — supersedes the M1–M4-era analysis. Reflects
> Skiff at **M0–M8.1 complete** (the 1.x roadmap is closed: S3 backend
> live-verified, two-way sync, built-in editor, regex find, masks,
> encoding, agent auth, OS integration, customizable UI, EN/DE i18n,
> skiff-cli). Every Skiff-side cell is in-repo verified (live test
> suites against real servers where applicable); competitor cells are
> spot-checked web research as of this date. Legend: ✓ yes · ◐ partial ·
> ✗ no · *fence* = deliberately out of scope. Re-verify before quoting
> publicly.

## 1. Competitor snapshots

**WinSCP** (Windows-only, GPL, 6.7.1 — Nov 2026) — the power-user
reference: SFTP/FTP/FTPS/WebDAV/SCP; **bidirectional folder sync**
("Synchronization" browser + "Keep remote directory up to date" watch
mirror; 6.7 added *local-to-local* sync); full scripting (WinSCP.com
scripts, .NET assembly, PowerShell); **built-in text editor with
timestamped remote backups**; regex bulk rename; remote find; folder
compare; permissions/symlinks; deep UI customization; Pageant + (6.7)
OpenSSH ssh-agent; SOCKS/HTTP/FTP proxies; 50+ languages; portable
install. No tabs (windows), no preview pane, Windows-only.

**FileZilla Client** (Win/Linux/macOS, GPL **v3** since 3.70 — Apr
2026; current 3.72.1; "FileZilla Pro" is the paid variant adding cloud
protocols) — FTP/FTPS/SFTP; site manager; queue with pause/resume;
**global speed limit**; **remote search (F3, regex on filename and
path)**; chmod/chown dialog; SFTP symlinks; auto-reconnect; SOCKS4/5 +
HTTP proxies with auth; external editor only. No folder sync, no
built-in compare, no bulk rename, no hash verification. Free tier has
no WebDAV/SMB/cloud.

**Cyberduck** (macOS/Windows, libre/donationware; 9.6.0 — Nov 2026) —
the protocol-breadth champion: SFTP, FTP/FTPS, WebDAV, Amazon S3,
Google Cloud Storage, Azure, OpenStack Swift, Backblaze B2, Dropbox,
IBM COS, and (9.6) OpenCloud/ownCloud Infinite Scale with OpenID
Connect sign-in; strong S3 features (multipart, versioning, presigned
URLs); download resume on FTP/SFTP/WebDAV; built-in editing;
**"timestamps" mode** (one-way upload-newer compare); keychain
integration; Finder/Explorer integration; `duck` CLI; macOS Quick
Look. Single-pane browser (no local tree pane), no tabs, no speed
limiter, no remote find (as far as known), no bulk rename. Its VFS/mount
story is the separate **paid** Mountain Duck product.

## 2. Feature matrix

| Feature | Skiff | WinSCP | FileZilla | Cyberduck |
|---|---|---|---|---|
| **Protocols** | | | | |
| SFTP | ✓ | ✓ | ✓ | ✓ |
| FTP / FTPS (explicit+implicit, active/passive, IPv6) | ✓ | ✓ | ✓ | ✓ |
| WebDAV | ✓ | ✓ | Pro only | ✓ |
| SMB2/3 | ✓ | ✗ | ✗ | ✗ |
| SCP (legacy) | ✗ *decided — use SFTP* | ✓ | ✗ | ✗ |
| Cloud (S3/GCS/Azure/B2/Dropbox…) | ◐ S3 only (8.2 demand-driven) | ✗ | Pro only | ✓✓ |
| **Core UI** | | | | |
| Dual panes + local tree | ✓ | ✓ | ✓ | ✗ (single-pane) |
| Tabs (independent sessions) | ✓ | ✗ (windows) | ✓ | ✗ |
| Saved sessions + OS keychain passwords | ✓ | ◐ (file + master pw) | ◐ (file + master pw) | ✓ |
| Host-key trust prompting | ✓ | ✓ | ✓ | ✓ |
| Quick-look preview (text/image/PDF) | ✓ | ✗ | ✗ | ◐ (macOS QL) |
| Dark modern UI / theming | ✓ + accent color | ◐ customizable | ◐ | ◐ |
| Customizable shortcuts/toolbars/colors | ✓ | ✓ | ◐ | ◐ |
| Localization | ◐ (EN/DE; infra makes more cheap) | ✓ 50+ | ✓ | ✓ |
| **Transfers** | | | | |
| Queue: pause/resume/cancel/retry, parallel pool | ✓ | ✓ | ✓ | ✓ |
| Drag & drop + clipboard (F5/F6) | ✓ | ✓ | ✓ | ✓ (Finder) |
| Conflict dialog (skip/overwrite/rename) | ✓ | ✓ | ✓ | ◐ |
| Resume (FTP REST / SFTP seek / WebDAV Range / SMB / S3 Range) | ✓ | ✓ | ✓ | ✓ |
| Speed limit (global token bucket) | ✓ | ✗* | ✓ | ✗ |
| SHA-256 verify, all protocols | ✓ | ✗ | ✗ | ◐ (ETag/MD5) |
| Auto-reconnect + resume downloads | ✓ | ◐ | ◐ | ◐ |
| Transfer log | ✓ | ✓ | ✓ | ✓ |
| Queue survives app restart | ✓ (resume banner) | ◐ | ✗ | ✗ |
| Speed sparkline + OS completion notifications | ✓ | ◐ | ✗ | ✗ |
| **Files** | | | | |
| Remote find | ✓ glob+regex, name+path | ✓ masks | ✓ **regex, name+path** | ✗* |
| Directory compare | ✓ + one-way apply | ✓ compare | ✗ | ✓ timestamps |
| Folder sync / mirror (two-way) | ✓ on-demand (newer-wins, never deletes) | ✓✓ | ✗ | ◐ one-way |
| Watch-mode mirror ("keep remote up to date") | ✗ *fence* | ✓ | ✗ | ✗ |
| Bulk rename (regex + numbering + preview) | ✓ | ✓ | ✗ | ✗ |
| Permissions chmod/chown | ✓ | ✓ | ✓ (chmod) | ✓ |
| Symlinks | ✓ (SFTP) | ✓ | ◐ | ◐ |
| Encoding / character-set selection | ✓ (FTP per-session) | ✓ per-session | ✓ | ◐ |
| File masks / filters | ✓ include/exclude + per-session | ✓ | ✓ | ✗ |
| **Editing** | | | | |
| External $EDITOR round-trip | ✓ | ✓ | ✓ | ✓ |
| Built-in editor | ✓ (line numbers, Ctrl+S) | ✓ | ✗ | ✓ |
| Edit conflict check (size+mtime) | ✓ | ◐ | ✗ | ◐ |
| Remote-edit backups (.bak) | ✓ | ✓ | ✗ | ✗* |
| "Open with" external app | ✓ | ✓ | ◐ | ✓ |
| **Network & auth** | | | | |
| Proxy SOCKS5 / HTTP CONNECT | ✓ SFTP+WebDAV (live-verified; FTP excluded by design) | ✓ (+FTP proxy) | ✓ (+auth) | ◐ |
| ssh-agent / Pageant | ✓ | ✓ | ✓ | ◐ |
| SSH key auth | ✓ | ✓ | ✓ | ✓ |
| **Automation & integration** | | | | |
| CLI | ✓ skiff-cli (ls/get/put/sync, shared profiles+keyring) | ✓✓ scripting/.NET/PowerShell | ✗ | ✓ (`duck`) |
| OS shell integration | ◐ skiff:// URIs, KDE service menus, Nautilus scripts (drag-out deferred) | ◐ | ✗ | ◐ (Finder) |
| Portable install | ◐ (RPM/AppImage) | ✓ | ✓ | ✗ |
| Auto-update | ◐ (scaffolded; endpoint deliberately inert) | ✓ | ✓ | ✓ |
| Multi-platform (Win/mac/Linux × x86/arm) | ✓ (macOS builds paused; RPM the test vehicle) | ✗ (Win only) | ✓ | ✓ |

\* as-known at compile time; verify before public quoting.

## 3. Where Skiff already beats or matches

1. **SMB2/3** — still none of the three support it; a real
   differentiator for NAS-centric users (and free, unlike FileZilla Pro).
2. **SHA-256 verification across all protocols** (opt-in) — no
   competitor has a comparable built-in (Cyberduck only does
   protocol-level ETag/MD5 on object stores).
3. **S3 without an SDK** — hand-rolled SigV4, multipart uploads,
   Range-resume downloads, custom endpoints + path-style addressing
   (MinIO/Ceph/Wasabi/R2), live-verified against a real S3 server.
   Cyberduck-class S3 basics inside a free, cross-platform tool.
4. **Auto-reconnect that resumes downloads from the partial file** —
   competitors reconnect the control channel at best.
5. **In-app quick-look** (text/image/PDF) — WinSCP/FileZilla have
   nothing; Cyberduck leans on macOS Quick Look.
6. **Modern cross-platform UI with tabs** — WinSCP is Windows-only with
   a classic customizable UI; FileZilla utilitarian; Cyberduck
   single-pane.
7. **Genuinely free** — MIT; no Pro tier (FileZilla), no donationware
   nag (Cyberduck), no Windows-only gap (WinSCP).
8. **At parity with the best of the three**: bulk rename,
   compare-with-apply, regex remote find (name+path), permissions,
   symlinks, resume everywhere, keychain storage, built-in editor with
   timestamped backups, on-demand two-way sync, agent auth, file masks,
   FTP encoding selection, proxy support, OS integration basics, CLI.

## 4. Remaining gaps — the honest list

### A. Real gaps worth considering (none scheduled; roadmap is complete)

1. **Cloud breadth** — GCS / Azure Blob / B2 / Dropbox / Swift /
   OpenCloud. Cyberduck's core market and FileZilla's upsell. Skiff
   covers S3 *and every S3-compatible endpoint*; native non-S3 clouds
   are M8.2, demand-driven.
2. **S3 depth** — object versioning and presigned URLs (deferred from
   8.1; multipart resume also open).
3. **Watch-mode mirror** — WinSCP's "keep remote directory up to
   date" runs continuously; Skiff sync is on-demand only (fenced
   post-1.0).
4. **Localization depth** — 2 languages vs WinSCP's 50+; the string
   table is extracted, so each new language is cheap effort.
5. **Distribution breadth** — macOS builds paused, Windows release
   pending; RPM+AppImage are the current vehicles, and the auto-update
   endpoint is still deliberately inert (scaffolded, signed bundles
   ready).
6. **Automation depth** — skiff-cli (ls/get/put/sync) vs WinSCP's
   full scripting/.NET/PowerShell surface; a scripting *engine* stays
   fenced.

### B. Deliberately fenced (by design, not oversight)

VFS/mount (note: Cyberduck monetizes exactly this as the *paid*
Mountain Duck) · scripting engine · generic SSH tunnel manager · plugin
API · watch-mode mirror · SCP (documented decision — SFTP covers it;
see FAQ). See the scope fence in [PARITY-PLAN.md](PARITY-PLAN.md).

### C. What's next

Nothing scheduled — the 1.x roadmap closed at M8.1. The remaining items
above are demand-driven: a concrete request for a cloud, a watch-mode
mirror, or a release-matrix push would each reopen a scoped milestone.

## 5. Sources

- WinSCP: winscp.net/eng/docs/history (6.7.1, 2026-11-11; 6.7 = local↔local
  sync + OpenSSH ssh-agent), winscp.net/eng/docs/guide_automation.
- FileZilla: filezilla-project.org/versions.php (3.72.1), en.wikipedia.org
  /wiki/FileZilla (GPL v2→v3 at 3.70.0, Apr 2026), filezillapro.com.
- Cyberduck: cyberduck.io/download (9.6.0, 2026-11-05), blog.cyberduck.io
  (9.6: OpenCloud/ownCloud IS, OpenID Connect), docs.cyberduck.io/protocols/s3.
- Skiff inventory: docs/PARITY-PLAN.md + docs/ROADMAP-1.x.md (status log
  through M8.1), README.md feature tables, and the in-repo live test
  suites (ftp/sftp/webdav/smb/s3 — all green against real servers).
