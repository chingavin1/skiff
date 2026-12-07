# Skiff vs WinSCP · FileZilla · Cyberduck — gap analysis

> Compiled 2026-12-07 from the repo's verified feature inventory
> ([PARITY-PLAN.md](PARITY-PLAN.md), M1–M4 all exercised in-repo) plus
> spot-checked web research (WinSCP 6.7.x docs, FileZilla remote-search
> docs, cyberduck.io / docs.cyberduck.io). Legend: ✓ yes · ◐ partial ·
> ✗ no · *fence* = deliberately out of 1.0 scope. Matrix reflects best
> current knowledge — re-verify before quoting publicly.

## 1. Competitor snapshots

**WinSCP** (Windows-only, GPL, 6.7.x) — the power-user reference:
SFTP/FTP/FTPS/WebDAV/SCP; **bidirectional folder sync** ("Synchronization"
browser + "Keep remote directory up to date" mirror); full scripting
(WinSCP.com scripts, .NET assembly, PowerShell); **built-in text editor
with timestamped remote backups**; regex-capable bulk rename; remote
find; folder compare; permissions/symlinks; deep UI customization
(colors/fonts/toolbars/shortcuts); Pageant integration; SOCKS/HTTP/FTP
proxies; 50+ languages; portable install. No tabs (windows), no preview
pane, Windows-only.

**FileZilla Client** (Win/Linux/macOS, GPL, 3.x; "FileZilla Pro" is a
paid variant adding cloud protocols) — FTP/FTPS/SFTP; site manager;
queue with pause/resume; **global speed limit**; **remote search (F3,
regex on filename and path)**; chmod/chown dialog; SFTP symlinks;
auto-reconnect; SOCKS4/5 + HTTP proxies with auth; external editor only.
No folder sync, no built-in compare, no bulk rename, no hash
verification. Free tier has no WebDAV/SMB/cloud.

**Cyberduck** (macOS/Windows, libre/donationware) — the protocol-breadth
champion: SFTP, FTP/FTPS, WebDAV, Amazon S3, Google Cloud Storage,
Azure, OpenStack Swift, Backblaze B2, Dropbox, IBM COS and more; strong
S3 features (multipart, versioning, presigned URLs); download resume on
FTP/SFTP/WebDAV; built-in editing; **"timestamps" mode** (one-way
upload-newer compare); keychain integration; Finder/Explorer
integration; `duck` CLI; macOS Quick Look. Single-pane browser (no local
tree pane), no tabs, no speed limiter, no remote find (as far as
known), no bulk rename.

## 2. Feature matrix

