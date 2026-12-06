# Sprigphora

A fast native Markdown editor for macOS, built with gpui
and gpui-component. Work in progress: it is not
ready for daily use yet.

- What it does: [`docs/PRD.md`](docs/PRD.md)
- How it is built: [`docs/TDD.md`](docs/TDD.md)

## Build and run

```sh
cargo run -p sprigphora -- path/to/folder
```

`scripts/check.sh` runs the same checks as CI.

## Known limits

- **Save and hard links.** A save writes a temp file and renames it over
  the old file (an atomic write). This breaks hard links to the file. A
  symbolic link stays: the save writes to its target.
- **Save and extended attributes.** Extended attributes of a file (for
  example Finder tags and comments) are not kept when the file is saved.
- **Network volumes.** macOS (FSEvents) does not report changes that
  another computer makes to files on a network volume. The file tree and
  open tabs do not show those changes until the folder is opened again.

## License

MIT. See [`LICENSE`](LICENSE) and
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
