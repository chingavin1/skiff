# Skiff user guide

Skiff is a dual-pane file transfer client for SFTP, FTP/FTPS, WebDAV and
SMB2/3 — Windows, Linux and macOS. This guide covers connecting,
navigating, transferring, editing and settings.

## Installing

- **Linux (RPM)**: verify and install with signature checking:

  ```sh
  sudo rpm --import skiff-public.key        # once (file ships in docs/)
  sudo dnf install Skiff-0.1.0-1.x86_64.rpm # pulls webkit2gtk-4.1/gtk3
  ```

  The RPM is GPG-signed (key fingerprint in `docs/SIGNING.md`); dnf
  verifies it automatically once the public key is imported. Other
  Linux bundles (deb, AppImage) and Windows installers (msi/nsis) ship
  with the release matrix; macOS uses the dmg (unsigned until the
  Developer ID lands — see the FAQ for first-run steps).
- Updates: Settings → **Check for updates** (see `docs/UPDATER.md` for
  the release procedure; the public update endpoint is not live yet).

## Connecting

1. **＋ New connection…** (tab bar, or Ctrl+T).
2. Pick the protocol: **SFTP**, **FTP/FTPS**, **WebDAV**, **SMB**, **S3**.
3. Fill host, port (sensible defaults per protocol), user, password.
   - **WebDAV**: the host field accepts a full URL
     (`https://host/base`); a start directory is appended to it.
   - **SFTP**: optionally use a private key file (+ passphrase) instead
     of a password.
   - **SMB**: the start-directory field carries the **share name**
     (e.g. `Documents`); the session roots at the share.
   - **S3**: the host field is the **endpoint** — a full URL
     (`https://s3.us-west-2.amazonaws.com`, or `http://127.0.0.1:9000`
     for a local MinIO) or a bare host (https, port 443). User = access
     key ID, password = secret access key. The **bucket** is its own
     field; tick **Path-style addressing** for MinIO/Ceph-style
     servers. Files over 8 MiB upload in multiple parts automatically;
     downloads resume.
   - **Proxy** (SFTP/WebDAV): `socks5://host:port` or `http://host:port`.
     FTP does not use the proxy field (see FAQ).
4. **Connect.** First contact with an SFTP host shows its key
   fingerprint — verify and accept; a later mismatch is a hard error
   (possible MITM).
5. Tick **Remember** to save the session: metadata goes to a local
   config file, the password to the OS keychain (macOS Keychain /
   Windows Credential Manager / Secret Service). Headless Linux without
   a Secret Service still saves the session; you'll be prompted for the
   password each connect.

Saved sessions appear as chips; reconnecting re-uses stored credentials.

## Working with files

- **Two panes**: local (left) and remote (right). Double-click or
  Enter to open directories; breadcrumb and directory tree for jumping
  around. **Tabs** give independent sessions (Ctrl+T new, Ctrl+W close).
- **Right-click** a file or folder for: download/upload, rename,
  delete, mkdir, permissions (chmod/chown on SFTP), symlink, bulk
  rename, compare, quick look, edit in the built-in editor, open with
  the system app. Multi-select with Ctrl/Shift — bulk operations act on
  the whole selection.
- **Remote find** (magnifier): recursive glob (`*`, `?`) or **regex**
  search — regex is tested against name *and* path — with progress and
  cancel; results jump straight to the file.
- **Compare**: diffs the local and remote directory of the current tab
  (one-way apply, with confirmation).
- **Synchronize** (compare panel → Synchronize…): mirrors the two
  folders in either direction, or runs a **two-way update** where the
  newer file wins conflicts and nothing is ever deleted. Always shows
  a dry-run preview listing every copy and delete first; copies run
  through the transfer queue (pause/resume/speed limits apply) and
  folders expand recursively.

## Transfers

- The **Transfers panel** queues everything with byte-level progress,
  speed and ETA. Pause/resume/cancel per item; resume works mid-file
  for SFTP/FTP/WebDAV downloads and SMB ( ranged reads); WebDAV uploads
  are whole-file (honest limitation — see FAQ).
- **Speed limit**: type a KB/s figure in the panel header (applies to
  all transfers; empty = off). Also settable as a default in Settings.
- **Verify**: toggle SHA-256 verification — after a transfer completes,
  Skiff re-reads the remote side and compares size + hash; mismatches
  fail the transfer loudly.
