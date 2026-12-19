# rs-shell brand mark

The app mark is the `>_` terminal prompt on a dark rounded square.

## Geometry

The in-app mark is painted by `paint_logo_glyph` in `app.rs`:

- a `>` chevron from (28%, 27%) to the centre and back to (28%, 73%);
- an underscore from (55%, 73%) to (76%, 73%);
- stroke `1.8 × scale.max(1.0)` in `theme::on_accent()`, on a rounded `theme::accent()`
  tile (welcome/legacy) or `theme::accent_dark()` tile (sidebar).

The raster assets mirror the same geometry on a dark `#171717` rounded square
with an off-white `#FAFAFA` stroke. They are used for the runtime window icon
(via `ViewportBuilder::with_icon`) and the Windows resource icon; the in-app
logo is drawn as vectors, so it stays crisp at any size.

## Files

| Path | Purpose |
| --- | --- |
| `docs/images/brand/rs-shell-icon-1024.png` | master, transparent outside the rounded square |
| `docs/images/brand/rs-shell-icon-256.png` | preview / runtime window icon |
| `docs/images/brand/rs-shell-icon-64.png` | small preview |
| `crates/app/assets/rs-shell-icon-256.png` | compile-time embedded icon used by `ViewportBuilder::with_icon` |
| `crates/app/assets/rs-shell-icon.ico` | Windows resource icon (16/24/32/48/64/128/256 px) |

`crates/app/build.rs` embeds the `.ico` on Windows; `main.rs` loads the 256px
PNG for the runtime window icon. The macOS packaging script uses the 1024px
master to build `AppIcon.icns`.
