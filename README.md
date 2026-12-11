# Sprigphora

A fast native Markdown editor for macOS, built with gpui
and gpui-component. Work in progress: it is not
ready for daily use yet.

- What it does: [`docs/PRD.md`](docs/PRD.md)
- How it is built: [`docs/TDD.md`](docs/TDD.md)

## Build and run

```sh
cargo run -p sprigphora -- path/to/folder path/to/file.md
```

Each folder opens as a workspace in its own window; each file opens as a
tab. `scripts/check.sh` runs the same checks as CI.

### The app (`Sprigphora.app`)

v1.0 is a source release (no signed download yet). To make the universal
app (Apple silicon and Intel), on macOS 14 or later with the Xcode
Command Line Tools:

```sh
rustup toolchain install   # the toolchain and the two targets
scripts/build-app.sh
```

The app is `target/bundle/Sprigphora.app` (also as a zip). Move it to
`/Applications`. It has an ad-hoc signature only, so the first time,
Control-click it and select Open.

The app opens Markdown files (`.md`, `.markdown`, `.mdown`, `.mkd`) and
`.txt` files from Finder ("Open With", or a double-click when it is the
default app) and from a drop on its Dock icon. From the command line:

```sh
open -a Sprigphora file.md
/Applications/Sprigphora.app/Contents/MacOS/sprigphora file.md folder
```

## Known limits

- **Save and hard links.** A save writes a temp file and renames it over
  the old file (an atomic write). This breaks hard links to the file. A
  symbolic link stays: the save writes to its target.
- **Save and ACLs.** A save keeps the extended attributes (for example
  Finder tags and comments) and the creation date of the file, but not its
  access control list (ACL).
- **Network volumes.** macOS (FSEvents) does not report changes that
  another computer makes to files on a network volume. The file tree and
  open tabs do not show those changes until the folder is opened again.

## License

MIT. See [`LICENSE`](LICENSE) and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