| Feature | Skiff | WinSCP | FileZilla | Cyberduck |
|---|---|---|---|---|
| **Protocols** | | | | |
| SFTP | ✓ | ✓ | ✓ | ✓ |
| FTP / FTPS (explicit+implicit, active/passive, IPv6) | ✓ | ✓ | ✓ | ✓ |
| WebDAV | ✓ | ✓ | Pro only | ✓ |
| SMB2/3 | ✓ | ✗ | ✗ | ✗ |
| SCP (legacy) | ✗ | ✓ | ✗ | ✗ |
| Cloud (S3/GCS/Azure/B2/Dropbox…) | ✗ *fence* | ✗ | Pro only | ✓ |
| **Core UI** | | | | |
| Dual panes + local tree | ✓ | ✓ | ✓ | ✗ (single-pane) |
| Tabs (independent sessions) | ✓ | ✗ (windows) | ✓ | ✗ |
| Saved sessions + OS keychain passwords | ✓ | ◐ (file + master pw) | ◐ (file + master pw) | ✓ |
| Host-key trust prompting | ✓ | ✓ | ✓ | ✓ |
| Quick-look preview (text/image/PDF) | ✓ | ✗ | ✗ | ◐ (macOS QL) |
| Dark modern UI / theming | ✓ fixed | ◐ customizable | ◐ | ◐ |
| Customizable shortcuts/toolbars/colors | ✗ | ✓ | ◐ | ◐ |
| Localization | ✗ *fence* | ✓ 50+ | ✓ | ✓ |
| **Transfers** | | | | |
| Queue: pause/resume/cancel/retry, parallel pool | ✓ | ✓ | ✓ | ✓ |
| Drag & drop + clipboard (F5/F6) | ✓ | ✓ | ✓ | ✓ (Finder) |
| Conflict dialog (skip/overwrite/rename) | ✓ | ✓ | ✓ | ◐ |
| Resume (FTP REST / SFTP seek / WebDAV Range / SMB) | ✓ | ✓ | ✓ | ✓ |
| Speed limit (global token bucket) | ✓ | ✗* | ✓ | ✗ |
| SHA-256 verify, all protocols | ✓ | ✗ | ✗ | ◐ (ETag/MD5) |
| Auto-reconnect + resume downloads | ✓ | ◐ | ◐ | ◐ |
| Transfer log | ✓ | ✓ | ✓ | ✓ |
| Queue survives app restart | ✗ | ◐ | ✗ | ✗ |
| Stats graph / completion sound | ✗ | ◐ | ✗ | ✗ |
| **Files** | | | | |
| Remote find | ✓ glob+cancel | ✓ masks | ✓ **regex, name+path** | ✗* |
| Directory compare | ✓ + one-way apply | ✓ compare | ✗ | ✓ timestamps |
| Folder sync / mirror (two-way) | ✗ *fence* | ✓✓ | ✗ | ◐ one-way |
| Bulk rename (regex + numbering + preview) | ✓ | ✓ | ✗ | ✗ |
| Permissions chmod/chown | ✓ | ✓ | ✓ (chmod) | ✓ |
| Symlinks | ✓ (SFTP) | ✓ | ◐ | ◐ |
| Encoding / character-set selection | ✗ (UTF-8 only) | ✓ per-session | ✓ | ◐ |
| File masks / filters | ✗ (hidden toggle) | ✓ | ✓ | ✗ |
| **Editing** | | | | |
| External $EDITOR round-trip | ✓ | ✓ | ✓ | ✓ |
| Built-in editor | ✗ (M3-7 skipped) | ✓ | ✗ | ✓ |
| Edit conflict check (size+mtime) | ✓ | ◐ | ✗ | ◐ |
| Remote-edit backups (.bak) | ✗ | ✓ | ✗ | ✗* |
| "Open with" external app | ✗ (follow-up noted) | ✓ | ◐ | ✓ |
| **Network & auth** | | | | |
| Proxy SOCKS5 / HTTP CONNECT | ◐ SFTP+WebDAV (FTP excluded by design) | ✓ (+FTP proxy) | ✓ (+auth) | ◐ |
| ssh-agent / Pageant | ✗ (key files only) | ✓ | ✓ | ◐ |
| SSH key auth | ✓ | ✓ | ✓ | ✓ |
| **Automation & integration** | | | | |
| CLI / scripting / .NET / PowerShell | ✗ *fence* | ✓✓ | ✗ | ✓ (`duck`) |
| OS shell context menu / file associations | ✗ | ◐ | ✗ | ◐ |
| Portable install | ◐ (RPM/AppImage) | ✓ | ✓ | ✗ |
| Auto-update | ◐ (scaffold; endpoint pending) | ✓ | ✓ | ✓ |
| Multi-platform (Win/mac/Linux × x86/arm) | ✓ | ✗ (Win only) | ✓ | ✓ |

\* as-known at compile time; verify before public quoting.

## 3. Where Skiff already beats or matches

1. **SMB2/3** — none of the three support it; a real differentiator for
   NAS-centric users (and it's in the free tier, unlike FileZilla Pro).
2. **SHA-256 verification across all four protocols** (opt-in) — no
   competitor has a comparable built-in (Cyberduck only does
   protocol-level ETag/MD5 on object stores).
3. **Global speed limiter** — FileZilla has one; WinSCP/Cyberduck don't
   (as far as known).
4. **Auto-reconnect that resumes downloads from the partial file** —
   competitors reconnect the control channel at best.
5. **In-app quick-look** (text/image/PDF) — WinSCP/FileZilla have
   nothing; Cyberduck leans on macOS Quick Look.
6. **Modern cross-platform UI with tabs** — WinSCP is Windows-only with
   a classic customizable UI; FileZilla utilitarian; Cyberduck
   single-pane.
7. **Genuinely free** — MIT; no Pro tier (FileZilla), no donationware
   nag (Cyberduck), Windows-only gap (WinSCP).
8. Bulk rename, compare-with-apply, remote find, permissions, symlinks,
   resume, keychain storage: at parity with the best of the three.

## 4. Missing features — the ask

### A. Parity gaps worth fixing (1.x candidates, by daily-driver impact)

1. **Folder sync / mirror** — WinSCP's flagship (two-way sync browser +
   "keep up to date"); Cyberduck's timestamps mode is one-way. Skiff
   has read-only compare + one-way apply only. *Fenced out of 1.0 by
   design — top 1.x candidate.*
