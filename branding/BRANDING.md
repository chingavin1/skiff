# Skiff — brand identity

A **skiff** is a small working boat: unglamorous, dependable, built to carry
cargo across water. That is the product in one word — Skiff carries files
across servers. The mark makes the metaphor literal but geometric:

- **Two sails, opposite directions** — the dual-pane layout; cargo moves
  between them.
- **The hull** — the vessel carrying the data, seated as one silhouette with
  its sails (one connected shape, legible at every size).
- **The wave** — flow and transfer; the only colored element, a bright
  waterline underline that keeps the mark grounded.
- **Deep navy field** — depth, trust, the dark surface the app is designed
  for. The gradient eases from night navy to open ocean.

## Assets

| File | What it is | Use |
|---|---|---|
| `icon-source.svg` | 1024×1024 squircle master (gradient field + mark) | Source of truth for all app icons |
| `mark.svg` | Full-color mark, transparent (white boat, `#63B4FF` wave) | Dark or branded surfaces, web/favicon |
| `mark-white.svg` | Monochrome white mark (wave at 72%) | Dark surfaces, outside the icon |
| `mark-navy.svg` | Monochrome navy mark (wave at 55%) | Light surfaces, print, monochrome |
| `lockup-white.svg` | Horizontal lockup, white (mark + wordmark) | Dark headers, docs hero, splash |
| `lockup-navy.svg` | Horizontal lockup, navy | Light headers, docs, invoices |
| `png/icon-*.png` | Rendered icon sizes 16→1024 | Docs, README, store listings |
| `png/mark-*.png` | Transparent-background renders of all three marks, 16→1024 (`mark-`, `mark-white-`, `mark-navy-`) | Anywhere without the squircle: dark/light UI, docs, overlays |
| `png/brand-sheet.png` | One-page visual summary | Review / reference |

`app/src-tauri/icons/` is **generated** from `png/icon-1024.png` — never
hand-edit it (see production below).

## Palette

| Name | Hex | Role |
|---|---|---|
| Navy | `#0E2A52` | Primary dark: icon field top, wordmark/marks on light |
| Ocean | `#0D3E80` | Icon gradient middle |
| Deep | `#12509E` | Icon gradient end (open ocean) |
| Wave | `#63B4FF` | The wave stroke; highlights, links on dark |
| Sail | `#F7FAFF` | Marks/wordmark on dark; near-white, never pure `#FFF` |
| App accent | `#0A84FF` | The app's default UI accent — sits beside the brand, same family |

Rules: the mark is Sail-on-Navy or single-color (Navy or Sail). The wave is
the only place a third color appears, and only in `mark.svg` / the icon.

## Typography

The wordmark is **Cantarell Bold**, converted to outlines — the lockup SVGs
carry raw path data, so they render identically everywhere with no font
dependency. If the wordmark must be re-set, use Cantarell Bold at
`letter-spacing: 0` and keep the same proportions (mark height : cap height ≈
2.2 : 1). UI text remains the platform system stack.

## Usage

- **Clear space:** keep clear space equal to at least 25% of the mark height
  on all sides. Nothing enters it — no text, borders, or other logos.
- **Minimum sizes:** app icon 24 px (the wave is the first detail to blur);
  standalone mark 20 px; horizontal lockup 180 px wide.
- **On photography/busy backgrounds:** use a mono mark at reduced scale, or
  place the lockup on a solid Navy/Sail panel. Never outline or shadow the
  mark to make it read.
- **Don't:** recolor outside the palette · rotate, skew, or mirror · add
  drop shadows, bevels, or glows · redraw the sails or hull · stack the wave
  under the wordmark (the lockup is horizontal only) · use the white mark on
  light surfaces (use `mark-navy`).

## Production

Render and regenerate from the master (host tools; no CI by design):

```sh
# icon PNGs (librsvg via ImageMagick)
magick branding/icon-source.svg -resize 1024x1024 PNG32:branding/png/icon-1024.png

# full platform icon set (icns, ico, pngs, android, ios) — from the container
podman exec -w /work/app skiff-dev \
  npx tauri icon --output src-tauri/icons /work/branding/png/icon-1024.png

# transparent mark PNGs — `-background none` is REQUIRED: ImageMagick otherwise
# bakes an opaque white canvas under SVGs that have no background rect (the
# squircle master hides this; the bare marks do not). Verify a render with
# `magick png/mark-512.png -alpha extract -format '%[min]' info:` → 0.
magick -background none branding/mark.svg -resize 512x512 PNG32:branding/png/mark-512.png
```

The squircle corner radius is 230/1024 (≈22.5%, the platform-standard
continuous-corner approximation). The wordmark outlines were extracted with
`opentype.js` (`charToGlyph` per-glyph paths — the shaping engine chokes on
Cantarell's GSUB table, so bypass it; do not "fix" this by re-shaping).

## History

Geometry was refined over four vision-review passes: v1 floating sails and
mismatched waves → v2 connected silhouette, bucket hull → v3 tapered hull,
bolder wave → v4 rounded hull corners (no "horn" artifacts), widened mast
channel (the sail gap survives to 16 px), wave weight tuned to support
rather than compete. Final: 8+/10 at 512 px, clean read at 32 px.