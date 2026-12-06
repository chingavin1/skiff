# Tauri macOS chrome — M0 notes

Goal: the Mac look — translucent/vibrant sidebar, content under the traffic
lights, system dark mode.

## What the skeleton already does

- `app/src-tauri/tauri.conf.json`:
  - `app.macOSPrivateApi: true` — required for private window effects.
  - window `titleBarStyle: "Overlay"` + `hiddenTitle: true` — traffic lights
    float over content, macOS-style.
  - `transparent: false` for now (transparent windows complicate shadows and
    Windows/Linux consistency); vibrancy instead via CSS `backdrop-filter`
    over a semi-opaque sidebar.
- `app/src/app.css` defines the design tokens (accent, sidebar tint, radii)
  so the same CSS works on all three OSes; on macOS the sidebar picks up a
  frosted look, elsewhere a solid tint fallback.

## Candidate approaches for real NSVisualEffectView vibrancy

1. **CSS-only (default):** semi-transparent sidebar color + `backdrop-filter:
   blur()` — works inside the webview, no private API, slightly less "real"
   than native vibrancy behind the window.
2. **Private API injection:** with `macOSPrivateApi: true`, inject an
   `NSVisualEffectView` behind the webview via a small Swift/ObjC shim in
   `src-tauri` (tauri macOS window handle). True vibrancy; maintenance cost.
3. **Third-party plugin** (e.g. a window-effects plugin) — evaluate in M1 if
   (1) looks insufficient.

## Verification plan (needs a Mac)

This host is Linux, so vibrancy can only be *configured* here, not seen.
Verification steps for M1 (on the user's Mac or a macOS CI runner):

1. `cd app && npm run tauri dev`
2. Confirm traffic lights overlay content; sidebar tint follows dark mode.
3. Compare approach (1) vs (2) visually; pick one; document in docs/.
