# Skiff app shell (Tauri 2 + Svelte 5)

Skeleton UI: sidebar sessions, toolbar, dual panes, transfer queue drawer,
status bar — all mock data for now. M1 wires it to `skiff-core` via Tauri
commands (the `ping` command in `src-tauri/src/lib.rs` proves the bridge).

## Prerequisites

- Node 20+ and Rust (stable)
- Platform SDK for Tauri:
  - **macOS**: Xcode Command Line Tools
  - **Windows**: WebView2 (preinstalled on Win 11)
  - **Linux**: `webkit2gtk4.1` + `libsoup3` dev packages
    (Fedora: `dnf install webkit2gtk4.1-devel libsoup3-devel`)

## Commands

```sh
npm install
npm run tauri dev     # hot-reload desktop app
npm run build         # frontend only → ../dist (works anywhere)
```

## Notes

- Icons are not generated yet. Before first bundling run:
  `npx tauri icon path/to/source.png` (creates `src-tauri/icons/`), then add
  the `bundle.icon` list back to `tauri.conf.json`.
- `src-tauri` is excluded from the root cargo workspace (it pulls the full
  Tauri stack); CI builds it on proper runners.
- macOS vibrancy / overlay title bar config lives in `tauri.conf.json`
  (`macOSPrivateApi: true`, `titleBarStyle: "Overlay"`); see
  `../spikes/TAURI-VIBRANCY.md` for the verification plan (needs a Mac).
- The visual direction mock (standalone, open in any browser):
  `../docs/ui-mock.html`.