2. **Built-in text editor** — WinSCP and Cyberduck edit in-app; Skiff
   shells out to `$EDITOR` in a terminal emulator (M3-7 was skipped as
   a stretch; this is the biggest editing-loop gap).
3. **Remote-edit backups** — WinSCP keeps timestamped `.bak` copies on
   overwrite; Skiff conflict-checks but never backs up.
4. **"Open with" external app** — temp-download + launch (already noted
   as an M3-4 follow-up).
5. **Regex remote search** — FileZilla's F3 matches regex on filename
   *and path*; Skiff matches globs on filename only. A
   "search subdirectories deeply / match path" toggle is the small win.
6. **FTP character-set / encoding selection** — WinSCP per-session
   encoding, FileZilla charset setting; Skiff is UTF-8-only (documented
   limitation). Legacy FTP servers are common enough that this bites.
7. **ssh-agent / Pageant integration** — both WinSCP and FileZilla have
   it; Skiff handles key files only.
8. **File masks / filters** — WinSCP per-session masks, FileZilla
   filters; Skiff has only the hidden-files toggle.
9. **OS integration** — shell context menus ("Copy path", "Open with
   Skiff"), protocol file associations, drag-out to other apps. All
   three competitors have pieces; Skiff has none.
10. **Customizable shortcuts / toolbars / colors** — WinSCP's hallmark;
    Skiff ships a fixed theme and fixed keys.
11. **Localization** — all three are multilingual (WinSCP 50+); Skiff
    is English-only (*fenced* for 1.0).
12. **Queue persistence across restart, stats graph, completion
    sound/OS notification** — minor but expected polish.
13. **Session organization** — site-manager trees (FileZilla) /
    collections (Cyberduck); Skiff has a flat session list.
14. **Portable/install breadth** — WinSCP+FileZilla portable zips;
    Skiff has RPM+AppImage today (Windows portable, macOS notarized DMG
    pending).
15. **Automation / CLI** — WinSCP scripting/.NET/PowerShell, Cyberduck
    `duck` CLI (*fenced*: no scripting engine in 1.0). A headless
    `skiff-cli` would be a differentiator FileZilla can't match.
16. **Cloud storage protocols** (S3/GCS/Azure/B2/Dropbox) — Cyberduck's
    core market and FileZilla's upsell (*fenced*: no multi-cloud in
    1.0).
17. **SCP** — WinSCP legacy support; SFTP covers the need (note only).

### B. Deliberately fenced out of 1.0 (by design, not oversight)

Two-way sync · VFS/mount · scripting engine · tunnel manager · plugin
API · multi-cloud backends · non-English UI. See the scope fence in
[PARITY-PLAN.md](PARITY-PLAN.md).

### C. Suggested 1.x order

**Sync/mirror → built-in editor + backups → regex search + masks →
encoding selection → ssh-agent → OS integration → localization.**

Rationale: sync is the single most-missed daily-driver feature across
all three competitors; the editor + backups complete the editing loop
Skiff started in M3; regex search/masks/encoding are small core work
with big power-user payoff; localization is large effort and last.

## 5. Sources

- WinSCP: winscp.net/eng/docs/guide_automation, /commandline
  (`/synchronize`, `/keepuptodate`), ssh.com academy summary; current
  release 6.7.1 (SourceForge, Nov 2026).
- FileZilla: remote search (F3, regex name+path) — filezillapro.com
  docs, exavault.com/blog/filezilla-in-depth, kinsta.com FileZilla guide.
- Cyberduck: cyberduck.io protocol list; docs.cyberduck.io/protocols/s3;
  docs.duck.sh/cyberduck/transfer (resume matrix).
- Skiff inventory: docs/PARITY-PLAN.md (M1–M4, verified in-repo),
  README.md feature tables.