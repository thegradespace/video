# Gradespace Video app icon

The Gradespace family's icon: the white ring and its bar on the app's own colour, with a glyph that
says what the app is for. Gradespace Video is teal with a play triangle.

## Palette

| Colour | Hex | Used for |
|---|---|---|
| Teal (app colour) | `#0B7285` | the tile, darkening to `#053F4B` at the bottom right |
| White | `#FFFFFF` | the ring |
| Light teal | `#B5ECF4` | the play triangle and the ring's bar |

## Geometry

- A 512-unit viewBox tile, rounded square `rx=112`, full bleed.
- macOS files (`filmcraft.icns`, `filmcraft-macos-512.png`) put the tile on Apple's grid (824 of
  1024 px, transparent margin). Windows, Linux and the web use the full-bleed tile.

## Files

File names keep upstream's (`filmcraft.*`), because build scripts and packaging look for them.

| File | What |
|---|---|
| `filmcraft.svg`, `filmcraft-small.svg` | the vector (the same file twice) |
| `filmcraft-1024.png` | 1024 px render |
| `filmcraft-macos-512.png` | runtime Dock icon on macOS (embedded by `apps/filmcraft/src/main.rs`) |
| `filmcraft.icns` | macOS bundle icon (copied into the app as `GradespaceVideo.icns`) |
| `filmcraft.ico` | Windows icon, 16–256 px (embedded by `apps/filmcraft/build.rs`) |
| `hicolor/<size>/apps/com.gradespace.video.png`, `hicolor/scalable/…svg` | Linux icon theme |
| `filmcraft-nightly*` | the same icon under the Nightly channel's file names; this fork ships no Nightly |

The browser build's `apps/filmcraft-web/web/favicon.png` (128 px) is the same icon.

## Regenerate

`python3 scripts/gs-icons.py` (needs Pillow, and `iconutil` on macOS for the `.icns`). It writes
every file above, each file's `.attribution` sidecar and the rows in `ATTRIBUTION.md`. Upstream's
`packaging/icons.sh` renders upstream's artwork pipeline and is not used.
