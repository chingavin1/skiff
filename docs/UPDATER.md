# Skiff updater — release procedure (M4-2)

Status: **scaffolded**. The plugin, config, signing keypair, and the
"Check for updates" button (Settings) are in place. Two things stand
between this and a working 0.1 → 0.2 update:

1. **A real update endpoint.** `tauri.conf.json` currently points at
   `https://updates.invalid/...` (deliberately inert). Point
   `plugins.updater.endpoints` at your host — any static file server
   works (GitHub Releases once billing is sorted, or any HTTPS host).
2. **Two released versions** to actually move between.

## Key handling

- Private key: `~/skiff-rc/keys/skiff-uploader.key` (chmod 600, **outside
  the repo — never commit it**). Generated with `tauri signer generate
  --ci` (no password). Lose it and updates can never be signed again.
- Public key: embedded in `tauri.conf.json` → `plugins.updater.pubkey`.
  It is public by design; shipping it in the app is the point.

## Cutting a release

1. Bump `version` in `app/src-tauri/tauri.conf.json` (and Cargo.toml if
   you keep them in sync) — e.g. `0.2.0`.
2. Build bundles **with signing** (the CLI picks the key up from the env):

   ```sh
   export TAURI_SIGNING_PRIVATE_KEY_PATH=~/skiff-rc/keys/skiff-uploader.key
   # or TAURI_SIGNING_PRIVATE_KEY="<literal key string>" for `signer sign`
   npm run tauri build -- --bundles rpm,deb,appimage   # per platform
   ```

   Bundlers emit `<artifact>.sig` next to each bundle — that signature is
   what clients verify against the embedded pubkey.
3. Publish per platform at the endpoint template:

   ```
   https://<host>/skiff/{{target}}/{{arch}}/{{current_version}}.json
   ```

   The manifest is Tauri's static JSON format, e.g. for Linux x86_64:

   ```json
   {
     "version": "0.2.0",
     "notes": "What changed.",
     "pub_date": "2026-12-08T12:00:00Z",
     "platforms": {
       "linux-x86_64": {
         "url": "https://<host>/skiff/linux/x86_64/Skiff_0.2.0_amd64.deb",
         "signature": "<contents of the .sig file>"
       }
     }
   }
   ```

   (`signature` is the raw signature string, not the file.)
4. Clients on 0.1.0 → Settings → **Check for updates** → the plugin
   downloads, verifies the signature, and stages the update. The
   install-and-relaunch step wires through `tauri-plugin-process`
   (follow-up: automatic; today restart manually after staging).

## Release automation notes

This repo runs **no GitHub Actions** (maintainer decision — no
cloud-build billing). The release steps below are therefore done
locally, or on a self-hosted runner using the archived workflow
(`docs/workflows/release.yml`) if ever restored:
build all targets → `tauri signer sign` any unsigned artifacts with
`TAURI_SIGNING_PRIVATE_KEY` (today: local key file
`~/skiff-rc/keys/skiff-uploader.key`) → upload bundles + `.sig` +
generate the per-platform manifest JSON → attach to the Release (or
sync to the static host). The endpoint template above matches GitHub
Releases' asset URLs if you serve manifests from the same release.

## Verification status

- [x] Plugin dependency + registration + config + pubkey
- [x] Settings "Check for updates" button (mock-verified: shows
      "Update available: 0.2.0")
- [ ] Real endpoint + a signed 0.2.0 artifact (needs the two items above)
- [ ] Install-and-relaunch automation (tauri-plugin-process)
