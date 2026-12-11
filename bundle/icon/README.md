# App icon sources

- `appicon-legacy.svg`: the icon for macOS 14 and 15. A rounded tile of
  824 × 824 px with a 100 px margin and a soft shadow, on a 1024 × 1024 px
  canvas (Apple's older macOS icon template). `Sprigphora.icns` comes from
  this file.
- `appicon-fullbleed.svg`: a square tile with no rounded corners and no
  shadow. macOS 26 and later adds these. It shows the look that
  `Sprigphora.icon` copies (the background gradient).
- `appicon-foreground.svg`: the logo layer only, for Icon Composer.
- `Sprigphora.icon`: the Icon Composer document for macOS 26 and later
  (#92). `Assets/foreground.svg` is a copy of `appicon-foreground.svg`
  (Icon Composer keeps its own copy). `icon.json` has the background
  gradient (`#FFFFFF` to `#E9F4E6`, as `appicon-fullbleed.svg`), the logo
  as one layer with no glass and a neutral shadow (on macOS 26 a glass
  layer makes the logo look embossed and its green lighter), a lighter green logo (`#7CC180`) for the dark look
  and a white logo for the tinted look (macOS colors it). Open it in Icon
  Composer (in Xcode ▸ Open Developer Tool) to change it.
- `Sprigphora.iconset/`: the 10 PNG sizes made from `appicon-legacy.svg`.

The logo is `assets/logo/sprigphora-logo.svg`. Its green is `#2E6837`. The
logo width is 80% of the tile, so the margin is about 10% at the sides and
20% at the top and bottom.

To make `Sprigphora.icns` again on a Mac:

```sh
iconutil -c icns bundle/icon/Sprigphora.iconset -o bundle/Sprigphora.icns
```

To make `bundle/Assets.car` again after a change to `Sprigphora.icon` (needs
Xcode 26 or later; `actool` also writes an `.icns` and a plist, which are
not used):

```sh
out=$(mktemp -d)
xcrun actool bundle/icon/Sprigphora.icon --compile "$out" \
  --app-icon Sprigphora --include-all-app-icons \
  --enable-on-demand-resources NO --development-region en \
  --target-device mac --platform macosx --minimum-deployment-target 14.0 \
  --output-partial-info-plist "$out/partial.plist" \
  --output-format human-readable-text --errors --warnings --notices
cp "$out/Assets.car" bundle/Assets.car
```

`--app-icon` is the icon name in `Assets.car`: it must be the same as
`CFBundleIconName` in `bundle/Info.plist`.

To look at one appearance without a build (`--rendition` is `Default`,
`Dark`, `ClearLight`, `ClearDark`, `TintedLight` or `TintedDark`):

```sh
"$(xcode-select -p)/../Applications/Icon Composer.app/Contents/Executables/ictool" \
  bundle/icon/Sprigphora.icon --export-image --output-file dark.png \
  --platform macOS --rendition Dark --width 1024 --height 1024 --scale 1
```
