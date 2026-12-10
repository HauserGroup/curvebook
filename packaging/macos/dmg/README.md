# macOS DMG Window & Volume Icon

What Finder shows when the CurveBook disk image mounts: a crisp `660 × 400 pt` Retina-ready
installer window with `CurveBook.app` and the `Applications` shortcut side by side, plus a custom
anodized-aluminum and pure-white mounted volume icon.

`packaging/macos/package.sh` copies these committed files directly into the DMG staging tree so
release builds remain deterministic and require no Finder AppleScript automation in CI.

| File | Purpose |
|---|---|
| `background.svg` | Vector source for the `660 × 400 pt` installer backdrop: studio-paper gradient, subtle scientific plotting grid, CurveBook top spectrum bar, wordmark, and 4PL sigmoidal drag arrow. |
| `background.tiff` | Dual-resolution HiDPI TIFF (`660 × 400 px` at `72 dpi` + `1320 × 800 px` at `144 dpi`, opaque RGB, Deflate, sRGB). Copied to `.background/background.tiff`. |
| `DS_Store` | Clean synthetic Finder view metadata: `660 × 432 pt` window (no toolbar/sidebar/statusbar), `128 pt` icons, `CurveBook.app` at `(185, 206)`, `Applications` at `(475, 206)`, and the background alias. Copied to `.DS_Store`. |
| `volume-icon.svg` | Vector chassis source for the mounted DMG volume icon (brushed anodized-aluminum chassis and pure-white top deck); `generate.py` composites `assets/app-icon/source/approved-seven-pane.png` onto it at render time. |
| `VolumeIcon.icns` | Multi-resolution macOS volume icon (`16–1024 px` including Retina). Copied to `.VolumeIcon.icns` with the HFS+ custom-icon flag enabled on the volume root. |
| `generate.py` | Self-contained Python 3 stdlib generator for `background.tiff`, `VolumeIcon.icns`, and `DS_Store`. |

## Layout Rules

- **Keep the volume name unversioned (`CurveBook`).** `.DS_Store` locates `.background/background.tiff`
  via an Alias record bound to `/Volumes/CurveBook`; the `.dmg` filename carries the version string.
- **Keep the surface behind icon labels bright.** Finder draws icon labels in dark ink in both Light
  and Dark Mode when a window has a custom background image.
- **Keep artwork clear of both icon boxes and label strips.** Both `128 × 128 pt` icon slots and the
  label area directly below them remain unobstructed.

## Regenerating

From the repository root (with `inkscape` / `resvg` / `rsvg-convert` and ImageMagick 7 `magick` installed):

```sh
python3 packaging/macos/dmg/generate.py
```
