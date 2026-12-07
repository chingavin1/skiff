# Skiff FAQ

**Why doesn't FTP use the proxy setting?**
FTP carries control and data on separate connections, and the FTP
backend (suppaftp) opens data channels itself with no hook to route
them. A control-only proxy tunnel would silently bypass the proxy for
the actual file bytes — worse than not offering it. SFTP and WebDAV
support SOCKS5 and HTTP CONNECT proxies properly.

**Why is there no SCP support?**
SCP is a legacy protocol that modern OpenSSH has deprecated in favour
of SFTP, and many current servers disable it outright. Skiff supports
**SFTP** instead, which covers the same use case with better semantics
(resume, atomic writes, key auth, agent auth). If you have a server that
only speaks SCP, that server is the thing to upgrade.

**Can I resume WebDAV uploads?**
No. Range-based PUT silently truncates on some servers (spike-verified),
so WebDAV uploads are whole-file by design. WebDAV *downloads* resume
via ranged GETs.

**Which SMB versions?**
SMB2 and SMB3 only. SMB1 is deliberately absent (legacy, insecure).
Domain auth and DFS are not wired yet — local accounts and workgroups
work; the share name goes in the start-directory field.

**Are non-UTF-8 SFTP paths supported?**
No — paths are handled as UTF-8. Files with legacy encodings in their
names may appear mangled. Documented limitation.

**Where are my passwords stored?**
OS keychain only (macOS Keychain, Windows Credential Manager, Linux
Secret Service), never in config files. Session metadata (host, user,
port, proxy) lives in `sessions.json` in the app config directory. On
headless Linux without a Secret Service, sessions still save but you
re-enter the password at each connect.

**What happens if the connection drops mid-transfer?**
The transfer is held, Skiff re-dials the session (up to 6 attempts with
a cancel-aware pause) and resumes: downloads continue from the partial
file, uploads restart from zero. The Transfers panel shows the attempt
count while reconnecting.

**Does Skiff two-way sync?**
Yes — the Synchronize flow (compare panel → Synchronize…) offers a
**two-way update** (newer file wins conflicts, never deletes) plus
one-way mirrors in either direction. Every run shows a dry-run preview
listing all copies and deletes before anything is applied. Directory
*compare* itself remains one-way-apply with explicit confirmation.

**How do I verify a download?**
Toggle **Verify** in the Transfers panel before transferring: after
completion Skiff re-reads the remote file and compares size + SHA-256
against the local copy; a mismatch fails the transfer with both hashes.

**Can I limit transfer speed?**
Yes — KB/s figure in the Transfers panel header (all transfers), or a
default in Settings. The limiter is a token bucket; it paces smoothly
even with large chunk sizes.

**Where do remote edits go?**
A temp copy is downloaded and opened in the **built-in editor** (in-app,
with line numbers). **Save (Ctrl+S)** re-uploads it; if the remote file
changed while you edited (size or mtime), the upload is skipped rather
than clobbering the change — your buffer stays visible with a
re-download option. Discard is two-click-armed when unsaved edits
exist. Temp files are always cleaned up.

**Is the update endpoint live?**
Not yet — the updater is scaffolded (plugin, signing key, check button)
and documented in `docs/UPDATER.md`; it activates when a release host
and a signed 0.2.0 artifact exist.

**The RPM/macOS/Windows builds aren't signed — is that safe?**
Linux RPMs are GPG-signed (free; import `docs/skiff-public.key` once —
`sudo rpm --import` — and dnf verifies every install). macOS and
Windows signatures need paid certificates (Developer ID / Authenticode)
that Skiff doesn't have yet; until they land, first-run steps:
- **macOS**: the dmg is unsigned — right-click the app → **Open** →
  **Open** again (or System Settings → Privacy & Security → "Open
  Anyway"). Verify the download's sha256 against the release notes.
- **Windows**: SmartScreen shows "Windows protected your PC" —
  **More info → Run anyway**. Verify the sha256 first.
Update bundles are signed independently of code-signing certs (the
updater minisign key — free — is already in place), so in-app updates
verify regardless.

**Which platforms/architectures?**
Windows, Linux, macOS × x86_64 and arm64. Linux RPMs (GPG-signed)
and AppImages are built and tested locally in-container today;
macOS/Windows builds happen on their own hardware or a future
self-hosted runner — this repo uses no GitHub Actions (see plan M4).