- **Queue persistence**: unfinished transfers are saved automatically
  and offered back on the next launch ("N unfinished transfers —
  Resume / Discard"). Downloads resume where the server allows;
  uploads restart.
- **Session groups**: the connect dialog's "Group (optional)" field
  files a connection under a sidebar group (ungrouped sessions list
  first). Drag sidebar rows to reorder; the order persists in
  `sessions.json`.
- **ssh-agent (SFTP)**: tick "Use ssh-agent (Windows: Pageant)" to
  authenticate with the keys your agent holds — every identity is
  tried in order. Key files and passwords keep working as before.
- **FTP character set**: for FTP sessions, the connect dialog offers a
  charset dropdown (UTF-8 default, Latin-1, Windows-1252/1250,
  Shift-JIS, GBK…). It applies to commands and directory listings;
  pick the server's legacy charset if filenames look garbled.
- **Speed sparkline + notifications**: the transfers panel head shows
  a live sparkline of aggregate transfer speed (last ~90 s). When a
  transfer completes you get an OS notification — disable it in
  Settings ("Notify when a transfer completes").

## Command line (`skiff-cli`)

`skiff-cli` runs transfers headlessly, reusing the same protocol core
and the same session profiles as the GUI (config dir + OS keyring):

```
skiff-cli profiles                       # list known sessions
skiff-cli ls my-nas /var/www             # list a remote directory
skiff-cli get my-nas /var/www/site.tar.gz ./
skiff-cli put my-nas ./backup /backups   # file or directory tree
skiff-cli sync my-nas ./local /remote --mode two-way --dry-run
```

Sync modes: `two-way` (default), `mirror-to-remote` (local wins),
`mirror-to-local` (remote wins). `--dry-run` prints the plan without
copying or deleting anything. Local dir = left, remote = right.

For headless boxes without a keyring daemon, passwords fall back to
`SKIFF_PASSWORD_<SESSION-ID>` env vars (dots/dashes → underscores),
then to a `password` field in `cli-profiles.json` (stored plaintext —
prefer the env var). CLI-only profiles go in `cli-profiles.json` in
the same config dir; sessions saved in the GUI are picked up
automatically. Symlinks are skipped; sync caps at 5000 entries per
side.

## Customization (Settings)

- **Accent color**: pick a color (or a preset swatch) to recolor the
  app's highlights — primary buttons, drop targets, the speed
  sparkline and more. "Default" restores the built-in blue. Changes
  preview live and apply at startup.
- **Keyboard shortcuts**: every action in the list (Rename, Copy,
  Move, New folder, Delete, Open, Up, Connect, Close tab, Find,
  Compare, Select all, Cut, Paste) shows its current shortcut. Press
  **Record**, then press the keys you want (e.g. `Ctrl+Shift+R`);
  `Esc` cancels recording. A rebound action's old shortcut stops
  working — **Reset** restores the default. Arrow keys and Esc are
  fixed.
- **Toolbar toggles**: hide the *Synchronize…* button or the status
  bar if you don't use them.
- **Auto-reconnect**: if the connection drops mid-transfer, Skiff holds
  the item, re-dials the session (up to 6 attempts, cancel-aware
  pause) and resumes downloads from the partial file. Uploads restart
  from zero (adapters have no append).

## Editing

- **Quick look**: preview text (256 KiB head), images and PDFs without
  a full download (ranged reads; size caps apply).
- **Built-in editor**: right-click → **Edit in editor** opens the file
  (temp copy, 8 MiB cap, UTF-8 text) in an in-app editor with line
  numbers. **Save (Ctrl+S)** writes it back — the upload is skipped if
  the remote changed in the meantime (size+mtime conflict check) and
  your buffer stays visible with a **Re-download & retry** option, so
  edits are never lost silently. **Discard** is two-click-armed when
  you have unsaved changes. Binary or non-UTF-8 files are refused with
  a pointer to an external editor. With **Back up files before
  overwriting** on (the default), the previous remote copy is kept as
  `<name>.bak-YYYYMMDDHHMMSS` — the editor and sync overwrite copies
  both honour it, and a failed backup aborts rather than clobbering.

## Settings

Gear button (tab bar): editor command, global speed limit default,
verify-by-default, default proxy, global **file masks**
(`*.log;!.git*` — include/exclude globs applied to listings, sync
walks and find; empty = show all), and update check. Stored in
`settings.json` in the app config directory; sessions live beside it.
Each session can carry its own mask instead: the connect dialog's
"File masks (this session)" field wins over the global setting for
that session's listings and walks.

**Language**: Settings → Language switches the whole UI to any of 59
languages — the picker lists each in its native script, applies
immediately and is remembered across restarts. Anything not translated
yet falls back to English.

## Opening Skiff from the system (`skiff://`)

Skiff registers a `skiff://` URL scheme. On Linux, run
`scripts/install-linux-integration.sh` once (per user, no root): it
registers the protocol, adds KDE Dolphin service menus and GNOME
Nautilus script entries ("Skiff: Copy path", "Skiff: Open with
Skiff"), and `--uninstall` removes everything again.

Two URI forms are understood:

- `skiff://connect?proto=sftp&host=nas.example&port=22&user=alice&path=%2Fdata&label=Work`
  opens the connect dialog pre-filled (passwords are never carried in
  URIs — enter them in the dialog, where they go to the OS keychain).
- `skiff://local?path=%2Fhome%2Falice%2FDownloads` focuses the local
  pane on a directory (this is what "Open with Skiff" uses).

Windows/macOS installer registration arrives with those platforms'
builds; the URI parser is platform-independent.
