# M0 Spike Results

Date: 2026-12-06 · Host: Fedora 45 (gavin-build-host), Rust 1.100.1, podman 6.1.3

## Summary

| Protocol | Library | Test target | Result |
|---|---|---|---|
| SFTP | russh 0.66.1 + russh-sftp 4.0.0 | in-process russh SSH server (pubkey); OpenSSH via `atmoz/sftp` container | **20/20 PASS** + auth selftest PASS |
| WebDAV | reqwest 0.13.5 | `rclone serve webdav` (Basic auth) | **10/10 PASS** |
| SMB | smb 0.12.3 (pure Rust) | samba 4.12 (`dperson/samba` container) | **7/7 PASS** |
| FTP | suppaftp 13.1.0 (tokio) | pyftpdlib 2.2.0 (host venv, ports 2121/2122-2130) | **39/39 PASS** |
| Tauri chrome | tauri 2 | — | config + `TAURI-VIBRANCY.md` only; needs macOS to verify |
| FTP | (not spiked) | — | deferred to M1 start; suppaftp is low-risk, test vsftpd early |

Reproduce: `./spikes/run_sftp.sh`, `./spikes/run_webdav.sh`, `./spikes/run_smb.sh`,
`cargo run -p sftp_probe -- --auth-selftest`.

## Findings → M1 implications

### SFTP
1. Pubkey auth works end-to-end. API takes `PrivateKeyWithHashAlg::new(Arc<PrivateKey>, Option<HashAlg>)`
   — hash alg only matters for RSA (sha1 vs sha2-256/512); ed25519 ignores it.
2. russh ships ssh-agent support (`russh::keys::agent::client::AgentClient`, `bind_session`) — wire into M1.
3. `read_dir` returns a fully-buffered `ReadDir` (sync iteration). Fine for normal dirs; note for huge dirs.
4. Chroot servers (e.g. atmoz/sftp) root the session at the user's home — the adapter treats the
   login dir as `/`, which matches user expectation from FileZilla/WinSCP.

### WebDAV
1. **Download resume: SUPPORTED.** Range GET → `206 Partial Content` + `Content-Range: bytes 6-10/19`,
   correct slice. M1 implements ranged resume on downloads.
2. **Upload resume: NOT supported — and dangerous.** A `Content-Range` PUT was accepted as a *plain*
   PUT and silently overwrote the whole file. M1 must never send partial PUTs; resume-upload is
   client-side only (temp file + re-PUT from 0, or split uploads).
3. **Parents must exist.** PUT into a non-existent collection → `409 Conflict`. Adapter needs an
   `ensure_parent_collections` (MKCOL chain) before writes.
4. `OPTIONS` advertises `Dav: 1, 2` — usable for class/feature detection.

### SMB
1. The pure-Rust client works end-to-end against real samba: NTLM session setup, tree connect,
   mkdir, 64 KiB write, `QUERY_DIRECTORY`, read-back byte-compare, delete file + dir. **The riskiest
   M0 bet is de-risked.**
2. **Dependency conflict (open item for M1):** `smb 0.12.3` → `sspi 0.23.1` pins `pkcs1 0.8.0-rc.4`,
   which `russh 0.66`'s `pkcs1 ^0.8` excludes (pre-releases don't satisfy `^0.8`). A single lockfile
   with both is impossible today. Options: (a) watch for sspi to move to pkcs1 0.8.x final,
   (b) vendor/patch sspi, (c) run the SMB adapter as a sidecar helper binary with its own lockfile.
   Decision needed at M1 integration; the protocol API itself is proven.
3. Server quirks hit while spiking (documented in `run_smb.sh`): dperson/samba `-s` format is
   `name;path;browse;readonly;guest;users`, users via `-u user;pass`, `-p` fixes share ownership;
   wait for `daemon_ready` in logs — the forwarded port opens before smbd is ready (ECONNRESET).
4. `QUERY_DIRECTORY` listings include `.`/`..` — UI must filter.

### FTP (added at M1 start)
1. Full op suite green: connect/login/FEAT/PWD/LIST+parse/TYPE I/MKD/STOR 1 MiB/RETR+byte-compare/
   SIZE/MDTM/rename/DELE/RMD/QUIT.
2. **Resume works both directions** (REST STREAM advertised): RETR after REST yields the correct
   tail; partial STOR + REST + STOR reassembles the file exactly (verified by size + content).
   FTP capabilities: `resume_download: true, resume_upload: true`.
3. FEAT advertises MLST with `type*;size*;modify*;unix.mode*` — prefer MLST/MLSD over LIST parsing
   when available (pyftpdlib offers MLST but not MLSD; handle both).
4. `tokio::io::Cursor` does not exist in tokio 1.54 — probes/adapters need their own in-memory
   AsyncRead (see `ftp_probe/src/main.rs`).
5. FTPS not spiked yet (suppaftp has `tokio-rustls-ring` feature); do it against a real vsftpd
   in CI/M1 later — plain FTP mechanics are proven.

### Tauri / UI
- `macOSPrivateApi: true` + `titleBarStyle: "Overlay"` + `hiddenTitle: true` configured in
  `app/src-tauri/tauri.conf.json`; verification plan in `spikes/TAURI-VIBRANCY.md` (needs a Mac).
- Linux build box lacks webkit2gtk-4.1 dev packages — frontend builds via Vite are verified here;
  the Tauri shell builds in CI / on desktop machines.

## Verdict

Stack bets hold: **russh (SFTP), reqwest (WebDAV), suppaftp (FTP), smb-rs (SMB)** — all four
protocol libraries proven against real servers. Proceeding to M1 implementation.
Open items: pkcs1/sspi conflict strategy (blocks single-lockfile SMB integration), macOS
vibrancy check, FTPS (TLS) verification.
