# App icon sources

- `appicon-legacy.svg`: the icon for macOS 14 and 15. A rounded tile of
  824 × 824 px with a 100 px margin and a soft shadow, on a 1024 × 1024 px
  canvas (Apple's older macOS icon template). `Sprigphora.icns` comes from
  this file.
- `appicon-fullbleed.svg`: a square tile with no rounded corners and no
  shadow. macOS 26 and later adds these. Use it with Icon Composer.
- `appicon-foreground.svg`: the logo layer only, for Icon Composer.
- `Sprigphora.iconset/`: the 10 PNG sizes made from `appicon-legacy.svg`.

The logo is `assets/logo/sprigphora-logo.svg`. Its green is `#2E6837`. The
logo width is 80% of the tile, so the margin is about 10% at the sides and
20% at the top and bottom.

To make `Sprigphora.icns` again on a Mac:

```sh
iconutil -c icns bundle/icon/Sprigphora.iconset -o bundle/Sprigphora.icns
```
