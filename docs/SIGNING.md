# Code signing & notarization — what to buy, where it plugs in (M4-1)

Status: **scaffolded, blocked on procurement.** Everything on the code
side is wired so certificates drop straight into GitHub repo secrets;
the workflows sign only when the secrets exist. Two purchases are
calendar-time, not code-time (plan risk #5):

> **This repo runs no GitHub Actions** (maintainer decision — no
> cloud-build billing). The release workflow referenced below is
> archived at `docs/workflows/release.yml` — inert. Until self-hosted
> runners exist, run the signing steps locally with the same
> environment variables (tauri-action consumes them identically), or
> sign with the platform tools by hand.

## 0. Linux — GPG/RPM signing (FREE, done)

Linux needs no paid certificate. The RPMs are signed with a GPG key
generated for this project:

- Fingerprint: `489583A66B2E691B3F062024EF4A7B63B5059390`
  (RSA-3072, sign-only, no expiry, no passphrase).
- Private key + revocation certificate: `~/skiff-rc/keys/gnupg/`
  (chmod 700, **outside the repo**; the revocation cert lives in
  `openpgp-revocs.d/` — keep both safe).
- Public key: `docs/skiff-public.key` (in the repo — public by design).
- Signing happens in the build container (`dnf install rpm-sign`, then
  `rpm --addsign` with a throwaway GNUPGHOME; temp key material is
  wiped after each build).
- Verification for users: `sudo rpm --import skiff-public.key` once,
  then `rpm -K Skiff-*.rpm` → "digests signatures OK" (dnf install
  verifies automatically once the key is in the system keyring).
- Signed RPM (M4 state): sha256 `13e975c7ff8b60486913c3b7ac8307a639e7aab032331a2c49ea986f857269f8`.

## 1. macOS — Developer ID + notarization

**Buy**: Apple Developer Program membership (USD 99/year, individual
or organization). Enroll early — organization enrollment needs a D-U-N-S
number and can take a week+.

**Produce**: a *Developer ID Application* certificate (Keychain Access
→ Certificate Assistant → request from a CA, or Xcode → Preferences →
Accounts → Manage Certificates). Export it as `.p12` with a password.

**Repo secrets** (Settings → Secrets and variables → Actions):

| secret | value |
|---|---|
| `APPLE_CERTIFICATE` | base64 of the exported .p12 |
| `APPLE_CERTIFICATE_PASSWORD` | the .p12 password |
| `APPLE_SIGNING_IDENTITY` | `Developer ID Application: Your Name (TEAMID)` |
| `APPLE_ID` | the Apple ID email used for notarization |
| `APPLE_PASSWORD` | an **app-specific password** (appleid.apple.com) |
| `APPLE_TEAM_ID` | the 10-char team ID |

`release.yml` passes these to tauri-action, which imports the cert,
signs the .app, and submits for notarization + staple. Local dev builds
stay unsigned (Gatekeeper warning on first open — expected).

## 2. Windows — Authenticode

**Buy** (one of):
- **Azure Trusted Signing** (~USD 11/month, requires a Microsoft
  partner verification for individuals — slowest but cheapest, and
  GitHub-hosted runners integrate cleanly), or
- a standard **OV/EV code-signing cert** from a public CA (Certum,
  DigiCert, Sectigo — USD 70–400/year; EV needs hardware-token
  delivery).

**Plug-in points**:
- With a p12: add a step to `release.yml` importing it into the
  runner's cert store, and set
  `bundle.windows.certificateThumbprint` in `tauri.conf.json` — Tauri
  then signs the .msi/.exe via signtool automatically.
- With Azure Trusted Signing: swap the signing step for their
  signing action (trusted-signing client) — tracked as a follow-up
  comment in `release.yml`.

Unsigned Windows builds SmartScreen-warn on first run; that is the
current (acceptable-for-RC) state.

## 3. Updater signing key (already done)

The minisign keypair for update bundles is generated: private key at
`~/skiff-rc/keys/skiff-uploader.key` (chmod 600, **never committed**),
pubkey embedded in `tauri.conf.json`. To enable signed updates in CI,
add the private key content as the `TAURI_SIGNING_PRIVATE_KEY` repo
secret (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if you later add a
password). `release.yml` already passes both to tauri-action; the
`updater-manifests` job fails the release if bundles ship without
`.sig` files while the key secret is set.

## Verification checklist

- [x] Linux GPG/RPM signing (free — key generated, RPMs signed, pubkey in repo)
- [x] release.yml matrix + conditional signing env (YAML-validated;
      archived at docs/workflows/ — repo runs no Actions)
- [x] updater keypair generated + pubkey embedded
- [x] manifest job fails loudly on missing signatures
- [ ] Apple Developer Program membership (user)
- [ ] Windows code-signing cert (user)
- [ ] Repo secrets added (user, after the purchases)
- [ ] First signed release cut (needs CI billing unblocked)
