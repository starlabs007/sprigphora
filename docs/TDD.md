# Sprigphora: Technical Design Document

| Field | Value |
| --- | --- |
| Status | Draft v0.77 (V1.0-11: exact preview place of a search result in a drawn block, #191) |
| Date | 2026-12-11 |
| Based on | `docs/PRD.md` v0.25 |
| Scope | v1.0 (MVP). Notes for v1.1 only where v1.0 must leave a seam. |

The PRD says **what** Sprigphora does. This document says **how** we build it.
When the two documents do not agree, the PRD wins for behavior, and this
document wins for implementation. Requirement IDs (F-11, M-7, G-4, ...) refer
to the PRD.

Items marked **[Spike]** need a short test in M0 before we depend on them.
Items marked **[Decided]** were design choices; §14 lists them and the reasons.

Name note: in this document, `Input` means the gpui-component code editor.
In gpui-component 0.12 that is `EditorState` (state) and `Editor` (element),
from `gpui-base`.

## 1. MVP scope (summary)

v1.0 = all P0 items of the PRD, plus F-9 (session restore), M-10 (front
matter) and M-3 (GFM alerts). Hard rule: F-11, no passive edits.

Not in v1.0, but the design keeps a seam for them: Live mode, Mermaid,
outline, minimap, multiple workspaces per window, user theme files,
rendered Markdown diff.

## 2. Design rules

1. **The UI thread only renders and handles input.** Parse, highlight
   preparation, search, git, diff, file I/O and image decode run on the gpui
   background executor. Results come back to the UI thread as versioned
   snapshots.
2. **Versioned results.** Each document has a version number. Each
   background result carries the version it was made from. The UI drops a
   result when its version is old.
3. **Bytes are sacred (F-11).** The app writes a file only when the user
   starts a save. Save writes the buffer text, and the encoder restores the
   exact original byte form (BOM, line endings). Nothing else changes bytes.
4. **Core logic has no gpui dependency.** Document, Markdown, git, diff,
   search, theme and settings logic are plain Rust crates. They compile fast
   and we test them without a window.
5. **Traits at the edges.** File system watch, git and clock are behind
   traits, so tests use fakes and run the same every time.
6. **No code from Markforge or Moeka.** We study behavior only (PRD §4).

## 3. Repository layout

A Cargo workspace. Crate names use the `sprig-` prefix.

```
sprigphora/
├── Cargo.toml                 workspace, shared dependency versions
├── rust-toolchain.toml        pinned stable toolchain, edition 2024
├── deny.toml                  cargo-deny: licenses, advisories, duplicates
├── about.toml, about.hbs      cargo-about: config and template for the notices
├── THIRD_PARTY_NOTICES.md     made by scripts/notices.sh, do not edit
├── crates/
│   ├── sprigphora/            bin: main, app init, menus, actions, keymap, window
│   ├── sprig-ui/              gpui views: workspace view, tree, tabs, editor,
│   │                          preview, git panel, diff view, search, status bar
│   ├── sprig-document/        text buffer snapshot, file I/O, encoding, line endings, save
│   ├── sprig-markdown/        pulldown-cmark → block model with source ranges
│   ├── sprig-highlight/       Markdown token pass, code fence highlight → token ranges
│   ├── sprig-images/          image fetch (HTTP) and decode, with limits (#59)
│   ├── sprig-workspace/       workspace model, file tree model, file index, watcher
│   ├── sprig-search/          workspace search, Quick Open matcher
│   ├── sprig-git/             GitBackend trait, git CLI backend, output parsers
│   ├── sprig-diff/            line diff, word diff, side-by-side alignment
│   ├── sprig-theme/           theme model, built-in themes, token styles
│   ├── sprig-settings/        settings model, JSON load, validation
│   └── sprig-test-support/    fixtures, fake watcher, fake git backend, helpers
├── assets/
│   ├── themes/                built-in theme JSON (embedded with include_str!)
│   └── icons/
├── fixtures/                  Markdown corpus, git output samples, golden images
├── bundle/                    Info.plist, icons, build-app script (universal .app)
└── docs/                      PRD.md, TDD.md
```

Dependency direction (an arrow means "uses"):

```
sprigphora → sprig-ui → { document, markdown, highlight, workspace,
                          search, git, diff, theme, settings, images }
markdown, highlight, diff, search, git, theme, settings, document, images: no gpui
workspace: no gpui (uses notify behind a Watcher trait)
```

Only `sprig-ui` and `sprigphora` depend on gpui and gpui-component. If
`sprig-ui` becomes slow to build, split it by feature (for example
`sprig-ui-git`) later.

Action types live in `sprig-ui` (`actions.rs`), because its views handle
some of them. `sprigphora` binds keys to them, builds the menu bar and
handles the app-level ones. A menu item is enabled only when a handler for
its action exists.

## 4. Platform and dependencies

| Area | Choice | Note |
| --- | --- | --- |
| Toolchain | Rust stable, edition 2024, pinned | `rust-toolchain.toml` |
| UI | `gpui` + `gpui-component` | Pin exact versions (or git revisions). Use the gpui version that the chosen gpui-component release needs. Update on a schedule (R-2). S-01 used `gpui-component` =0.12.0, `gpui-base` =0.12.0, `gpui-pre` 0.3.15 (through `gpui-kit` =0.12.0). |
| Text | `ropey` | gpui-component `Input` stores text as `ropey::Rope`. A clone is cheap (shared nodes). |
| Markdown | `pulldown-cmark` | See §6. |
| Markdown source grammar | `tree-sitter-md` 0.5 (block and inline grammars) | Source highlighting only, §7.2. MIT. |
| Code highlight | gpui-component tree-sitter highlighter + our own grammar crates (`tree-sitter-haskell`, `-r`, `-objc`, `-dart`, `-powershell`, `-xml`, `-nix`, `-dockerfile-updated`, `-ini`, `-scss`, `-erlang`, `-elm`) | Spike S-05: bundled grammars give 30 working languages; with ours, 46 (M-8 needs 40). All MIT or Apache-2.0. About +8.7 MB in the `.dmg` (P-10). §7.3. **[Decided]** §14 C-4. |
| Diff | `imara-diff` (histogram) | Line diff and word diff, §9.5. About 6 times faster than `similar` on 5 MB (#122). |
| Watch | `notify` (FSEvents) + own debouncer | §8. |
| Search | Own engine: `sprig-document` `decode` and `find::Matcher` (`regex`), `globset` for the include and exclude globs; the file list is the `FileIndex` (`ignore`) | §8.4. No `grep-*` crates: the search must give the same text and matches as the editor and the find bar (owner, #105). |
| Quick Open match | Own substring matcher (`sprig-search`) | T-6, #55: no fuzzy match, so no `nucleo-matcher` (MPL-2.0). |
| Encoding | `encoding_rs`, `chardetng` | Detect non-UTF-8 files for read-only view (F-10). |
| Images | `image` (PNG, JPEG, GIF, WebP decoders, pure Rust), `ureq` =3.6.0 with `native-tls-no-default` | Remote images (M-5), §9.1, #59. `ureq`: small, no async runtime. TLS from macOS (Security framework) with the system trust store; no root certificates of its own (the `webpki-roots` data is CDLA-Permissive-2.0, not on the list). Exact pin: the link-local check uses its `unversioned` resolver API. |
| Settings | `serde`, `serde_json`, `serde_ignored` | JSON with comments and trailing commas: an own pass turns them into spaces, so `serde_json` errors keep the line and column. `serde_ignored` lists unknown keys. §12.2. |
| Errors | `thiserror` in libraries, `anyhow` in the app | |
| Logs | `tracing`, `tracing-subscriber` | Log file in `~/Library/Logs/Sprigphora/`. No telemetry. |
| Tests | `insta`, `proptest`, `tempfile`, `criterion` | §13. |
| Mermaid (v1.1) | Ondine → SVG → `resvg` → image | §15. |

License rule: all dependencies must be MIT, Apache-2.0, BSD, ISC, Zlib,
Unicode or similar. `cargo-deny` in CI blocks GPL, LGPL and AGPL
(`deny.toml`). A license that is not on the list (for example MPL-2.0) is
allowed only for one crate at a time, with the reason in `deny.toml`. Only
crates.io is a permitted source. Duplicate versions give a warning.
`THIRD_PARTY_NOTICES.md` comes from `cargo-about` (`about.toml`,
`about.hbs`). Assets that are not crates (fonts, icons, adapted themes) are
listed by hand in the "Assets" table in `about.hbs`. Only the macOS targets
are checked, because the app ships for macOS only.

## 5. Document model

### 5.1 Ownership of text

In v1.0, the source editor is gpui-component `Input` in code-editor mode.
`Input` owns the live `ropey::Rope` while the user types.

**[Decided] C-1.** `Input` is the single live text buffer. On
each `InputEvent::Change`, the editor view takes a `Rope` clone (cheap) and
gives it to the `Document` as a new snapshot with `version += 1`. All other
parts (parse, preview, git gutter, search in open buffers) read snapshots,
never the `Input` itself. In Read mode (no editor visible) the `Document`
keeps the text without an `Input`.

Reason: one buffer, no sync bugs between two ropes. For Live mode (v1.1),
the custom element will own a rope in `sprig-document`, and the same
snapshot interface stays.

### 5.2 `Document` struct (sprig-document)

```rust
pub struct Document {                 // fields private, read by methods
    path: Option<PathBuf>,            // None for a new unsaved file (⌘N)
    text: Rope,                       // latest snapshot (normalized to "\n")
    saved_text: Rope,                 // text at last load or save (is_dirty)
    version: u64,                     // +1 on every change
    saved_version: u64,               // version at last load or save
    format: ByteFormat,               // how to write the text back
    disk: Option<DiskState>,          // what we last read or wrote
    read_only: Option<ReadOnlyReason>,
}

pub struct ByteFormat {
    pub bom: bool,                    // UTF-8 BOM present on load
    pub line_ending: LineEnding,      // Lf or CrLf (Cr: read-only)
    pub final_newline: bool,          // only recorded, never changed
}

pub struct DiskState {
    pub mtime: SystemTime,
    pub len: u64,
    pub hash: u64,                    // xxh3 of the file bytes
}
```

`is_dirty()` is `version != saved_version` **and** the text is not equal to
the saved text. (Undo back to the saved state makes the tab clean again.
Compare only when the length is equal, so the check stays cheap.)

`ReadOnlyReason` is `MixedLineEndings` (C-5) or `Encoding(name)` (F-10, the
WHATWG name of the detected encoding). `Rope` is the `ropey` rope of the
editor (same exact version as gpui-component, C-1).

A save runs as a `SaveJob` (a snapshot: path, text, version, format, disk
state) on the background executor, so the user can type while it runs.
`mark_saved` then records the saved text and version; edits made during the
save stay dirty.

### 5.3 Load

1. Read all bytes (on the background executor).
2. If the bytes start with a UTF-8 BOM, record `bom = true` and remove it.
3. Decode as UTF-8. If this fails, detect the encoding with `chardetng`,
   decode with `encoding_rs`, and open read-only with a notice (F-10).
4. Detect line endings. `"\n"` only → `Lf`. `"\r\n"` only → `CrLf`. Old Mac
   `"\r"` only, or a mix → read-only with a notice. **[Decided] C-5.**
5. If `CrLf`: normalize `"\r\n"` to `"\n"`. **[Decided] C-7** (spike S-02,
   issue #3, code in `spikes/s02-crlf/`). The editor rope and every
   snapshot never contain `"\r"`. `Input` itself keeps `"\r\n"`, but Enter
   inserts a bare `"\n"` and Paste inserts `"\r\n"` as is, so keeping the
   disk form would make mixed files. Normalizing also keeps `"\r"` out of
   the highlighter, block model, search and column numbers.
6. Files over 10 MB: open with large-file mode (§11.4).

Steps 1 to 5 are in `sprig-document` (`load`, `decode`; M1-01, issue #46).
Step 3: a UTF-16 BOM gives the encoding; else `chardetng` guesses it (no
UTF-8, no top-level domain hint), and `encoding_rs` decodes it. The text
shows in the preview and in a read-only editor, with the encoding name in
the notice. A mixed file shows its preview (`"\r"` and `"\r\n"` become
`"\n"`) with a read-only notice. Load and parse run on the background
executor.

The notice (read-only, or "cannot open") is a bar of the document view
(`notice-bar`), full width above the panes and under the disk bar, in all
view modes (POL-09, #188). The status bar also shows "Read-only".

### 5.4 Save (F-4, F-11)

1. If the document is clean, ⌘S does nothing. It does not write and it does
   not touch the mtime.
2. Check the disk: `stat` the path. If mtime or length is not equal to
   `DiskState`, read and hash. If the hash changed, ask the user (overwrite,
   reload, or cancel). Never overwrite an external change without asking.
3. Encode: text → restore line endings (`"\n"` → `"\r\n"` if `CrLf`) →
   add BOM if `bom` → bytes. This is the only transform, and it is the
   exact inverse of load. (Exact because C-5 opens mixed files read-only,
   so a `CrLf` file has no bare `"\n"`.) Safety net: if a `"\r"` got into
   the text in spite of the Paste guard (§7.1), encode maps it to the
   file's ending, so a save never writes a mixed file. Debug builds assert
   that snapshots have no `"\r"`.
4. Write atomically: temp file in the same folder (`.<name>.sprig-<rand>`),
   `write_all`, copy the metadata of the source file, `sync_all`, `rename`
   over the target. If the path is a symlink, write to the resolved target
   path, so the link stays. Metadata (V1.0-12, #194), the same as
   NSDocument's safe save: the extended attributes (Finder tags and
   comments, `FinderInfo`, quarantine, the attributes of other apps), the
   creation date and the file mode. The modification time is the time of
   the save. The source file is the file that the document was opened
   from: for Save, the file that is replaced; for Save As, the old path, so
   the new file is a copy of it, as in Finder (OQ-2, OQ-4). An untitled
   document has no source: nothing is copied, and the mode comes from the
   replaced file if there is one. A failed copy is a warning in the log,
   not a save error (OQ-1). `rustix` (`fs` feature) copies the extended
   attributes with no `unsafe` code (OQ-3).
5. Record the new `DiskState` and `saved_version`. Tell the watcher to
   ignore the events from this write (§8.3).

Known limits: rename breaks hard links. This is the same as most editors.
ACLs are not kept: `fcopyfile` copies them, but it is an `unsafe` call, and
ACLs are rare on user files (#194 OQ-3; note in README).

UI (M1-01): ⌘S, ⌘⇧S, File ▸ Save / Save As, and the title bar Save button
(shows while the document is dirty, PRD §4.1). The status bar shows
"Unsaved changes", and the window close button shows the edited dot. Step 2
asks with an alert: Overwrite (writes the latest text with no check), Reload
(loads the file again; the changes are lost), Cancel. A save error (no
permission, disk full, folder gone) shows an alert; the document stays
dirty. Save As uses the macOS save panel, which asks before it replaces a
file; the byte form stays. Read-only documents (C-5, F-10) have no Save and
no Save As. File ▸ New (⌘N) makes an untitled document (`path: None`) in
the mode of `view.new_file_mode` (§12.2, #172; Split V by default); its
first ⌘S is Save As. Until tabs (M1-02), ⌘N and
opening a file take the place of the open document.

**F-11 invariant:** `encode(decode(bytes)) == bytes` for every file that
opens editable. Tests in §13.3 check this.

### 5.5 Undo

`Input` has its own undo stack. v1.0 uses it. Markdown commands (E-10) and
list continuation are edits through `Input`, so they are one undo step
each. Live mode (v1.1) will need its own undo in `sprig-document`.

## 6. Markdown model (sprig-markdown)

### 6.1 Parser options

`pulldown-cmark` with: `ENABLE_TABLES`, `ENABLE_FOOTNOTES`,
`ENABLE_STRIKETHROUGH`, `ENABLE_TASKLISTS`, `ENABLE_GFM` (gives GFM alert
kinds on block quotes, M-3). Use `into_offset_iter()` to get the source
byte range of each event.

Front matter (M-10) is only at the start of the file (after a BOM). The
metadata options (`ENABLE_YAML_STYLE_METADATA_BLOCKS`,
`ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS`) make pulldown-cmark accept a
metadata block on any line, so they are not on for the whole text (#73).
If the first line is `---` or `+++`, `parse` gives pulldown-cmark, with
these options, only the text up to the first line that can close the
block. If that gives a metadata block, it is the front matter. The rest is
parsed without the options, and its ranges are moved by the offset. A
`---` block later in the file is a thematic break and text, as on GitHub.
tree-sitter-md (§7.2) has the same rule.

GFM extended autolinks (M-2): **[Decided] C-10** (spike S-06, issue #7,
code in `spikes/s06-autolinks/`). pulldown-cmark 0.13.6 does only
CommonMark `<...>` autolinks; no option gives bare `www.`, `http(s)://`,
`ftp://` or e-mail links. So `sprig-markdown` has its own pass:

- Group `Text` events with back-to-back source ranges (a `\` escape gap
  also joins) into runs. Skip text in links, images, code blocks and front
  matter.
- Scan the **source bytes** of each run with the GFM rules (a port of
  cmark-gfm `autolink.c`: left edge, valid domain, cut at `<`, trailing
  punctuation, unmatched `)`, trailing `&name;`, e-mail, `mailto:`/`xmpp:`).
  The result is `AutoLink { range, href, kind }` with exact source ranges;
  it becomes `Inline::Link` in the block model.
- Result: 11/11 GFM spec autolink examples pass (pulldown-cmark alone:
  0/11); no other GFM spec output changes. Cost at 1 MB: about 3 ms (parse:
  4 ms), linear on bad inputs.
- Known differences from GitHub: a link stops where pulldown-cmark already
  made another inline (`www.a.com/*b*` links only `www.a.com/`), and a link
  inside an open `[` is still a link. Rare.
- `linkify` was rejected: its rules are not GFM (wrong on 8/24 cases).

### 6.2 Block model

```rust
pub struct MdDoc {
    pub version: u64,
    pub front_matter: Option<FrontMatter>,   // kind (Yaml|Toml) + range
    pub blocks: Vec<Block>,                  // top-level blocks, in order
    pub line_index: LineIndex,               // byte offset ↔ line
    pub headings: Vec<HeadingRef>,           // for anchors (M-6), outline (v1.1)
    pub footnotes: BTreeMap<String, BlockId>, // sorted: stable output
}

pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,          // Paragraph, Heading{level}, Code{lang,..}, List{..},
                                  // Item{task}, Quote{alert}, Table{align}, TableHead,
                                  // TableRow, TableCell, Html, FootnoteDef{label}, Rule
    pub range: Range<usize>,      // source bytes
    pub lines: Range<u32>,        // source lines
    pub children: Vec<Block>,
    pub inlines: Vec<Inline>,     // text, emphasis, strong, code, link, image, ...
}

pub struct Inline {
    pub kind: InlineKind,         // Text, Code, Html, SoftBreak, HardBreak, Emphasis,
                                  // Strong, Strikethrough, Link{dest,title,kind},
                                  // Image{dest,title}, FootnoteRef
    pub range: Range<usize>,      // source bytes
    pub children: Vec<Inline>,    // content of emphasis, links, image alt
}
```

- All ranges are inside the text, on char boundaries and in source order
  (a `proptest` checks this). Where pulldown-cmark starts a block on the
  `\n` before it, the builder moves the start to the end of the block
  before.
- `LinkKind`: `Inline`, `Reference`, `Angle` / `AngleEmail` (CommonMark
  `<...>`), `Autolink(Www|Url|Email)` (C-10).
- Heading slugs (M-6) follow GitHub (`github-slugger`): lowercase, drop
  punctuation, each space to `-`; duplicates get `-1`, `-2`, and so on,
  up to the first free slug.

The block model is the single source for the preview, scroll sync, link
anchors, and later the outline, Live mode and the rendered diff (PRD §9
rule 2).

### 6.3 Parse schedule

- Parse the whole document on the background executor after a debounce of
  about 100 ms from the last change (E-4).
- pulldown-cmark is fast (roughly 1 ms for 100 KB on an M1, to confirm with
  the benchmark). Full re-parse is the v1.0 plan. Incremental parse is an
  optimization for later, only if P-5 fails.
- One parse task per document at a time. A new change cancels the waiting
  task. A result with an old version is dropped.

## 7. Source editor and highlighting

### 7.1 Editor view (sprig-ui)

`EditorView` wraps a gpui-component `InputState` in code-editor mode with
line numbers, soft wrap and current line highlight (E-7). It adds:

- Markdown commands (E-10): bold, italic, code, link, heading level, list,
  task, quote. Each command is one edit through the `Input` API.
- List continuation on Enter (E-10): read the current line, insert the next
  marker. Only on Enter, never on save.
- M1-07 (#52): the text logic is `sprig_markdown::commands` (no gpui): each
  function gives one `TextEdit` (range, new text, new selection) or `None`.
  `sprig-ui/src/editor_commands.rs` applies it with `set_selected_range` and
  `replace`, so it is one undo step. The Format menu actions are handled on
  the editor pane, so they are enabled only where the editor shows.
  Remove Heading has its handler only while a line that the selection
  touches is a heading (`commands::has_heading_line`, checked on each
  render; it skips fences in the selected lines, but does not see a fence
  that opens above them, because that needs a scan from the text start: then
  it is enabled, and the command changes nothing; a selection over more than `MAX_HEADING_CHECK_LINES` (1,000)
  lines is not checked and enables it). The limit keeps the check under 5 %
  of a frame: about 75 ns per line against about 1.7 ms per frame (release,
  `sprig-ui/examples/heading_check_timing.rs`; 1,000 lines 4 %, 2,000 lines
  9 %). Enter,
  Tab and ⇧Tab are `capture_action`s on the editor pane: in a list item they
  edit and stop propagation; else `Input` does its usual work. They do
  nothing in a fenced code block (a scan of the fences from the text start).
  Heading and list commands also skip lines of fenced code; Quote takes
  them (a quote can hold a code block). An inline command removes the
  markers around the selection only when they belong to one span (in
  `*foo* bar *baz*`, Italic on ` bar ` wraps it).
  Tab nests the item under the item above at the same level (indent = that
  item's text column); ⇧Tab moves it to its parent's column. Child lines
  move with it. A first item does not move (an indent of its own marker,
  such as `10. `, could make a code block). Tab with a selection over more
  than one line is the editor's own block indent, which does not know
  lists. Enter and Tab pass to the editor while an input method composes,
  and when the cursor line is no list item (then the whole text is not
  copied). Known limits: gpui-base has no public way to know the number of
  cursors, and `set_selected_range` removes the extra ones, so a command
  or a list Enter with more than one cursor keeps only the active one.
  Inline commands wrap a multi-line selection as one span.
- Auto indent and bracket pairs (E-7): `editor_commands::init` sets the
  `LanguageConfig` of the editor language: no structural brackets (no extra
  indent level, no split of `(|)` on Enter) and the auto-closing pairs
  `()`, `[]`, `{}`. `Input` keeps the indent of the line on Enter. No
  backtick pair: `Input` asks the language provider whether the cursor is
  in code, and gpui-component owns that provider, so a typed fence would
  get a fourth backtick.
- Find and replace (E-8): **[Decided] C-9** (spike S-04, issue #5, code in
  `spikes/s04-find-replace/`). Our own find bar in `sprig-ui`. The
  built-in `Input` search is literal only: no regex, no whole word, and
  ASCII-only case folding. Its panel and matcher are closed. The find bar:
  - Matcher: `regex` crate on the rope snapshot (Unicode case folding,
    `^`/`$` per line, literal mode escapes the query). Whole word is a check
    on the chars around each match. Empty matches are skipped; a bad regex
    shows an error. Regex replace expands `$1`. The matcher is
    `sprig_document::find` (no gpui); the bar is `sprig-ui/src/find_bar.rs`.
  - Highlight: two `EditorState` range decoration collections (fill for all
    matches, frame for the current one). They follow edits; we re-scan on
    each new snapshot while the bar is open.
  - Next/previous: our match index with wrap, then `set_selected_range`
    (the editor scrolls to it). The bar shows `n/total`.
  - Replace one: select the match, `replace`. Replace all: one `replace`
    over the range from the first to the last match. Each is one undo step.
  - `Editor` is not `searchable`, so ⌘F and ⌥⌘F reach `EditorView`.
    `replace` ignores read-only, so the bar disables replace for read-only
    documents. Set read-only on the `Editor` element, not only on the state.
  - M1-06 (#51): texts up to `FIND_BACKGROUND_BYTES` (256 KiB) are scanned
    on the UI thread, so the count changes in the same frame as the query;
    larger texts on the background executor (a result for an old scan is
    dropped). Over `MAX_HIGHLIGHTED_MATCHES` (10,000) only the current match
    is highlighted. Highlight colors: the theme `warning` color (a light fill
    for all matches, a strong fill and a frame for the current one). A new
    query selects the first match at or after the selection start. ⌘G with
    no bar opens it with the last query. Replace one replaces the selected
    match and selects the next; if the selection is not a match, it selects
    the next match only. The last query and options are kept per window
    (`FindMemory`); find history is E-13 (v1.1). ⌘F and ⌥⌘F put the selected editor text in the find
    field (no Use Selection for Find command): only when the editor shows
    and has the focus (or the preview, with its plain text, #166 OQ-5),
    the selection is on one line, and it is not a match
    of the last query (so ⌘F after ⌘G or Esc keeps a regex query). In regex
    mode the text is escaped (`find::literal_query`). Else the field keeps
    the last query.
  - Find in the preview (V1.0-06, #81): the bar has a `FindTarget`, the
    editor or the preview. In Read mode ⌘F, ⌘G and ⌘⇧G search the preview
    and the mode does not change. In Source mode and the split modes they
    search the editor (owner, PR #167; this replaces #81 OQ-4). After a
    mode change the bar moves to the pane of the new mode, keeps the query
    (`FindMemory`), the replace text and the replace field, and only marks
    the matches. The matcher runs on the
    preview text model (§9.1) with the same `FIND_BACKGROUND_BYTES` rule; no match
    crosses two pieces, and collapsed front matter is left out. The preview
    draws the marks (`preview/marks.rs`): the light `warning` fill for all
    matches, and for the current one a solid `warning` fill with the theme
    `background` as text color (a text run cannot draw a frame, and an
    underline looks like a link). There is no limit of highlighted matches:
    the preview marks only the blocks that it draws. Next and previous
    scroll the preview to the match (§9.1, "Scroll to a match"). Replace is
    disabled, with the tooltip "Switch to a split mode to replace" (#81
    OQ-1). Esc focuses the pane that the bar searched. When the bar moves
    to the other pane, the new bar keeps the replace text too.
  - Split modes (owner, PR #167): the editor keeps the focus. gpui
    focuses an element that tracks focus on a mouse down; the preview
    stops that with its own mouse-down listener while
    `set_focus_on_click(false)` (the document view sets it when it
    draws, from the mode). If the focus is out of the document (the
    sidebar), the click gives it to the editor. The editor bar gives the
    preview its matches
    (`FindBar::set_mirror`): the preview searches its own text with the
    same matcher (cached per text, hidden range and query) and marks the
    matches that show an editor match (`PreviewDoc::text_of_source`), so
    a link URL or a match over style markers has no mark and the count
    stays the editor's. `PreviewDoc::texts_of_sources` maps all editor
    matches in one pass over the pieces of each item, so many matches in
    one big block (a long table) do not walk it once each. The current
    mark is the one that shows the current editor match. Over
    `MAX_HIGHLIGHTED_MATCHES` editor matches only the current one is
    marked. The marks need the same text in both panes:
    `PreviewDoc::source_hash` (a hash of the parsed source) must be the
    hash of the scanned editor text. An editor scan makes the hash only
    while the bar has a mirror; a bar that gets a mirror after a scan
    without one (from Source mode) scans again. While a parse waits (or a
    large file waits for save, §11.4) the preview keeps the marks of the
    text that it shows, but only for the same query: a new query removes
    them until its marks are ready. The preview does not scroll for find: with scroll
    sync on it follows the editor (§9.2); with it off it only marks.
  - Find does not use the preview selection (only ⌘F takes its text), so
    the bar keeps `current_shown`: the
    preview showed the current match (a step, a new query, open at match),
    so the next step goes one further. A scan that only marks the first
    match from a place (a new text, a bar that moved) does not show it,
    and the next step goes to it. After an edit, the place is the current
    match moved with its block (`PreviewText::place_in`: the same distance
    from the start of the text of the block that the list update or the
    reload gives for it).
- Zoom (E-12, #53): `sprig_ui::zoom::Zoom`, whole percent, 10 % steps
  from 50 % to 300 % (constants in `zoom.rs`). A multiplier on
  `editor.font_size` (`Editor::text_size`) and `preview.font_size`
  (`render::Ctx`); the UI font does not change. Per window: the
  `WorkspaceView` holds it and gives it to each `DocumentView` (also to new
  tabs). Not in `settings.json` (F-11); the session file keeps it (F-9,
  M1-11). View menu: Zoom In (⌘+, also ⌘=), Zoom Out (⌘-), Actual Size
  (⌘0); an item is disabled where it changes nothing.
  - A zoom keeps the top source line of each pane that shows: it is a
    pending place, as for a mode change (§9.2), and the panes are hidden
    for one frame. The place waits for the next render: a layout callback
    that the frame before queued would read the old line height.
  - The preview measures its items again (`remeasure`, or `reset` with a
    new height hint) and scales the offset in the top item. Without
    `measure_all` the top item is not measured at the place: it keeps that
    scaled offset.
- Git gutter marks (G-4): see §9.6.
- Paste guard (C-7): a `capture_action` for `Paste` on the parent of
  `Editor`. If the clipboard text has `"\r"`, insert the text with
  `"\r\n"` and bare `"\r"` changed to `"\n"` (`EditorState::replace`, one
  undo step) and stop propagation. Else `Input` pastes as usual. The
  system clipboard is not changed. Known gap: with `"\r"` in the
  clipboard, one-line-per-cursor paste is not done (all text goes to each
  cursor).

M0 (issue #27): the editor is `DocumentView`'s `EditorState` (no own
`EditorView` yet), plain text (Markdown colors are M1), with line numbers,
soft wrap and current line highlight from the settings. The Paste guard is
in place (`sprig_document::normalize_line_endings`). Edits stay in memory:
the status bar shows "Edited (not saved)"; save and F-6 come in M1. A
read-only document (C-5, F-10) has a read-only editor. M1-01 (issue #46):
each `Change` gives the editor rope to the `Document` as a new snapshot
(C-1), and save replaces the "Edited (not saved)" note (§5.4).

### 7.2 Markdown source highlighting (M-7, M-9, A-3a)

**[Decided] C-2** (spike S-01, issue #2, code and numbers in
`spikes/s01-md-highlight/`): keep the gpui-component editor and install our
own highlighter. No fork, no vendored patch, no custom element in v1.0.

gpui-component 0.12 has a public seam for this:
`EditorState::set_highlighter_factory(InputHighlighterFactory)` installs an
app-owned `InputHighlighter` (`update`, `styles`, `fold_ranges`). `styles`
returns `Vec<(Range<usize>, HighlightStyle)>` for the range the editor
paints. gpui `HighlightStyle` sets color, background, font weight, italic,
underline and strikethrough, so A-3a is complete.

Do not use gpui-component injection layers for Markdown. Every paragraph is
an injection, and gpui-component runs the injection query over the whole
document on every edit, with size caps (4096 combined ranges, 512 KB, 16k
lazy layers). In S-01 this gave 56–177 ms per keystroke at 1 MB, and inline
styles were lost after about 250 KB. gpui-component's own `markdown`
language took 373 ms.

`MdHighlighter` (in `sprig-ui`, uses `sprig-highlight`):

1. **On each edit:** incremental parse of the tree-sitter-md **block**
   grammar only, with our block query (`md.*` capture names). Through
   gpui-component's `SyntaxHighlighter` with a language entry that has no
   injections, or tree-sitter directly.
2. **On `styles(range)`:** walk the block tree for the range. Parse each
   `inline` and `pipe_table_cell` node with the inline grammar (included
   ranges skip `block_continuation`, so `> ` and list indents are not
   inline text). Highlight fenced code (§7.3) and front matter (M-10: YAML
   for `---`, TOML for `+++`) with the gpui-component highlighter for that
   language. Cache each result by content hash, with positions relative to
   the node, so an edit elsewhere keeps the cache. Bound the cache.
3. **Merge:** lay the inline and code runs over the block runs, field by
   field (strong inside a heading keeps the heading color and adds bold).
4. **Resolve:** our style table maps `md.*` names to `TokenStyle` from
   `ThemeStore` (A-3a). Other names (code) use the code highlight theme.
   The editor's own resolver knows only 41 fixed names, so our highlighter
   ignores it.

S-01 numbers (release build, typing in the middle of the file): 1 MB,
keystroke p50 0.48 ms, p95 0.85 ms, visible styles 0.21 ms; 10 MB,
keystroke p95 12 ms. Every M-7 token was styled in the real editor window.

`sprig-theme` keeps the token list (`MdToken` enum: heading marker and
text for H1–H6, emphasis, strong, strike, code, link text/url/title, image,
image alt, list marker, task open/done, quote, quote marker, table
pipe/header/delimiter, HTML, footnote, alert label, front matter, escape,
code block, code info string, syntax marker). The theme keys in A-3a are
the same enum. The queries map capture names to this enum.

Notes from S-01:

- tree-sitter-md has no footnote node. `[^x]` is a shortcut link whose text
  starts with `^`: match it with a query predicate. GFM alert labels
  (`[!NOTE]`, M-3) are the same.
- In the block tree, `inline` nodes also have anonymous punctuation
  children. Exclude only `block_continuation` from the inline parse.
- Overlapping captures merge field by field; later patterns win. Put
  general patterns first and syntax markers last.

M1 (issue #49): `sprig-highlight` (no gpui) holds the block parse
(`BlockParser`, tree-sitter directly, with an optional time budget; the
result `BlockTree` is `Send`), the queries (`crates/sprig-highlight/queries/`,
capture names `md.` + an `MdToken` key), the lazy inline pass with its
cache (`Highlighter::tokens`, block tokens only for large files), the
merge (`resolve`) and the search for fences and front matter
(`embedded`). A capture of the inline grammar is cut at the block
continuations, so `> ` and list indents never get an inline style; the `>`
on later lines of a quote is a `block_continuation` with `>`.

**Keystroke cost (measured in #49).** In tree-sitter-md, an edit builds
again every child of the parent node (document or section). So the cost
of a keystroke grows with the number of blocks between two headings.
`cargo bench -p sprig-highlight --bench highlight`, 1 MB, typing in a
paragraph in the middle:

| Text | First keystroke | First after a warm parse | p50 | p95 |
| --- | --- | --- | --- | --- |
| Normal (TDD, PRD, README: headings) | 40 ms | 2.6 ms | 0.05 ms | 0.12 ms |
| Dense (fixture corpus, almost no headings) | 103 ms | 41 ms | 17 ms | 32 ms |

S-01 typed in a text with headings, and its p50/p95 left out the first
keystroke (max 84 ms), so it did not show this. A grammar fork (or a parse
in pieces) is not done in v1.0. Instead (owner decision on #49, option A):

- **First parse off the UI thread.** A full parse takes 170–220 ms at 1 MB
  (P-3). Show the text first; apply styles when the background parse
  ends. Then parse once more with no edit, also in the background (a
  "warm" parse): it makes the first keystroke 2.6 ms instead of 40 ms.
- **Time budget per edit on the UI thread** (`UI_PARSE_BUDGET` =
  1.5 ms in `sprig-highlight`, so the UI-thread time stays under 2 ms: the
  parse checks the time only between its steps, and with a 2 ms budget the
  measured p95 was 2.2 ms; with 1.5 ms it is 1.6 ms). When it is over, keep the old styles and parse the newest text
  in the background (older edits are dropped). Typing never waits (M-9,
  P-2); in a dense file the colors come up to about 50 ms late at 1 MB.
- Theme change: `ThemeStore` keeps a `SharedTheme` handle; the highlighter
  reads the token styles from it at each paint, and the theme change
  redraws all windows. No new parse.
- Fold ranges: none in v1.0 (E-11 is P2).

The editor (`crates/sprig-ui/src/highlighter.rs`): `MdHighlighter` is the
`InputHighlighter` of each editor, installed with
`EditorState::set_highlighter_factory`. The editor language name stays
empty, so gpui-component keeps its default editing rules (no auto pairs):
colors do not change typing. `editor.markdown_highlighting` off installs a
factory that gives no highlighter (plain text in one color); a change of
the setting installs the other factory. Front matter: the gpui-component
highlighter for YAML or TOML, with the code styles of the editor's own
resolver (theme `highlight.syntax`), laid over the front matter token.
The styles go to the editor ordered and covering the painted range (gaps
get the default style).

Parse flow in `MdHighlighter` (`UI_PARSE_BUDGET` = 1.5 ms):

- First text, or a change with no edit: parse all of it in the background,
  then the warm parse. Until then the text has no styles.
- An edit: the painting tree gets the edit and the new text
  (`BlockTree::edit`): nodes after the edit move with it, so only the
  styles near the edit can be wrong until the parse ends. Then the UI
  thread parses within the budget; over it, the background goes on from
  that tree.
- An edit while a background parse runs: kept in a queue. When the parse
  ends, its tree gets the queued edits, then the parse runs as after an
  edit. Only one background parse runs at a time per editor; the editor
  repaints when it ends.

Known gaps (source colors only; the preview has them): GFM extended
autolinks (`www.example.com`, M-2) and the backslash hard line break have
no color, because tree-sitter-md has no node for them.

### 7.3 Code fences (M-8)

The editor highlights each fence lazily with the gpui-component highlighter
for its info string, cached by content (§7.2 step 2). The preview uses the
same highlighter (§9.1), so colors are the same in both views.
`SyntaxHighlighter` is `Send`, so the preview runs it on the background
executor (S-05).

Languages (spike S-05, C-4): gpui-component 0.12 bundles 34 grammar
features, but only 30 give colors. `swift`, `csharp`, `cmake`, `proto` and
`graphql` have an empty query, and `cpp` and `tsx` miss their base (C, JS)
query. At start, before the first highlighter, we:

1. Turn on the bundled grammar features one by one (not
   `tree-sitter-languages`).
2. Register 12 more grammars with `LanguageRegistry::register` and the
   crate's own highlight query: haskell, r, objc, dart, powershell, xml,
   nix, dockerfile, ini, scss, erlang, elm.
3. Re-register swift, csharp, cmake, proto with the crate's query, and cpp
   (C++ + C query) and tsx (TS + JSX + JS query).

Result: 46 languages. OCaml, F#, Julia also work, but add 2.7 MB to the
`.dmg`; add them only if users ask. GraphQL needs our own query (later).
Rules from the spike:

- **One highlighter per language, reused.** `SyntaxHighlighter::new`
  compiles the query each time: up to 150 ms (swift, haskell), 20–40 ms
  for many common languages. A reused highlighter takes under 0.2 ms for a
  small fence. Create each one on the background executor the first time
  its language shows; show the fence plain until it is ready.
- **Own alias map.** gpui-component knows few aliases and is case
  sensitive. We map the info string (first word, lower case, without `{.`)
  to a registry name: `js`/`jsx`/`mjs` → javascript, `sh`/`shell`/`zsh`/
  `console` → bash, `yml` → yaml, `py` → python, `h` → c, `cc`/`c++` →
  cpp, `cs`/`c#` → csharp, `golang` → go, `ps1`/`pwsh` → powershell,
  `docker`/`containerfile` → dockerfile, `svg`/`plist` → xml, `hs` →
  haskell, and similar. Unknown: plain text.

Cost: about +8.7 MB in the compressed `.dmg`, +64 MB on disk; about 10 s
more for a clean build (once; grammar crates are cached).
Measured in M1-05 (stripped release binary in a UDZO `.dmg`): 10.8 →
19.3 MB (+8.5 MB); binary 25.3 → 88.2 MB.

How it works (M1-05, `sprig-ui/src/code.rs`):

- `code::init` registers the grammars at app start; the bundled ones are
  gpui-component features, one by one (no `graphql`: its query is empty).
- Results are cached for all views by `CodeKey` = (language, xxh3 of the
  code, xxh3 of the theme name), at most `MAX_CACHE_ENTRIES` (4096); a full
  cache starts again empty. Highlighters wait in a pool per language and
  get new text; the pool keeps no text.
- On a miss, the view asks once (`Pending`, per view) and paints the fence
  plain; a background job colors it, and the view draws again. The editor
  gets its `AsyncApp` and entity at its first `update`.
- Both views give the theme of the components (`highlight_theme`) to the
  highlighter; `SharedTheme::code` gives it to the editor. The editor lays
  the code colors over the Markdown code block style.
- The editor colors the fence content with its last line break; the
  preview model has the code without it, so the preview key adds it again:
  both views share one result.
- Over `large_files.plain_source_mb`, fences are plain in the editor too.
- Known limit: in a list or quote, the editor gives the highlighter the
  fence lines with their `>` or indent, so its colors there can differ
  from the preview.

Preview code block (#50 Q1): the language name (from the info string, as
written) shows in small muted text at the top right of the box, and a copy
button (Lucide `copy`) shows there on hover. The copy button copies the
code text (no final newline added). Both are an overlay on the box, not a
row, so the measured height of the block does not change.

Other text files (F-3, M1-22, #77): the language registry and alias map
above also select the language of a file that is not Markdown, by
extension or exact file name (`Dockerfile`, `Makefile`, `.gitignore`, ...);
no match is plain text, and `.txt` is plain text. These files open in
Source mode only (mode switch and ⌘E off, no preview parse, no word count;
the status bar shows the language name), with line numbers and the same
editing rules as Markdown (F-11). Above `large_files.plain_source_mb` they
show no colors. A binary file does not open: a notice offers Open With
Default App.

How it works (#77):

- `FileKind` (`sprig_ui::file_kind`): `Markdown`, `Code(language)` or
  `PlainText`, from the path only. Order: Markdown extensions
  (`preview::MARKDOWN_EXTENSIONS`), then exact file names (any case:
  `Dockerfile`, `Containerfile`, `Makefile`, `GNUmakefile`,
  `CMakeLists.txt`, `Gemfile`, `Rakefile`, shell dot files such as
  `.zshrc`, `.gitconfig`, `.editorconfig`), then the extension through a
  few extension-only aliases (`pyi`, `psm1`, `hxx`, `sc`, ...) and the
  fence alias map. A result of `markdown` (`.mdx`) is Markdown. No shebang
  check. An untitled document is Markdown. Save As sets the kind again from
  the new name.
- `DocumentView` holds the kind. For a kind that is not Markdown:
  `set_mode` gives Source mode for every mode (⌘E, the View menu, the title
  bar), a load or a restored tab opens in Source mode, the load and the
  edits run no preview parse, the title bar has no mode switch, and the
  Markdown commands (Format menu, list continuation, list indent) are not
  registered on the editor pane, so their menu items are off and their
  keys go to the editor.
- Colors: `CodeHighlighter` (`sprig_ui::code_highlighter`), our
  `InputHighlighter` around the gpui-component `SyntaxHighlighter` of the
  language, painted with the editor's code theme (the fence colors). The
  editor language stays `EDITOR_LANGUAGE` (`""`), so the language's auto
  pairs and indent rules do not apply. The first parse, and the parse of a
  new text (reload), run on the background executor; the text shows with
  no colors until then. An edit parses on the UI thread within
  `UI_PARSE_BUDGET`; over it, the old tree paints and a full parse runs in
  the background. Edits during a background parse wait in a queue and go
  to its result. `editor.markdown_highlighting` is for Markdown only.
  Plain text has no highlighter.
- Binary: `sprig_document::load` gives `LoadError::Binary` when the first
  `BINARY_CHECK_BYTES` (8,000, as git) hold a NUL byte, unless a UTF-16
  BOM starts the file (F-10). The tab keeps the file name and shows the
  notice with Open With Default App (`App::open_with_system`); it has no
  editor and no document.
- A link in the preview to a file that is not Markdown still does nothing
  (logged), as before.

## 8. Workspace, file tree and file watching

### 8.1 Workspace model (sprig-workspace)

One workspace per window in v1.0 (W-1). Data:

- `root: PathBuf` (canonical path).
- `tree: FileTree`: nodes with `name`, `kind`, `children: Option<Vec<NodeId>>`
  (`None` = not loaded yet, lazy load, W-4), git badge, change dot.
- `file_index`: a flat list of all files (respect `.gitignore`), for Quick
  Open (T-6). See "File index and Quick Open" below.

Visibility classes (#55, `sprig-workspace/src/visibility.rs`). Every item
of the workspace folder is in one class:

| Class | Items | Tree, tree filter | Quick Open, search (M2) |
| --- | --- | --- | --- |
| Never shown | `.git` (folder or file), `.DS_Store`, `._*` (AppleDouble), `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems`, `.DocumentRevisions-V100`, `Icon\r` (`NEVER_SHOWN_NAMES`, `APPLE_DOUBLE_PREFIX`) | no | no |
| Ignored | `.gitignore`, `.ignore`, `.git/info/exclude` and the global git excludes ignore them (`.gitignore` only in a git repository, as git and ripgrep do) | yes | no |
| Shown | all others, also dot files that are not ignored (`.github/`, `.vscode/`) | yes | yes |

The watcher still reports events in `.git` (M3 needs them); the tree and
the index drop them. W-5 (v1.1) adds settings to hide the ignored class
and the dot files of the shown class.

File index and Quick Open (T-6, M1-10, issue #55):

- `FileIndex` (`sprig-workspace/src/index.rs`): the relative paths of all
  shown files, sorted, in an `Arc<Vec<PathBuf>>`. `FileIndexModel`
  (`sprig-ui/src/quick_open.rs`) makes it with `FileIndex::build` (an
  `ignore` walk) on the background executor when the folder opens.
- Each watch batch goes to `FileIndex::updated` on the background executor,
  one batch after the other. It walks again only the paths of the batch,
  from the root and only through the folders on the way to them, so the
  ignore files above a path count, as in a full walk. A changed `.gitignore`
  or `.ignore` walks its folder again; a changed `.git/info/exclude`, a new
  or removed `.git`, or a `Rescan` of the root walks the whole workspace. The
  files below each path go out of the sorted list (one run each), and the
  new ones merge in. `None` when nothing changed, so a save does not run
  the query again.
- Matcher (`sprig-search`, no fuzzy match, owner decision on #55): the query
  splits at spaces into words; each word must occur in the relative path
  as one unit. Smart case: with no uppercase letter in the query, case is
  ignored (Unicode lowercase, char by char). Rank: `MatchTier` (file name
  same as the query, name starts with it, name contains all words, only the
  path contains them), then fewer chars, then Finder order. At most
  `MAX_RESULTS` (200) results; bold ranges only for those. 10,000 paths:
  under 2 ms per query in release (`benches/quick_open.rs`; budget 16 ms).
- Panel (`QuickOpenView`): ⌘P (File ▸ Quick Open…) shows it over the
  content area, below the title bar; ⌘P again focuses its field. Each change
  of the query matches on the background executor; a result of an old
  query is dropped. The index entity notifies the panel, so a new or removed
  file shows at once. Rows show the file name, then the folder in the muted
  color; matched text is bold. ↑ ↓ stop at the first and last row (bound in
  `QuickOpen > Input`: the one-line input takes ↑ ↓ in its own context and
  does nothing with them). ⏎ or a click opens the file in a tab, or
  activates its tab; Esc or a click outside closes the panel. An empty
  query shows no files until M1-11 gives recent files (#55 Q2). All files
  show, not only Markdown; they open as from the tree (#55 Q3).

Tree state in the session (M1-23, issue #88, §12.3):

- Save: `FileTree::expanded_paths` gives the expanded folders as paths
  relative to the root, by depth and then in tree order (a walk of the
  loaded folders, breadth first), at most `MAX_RESTORED_FOLDERS` (500).
  Expanded folders inside a collapsed folder count too: they show again
  when it expands. Also the selected row and the top row, as relative
  paths (not row numbers: files can change before the next start). The
  top row is the scroll offset divided by `TREE_ROW_HEIGHT`. While the tree
  filter shows, the top row is not saved, and the filter text never is
  (#88 Q2).
- Restore: `TreeSession::checked` drops entries that are not relative
  paths below the root (`..`, absolute, empty, not a text), and duplicates.
  One task on the background executor (`read_restored_folders`) reads the
  root, each saved folder and its parents, parents first. A folder is read
  only if its parent's listing has a folder of that name, so a folder that
  was deleted, that became a file or that is never shown is skipped with
  all folders below it; a folder that cannot be read is skipped (log
  only) and stays collapsed. The UI thread then gives the listings to
  `FileTree::apply_restored` (parents of an expanded folder are loaded,
  not expanded), selects the row (or its nearest parent that shows; a
  selection that the user made meanwhile stays) and scrolls the top row
  to the top (`scroll_to_item_strict`).
- Watch events during the read: the folders of the restore count as
  loaded for the batch; a folder that a batch changes during the read is
  read again after the restore is applied (as the stale-read check of an
  expand, §8.3).
- While the read runs, the session saves the state that it restores.

v1.1 (W-2, W-3): a window holds `Vec<Workspace>`. Keep tab and pane state
in a `WorkspaceState` struct now, so v1.1 only adds the list.

Tabs (T-1, T-2; M1-02, issue #47):

- `sprig-workspace/src/tabs.rs` (no gpui): `WorkspaceState` holds the tabs
  (`TabId`, path; `None` = untitled) and the active tab. A new tab opens
  after the active tab; a file that a tab shows only activates that tab.
  Closing the active tab activates the tab on its right, else on its left.
  ⌘9 (`MAX_TAB_NUMBER`) goes to the last tab. ⌘⇧] / ⌘⇧[ go in bar order.
  ⌃Tab / ⌃⇧Tab (POL-05, issue #180): `recent` holds all tab ids, most
  recently used first; each activation moves its tab to the front.
  `switch_tab` is one step of a tab switch: the first ⌃Tab step goes to
  `recent[1]` (the last used tab), each later ⌃Tab step to the tab on the
  right, each ⌃⇧Tab step to the tab on the left (with wrap). The steps do
  not change `recent`; `end_tab_switch` moves the shown tab to the front,
  so the start tab is then the last used one. `WorkspaceView` ends the
  switch when ⌃ is released (`on_modifiers_changed` on the root) and when
  the window stops being active. A ⌃Tab with ⌃ not down
  (`window.modifiers()`) is a tap: `tap_switch_tab` ends an open switch
  (a missed release), takes one step and ends. Another activation or a
  close during a switch ends it first. Session restore does not keep the
  order: `reset_recent` puts the active tab first, then bar order.
  `ClosedTabs` is the ⌘⇧T stack, at most `MAX_CLOSED_TABS` (10) per
  window. `tab_details` gives the fewest last folder names that tell tabs
  with the same file name apart.
- `WorkspaceView` keeps one `DocumentView` per `TabId`, so mode, split
  layouts, editor and scroll stay per tab (PRD §7.4). A closed tab keeps a
  `ViewState` (mode, layouts, preview `ListOffset`, editor selection and
  scroll) that ⌘⇧T gives back. Untitled tabs do not go on the stack.
- Restore view state (POL-07, #182): a closed tab's entry is a `TabSession`
  (a document `ViewState`, or a diff target and layout). It goes on the
  ⌘⇧T stack and in `ViewStates`: per window, the newest first, one per
  file and diff target, at most `MAX_VIEW_STATES` (50), kept in the
  session (`WindowSession::view_states`, also for closed workspaces). Each
  open of a new tab (`open_tab`, `open_diff`; ⌘⇧T goes through them) takes
  the entries of its file out of both (`ClosedTabs::take_newest`,
  `ViewStates::take`) and, if `view.restore_view_state` is on, restores
  the state before the load. Off: the defaults (`view.open_file_mode`,
  `diff.layout`). A search result still goes to its match, and a heading
  anchor wins over the kept preview scroll. Session restore at launch uses
  the saved tabs, not this list.
- Own tab bar (not gpui-component `TabBar`: its tabs do not shrink and have
  no tooltip). Tabs shrink from `TAB_MAX_WIDTH` to `TAB_MIN_WIDTH`, then the
  bar scrolls; the active tab is scrolled into view.
- Unsaved-changes guard (F-6, M1-03, issue #48): before a dirty document
  closes (⌘W, tab close button, ⌥⌘W, ⌘⇧W, red button, quit), a sheet asks "Do
  you want to save the changes to <name>?": Save, Cancel, Don't Save, and
  Don't Save All when 2 or more dirty tabs are left (for quit: in all
  windows not asked yet, and it approves the whole quit). The guard makes each
  tab active before it asks, in tab order; for quit, window by window, the
  active window first. Save of an untitled document shows the save panel.
  Cancel, a cancelled save panel or a failed save stops the whole close or
  quit. File ▸ Close All Tabs (⌥⌘W, POL-04) runs the guard for all tabs
  of the window, then closes them in tab order (each on the ⌘⇧T stack);
  the window stays open, and on Cancel no tab closes.
  `DocumentView::save_and_wait` gives `true` when the save chain
  (panel, alerts, write) ends with no unsaved changes. The window close
  uses `on_window_should_close`; quit (⌘Q, app menu) runs
  `app::quit_guard` before `cx.quit()`. Dock ▸ Quit, logout and restart:
  C-13. The save-conflict alert (§5.4: Overwrite, Reload, Cancel) is the
  guard for its Reload. The M1-09 disk bar's Reload asks "Discard your
  changes?" (Discard, Cancel) instead of the guard (§8.3).
- Save As onto a file that another tab shows asks first; a yes closes that
  tab after the write. A dirty other tab is not replaced.
- A tab that stops drawing while it has the focus (a ⌘-click on a link
  opens another tab) gives the focus to the active tab, so keys still work.
- Word count (status bar): `MdDoc::word_count`, made with each parse on the
  background executor. Code blocks, HTML and front matter do not count.
- File size (status bar, POL-06): `Document::encoded_len`, the size of the
  file that a save of the text now writes (BOM and CRLF included); a
  read-only file shows its size on disk. `DocumentView::file_size` keeps it
  per text version, so a CRLF file is not counted on each frame. It changes
  with each edit. Text: "980 B", "12.4 KB", "3.1 MB" (`strings::file_size`,
  1 KB = `BYTES_PER_KB` = 1024 bytes, MB as `large_files`).
- Status bar items (POL-06): left: branch, sync, cursor, the word count /
  file size item, notices; right: Idle, session and settings notices, zoom,
  language, line ending, encoding, frame rate. No view mode item (the title
  bar shows the mode); a diff tab shows "Diff". The word count / file size
  item of a Markdown file shows what the window chose
  (`WorkspaceView::word_count_item`, start value `ui.word_count_item`); a
  click shows the other, in that window only, and is not written to
  `settings.json` (F-11). A file that is not Markdown has no word count: the
  item shows its size and a click does nothing. The zoom item shows when the
  zoom of the window is not 100 %; a click resets it (as ⌘0).

### 8.2 Watcher

```rust
pub trait Watcher: Send + Sync {
    fn watch(&self, path: &Path, recursion: Recursion, sink: BatchSink)
        -> io::Result<WatchHandle>;            // dropping the handle stops it
}
pub type BatchSink = Arc<dyn Fn(Vec<FsEvent>) + Send + Sync>;
pub enum Recursion { Recursive, NonRecursive }
pub enum FsEvent { Created(PathBuf), Removed(PathBuf), Modified(PathBuf),
                   Renamed { from: PathBuf, to: PathBuf }, Rescan(PathBuf) }
```

The real implementation (`NotifyWatcher`, M1-09, #54) uses `notify` with
the FSEvents backend. FSEvents watches a whole folder tree with one
stream, so the size of the workspace costs nothing at start and nothing
when idle; the cost grows with the number of changes. Watches:

- The workspace root: one recursive watch per window.
- Each open file outside the workspace: a non-recursive watch on its
  folder, stopped when the last tab of that folder closes (#54 Q2).

Debounce (#54): a thread per watch. The first event starts a fixed
`DEBOUNCE_WINDOW` (100 ms); at its end all events of the window go out as
one batch. So a long burst (a build) still gives a batch each 100 ms. The
batch (`Batcher`) has one entry per path. While it has more than
`MAX_BATCH_PATHS` (200) entries, the deepest paths become a `Rescan` of
their folder, one level at a time (at most a `Rescan` of the root).
FSEvents gives the two sides of a rename as separate events: a gone path
followed by a path that exists is taken as one `Renamed`; other sides are
`Modified`. Events in `.git/objects/` are dropped.

The UI gets the batches of all watches of a window through one channel
(`sprig-ui/src/watch.rs`), in order. The app sets the `FileWatcher`
global in `main`; tests set the fake watcher of `sprig-test-support`, which
sends batches by hand.

Batch handling (W-7, F-5):

- **Tree:** on the background executor, `resolve_tree_changes` drops the
  events whose folder is not loaded (and `.git`), and `stat`s the rest.
  The UI thread then applies the result (`FileTree::apply_change`) to the
  loaded part of the tree. Nodes keep their ids, so expansion and
  selection stay; a rename keeps the node (a moved folder keeps its loaded
  children), but a rename onto an item that the tree shows keeps that item
  (a save through a temp file). A rename where the old path still names
  the same item (same inode: a case-only rename on a volume that ignores
  case) is a rename. A `Created`, `Removed` or `Modified` event of a path
  that a later `Renamed` of the same batch starts from or goes to is
  skipped (V1.0-13, #196): the rename reads the disk state of each of its
  paths that the tree shows. Reason: FSEvents can give the old path of a
  rename the flags of an earlier write too, and `notify` makes an event
  for each flag, so a `Modified(old)` comes before the rename. Without the
  skip it removes the node (the old path is gone from disk), and the
  rename adds a new node. A change after the rename is not lost: `Batcher`
  can move its event before the rename (one entry for each path, at its
  first place), but the rename reads the disk (a new file at the old
  path shows). A `Created`, `Removed` or `Modified` event of a path that
  the tree shows, below the `from` of a later `Renamed` of the batch that
  moves the node (a plain rename), is held (V1.0-15, #199). After the
  nearest such rename, `Rescan(to)` is added once: with `[Modified(old/x.md),
  Renamed { old → new }]`, `x.md` keeps its node under `new/`. Reason: the
  same FSEvents flags; at its old path `x.md` is gone from disk, so it
  would be removed and would not move with the folder. A skip is not a
  fix: a `Removed(old/x.md)` before the rename is a real delete. The
  rescan reads the disk and keeps the ids of the nodes that still exist,
  so a change, a delete and a new file are all right. A batch with no
  such event gets no rescan. Cost: the rescan reads all loaded folders at
  and below `to`, not only the folders of the held events (#199 OQ-1;
  only in a batch with a held event). An event below the `to` of a later rename is
  not held: `to` is not a loaded folder before the batch, so the event is
  dropped, and the rescan reads that folder (#199 OQ-2). Known limit
  (#196): if the two events come in two batches, the node is still new
  (OQ-3). Known limit (review of #201): if the moved folder is being
  expanded (its first read runs) when the batch comes, that read uses the
  old path and fails, the folder shows closed, and the held event is lost
  until the folder is expanded again. This was so before #199 too. On
  `Rescan`, the loaded folders at and below that
  folder are read again in the background. Batches apply in order, and a
  batch waits for the rescan reads of the batch before it. An event in a
  folder whose first read (an expand) runs makes that folder read again
  when the read ends.
- **Open documents:** each tab whose file an event touches checks the
  disk (§8.3).
- **Git:** events under `.git/` are not shown in the tree. Changes to
  `.git/index`, `.git/HEAD`, `.git/packed-refs` and `.git/refs/**` start a
  git refresh; so does any event in a work tree (§9.4).

Measured cost (`sprig-workspace/examples/watch_timing.rs`, release,
100,000 files in 100 loaded folders): the UI-thread time of a batch is
0.25 ms for 10,000 new files in a folder that is not loaded, 0.7 ms for
10,000 new files in a loaded folder (a rescan of 11,000 entries), and
0.9 ms for 200 single updates. Goal: < 2 ms. For this, `set_children`
trusts that a listing from `read_folder` is in tree order (checked only in
debug builds), and a child lookup is a binary search.

Known limit: FSEvents does not report changes that another computer
makes on a network volume (README).

Known limit (V1.0-14, #198): events of changes made just before a watch
starts (about 100 ms, more when the Mac is busy) can come two times.
`notify` 9 starts the FSEvents stream at a fixed event id, so FSEvents
first sends a history replay and then the live events; a late event of
`fseventsd` can be in both. Each batch handler reads the disk state, so a
second copy is expected to cause only a second read or git refresh (not
checked by a test).

### 8.3 External changes to open files (F-5)

1. On an event for an open file, `stat` it (`disk_change`, on the
   background executor). If mtime and length are equal to `DiskState`,
   ignore it.
2. **Own writes:** after our own save, `DiskState` already has the new
   mtime, length and hash, so step 1 drops our own events. An event that
   comes while our write or a load runs is checked again after it.
3. Otherwise read and hash. If the hash is equal, update `DiskState` only
   (a `touch` is not a change). Equal bytes also remove a bar of step 5
   or 6 (the other app took its change back, or the file came back).
4. If the document is clean: reload. Keep the cursor (line and byte in the
   line) and the top lines of the panes at the same line numbers
   (clamped). Reload does not change the file (F-11).
5. If the document is dirty: show a bar in the tab: "This file changed on
   disk. Compare / Reload / Keep Mine". Reload asks "Discard your changes to
   <name>?" (Discard, Cancel), because the reload drops the unsaved
   changes and clears the undo history. It is not the F-6 guard: its Save
   would overwrite the change on disk and then show the save-conflict
   alert (owner choice on #54). Keep Mine records the changed file as the
   known `DiskState`, so a later save overwrites it with no alert, and
   more events for the same change show no bar. Compare (M3-07, #127)
   opens a diff tab (§9.5) of the file on disk (left) and the tab text
   (right), target `DiskToWorkingTree`. It needs no git repository. The
   bar stays until Reload or Keep Mine. The diff tab follows a new change
   on disk (watcher event) and an edit in the tab (debounce); after Reload
   or a save its two sides are equal ("No changes."). Both sides are
   decoded text, so the diff does not show other line endings, a BOM or
   another encoding on disk: when these differ from the tab, a warning
   line under the header names both ("Line endings or encoding differ. On
   disk: CRLF, UTF-8. In the editor: LF, UTF-8."). Compare only reads
   (F-11).
6. If the file was deleted (or moved away): show "This file was deleted on
   disk. Save creates it again." The tab name is struck through. Keep the
   buffer. Save (⌘S, and the title bar Save button, which shows for a
   deleted file that is not read-only) creates the file again, also with
   no unsaved changes. The bar has no Save button of its own: the title
   bar has one (owner choice on #84).

The bar messages and the status bar "Unsaved changes" use the theme
`warning` color, as the settings warnings do. The title bar Save button
has the Lucide `save` icon. If
   the file comes back with the same bytes, the mark goes away.

### 8.4 Workspace search (S-1, S-2, P-6)

M2-01 (#105). The engine is `sprig-search/src/workspace_search.rs` (no
gpui). The panel (M2-02), open at a match (M2-03) and current results
(M2-04) use it.

Scope: one workspace, the one of the window where the search starts
(PRD S-1). Search across workspaces is S-6, v1.1, with multiple
workspaces (W-2): in v1.0 a window has one workspace (W-1).

Input (`SearchRequest`):

- `files`: the `FileIndex` of the window (§8.1): the shown files only, the
  same files as Quick Open, sorted by path. No second walk. While the index
  is still being built, the panel waits for it (#105 Q3).
- `open_texts`: the snapshot text of each open tab with unsaved changes,
  by relative path. Such a file is searched from this text, not from the
  disk, so the results agree with what the user sees (#105 Q1, C-1). Other
  files are read from the disk.
- `query`: `FindQuery` (text, match case, whole word, regex), plus include
  and exclude globs.

Text and matches: **[Decided] C-14.** Each file is decoded with `decode` (§5.3)
and searched with `find::Matcher` (C-9), the code of the editor and the find
bar. So the search sees the editor text (no BOM, `"\n"` endings, UTF-16 with
a BOM and F-10 encodings decoded), and a query finds the same matches as
in the find bar: literal mode escapes the query, Unicode case folding,
whole word with the find bar rule, `^` and `$` per line, empty matches
skipped, a regex with `\n` can match across lines. The `grep-*` crates of
the first plan had other rules (owner decision on #105). A bad regex or
glob gives `SearchError`, and no search starts.

Files that are not searched: larger than `MAX_SEARCH_FILE_BYTES` (20 MB,
checked with `stat` before the read, and the read stops after 20 MB + 1
byte, for a file that grew after the `stat`), binary (`is_binary`: a NUL byte in
the first 8,000 bytes, the F-3 rule of the editor), or not readable (removed
after the index was made). They are counted in `SearchSummary`, not shown.

Globs (`include`, `exclude`, separated by commas, `globset`): a comma
inside `{}` or `[]` does not separate (`*.{md,txt}`). Relative to the
root. A glob with no `/` matches at all depths (`**/` before it). A
glob with a `/` (or a leading `/` or `./`) is anchored to the root. A glob
that matches a folder matches all files in it (`/**` after it); a glob that
ends with `/` matches folders only. `*` does not match `/`.

Results (`SearchEvent`):

- `File(FileMatches)`: one per file with a match: the relative path and the
  lines with a match. A `LineMatch` has the line number (from 1), the
  preview text (the line without its ending), and the match ranges as byte
  offsets from the line start. These are offsets in the document text, not
  in the file, so open at a match (M2-03) adds the line start offset and
  gets the find bar range. A match across lines is in its first line; its
  end is after the line end. A line longer than `MAX_PREVIEW_LINE_CHARS`
  (300) has a cut preview: it starts `PREVIEW_CHARS_BEFORE_MATCH` (40)
  chars before the first match (`text_start`, `cut_end`); `text_ranges`
  gives the highlight ranges in the preview.
- `Skipped { path, reason }`: one per file that was not searched
  (`SkipReason`: `Binary`, `TooLarge`, `Unreadable`), in list order with
  the `File` events (M2-04: the panel keeps the reasons per file).
- `Done(SearchSummary)`: the last event: files searched, files with
  matches, matches, skipped binary and large files, unreadable files, and
  `limit_reached`.

Threads: up to `MAX_SEARCH_THREADS` (8) workers take the files in list
order and search them in parallel. One emitter thread gives out the
results in list order, so the list does not jump and tests are stable.
The results that wait for a slow file stay small: a worker stays at most
`MAX_FILES_AHEAD` (1,024) files ahead, and does not start a new file while
20,000 matches wait (the next file of the emitter never waits). A worker
keeps at most the matches that are still free under the limit (plus one).
At `MAX_SEARCH_MATCHES` (20,000) the emitter cuts the last file at the
limit, sets `limit_reached`, and stops the workers. Exactly 20,000 matches
is a complete list. A panic in a worker (a bug) counts its file as
unreadable, so no later file is lost.

Stop: `SearchHandle::stop` (also on drop of the handle). When it returns,
the sink gets no more events (no `Done` either), and the threads end after
their current file. A new query drops the old handle.

F-11: the search only reads files (`stat` and `read`). A test checks that
bytes and mtime do not change.

Measured (`benches/search.rs`, release, M-series Mac, 10,000 Markdown files
of about 2 KB, 4 folders deep, warm page cache):

| Query | First result | End |
| --- | --- | --- |
| A word in all files (10,000 matches) | 0.3 ms | 83–90 ms |
| A common word (stops at 20,000 matches) | 0.2 ms | 9–16 ms |
| No match | 80–85 ms (= end) | 80–85 ms |
| Regex `meet\w+ \w+` (20,000) | 0.8 ms | 12 ms |
| Whole word, match case (20,000) | 0.1 ms | 10 ms |

P-6 asks for the first result under 100 ms: met. With no match, the end
(the "no results" state) comes in under 100 ms too.

In the app (M2-05, #109): the Search panel logs `search first result ms=`
(from the start of a full search to the frame that shows its first
result) and `search done ms= files= matches=` (to the frame that shows the
end). A search with no match logs only its end. The panel logs from its
render, so the times are right only while it shows. To run the check: a
`session.json` (§12.3) with the workspace, `sidebar_panel: "search"` and
the query, in a scratch `HOME`; the restored query runs at start-up. So
the search runs while the app starts, and the times are on the high side.
Release build, M-series Mac, 4 runs per query (the highest end is the
first, cold run):

| Workspace | Query | First result | End |
| --- | --- | --- | --- |
| Bench files (10,000, `make_workspace` of `benches/search.rs`) | A word in all files (10,000 matches) | 28–57 ms | 213–700 ms |
| Bench files | `garden` (stops at 20,000) | 28–33 ms | 33–46 ms |
| Bench files | No match | – | 207–224 ms |
| `mdn/content` at `2aa4bedae1086065908914c08bc2bd4228144509` (16,475 files, `.gitignore`, `git clone --depth 1`) | `browser` (stops at 20,000, after 7,256 files) | 29–32 ms | 130–229 ms |
| `mdn/content` | `WebAssembly` (5,702 matches) | 27–32 ms | 277–431 ms |
| `mdn/content` | No match | – | 274–280 ms |

P-6 met in the app. The first result includes one `SEARCH_RESULTS_INTERVAL`
(16 ms) and a frame. The end is later than in the benchmark because the
search runs while the app starts.

Panel (M2-02, #106): `sprig-ui/src/search_panel.rs`, the Search panel of
the left sidebar (`SidebarPanel::Search`, the switch button "Search").

- ⌘⇧F (Edit ▸ Find ▸ Search Workspace…, enabled with a folder): shows the
  sidebar and the panel, focuses the query field and selects its text.
  The one-line selection of the focused editor goes in the field (escaped
  in regex mode), unless it is one whole match of the query: the ⌘F rule
  (§7.1). The editor binds ⌘⇧F to its own Replace, which it does not
  handle, so the key reaches the window.
- ⌘B (View ▸ Toggle Sidebar) hides the sidebar. A hidden element gets no
  keys, so when a field or list of the sidebar (Search panel or file
  tree) has the focus, the focus goes to the active tab, else to the
  window (#115), in the same frame rule as a tab that is not active any
  more. A second ⌘B then shows the sidebar again.
- General focus guard (#118): `gpui_kit::open_window` wraps the
  workspace view in a `Root` view, so a focus on an element that is gone
  (it no longer draws, or it belongs to another window) sends keys and
  menu checks to `Root`, which has none of our actions: keys do nothing
  and the menu items are disabled. The workspace view listens with
  `cx.on_focus_lost` (gpui calls it after a frame whose focus path became
  empty) and focuses the active tab, else the window. The render rules
  for a hidden tab and a hidden sidebar stay: they move the focus in the
  same frame.
- Fields: the query with the options Case, Whole word and Regex in it
  (Lucide icons, the name in the tooltip and the VoiceOver label), and the
  include and exclude fields behind the "…" toggle (#106 Q2). Hidden
  filters still apply; the summary line then says "File filters are on".
- When the search starts (#106 Q1): a change in a field starts it after
  `SEARCH_DEBOUNCE` (200 ms) with no key, and stops the old search at
  once. ⏎ in a field, an option and ⌘⇧F with a selection start it at
  once. A new search drops the old results. An empty query clears the
  list. With no `FileIndex` yet, the panel waits ("Searching…") and starts
  when the index is ready.
- Dirty tabs: the panel gets their text from a list of the window's
  documents that it can read while the workspace view is in an update
  (`OpenTexts`), not from the view itself.
- Streaming: the sink of the engine puts the events in an inbox (a
  `Mutex<Vec>`); a UI task takes them every `SEARCH_RESULTS_INTERVAL`
  (16 ms, one frame) and adds them in one list update. No search thread
  wakes the UI thread (the gpui test scheduler does not allow a wake-up
  from another thread), and 20,000 matches cost a few list updates, not
  20,000.
- List (`uniform_list`, rows of `SEARCH_ROW_HEIGHT` = the tree row): a
  file row (chevron, name, folder in the muted color, match count) and
  its line rows (line number, text). The text loses its leading white
  space, and starts `ROW_CHARS_BEFORE_MATCH` (24) characters before the
  first match, after "…", when the match is further in (the sidebar is
  narrow). Marks: the theme `warning` color at the find bar fill opacity.
  Rows join as the results come; the list does not scroll by itself.
- Summary line: "Searching…", "N results in M files" or "No results",
  the limit note, "N files skipped" (tooltip: binary, larger than 20 MB,
  not readable). A bad regex or glob shows its error in the `warning`
  color, and the old results go.
- Keys: ↓ in the query field goes to the list (first row). In the list:
  ↑ ↓ (no wrap), ← collapses a file or goes from a line to its file row,
  → expands a file, ⏎ on a file collapses or expands it, ⏎ on a line
  opens the file at the match (below), Esc goes back to the field.
  A click on a row does the same as ⏎.
- The panel lives as long as the window: the query, options, filters and
  results stay when the Files panel shows. A window that closes drops the
  panel and so stops its search. The session keeps the query, options,
  filters and the filter toggle, not the results (#106 Q3, §12.3).
- F-11: the panel only reads (a test checks bytes and mtime).

#### Open at match (S-4)

M2-03 (#107). `SearchPanelEvent::Open` has the path, the line, the first
match of the line and the query that found it (the query when the search
started, not a newer one in the field). `WorkspaceView::open_at_match`:

- Opens the file as Quick Open and the tree do: the tab that shows it
  becomes active, else a new tab after the active tab, in the mode a new
  tab gets (§9.3).
- `DocumentView::go_to_match` with a `MatchTarget`. A file that loads
  goes to the match when it shows. The mode does not change (§9.3).
- Out of date: the match is checked again in the text now
  (`Matcher::is_match_at` from the line start, so `^`, `\b` and whole word
  see the same text before it). If it is not a match there, the cursor
  goes to the start of the line (clamped to the text) and no text is
  selected. Text that is not a match is never selected.
- Selection: the editor selects the match. With no editor yet (Read
  mode) or before it has the text, the selection waits in the tab view
  state (`pending_editor_view`), and the editor shows it when the mode
  changes.
- Scroll: a `Place`. In the active tab (`go_to_match` with `shown`) it
  applies at once, after the find bar opens, so the next frame shows the
  match with the bar and nothing moves after it (V1.0-09). Else (a tab
  that was not active, a file that loads, a place that waits) it applies
  after the next layout, with the panes hidden until then (§9.2). The
  editor gets the match line with `MATCH_CONTEXT_LINES` (3) lines above it
  at the top; the preview gets the block that holds the match line at the
  top. Only the panes that show scroll. In a split mode with scroll sync
  off, a tab that already shows the file keeps the preview place
  (`Place::preview` is `None`, no reveal), as find does (owner, PR #167);
  a file that loads (a new tab) has no place to keep, so both panes go
  to the match.
- The preview place (V1.0-11, #191): if the last frame drew the text of
  the match (`Place::preview_match`, the source bytes of the match), the
  preview takes its place from that text layout
  (`PreviewView::place_at_source`, the `TextLayout`s of the hit-testing
  list, #166): the match line with 3 lines above it at the top, as the
  reveal puts it. Then the reveal after the place finds the match in view
  and does not scroll, so the preview moves one time. Else (a block far
  from the view, a new text, an out-of-date result) the place is a
  fraction of the block (`item_fraction_at_line`). In a block whose lines
  wrap to very different row counts, that is not where the match is, so
  the reveal after the place moves the preview again. That reveal is not
  a user scroll (`Reveal::quiet`): it sends no `PreviewEvent::Scrolled`,
  so scroll sync does not move the editor from its place. The exact place
  is not used while the preview model is older than the text (a parse
  waits or runs, or a large file has edits that only a save shows): the
  bytes of the match would map through the old model. Scroll sync (§9.2)
  still uses the fraction (#191 OQ-2). A second click on the same result, with no scroll and no
  new width since the reveal (`PreviewView::shows_revealed_current`), does
  not move the preview (V1.0-09). At another width the blocks wrap
  differently, so the click places and reveals again.
- Marks (owner, PR #112): if the editor shows, the find bar opens with
  the query. It needs the window: in the active tab it opens in the
  Search panel's event handler (`subscribe_in`), else at the next frame
  (OQ-1 of V1.0-09). It marks all
  matches as ⌘F does; the clicked match is the current one (the stronger
  fill). The bar does not move the selection (`FindBar::new` with
  `keep_selection`, `FindBar::set_query`): the current match is the
  first from the selection start, so an out-of-date result keeps the
  cursor with no selection, and the next match is marked as current. An
  open bar gets the new query. The focus stays in the editor. Esc closes
  the bar and its marks, as for ⌘F.
- Read mode (V1.0-06, #81): the preview find bar opens with the query
  (`FindBar::set_query_at_source`) and marks all matches. The current
  match is the preview match that shows the source bytes of the clicked
  match, mapped by source position (#81 OQ-5, §9.1 source runs). After the
  place, the preview scrolls to that match (`reveal_after_place`), so also
  a match far into a long block is in view. An out-of-date result, or a
  match in text that does not show (a link URL), has no current match:
  the preview shows the block of the line, and ⌘G goes to the next match
  from there.
- Split modes (owner, PR #167): the editor bar opens as above, and the
  preview marks its matches (§7.1); the clicked match is the current mark.
- Focus: the tab, as a tab that becomes active: the editor if it shows,
  else the preview (#107 Q1). ↑ ↓ in the list do not open files.
- Find memory: the query and options go to the window's `FindMemory`
  (§7.1), so ⌘G goes to the next match with the same rules (#107 Q2),
  also in a tab in Read mode, where no bar opens.
- Tests: `open_at_match_tests.rs` (flow 8 of §13.2): each mode, a new
  tab, a tab that shows the file, an out-of-date result, a match in
  unsaved text, ⌘G, the bar marks and an open bar. No write to disk.

#### Current results (S-3)

M2-04 (#108). The results stay correct when files change, file by file
(#108 Q1):

- Disk: `WorkspaceView::on_watch_batch` gives the panel the
  `changed_targets` of the batch (`sprig-workspace`, the paths that the
  `FileIndex` walks again): changed files, folders of a `Rescan` or of a
  changed ignore file, or the root if any file can change (a root
  `.gitignore` or `.ignore`, `.git/info/exclude`, a new or removed
  `.git`). An ignore file in a subfolder changes only that folder, so only
  that folder is searched again.
- Typing: `DocumentEvent::TextChanged` (each edit, and a reload of the
  file) gives the panel the tab's file; a dirty tab that closes with no
  save does too (the file has its disk text again). The panel waits for
  `SEARCH_DEBOUNCE` with no new edit.
- Update: the panel searches the files of the index at or below the
  changed paths (`files_below`: one run of the sorted index per path),
  with the query and filters of the results (`searched`) and the dirty
  tab texts. At the end, the groups of those files go, and the new ones
  go in at their place in index order (paths are sorted). The panel keeps
  the skip reason of each skipped file (`Skipped` events), so the counts
  of the summary line (matches, files, skipped binary, large and
  unreadable files) follow; `files_searched` is not shown and keeps the
  count of the full search. A root target starts a full search instead.
- Match limit: each search has its own `MAX_SEARCH_MATCHES`. If the list
  was cut at the limit, a change starts a full search (an update cannot
  add the results after the cut, and the note must go when the matches
  go). If an update reaches the limit, or the list would go past it, a
  full search runs instead of the update.
- When: the update waits for the `FileIndexModel` to apply the batch (it
  notifies when it is current, also if the batch changed nothing; Quick
  Open matches again only when the file list is a new one), for a
  running full search to end, and for the panel to show. A hidden panel
  only collects the changed paths (`set_visible`). A new search drops
  them: it reads all files as they are. With no results (no query, an
  error) the changes are dropped. During an update, new changes wait for
  its end.
- Selection: kept by file and line number (`RowKey`), so it stays on its
  row when rows above it change; if its row goes, the row at the same
  index (or the last row) is selected. Collapsed files stay collapsed.
- Tests: `current_results_tests.rs` with the fake watcher: a changed, a
  deleted and a new file, a root `.gitignore` change, typing after the
  debounce, a hidden panel, the selection, the skipped count, the match
  limit. The app writes nothing.

## 9. Rendering

### 9.1 Preview (E-1 to E-4, E-14, M-1 to M-6, M-10)

**[Decided] C-3.** Our own preview renderer, built from the
block model with gpui elements, not gpui-component `TextView`. Reasons:

- Scroll sync (E-3, P0) needs to know the screen position of each source
  block. Our renderer records this; `TextView` parses the Markdown itself
  and does not give source positions.
- Token styles (A-3a), GFM alerts, front matter, footnotes and relative
  image paths need full control.
- Live mode and the rendered diff (v1.1) need the same block renderer.

Cost: more work in M0/M1 than `TextView`. We reuse gpui-component parts
where they fit (scroll bars, the code highlighter, text styles).

Structure:

- `PreviewView` holds the last `MdDoc` and a gpui `list()` element (variable
  height, virtual: it lays out only visible blocks). One list item = one
  top-level block. This keeps big documents fast (P-4).
- Each block renders to gpui elements: `StyledText` with highlight runs
  for inline styles, `div` grids for tables, a checkbox glyph for tasks
  (read-only in v1.0), a colored bar and icon for alerts, a dim collapsible
  box for front matter.
- Code fences: the gpui-component highlighter on the background executor;
  cache by `(lang, code hash, theme id)`.
- Images (M-5): resolve relative paths from the document folder. Load and
  decode on the background executor, with the limits below. The setting
  `preview.block_remote_images` stops all remote loads. Use gpui `img()`
  with the decoded image. Details: "Images" below (#59).
- Links (M-6): ⌘-click. Relative `.md` path → open in a tab. `#anchor` →
  scroll to the heading (GitHub slug rules). URL → `open` in the browser.
- Raw HTML (v1.0): show it as dim source text. No HTML rendering, no
  scripts (M-4 is v1.1).
- Scroll keys (POL-09, #188): key context `Preview` on the preview, which
  has the focus in Read mode. ⌘↑ / Home go to the start, ⌘↓ / End to the
  end, Page Up / ⇧Space and Page Down / Space scroll the view height less
  2 lines, ↑ / ↓ scroll 2 lines of body text (at the preview font size
  and zoom). In a split mode the editor has the focus and its own keys.

On a new `MdDoc`, the list keeps its scroll anchor (the block at the top +
offset inside the block), so the view does not jump. Block ids are new in
each parse, so the view finds the same block again by a hash of its source
text, nearest to its old line; if no block has the same text (it was
edited), it uses the block at the old line and offset 0.

Implementation (M0, issue #26), in `sprig-ui/src/preview/`:

- `model.rs`: `PreviewDoc`, made once per `MdDoc` on the background
  executor: one item per top-level block (front matter first), inline
  styles as `MdToken` spans, link targets resolved. No colors or fonts, so
  a theme or settings change needs no new model; a snapshot test checks it
  (`crates/sprig-ui/tests/preview_snapshot.rs`).
- `render.rs`: elements from the model on each frame. Sizes are em of
  `preview.font_size` with GitHub values (line height 1.5, headings 2 to
  0.85em, code 85 %); the content is at most `preview.content_width` wide
  and centered. The list remeasures when the settings or the theme change.
- Up to `MEASURE_ALL_MAX_ITEMS` (3,000) blocks, the list measures all
  blocks (`ListState::measure_all`), not only the visible ones, so the
  scrollbar has the full height from the first frame. It measures a block
  once; later frames measure only new blocks. Cost: about 4 µs per block on
  the first frame (release build), so at most about 12 ms. An edit updates
  the list with `splice`, so it measures only the changed blocks.
- Over the limit (#67), the list measures only the visible blocks. A block
  that is not measured yet counts with one height hint for all blocks: the
  average of `source lines × line height + block gap`. gpui has no hint
  for each item. The hint goes in after the list layout and before the
  scrollbar reads the height (a `canvas` between the two), so also in the
  frame where gpui clears the hints for a new width. The estimate has no
  line wraps: 98 % of the measured height for dense text, about 77 % for
  normal text, so the thumb gets a little smaller while the user scrolls.
- Links: ⌘-click only (a plain click selects text, #166). Schemes `http`, `https`, `mailto`, `ftp`, `xmpp` open with
  the system; other schemes do nothing. A relative path with a Markdown
  extension (`md`, `markdown`, `mdown`, `mkd`) opens in the content area,
  at `#anchor` if given (M0 has no tabs: it replaces the open file); other
  files do nothing. Anchors match the GitHub slug, then its lower case.
  A link or image path that starts with `/` is from the workspace folder;
  `.` and `..` are removed from the path text. A link with only a query is
  in the same document. An ordered task item shows its number and glyph.
- Images: local paths (from the document folder, `%XX` decoded) and remote
  `http`/`https` URLs. An image in a paragraph is on its own line. Loads
  and limits: "Images" below (M1, #59).
- Code blocks are plain monospace text in M0 (colors in M1).
- Preview text model (V1.0-06, #81), `text.rs`: `PreviewText`, made with
  `PreviewDoc` on the background executor. Each text element that
  `render.rs` draws is a piece (a heading, the text of a paragraph, a
  table cell, a code block, an HTML block, the front matter);
  `for_each_piece` gives the pieces of a node in draw order, and the
  renderer numbers them the same way (a debug check compares the
  lengths). All pieces are in one string with a line break between them,
  so one scan finds all matches; positions are bytes of that string, and
  a piece knows its item. Not in it: image alt text in a paragraph, list
  markers, alert titles, footnote labels (#81 OQ-3). Find (§7.1) and
  select and copy (V1.0-07, below) use it. A piece of source text (code,
  HTML, front matter) is marked `code`: a triple-click selects one line
  of it.
- Select and copy (V1.0-07, #166, E-14), `selection.rs` and `hit.rs`:
  gpui `StyledText` has no selection, so the preview has its own. A
  `Selection` is two bytes of the `PreviewText` string (anchor and head),
  not screen positions, so ⌘A and copy need no layout: they work also for
  blocks that are not measured. After an edit each end moves with its
  block (`PreviewText::place_in`), as the find place does; a selection of
  all the text stays all of it. A selection that gives no plain text (only
  collapsed front matter) copies nothing.
  - Hit-testing: each frame, the renderer keeps the `TextLayout` of each
    drawn piece with its bytes; an empty `canvas` after each list item
    gives them to the view in its prepaint, when they have their place
    (a measured block that is not drawn gives none). A mouse event finds
    the drawn piece nearest to the point (first by height, then by side),
    then the nearest character edge in it.
  - Mouse: a press puts the place, a double-click selects a word (Unicode
    word edges), a triple-click a piece (a line of source text);
    shift-click extends from the anchor; a drag goes on in the unit of the
    press. While a drag is on, a `canvas` adds window mouse listeners, so
    the drag follows the mouse also out of the view. Past the top or the
    bottom of the view, a timer scrolls every 16 ms by the distance past
    the edge (1 to 3 lines) and extends the selection. ⌘-click is for
    links: the selection does not change. The I-beam shows over text.
    A press on a control (the code Copy button, the front matter header,
    the scrollbar) stops there and is not a text press.
  - The selection draws as one more highlight run (the theme `selection`
    color), merged over the style runs and the find marks; the current
    match goes over the selection, so it stays visible.
  - Keys and menus: ⌘C and ⌘A in the `Preview` key context, bound to the
    text field actions `Copy` and `SelectAll`, so Edit ▸ Copy and Select
    All are enabled when the preview has the focus. A right-click menu has
    Copy and Select All (#166 OQ-6); its actions go to the preview.
  - Focus: in Read mode a click gives the preview the focus. In a split
    mode a plain click does not (#167); a press that selects text (a drag,
    a double- or triple-click, shift-click) and Select All do, so ⌘C copies
    the preview.
  - Plain text (`plain_text`), as browsers do for `text/plain`: the shown
    text (no Markdown markers); a blank line between blocks; list items
    with `-` or their number, nested items indented under the marker
    (#166 OQ-2); task items with `[ ]` / `[x]` (OQ-3); table cells with a
    tab, rows with a line break; code with its lines; the alt text of an
    image in a paragraph (OQ-4); the alert title and the footnote label.
    Collapsed front matter is left out. Text between two pieces (breaks,
    markers, alt text) is in the copy when the selection covers the line
    break between them in the model; text before the first piece or after
    the last only with all the text selected. The clipboard gets only
    plain text. "Copy as Markdown" is v1.1 (#166 OQ-1).
- Source runs (#81 OQ-5): each piece has `SourceRun`s, from the source
  range of each inline (`Inline::range`). A run is exact if the source
  holds the shown text as it is (plain text, the code of a code span, a
  fence); else it maps as a whole (`\*`, entities, soft breaks). Source
  bytes count from the item start, so a block that moves keeps equal
  nodes and is not measured again. `PreviewDoc::text_of_source` maps
  source bytes to shown bytes (open at match); "Copy as Markdown" (#166)
  can use the same runs.
- Find marks, `marks.rs`: the renderer looks up the matches of each piece
  (`FindMarks::for_piece`) and merges them over its own highlight runs
  (`merge`: gpui needs runs in order with no overlap). Marks come from the
  model, so a block that is not drawn needs no layout. Marks of an older
  text (a scan that is not done yet) are not drawn.
- Scroll to a match (`PreviewView::reveal_step`): it takes a frame to know
  where a match is. While a scroll waits, the piece with the current
  match gets an empty `canvas` after it whose prepaint reads the match
  position from the `TextLayout`; a `canvas` after the list then scrolls
  (`window.defer`): no scroll if the match is in view, else the match line
  with 3 lines above it at the top. If the match was not drawn (far away,
  maybe not measured), its block goes to the top first, and the next frame
  tries again (at most 3 times). Open at match places the preview by the
  same rule from the last frame where it can (§8.4), so its reveal does
  not scroll then. The reveal after a place (open at match) is quiet: its scroll is not a user scroll, so scroll sync does not
  follow it. When a reveal ends, the preview keeps the current match, the
  scroll top and the view width (`Revealed`); a new current match clears
  it. The wrapper of the piece with the match
  must not change its layout: a gpui test compares the block height with
  and without it, in a table cell and a list item.

Images (M-5, M1 issue #59). All image bytes are untrusted: a document and
an image server can come from anyone. The design follows the security
review of #59:

- `sprig-images` (no gpui, no `unsafe`) does the work. `Fetcher::fetch`:
  GET only; `http` and `https` only; user name, password and fragment are
  removed from the URL; at most 5 redirects, each one checked (no `https`
  → `http`, no other scheme); 10 s for the whole request, redirects and
  body included; at most 20 MB, counted while reading (also with no
  `Content-Length`); no cookies, no `Referer`, no proxy (the link-local
  check must see the real server address; an app started from Finder has
  no proxy environment variables anyway, so a network that needs a proxy
  gets no remote images in v1.0); `User-Agent` is `Sprigphora/<version>` only. A resolver
  drops link-local addresses (`169.254.0.0/16`, `fe80::/10`, also IPv4
  mapped) after DNS, for each connection, so a redirect or a DNS name
  cannot reach the cloud metadata address. Loopback and private addresses
  stay allowed (local docs servers). `read_local` has the same byte limit.
- `decode`: remote images PNG, JPEG, GIF and WebP only; local images also
  BMP, ICO and TIFF, as gpui showed them before (#96 review). Found from
  the first bytes (not from the extension or `Content-Type`). Pure Rust decoders only (the
  `image` crate): no ImageIO, no C decoder reads document data. The size
  in the header is checked before the pixels are decoded: at most
  100 megapixels and 16,384 pixels on a side (Metal texture limit); the
  decoder also gets an allocation limit. Animations: at most 300 frames
  and 400 MB for all frames; the first bad frame stops the decode (a
  decoder can repeat its error for ever). A decoder panic is caught and is
  an error.
- After the decode, an image with a side over 4,096 px
  (`MAX_DISPLAY_SIDE`) is made smaller (same aspect ratio, before the
  RGBA copy; animation frames too). Images with alpha are averaged with
  premultiplied alpha, so clear pixels give no dark fringe. The pane is never wider than the
  screen (5K: 5,120 px), and a decoded image costs its RGBA bytes twice:
  in RAM and as a GPU texture (unified memory). Measured on #96 (release):
  maps of 58 and 73 MP keep 33 and 45 MB, not 233 and 291 MB; decode
  0.5–0.6 s; peak while one decodes 280–335 MB, freed after.
  Extra bytes after an image are never used.
- SVG: a local `.svg` file still goes to gpui `img(path)` (resvg), as in
  M0. Remote SVG does not load (placeholder): an SVG file can need much
  CPU and memory, and it can point to other files. `resvg` with limits
  comes with Mermaid (v1.1).
- `sprig-ui/src/images.rs`: `ImageStore` (gpui global) runs the loads on
  the background executor, at most 4 at a time (a queue for the others),
  so network waits do not hold many background threads. One load per
  image (keyed by path or URL); views that ask while it loads wait for it.
  Memory cache of decoded images: 100 MB, least recently used goes first;
  a preview keeps the images that it shows, so a shown image never loads
  again. A GPU texture is freed (`App::drop_image`) when the last holder
  lets the image go: the cache (evict, or `forget` of a local image) or a
  preview (new document, or the view is released). No disk cache (#59 Q3). A failed load is not tried
  again until the document comes from disk again (open, reload): then the
  preview forgets its failed images and its local images.
- When an image is ready, the store tells the preview, which remeasures
  that list item, so the scroll anchor and the scrollbar stay right.
- `preview.block_remote_images` is checked when a frame draws (no new
  request) and when a load leaves the queue: the settings turn the block
  on in the store, which drops the queued remote loads. At most 4 loads
  that run already can end; their images stay hidden.
- At most 200 different remote URLs per document
  (`MAX_REMOTE_IMAGES`); more show a placeholder.
- Placeholders (alt text and an icon): while it loads; "remote image not
  loaded" after a failure; "remote image blocked" with
  `preview.block_remote_images`; "too many remote images in this
  document" over the limit. Footnote
  definitions stay where they are in the source (the list is in source
  order, which scroll sync needs). The front matter box starts open.
- Extra Lucide icons (alerts, done task, image placeholder) are embedded by
  `sprig_ui::SprigAssets`; gpui-kit embeds only its component icons.

### 9.2 Scroll sync (E-3)

- Map: source line → block (from `Block.lines`). Preview: block → y range
  (from list layout).
- Editor scrolls → find the block at the top visible source line → find the
  fraction inside the block → scroll the preview to the same fraction of
  that block's y range. The other direction is the same in reverse.
- Avoid loops: the side the user scrolls is the "driver" for 150 ms. Scroll
  events from the other side are ignored in that time.
- Blocks that are not laid out yet: the gpui list estimates heights; sync
  is approximate there and becomes exact after layout.

Implementation (M0, issue #27), in `DocumentView`:

- A source position is a line number with a fraction. Editor side: the top
  display row (scroll offset / line height) → buffer line by the display
  map; with soft wrap, the row in the line gives the fraction. Preview
  side: `PreviewDoc::item_fraction_at_line` and `line_at_item_fraction`.
  Blank lines after a block map to the end of that block.
- Editor scrolls: seen by observing the `EditorState` (a wheel scroll
  notifies it). Preview scrolls (wheel or scrollbar): the preview compares
  its scroll position with the last frame and sends
  `PreviewEvent::Scrolled`. A new document does not send it.
- The driver hold is a 150 ms timer task (`SCROLL_DRIVER_HOLD`), so tests
  move it with the fake clock.
- Setting `editor.scroll_sync` (default `true`) turns sync off (E-3).
  It is the start value of each window. View ▸ Scroll Sync (#53) turns it
  off or on for the window (all its tabs), with no write to
  `settings.json`; the session file keeps it (M1-11). A change of the
  setting applies to all windows. Turned on in a split mode, the preview
  goes to the editor's place at once.
- macOS menu items have no checkmark callback: the active window puts its
  state in the `MenuChecks` global, and the app sets the menus again when
  it changes.
- Entering a split from Read mode scrolls the editor to the preview
  position after the layout of the editor, also with scroll sync off.

### 9.3 View modes and splits (E-1 to E-2c, E-1a)

`DocumentView` holds the mode (`Read`, `SplitV`, `SplitH`, `Source`), the split
fraction (default 0.5 for `SplitV`, preview 0.3 for `SplitH`), and the side
order. The divider is a drag handle with a minimum size per side;
double-click resets. All of this state goes into the session file (F-9).
The editor `Input` is created when a split mode or Source mode is first used, and kept
while the tab is open.

Implementation (M0, issue #27): `sprig-ui/src/document_view.rs`.

- ⌘E cycles the modes (Source mode below). ⌥⌘E swaps the sides (nothing
  in Read mode). Both are View menu items, enabled when a file is open.
  The title bar switch has one button per mode, in the ⌘E order (#172):
  Read (`glasses`), Split V (`columns-2`), Split H (`rows-2`), Source
  (`code-xml`). With `ui.mode_switch: "icons_and_labels"` the split
  buttons have the short labels "Split V" and "Split H", and the full
  names (as in the status bar) in a tooltip.
- Each direction has its own `SplitLayout` (editor fraction, side order).
  The fraction is of the two panes without the divider (flex grow), so the
  minimum size (`MIN_PANE_WIDTH`, `MIN_PANE_HEIGHT`) is the same on both
  sides. Double-click resets the fraction, not the order. The session
  file keeps both layouts of each tab (§12.3).
- The divider is a gpui drag (`on_drag` + `on_drag_move` on the split); its
  center follows the mouse.
- Source mode (E-1a, M1-16, issue #63): the editor fills the pane; no
  divider. ⌘E cycles Read → Split vertical → Split horizontal → Source →
  Read. ⌥⌘E does nothing in Source mode. The title bar switch has a button
  for each of the 4 modes (#172; was Read, Split and Source), each as a
  Lucide icon (`sprig_ui::assets::icons`), with the mode name in a tooltip
  or as a label (`ui.mode_switch`, §12.2), as above.
- In Source mode the background parse still runs (the status bar word
  count needs it), but its result waits in `pending_doc` and does not go
  to the preview. When the preview shows again, it gets that result.
- Switching modes keeps the place, also with scroll sync off. Each pane
  that stays keeps its top source line, and a pane that did not show takes
  the line of the other. The lines are read before the switch and set after
  the next layout (`Place`), because a new width wraps the lines
  differently.
- Until a `Place` applies, the panes can be hidden (`hidden_until_placed`:
  they get their layout but do not paint; the parent paints the
  background). `Place::hide_panes` says if they are. Hidden: a mode
  change, a zoom, a file that loads (a new tab, a reopened tab) and a
  reload (F-5), because the width, the line height or the text changes,
  so the first frame would show other text. Also a search result in a
  tab that was not active: its last layout can be at another window
  size. A search result in the active tab does not wait (V1.0-09): its
  panes have their layout at the same width, so the place applies in the
  click handler and the next frame shows the match. A place that hides
  stays hidden if a result comes before it applies, and a zoom before the
  place of a result hides the panes.
- Until the editor's next layout applies a place, it still has its old
  scroll: `editor_top_line` gives the line of the place
  (`placing_editor_line`), so a zoom or a mode change in that frame keeps
  it.
- With scroll sync off, a hidden pane remembers its place (`Remembered`)
  and returns to it, unless the user scrolled the other pane after it was
  hidden: the pane scrolled last decides. Memory is per tab, and a new
  load of the file clears it.
- Mode changes come from the user only (PRD §7.4). Only the mode commands
  (⌘E, the title bar switch, the View menu) and session restore (F-9) set
  the mode of an open tab. Other features must not set it: a feature that
  needs a pane that does not show works in the pane that shows (for example
  open at a search match, S-4, scrolls the panes that show), or it is
  disabled (git gutter marks in Read mode, G-4). The mode a new tab opens
  in is not a change: the default (K-2), or Source mode for F-3 files and
  large files (§11.4). Find works in the preview in Read mode (E-8, §7.1,
  V1.0-06), so it has no exception. A test for each new feature checks
  that the mode does not change.
- Each tab has its own `DocumentView` (M1-02, §8.1). A new tab starts in
  the mode of `view.open_file_mode` (§12.2, #58), or `view.new_file_mode`
  for ⌘N (#172), read when the tab is made:
  a change of the setting does not change open tabs. Reload of a changed
  file gives the editor the new text with `set_value` (no `Change` event,
  undo history cleared).
- Preview update (E-4, §6.3): each `Change` takes a rope clone, waits
  `PARSE_DEBOUNCE` (100 ms), parses on the background executor and drops
  a result with an old version. The list is updated with `splice`: items
  at the start and end with the same source text and node keep their
  measured height.

### 9.4 Git status in the UI (G-2, G-3, W-6)

`GitStore` (`sprig-ui/src/git_store.rs`, one per window, #123) keeps the
last `RepoStatus` per repository. Tree badges, folder dots, the Git panel
and the status bar read from it.

- **Backend:** the app finds git at start-up on the background executor
  (§10.2) and sets the `Git` global (a `CliGitBackend`); again when
  `git.path` changes. No usable git: no global, git features off, the
  reason in the log and in the `GitOff` global (the Git panel shows it,
  #121 Q3). Tests set `FakeGitBackend`.
- **Repositories (G-1):** the repository of the workspace folder (its root
  can be above the folder), the nested repositories and submodules below
  it, and the repository of each open file outside the workspace (dropped
  when its last tab closes). An outside file is matched to its repository
  by the folder that its tab has: that path can have a symlink (`/tmp` on
  macOS), and git gives the real path of the root (#135). Discoveries of
  outside folders run in order; each one keeps the later ones (#135). Nested ones: `find_repo_roots`
  (`sprig-workspace`) walks the folders with the ignore rules and takes
  each folder with a `.git` item, then `discover` checks it. So a
  repository in an ignored folder (`node_modules/`) is not found. The walk
  runs when the folder opens and when a `.git` item below it is made,
  removed or renamed (then the discovery cache is cleared:
  `GitBackend::clear_discovered`, §10.1).
- **Refresh triggers:** watch events (§8.2), window focus, a save of a
  file (`DocumentEvent::Saved`), and after each git write.
- **Writes (#146):** `GitStore::write(repo, op)` runs `op` (a call of a
  write method) on the background executor after the writes that the
  window asked for before it (each one waits for the task of the one
  before), so they run in the order the user asked for them. When it ends,
  also with an error (git can change something before it fails), the
  status of the repository and of its submodule parents runs again, and
  `GitStoreEvent::BaseChanged` tells the gutter to read its base again.
  `is_writing(repo)` is true from the ask to the end. The writes are kept apart from the repositories of the window: a
  write that the user asked for runs to its end also when its repository
  leaves the window meanwhile (the last tab of an outside file closes),
  and its submodule parents (found when it was asked for) still refresh
  (#154 review). Only a window that closes drops writes that did not run:
  their tasks give `GitError::Cancelled`. An event
  in a work tree refreshes the repository with the deepest root that holds
  the path. A removed or moved folder that holds a repository root finds
  the repositories again (the watcher can report only that folder, #135).
  An event in a submodule (work tree or git folder) also
  refreshes each parent that has it as a submodule: the git folder of the
  submodule is in the parent's git folder (`.git/modules/<name>`), and the
  parent's status lists a changed submodule (#135). In a git folder only `index`, `HEAD`, `packed-refs` and
  `refs/**` count (a write through `index.lock` is a rename onto `index`);
  other files there (`index.lock`, `logs/`) do not. A `Rescan` refreshes
  each repository at, above or below its folder.
- **Ignored folders (#132):** an event in the work tree whose path the
  ignore rules of its repository ignore (for example `target/` during a
  build) starts no status: git does not list ignored files. The rules are
  the ones git uses: the `.gitignore` files of the work tree,
  `info/exclude` of the git folder and the global excludes
  (`sprig-workspace` `RepoIgnore`, `ignore` crate matchers). Each
  repository of the workspace reads them on the background executor; the
  walk does not go into ignored folders or nested repositories, and reads
  the `.gitignore` of each folder it visits, also when a rule matches the
  name `.gitignore` (as git does). Until they are read, no event is
  skipped. A change of a `.gitignore` in a folder that is not ignored, or
  of `info/exclude`, reads them again and refreshes. A
  `Rescan` of an ignored folder refreshes nothing; another `Rescan` reads
  the rules again. The watcher does not say whether a path is a folder, so
  a rule for folders only (`target/`) matches the paths below the folder,
  not the folder itself (one status too many when `target/` is made or
  removed). Known limits: a tracked file that matches a rule (`git add
  -f`) does not refresh on its events (#132 Q2: window focus and save
  still refresh); a change of the global excludes file is not seen until
  the rules are read again. Rules that are not read (only extra statuses):
  `info/exclude` of a linked worktree (git reads it from the common git
  folder, not `.git/worktrees/<name>`), and a `core.excludesFile` set in
  the repository's own config (the `ignore` crate reads only the user's
  config).
  A git folder outside the
  workspace (a workspace inside a repository, an outside file) gets its own
  recursive watch (`WindowWatches::set_git_dirs`). The watcher drops events
  in `objects/` of a git folder, also of a submodule
  (`.git/modules/<name>/objects`).
- **Refresh rules:** one status job per repository at a time. A trigger
  while a job runs sets a "dirty" flag; when the job ends, one more job
  runs. So a burst of events makes at most two jobs.
- **Background work:** the job runs `status`, compares it with the last
  one, and computes the marks (badges by full path; folder dots: walk up
  the parent paths of each changed file to the workspace folder, or to the
  repository root outside it). An equal status (and equal nested roots)
  changes nothing and draws nothing (P-8). The UI thread only swaps the new
  values in; a frame looks up only the rows that it draws.
- **Badges (#123 Q1, Q2):** a letter at the right of the tree row,
  centered in a column of `GIT_BADGE_WIDTH` (16 pt) so that letters and
  folder dots line up (the Git panel uses the same column for its badges
  and group counts)
  (`M` modified or type changed, `A` added, `D` deleted, `R` renamed or
  copied, `U` untracked, `!` conflict) and the file name in the same
  `git.*` theme color. Order: conflict, then the work-tree change, then the
  index change. The first entry of a path wins (git lists tracked entries
  first). A changed submodule is a folder: a dot, no letter. The entry of a
  nested repository in its parent's status is left out (it has its own
  status). Folders get a small dot (`git.modified` color) when a file
  below has changes. Filter results show badges too. No dimming of ignored
  files in v1.0 (#123 Q4: `--ignored` is slow on large repositories).
- **Branch (G-3, #123):** the status bar shows the branch of the active
  file's repository (with no file, such as an untitled document, of the
  workspace repository; a file in no repository shows no branch, #135):
  the name, then
  `↑n` and `↓n` for the commits ahead and behind (only the ones that are
  not 0; no upstream: the name only; the tooltip names the upstream). A
  detached `HEAD` shows the short commit id (7 hex digits). The title bar
  has no branch (PRD G-3 changed in #123: the same text twice, and a
  workspace folder that is not in a repository had none).
- **Git panel (G-2, #124):** `GitPanel` (`sprig-ui/src/git_panel.rs`),
  the third sidebar panel ("Git", ⌃⇧G, Git ▸ Git Panel; ⌘⇧G stays Find
  Previous, Q4). ⌃⇧G shows the sidebar and the panel and focuses its
  list. One section per repository (folder name and branch name):
  workspace repositories first, then the ones of open files outside it,
  each part by root. With more than `GIT_PANEL_EXPANDED_REPOS` (5)
  repositories the sections collapse (Q3): a new section while there are
  more, and all sections when the count goes above 5, but not a section
  that the user collapsed or expanded. A section keeps its state when a
  new git backend finds the repositories again (#137 review). Groups Merge Conflicts,
  Staged Changes, Changes, Untracked, with a count; empty groups are
  hidden, a repository with no changes shows "No changes". A file with
  changes in the index and in the work tree is in both groups, each with
  the badge of its side. The entry of a nested repository is left out.
  Flat list per group (Q2): file name in the badge color, folder path
  (dim), badge letter at the right; `uniform_list`. The groups
  (`RepoGroups`) are made on the background executor with the marks, so
  the UI thread only lists row indexes. A new status updates the list in
  place; the selected row stays selected while it is in the list, else
  the selection keeps its place. Keys as in the Search panel: ↑ ↓, ← to
  the section title then collapse, → expand, ⏎ opens. A click or ⏎ on a
  file row asks for the diff of that file and group
  (`GitPanelEvent::OpenDiff`, Q1), and the window opens a diff tab
  (§9.5): Staged Changes → HEAD ↔ Index; Changes and Untracked → Index ↔
  Working Tree (a deleted file too); Merge Conflicts → the file. The row
  button (Lucide `file-text`, on hover and on the selected row) opens the
  file.
  Messages in place of the list: "Looking for git…" while the app looks
  for git, the `GitOff` reason with an Open Settings button, "No git
  repository." (the store notifies when its search for repositories
  ends, also with none found). A repository whose status failed shows
  only its title. The panel lives as long as the window.
- **Stage, unstage, discard (G-12, G-14, #148):** each file row has
  buttons (on hover and on the selected row, as Open File, with a
  VoiceOver label): Staged Changes → Unstage (Lucide `minus`); Changes →
  Discard Changes (`undo-2`) and Stage (`plus`); Untracked → Move to
  Trash (`trash`) and Stage; Merge Conflicts → Stage (it marks the file
  resolved). Group titles: Staged Changes → Unstage All; Changes →
  Discard All and Stage All; Untracked → Move All to Trash and Stage All;
  Merge Conflicts none (OQ-3: the owner chose Discard All, with a confirm
  that lists the files). Keys while the list has focus (OQ-2): Space
  stages or unstages the selected file row, ⌘⌫ discards it. The Git menu
  (below) acts on the selected row while the list has focus, else on the
  file of the active document tab; an item is enabled only when the row,
  or a row of the file, has its action and no write is pending for it
  (#156 smoke 10.8: a staged file has Unstage File only; a file in Staged
  Changes and in Changes has all three). `RepoGroups` keeps a map from
  path to rows, made with the groups on the background executor, so the
  check on each frame is a map lookup (P-7). The panel sends
  `GitPanelEvent::Action(FileAction)` (`sprig-ui/src/git_actions.rs`: a
  kind and the rows of one repository); the workspace view runs it. A
  staged rename gives git both paths (`PanelEntry::from`).
  - **Confirm:** a discard or a move to the Trash asks first (native
    alert, Warning, as the F-6 guard): "Discard changes to “name”? / This
    cannot be undone." or "Move “name” to the Trash? / Git does not track
    this file.". For more than one file the detail lists the paths
    (`CONFIRM_MAX_LISTED_FILES`, 10; then "and N more files"). Cancel
    (Esc) does nothing. Stage and unstage do not ask.
  - **Run:** `GitStore::write_files(repo, rows, op)` queues the write as
    `write` does, and marks the rows' paths pending (`PanelRepo::pending`)
    from the ask until the first status job that starts after the write
    ends (a job that ran meanwhile can show the old state): each job has a
    number, and the write records the next one when it ends. Pending rows
    are dimmed (`GIT_PENDING_ROW_OPACITY`) and have no buttons; Space and
    ⌘⌫ skip them (OQ-1: the row moves to its new group with the status,
    not before). A failed write ends the pending state the same way.
  - **Trash (OQ-4):** an untracked file goes to the macOS Trash through
    the `Trash` global (`sprigphora/src/trash.rs`: the `trash` crate, MIT,
    with `NSFileManager trashItemAtURL:`; its default Finder method runs
    `osascript`, and macOS asks to let the app control Finder). The move
    runs in the write queue too, so the status after it runs. Finder may
    show no "Put Back" for the file (a macOS bug). Tests set a fake.
  - **Tabs of a file moved to the Trash (#156 smoke 10.1):** as in other
    editors, a delete that the user asked for in the app closes the file's
    tabs. When the move ends (also after a failure: the files before it
    moved), the app checks which files are gone, then closes their clean
    document tabs and all their diff tabs. A document tab with unsaved
    changes stays open with the deleted-file bar (its text is not lost),
    and so does its Compare tab. The closed tabs do not go on the ⌘⇧T
    stack (their files are gone), and the focus stays where it is. A
    discard of a tracked file deletes nothing: its tabs stay and reload.
  - **Errors:** an alert (Warning, OK) with the title of the action
    ("Could not stage the changes." …) and, as the detail, a hint for a
    known `Refusal` (`Locked`; M4-04 adds the commit reasons) and git's
    text (`git_actions::error_detail`). A write that a closed window
    stopped (`Cancelled`) shows nothing.
  - **Open buffers (F-5, F-11):** the app does not change a buffer. After
    a discard the watcher reports the file: a clean tab reloads, a tab
    with unsaved changes shows the disk bar. Stage and unstage change no
    file in the work tree.
- **Commit box (G-15, #149):** `CommitBox` (`sprig-ui/src/commit_box.rs`)
  at the top of the Git panel, above the list (#149 OQ-1). It shows while
  the panel has a repository.
  - **Parts:** a title "Commit to <repo> (<branch>)" (a detached `HEAD`
    shows its short commit id, as the section title), Summary (one line
    of text; it wraps and grows from `COMMIT_SUMMARY_MIN_ROWS` (1) to
    `COMMIT_SUMMARY_MAX_ROWS` (4) lines, #159 review), Description (many
    lines; it grows from
    `COMMIT_DESCRIPTION_MIN_ROWS` (2) to `COMMIT_DESCRIPTION_MAX_ROWS`
    (8) lines, then scrolls), the "Amend last commit" checkbox and the
    Commit button.
  - **Target repository:** the repository of the selected row, else the
    first repository of the list (#149 review). `GitPanel::commit_target`
    gives it to the box after each new status and each selection change
    (`CommitTarget`: repository, name, branch, number of staged files,
    conflicts, `has_head`). `set_value` of a field needs the window, so
    the box takes a new target at its next draw, or at the next action
    (commit, amend, focus). While a commit runs the target stays.
  - **Message:** the summary; with a description, a blank line and the
    description (`CommitDraft::message`). The app does not wrap or trim
    it; git's `commit.cleanup` applies (`-F -`, "whitespace" mode: `#`
    lines stay).
  - **Commit is off** (`CommitBlock`), with a tooltip: merge conflicts in
    the repository (git refuses then; #149 review), an empty summary
    (only spaces is empty), nothing staged and amend off (#149 OQ-2: no
    smart commit). While a commit runs or the amend message loads the
    button is off with no tooltip. The staged count is the last status:
    right after a stage the button can be off until the status shows the
    file.
  - **Keys:** ⏎ in Summary moves to Description: the summary is a text
    area with `submit_on_enter`, and the box takes the `Enter` action that
    it passes on, so the key types no line break. A line break that gets
    into the summary (⇧⏎, a paste) becomes a space, and the cursor stays
    in place. ⌘⏎ in either field commits: gpui-component sends
    `InputEvent::PressEnter { secondary }` for it, so the keymap has no
    binding of its own.
  - **Commit:** `GitStore::write` runs `GitBackend::commit` in the write
    queue of the repository (after the stages that the user asked for
    first); the status runs again when it ends. While it runs the fields
    are read-only and the button says "Committing…" (hooks can be slow).
    On success the fields clear, amend goes off and the draft of the
    repository ends. On an error: an alert (Warning, OK), title "Could
    not commit." or "Could not amend the last commit.", detail a hint
    for `NoIdentity`, `HookFailed`, `NothingToCommit`, `NothingToAmend`,
    `EmptyMessage` (and `Locked`), then git's text; the fields keep the
    message.
  - **Amend:** the checkbox is off before the first commit (`has_head`).
    On: the fields show the message of the last commit
    (`GitBackend::last_commit_message` on the background executor; the
    fields are read-only until it arrives; `CommitDraft::from_message`
    splits it at the first line and the blank line). Off: the draft comes
    back; edits of the amend message are lost (#149 review). With nothing
    staged, amend changes only the message. A new target turns amend off.
  - **Summary counter (#149 OQ-3):** over `COMMIT_SUMMARY_SOFT_LIMIT`
    (50) characters the number of characters shows at the right of the
    summary; over `COMMIT_SUMMARY_WARN_LIMIT` (72) it has the theme
    `warning` color. No hard limit.
  - **Drafts:** one per repository, kept in the box while the window is
    open and in the session (§12.3). A change of the fields while amend is
    off updates the draft of the target.
- **Branch picker (G-16, #150):** `BranchPicker`
  (`sprig-ui/src/branch_picker.rs`), a panel in the style of Quick Open
  (same size, place and keys; the two do not show at the same time).
  - **Open:** Git ▸ Switch Branch… (⌃⇧B, #150 OQ-1; ⌘⇧B is Bold) or a
    click on the status bar branch. The target is the repository of the
    status bar branch (`GitStore::branch_repo`: the file of the active
    tab, else the workspace repository); with no branch in the status
    bar the menu item is off. ⌃⇧B while the picker shows focuses its
    field; a picker of another repository (the active tab changed) is
    replaced (#160 review). Esc or a click outside closes it.
  - **List:** `GitBackend::branches` on the background executor when the
    picker opens (no write queue: it only reads), and again when a
    switch, create or delete of its repository ends: a picker opened
    while a switch waited in the queue showed the old current branch
    (#160 review). Until the first load ends there are no rows, also no
    Create row. `branch_rows` makes the
    rows: a detached `HEAD` (its short commit id, the current row), the
    local branches (the current one first, then the newest commit first),
    then the remote branches that no local branch tracks and that have no
    local branch of the same name (#150 OQ-3; the local name is the part
    after the first `/`), newest first. Each row has an icon (branch,
    cloud for remote) and a label ("current", "remote", "detached HEAD").
  - **Filter:** at each key, on the UI thread (a list of branches is
    small): names that contain the trimmed text, with no difference
    between ASCII upper and lower case (so the bold range has the same
    byte offsets). When the text is the name of no branch, a row "Create
    branch “<name>”" is last (#150 owner choice), so ⏎ chooses the best
    match; it is the only row when nothing matches. ↑ ↓ move the
    selection (bound in `BranchPicker > Input`, as Quick Open).
  - **Choose (⏎ or a click):** a branch: `switch_branch` (a remote one
    makes a local branch that tracks it, git's default); the Create row:
    `create_branch` (at `HEAD`, then switch); the current row: close. The
    picker closes, and the write runs in the write queue of the
    repository (`GitStore::write`); the status runs again when it ends.
  - **Delete:** a row button (trash icon; on the selected row and on
    hover) on local branches that are not current. An alert asks first
    (Delete, Cancel). `delete_branch` without force; when git refuses a
    branch that is not merged (`Refusal::NotMerged`), a second alert
    "The branch “<name>” is not merged." with git's text (Delete Anyway:
    `-D`, Cancel). The picker stays open and loads the list again after
    each delete (#150 owner choice). No delete key: ⌘⌫ edits the field.
  - **Errors:** an alert (Warning, OK) "Could not switch the branch.",
    "Could not create the branch." or "Could not delete the branch.",
    with a hint and git's text (`git_actions::error_detail`). A switch
    that local changes stop (`LocalChanges`) has the hint "commit or
    discard them first" (no stash in v1.0, G-20); `BranchExists` and
    `InvalidName` have hints too.
  - **Open tabs (F-5, F-11, #150 OQ-2):** no alert before a switch, and
    the app changes no buffer and writes no file. git changes the files;
    the watcher reports them, so a clean tab reloads and a tab with
    unsaved changes keeps its buffer and shows the disk bar (Compare,
    M3-07). Test: `branch_flow_tests` (real git: bytes and modification
    times of the work tree after the switch and after the reload).
- **Fetch, pull and push (G-17, G-18, #151):** `sprig-ui/src/git_remote.rs`
  keeps the running remote command of each repository (`RemoteOps`): its
  `RemoteKind` (Fetch, Pull, Push), its `RemoteProgress` and its
  `CancelHandle`.
  - **Commands:** Git ▸ Fetch, Pull, Push act on the repository of the
    status bar branch; the three buttons of a Git panel section title (on
    hover and on the selected row, as the row buttons) act on that
    repository (`GitPanelEvent::Remote`); a click on the sync item of the
    status bar (↑↓, after the branch) opens a menu with the same three,
    which opens above the item. No automatic fetch (#151 OQ-3): the app
    uses the network only when the user asks (PRD §8.2).
  - **Run:** `GitStore::start_remote(repo, kind)` runs the backend method
    in the write queue (`GitStore::write`), so the status runs again when
    it ends (ahead and behind). The progress callback sends each line of
    git on a channel; a task on the UI thread feeds it to
    `RemoteOps::progress`, which notifies only when the percent changes
    (git writes a line for each percent). One remote command per
    repository at a time: `start_remote` gives `None` while one runs, and
    the menu items and buttons of that repository are off (OQ-1).
  - **Progress (OQ-1):** the status bar sync item shows a spinner and
    "Pulling… 45%" (the percent of git's current phase; none in a phase
    with no total); the section title shows the spinner in place of its
    buttons. No progress window. A click on the status bar item or on the
    title spinner cancels (`CancelHandle`: `SIGTERM`, then `SIGKILL`); the
    text is "Stopping…" until git stops, and a cancelled command shows no
    alert. A fetch changes refs only at its end; a pull cancelled after its
    fetch can leave a merge or rebase in progress, which the bar below
    shows.
  - **Errors:** an alert (Warning, OK) "Could not fetch.", "Could not
    pull." or "Could not push.", with a hint for a known `Refusal` and
    git's text (`git_actions::error_detail`): `AuthFailed` (SSH agent or
    credential helper; the app never asks for a password),
    `HostKeyUnknown` (connect once in Terminal), `RemoteNotFound`,
    `PushRejected` (pull first; no force push), `Conflicts`, `Diverged`
    (set `pull.rebase`), `NoUpstream`, `NoPushRemote`, `LocalChanges` and
    `Locked`. A changed host key has no hint: git's (ssh's) text only.
  - **Merge or rebase in progress (OQ-2):** the status has
    `RepoStatus::operation` (`RepoOperation::Merge` or `Rebase`), from the
    files of the git folder as git finds them: `MERGE_HEAD`,
    `rebase-merge/`, `rebase-apply/` (not during `git am`). The git folder
    comes from the discovery cache, so it costs no command (P-7). The Git
    panel shows a bar above the list for each such repository: "Merge in
    progress" or "Rebase in progress", the repository, the hint "Resolve
    the conflicts, then finish in Terminal." and Abort. Continue and Skip
    are G-20 (P2); the Conflicts group lists the files. Abort (also Git ▸
    Abort Merge…, the `AbortMerge` action, for the status bar repository;
    enabled while it has a merge or rebase, #161 review) asks first
    ("Abort the merge?" / "Abort the rebase?", Warning; Abort Merge or
    Abort Rebase, Cancel), then runs `git merge --abort` or `git rebase
    --abort` (`GitBackend::abort_merge`, `abort_rebase`) in the write
    queue; a failure shows git's text. When the user answers, the abort
    runs only if the status still shows that merge or rebase: the user can
    have ended it in Terminal meanwhile (#161 review). A failed lookup of
    the git folder gives no operation; it does not fail the status.
  - **P-8:** nothing runs on a timer. The spinners animate only while a
    command runs; when it ends, its state goes and the window is idle
    again. Tests: `remote_flow_tests` (fake: each command from the menu,
    the panel and the status bar menu, progress, cancel, one at a time,
    each error kind, the bar and Abort, no task or job after the end);
    `sprig-git/tests/remote.rs` (real git: a pull with conflicts gives the
    operation, and abort ends it).
- **Git menu (#148 OQ-5):** a top-level menu between View and Window: Git
  Panel (⌃⇧G, was View ▸ Git), Compare with HEAD (was in File, owner
  comment on #148), Stage File, Unstage File, Discard Changes… (⌘⌫ shows
  only while the Git panel list has focus), then Commit and Amend Last
  Commit (#149), then Switch Branch… (⌃⇧B, #150). Commit commits with the
  box; when the box cannot, the Git panel shows and the summary field gets
  the focus. Amend Last Commit turns amend on or off (a checkmark,
  `MenuChecks::amend`), shows the panel and focuses the summary field; it
  is enabled when the target has a commit. Then Fetch, Pull and Push
  (#151), for the repository of the status bar branch; they are off while
  a remote command of that repository runs. Last, Abort Merge… (#161
  review), on while that repository has a merge or rebase in progress.
- **F-11:** git runs with `GIT_OPTIONAL_LOCKS=0` (§10.3), so a status does
  not write the index, also when a file's time changed but its content did
  not (a plain `git status` writes the index then). Test:
  `sprig-git/tests/cli.rs` `status_writes_nothing`.

Measured cost (P-7, `sprig-ui/examples/git_status_timing.rs`, release,
git 2.43, a repository with 100,000 committed files in 100 folders):

| Changed files | `git status` (background) | Badges and dots (background) | UI thread |
| --- | --- | --- | --- |
| 0 | 160 ms | 0.00 ms | 0.00 ms |
| 100 | 162 ms | 0.06 ms | 0.01 ms |
| 10,000 | 181 ms | 5.8 ms | 0.21 ms |

The UI-thread time includes the drop of an old status of the same size
and the badge lookups of 60 rows. The nested-repository walk takes 58 ms
(background). Goal: UI-thread time < 2 ms.

P-7 in the app (#128): each status job ends with an info log line
`git status done ms=… ui_us=… entries=…` (`ms`: git, the compare and the
marks on the background executor; `ui_us`: the update on the UI thread;
no `entries` when the status did not change). Release app, Apple silicon,
macOS 26, git 2.54, the repository of `scripts/make-p7-repo.sh` (100,000
files in 100 folders, one commit; the same shape as the example above),
Git panel shown:

| Case | `ms` (background) | `ui_us` (UI thread) |
| --- | --- | --- |
| First status, 100 changed files | 175 | 14 |
| One more changed file (5 times) | 180–199 | 20–26 |
| `touch` of a file (no change) | 194 | 0 |
| 10,000 files changed in a burst (11 jobs, 985 → 10,000 entries) | 196–295 | 21–303 |

A real repository, same app and Mac: a shallow clone of the Linux
kernel (`github.com/torvalds/linux`, commit `b83b037f9`, 97,399 files;
13 files show as changed after the clone, because their names differ only
in case on the case-insensitive disk):

| Case | `ms` (background) | `ui_us` (UI thread) |
| --- | --- | --- |
| First status, 13 changed files | 401 | 16 |
| One more changed file, then no change (5 jobs) | 336–375 | 0–14 |
| 10,000 `.c` files changed in a burst (7 jobs, 721 → 10,014 entries) | 378–996 | 14–331 |

All UI-thread times are under 0.34 ms (goal < 2 ms), so a refresh does
not drop frames (P-7). Smoke steps 9.30 and 9.31 check the frame rate
counter and P-8 after a refresh by hand.

P-7 for writes (#153): each write of `GitStore::write` (stage, unstage,
discard, commit, branches, fetch, pull, push) ends with an info log line
`git write done ms=… ui_us=… ok=…` (`ms`: git on the background
executor; `ui_us`: the end of the write on the UI thread, which starts
the status job; `ok`: git did not fail). The status after the write logs
its own `git status done` line. Smoke steps 10.26 and 10.27 check a
stage, a Stage All and a commit on the repository of
`scripts/make-p7-repo.sh` with the frame rate counter. Release app, same
Mac and repository as above, 100 changed files:

| Write | `git write done` `ms` | `ui_us` | `git status done` after it: `ms` / `ui_us` |
| --- | --- | --- | --- |
| Stage one file | 68 | 27 | 176 / 7 |
| Stage All (100 files) | 204 | 7 | 191 / 11 |
| Commit | 544 | 14 | 178 / 6 |

Measured 2026-12-10 (smoke 10.26). After each write the log also has a
second `git status done` line (164–203 ms, `ui_us` 0–1), most likely the
refresh of the file watcher. No slow frame showed on the counter.

Ignore rules (#132), same repository with a `.gitignore` at the root (8
rules) and in each of the 100 folders (3 rules): reading the rules takes
72 ms (background). The ignore check of a full watch batch
(`MAX_BATCH_PATHS`, 200 paths) on the UI thread:

| Batch of 200 paths | Ignored | UI thread |
| --- | --- | --- |
| Below `target/debug/build/…` | 200 | 0.32 ms |
| Tracked files in different folders | 0 | 0.22 ms |

Before #132, a long build ran a status about each 260 ms (100 ms debounce
+ the status) on a repository of this size; now it runs none.

### 9.5 Diff view (G-7, G-8, G-10)

- Get both sides as text (§10.3), compute the diff in `sprig-diff` on the
  background executor.
- `sprig-diff` (#122): `LineDiff::new(old, new)` diffs by lines with the
  `imara-diff` histogram algorithm and the git indent heuristic (where an
  added or removed block could start one line up or down). A line includes
  its line ending in the compare, as in git; callers decode both sides
  with `sprig_document::decode`, so all line endings are `"\n"`. The result
  is a list of hunks (old line range → new line range).
- Changed pairs: in a hunk, old line `i` pairs with new line `i`; the lines
  left over on the longer side have no pair (as GitHub does). Known limit:
  a line added at the top of a changed block moves all pairs below it, so
  their word diffs mark most of each line. Pairing by similarity is not in
  v1.0.
- Word diff of a changed pair (`diff_words`, `WordDiffs`): tokens are the
  parts between Unicode word boundaries (UAX #29, `unicode-segmentation`):
  words (`can't`, `foo_bar`, `1.5` are one word each), runs of spaces, and
  each other char alone. Each CJK ideograph is its own token, so a change
  in text with no spaces does not mark the whole sentence (owner, #122).
  Myers algorithm on the tokens. Two changes with only white space between
  them make one range. No word diff when a line has
  `WORD_DIFF_MAX_LINE_CHARS` (2,000) chars or more, or when a side is over
  `large_files.plain_source_mb`: line colors only.
- Work budget (#130 review): `WordDiffs` does the pairs from the top until
  their work (tokens × changed tokens) reaches `WORD_DIFF_MAX_WORK`; the
  pairs after that get line colors only. 3,000 pairs of long lines that
  are almost all different: 82 ms (24 pairs done), not about 10 s. Usual
  diffs never reach the budget.
- A pair whose lines differ only in the line ending gets an empty word
  diff (no highlight). After decode this is only a final newline that was
  added or removed; the diff view shows a "No newline at end of file"
  marker for it (M3-06, #126).
- Cost (release, `cargo bench -p sprig-diff --bench diff`, Markdown-like
  text, one change in 20 lines):

  | Step | 1 MB | 5 MB |
  | --- | --- | --- |
  | Line diff | 2.7 ms | 16 ms |
  | Side-by-side rows | 0.02 ms | 0.3 ms |
  | Word diffs (all pairs) | 2.0 ms | 10 ms |
  | Diff view (line diff, rows, word diffs) | 4.8 ms | 27 ms |

  On the same text `similar` took 7.6 ms (1 MB) and 106 ms (5 MB) for the
  line diff (Myers; patience 11 and 130 ms). On text with no blank lines
  and many lines that repeat, the histogram diff took 160 ms on 5 MB
  (`similar` Myers 68 ms). Both run on the background executor, so the
  UI thread does not wait.
- Side by side (G-7): two columns, aligned rows (`LineDiff::side_by_side`:
  equal, changed pair, removed with a filler right, added with a filler
  left). Word-level changes inside changed line pairs are highlight runs.
- Inline (G-8): one column with `-` and `+` rows (`LineDiff::inline`: the
  removed lines of a hunk, then its added lines).
- Rows have one fixed height (no soft wrap in the diff view), so the view
  uses gpui `uniform_list` and stays fast on big files (P-4).
- Targets in v1.0: working tree vs. index, index vs. HEAD, working tree vs.
  HEAD, and disk vs. working tree (Compare in the disk-change bar, §8.3).
  "Working tree" means the buffer text if the file is open and dirty;
  "disk" (`DiffSide::Disk`) is always the file on disk.

Diff tab (M3-06, #126, `sprig-ui/src/diff_view.rs`):

- A tab kind of its own: `Tab.diff = Some(DiffTarget)`. A file can have a
  document tab and diff tabs at the same time; `find_path` and the file
  commands skip diff tabs. Read only: the view has no editor and writes
  nothing (F-11). The tab shows a compare icon (Lucide `git-compare`), the file name and
  a dim word for the target: "staged" (HEAD ↔ Index), "unstaged" (Index ↔
  Working Tree), "HEAD" (HEAD ↔ Working Tree), "disk" (Disk ↔ Editor: the
  working tree of Compare is named "Editor"). The versions show in the
  tooltip (with the path), the breadcrumb ("name (Old ↔ New)") and the
  header, so the tab stays short. The tab bar adds a
  folder detail only between tabs with the same title: documents with
  the same name, or diff tabs with the same name and target
  (`tab_bar_details`).
- Opens from the Git panel (§9.4) and from Git ▸ Compare with HEAD (the
  file of the active document tab, working tree ↔ HEAD), and from Compare
  in the disk-change bar (§8.3). A second open of the same file and target
  goes to the tab that is open. A new tab of a dirty file gets the buffer
  in `DiffView::new`, so its first load shows the buffer with no debounce.
- Layout: the `diff.layout` setting (`side_by_side` or `inline`) is the
  layout of a new tab. The two header buttons and the
  `ToggleDiffLayout` action (⌘E and View ▸ Toggle Diff Layout while a
  diff tab is active: key context `DiffTab` on the window, so also with
  the focus in the sidebar; a diff tab has no view modes) change only
  that tab; the top line stays at the top (`DiffModel::row_in`). The header button `file-text` opens the
  file.
- Sides: the working tree is the text of a dirty tab of the file (a
  `Rope` clone; the string is made on the background executor), else the
  disk. HEAD and index come from `GitBackend::blob`. A target with no git
  side (`DiffTarget::uses_git`: Compare) loads with no repository and
  ignores the git store. A missing side is
  empty (an untracked file, a deleted file). A side over `DIFF_MAX_MB`
  (20, the search limit) shows "too large"; a side with a NUL byte shows
  "binary"; equal sides show "No changes."; an empty file with no other
  version shows "New empty file." or "Empty file deleted."; a file
  outside a repository shows "No git repository."; when neither side has
  the file, the message names both sides and the likely cause: "This file
  is not in Index or in Working Tree. It was deleted, moved or renamed."
  (when the new side is the index: "It is not staged now.", #156 smoke
  10.1). The old diff stays until the new one is
  ready, so the view does not flash.
- Rows: one `uniform_list` with a fixed row height (`DIFF_LINE_HEIGHT_EM`
  of the editor font), no wrap. Old and new line numbers (two columns
  inline, one per side side by side). A tab shows as `DIFF_TAB_WIDTH`
  spaces; a line shows its first `DIFF_MAX_SHOWN_LINE_CHARS` chars.
  Horizontal scroll moves all text columns together, up to the end of
  the widest line, with a horizontal overlay scrollbar (gpui-base
  `ScrollbarHandle` on `TextScroll`; it shows while the text scrolls, as
  the vertical one). The widest line: the model keeps the
  `DIFF_WIDTH_SAMPLE_LINES` (16) lines with the most columns
  (`unicode-width`: CJK and emoji count two, tabs, the marker); the view
  lays them out with the text system and takes the widest, once per diff,
  font and size. The limit is computed from the width of the rows when
  they get their bounds (prepaint, before the rows are laid out), so a
  resize or a new diff uses the width of the same frame. Columns alone are not enough: CJK in a fallback font is
  about 1 em, two columns of SF Mono 1.2 em (300 chars overshot by about
  840 pt). The scroll is clamped again after a layout change, a new diff,
  a zoom or a new width. Colors: the `diff.*` theme keys.
- "No newline at end of file" marker on the last line of the side that has
  no final newline, only when that line is in a hunk (as git).
- Updates: an edit in a tab of the file diffs again after
  `DIFF_UPDATE_DEBOUNCE` (= `GUTTER_DIFF_DEBOUNCE`, 300 ms); a save, a
  dirty tab closed with no save and Save As at once. A watcher event for
  the file (no dirty tab, or always for a `Disk` side), a new repository status (`Arc` compare) and
  `GitStoreEvent::BaseChanged` of the file's repository load again.
- Session: `TabSession.diff = {target, layout}` (optional, so version 1
  files still load). A Compare tab is not kept (`DiffTarget::in_session`):
  its right side is unsaved text, which the session does not keep. When it
  is the active tab, the next kept tab is the active one in the session,
  else the kept tab before it. A closed Compare tab does not go on the
  ⌘⇧T stack either. ⌘⇧T reopens a closed diff tab with its target and
  layout.

Measured scroll cost (P-4, `sprig-ui/examples/diff_timing.rs`, release,
the 5.1 MB text of §9.6 (100,000 lines, one change in 20), a window of
1,100 × 760 pt, a scroll of 60 rows per frame, so each frame shows only
new rows, 200 frames):

| Layout | Rows | Median frame | Worst frame |
| --- | --- | --- | --- |
| Side by side | 101,667 | 1.62 ms | 2.32 ms |
| Inline | 103,334 | 1.23 ms | 1.74 ms |

Goal: a frame under 8.3 ms (120 Hz). Open (read, diff on the background
executor, first frame, widest-line layout): 524 ms.

### 9.6 Gutter marks (G-4)

**[Decided] C-8** (spike S-03, issue #4, code and numbers in
`spikes/s03-gutter/`): use the public gutter decoration API of
gpui-base 0.12. No column next to `Input`, no vendored patch.

`GitGutter` (`sprig-ui/src/git_gutter.rs`, one per document view; the
window gives each view its `GitStore`). Only a view whose editor shows
has marks: Read mode makes no editor, and an editor that Read mode hides
reads no base and runs no diff; when it shows again, the base is read
and the text diffed.

Base (#125 Q1): the index blob (`:path`), or `HEAD:path` if the index does
not have the file, decoded with `sprig_document::decode` as the editor text
is. An untracked entry in the status reads no blob. A file that neither
has (an ignored file), a file in no repository, an untitled document and a
file over `large_files.plain_source_mb` (#125 Q2; the blob read stops at
that size, `GitError::TooLarge`) have no base: no collections, no strip.
The base is read when the editor gets a file, when the repository of the
file has a new status (`GitStore::file_status`, a new `Arc`), and on
`GitStoreEvent::BaseChanged`: a watch event for the index, `HEAD` or a
ref, a rescan, or window focus. The status has no blob ids and can stay
equal when the index changes (a file that stays `MM` after `git add -p`,
#138 review), so the git folder event is the trigger too. A new base
that is equal to the old one does not diff again. A failed read keeps
the marks and reads again at the next event. Only a change of
`large_files.plain_source_mb` reads the base again on a settings
change.

After a debounce (`GUTTER_DIFF_DEBOUNCE`, 300 ms) from a change, diff the
buffer snapshot against the base on the background executor. A new text,
a new file (load, reload, Save As) and a theme change diff at once. A
load or reload clears the old marks first: the editor cannot move them
over a text that `set_value` replaced. The result is a list of line ranges with `Added`, `Modified`,
`Deleted` (a replaced block is `Modified`; `Deleted` is an empty range at
the line below the removed lines): `LineDiff::gutter_marks` in
`sprig-diff` (§9.5); `Lines::byte_range` gives their byte ranges. Drop a result whose snapshot is older
than the buffer: each new text drops the waiting or running diff task, and
a result also checks the text version before it is set.

Drawing:

- `GitGutter` makes one `GutterDecorationCollection`
  (`EditorState::create_gutter_decorations_collection`) and one
  `OverviewRulerDecorationCollection` (scrollbar marks, left lane) when the
  first base of the file is read (just after the file opens, or when the
  repository status arrives). The strip (3 px, before the line numbers) is
  reserved while the collection exists, so text does not move when marks
  arrive or go (a stage). Another file in the same tab clears the marks
  and keeps the strip until its base is known. No base: the collections
  are disposed.
- After each diff, line ranges become UTF-8 byte ranges of the snapshot,
  `GutterDecoration::new(range).with_color(theme color)`, and one `set`
  with the whole list. A non-empty range marks every line it touches,
  with all soft-wrap rows; an empty range draws a pill on the line
  boundary (deleted lines).
- The editor moves the ranges with each edit, so marks stay on their lines
  until the next diff. Small errors (undo, Enter at the end of a marked
  line) last until that diff.
- Scrollbar marks: the editor merges only touching marks of one color, so
  many mixed marks make one quad each, each frame (5000 marks: 32 ms per
  frame). Bucket them to about `GUTTER_RULER_BUCKETS` (400) entries
  (strongest kind wins) before `set`: 0.45 ms per keystroke and frame.
- Hunk revert (G-14, #152): a click in the gutter of a marked line (the
  mark strip, the line numbers or the margin; not a fold icon, which
  folds) opens `HunkPopover` (`sprig-ui/src/hunk_popover.rs`) at the
  click. `EditorState::hit_test` gives the gutter column and the row, in
  a capture listener before the editor, so the editor still gets the
  click (the line is selected). The 3 px strip alone was too small to
  hit (owner, #162). The popover shows the base lines of the hunk, no colors, at most
  `HUNK_POPOVER_MAX_LINES` (20) then "N more lines", and Revert. Esc, a
  click outside it, an edit, a scroll, a mode change, a new file, or the
  editor losing the focus (`InputEvent::Blur`: the find bar, another tab)
  close it. Each popover has an id, so a click outside the old popover
  does not close a new one. Edit ▸ Revert Change at Cursor (`RevertHunk`) reverts the hunk at the
  cursor line; it is enabled in an editor that can change and has the
  strip. `GitGutter::hunk_at_line` finds the hunk: the hunk whose lines
  hold the line, else a `Deleted` hunk at that line or the line below it
  (its pill is on the boundary). It uses the hunks of the last diff when
  they are for the text and the base of now (a new base drops them); else
  (in the debounce, or before the diff of a new base) it diffs on the UI
  thread, so a revert never uses old byte ranges or old base lines. Revert is an edit of the buffer
  (#152 OQ-1): select the byte range of the hunk and `replace` it with
  the base lines, one undo step; the cursor goes to the start of the
  hunk. The tab becomes dirty, and nothing is written until the user
  saves (F-11, #152 OQ-2). The base and the editor text both have `"\n"`
  line endings (`sprig_document::decode`), so the save writes the
  reverted lines with the line ending of the file, also for an LF base of
  a CRLF file. A read-only document shows Revert disabled. Hunk staging
  (G-13) is v1.1.
- Not used: `LineDecorationProvider` (per-frame, rows not tracked across
  edits, square icons only).

Cost on 5 MB with 5000 marks: keystroke and frame 0.19 ms (gutter) and
0.45 ms (gutter + bucketed scrollbar), 0.16 ms with no marks. The spike's
line diff took 100–130 ms on the background executor.

In the app (#125, `cargo run --release -p sprig-ui --example
gutter_timing`, the spike's text: 100,000 lines, 5.1 MB, 5,000 marks, 399
scrollbar marks): the line diff takes 228 ms on the background executor
(lines that repeat, as in §9.5). One keystroke and one frame of the
document view in Source mode take 167–172 ms with the marks and 167–170 ms
with no git store, so the marks add less than the noise (about 0.5 ms;
3 runs). The keystroke alone takes 0.14 ms; the time is the frame of the
document view on a 5 MB text, with or without marks (a separate issue).

## 10. Git backend (sprig-git)

### 10.1 Trait

```rust
pub trait GitBackend: Send + Sync {
    fn discover(&self, path: &Path) -> Result<Option<RepoInfo>, GitError>;
    fn status(&self, repo: &RepoId) -> Result<RepoStatus, GitError>;
    fn blob(&self, repo: &RepoId, rev: BlobRev, path: &Path, max_bytes: u64)
        -> Result<Option<Vec<u8>>, GitError>;
    fn clear_discovered(&self) {}   // forget cached `discover` results

    // Local writes (M4-01, #146)
    fn stage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;
    fn unstage(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;
    fn discard(&self, repo: &RepoId, paths: &[PathBuf]) -> Result<(), GitError>;
    fn commit(&self, repo: &RepoId, message: &str, amend: bool) -> Result<(), GitError>;
    fn last_commit_message(&self, repo: &RepoId) -> Result<Option<String>, GitError>;
    fn branches(&self, repo: &RepoId) -> Result<Vec<Branch>, GitError>;
    fn create_branch(&self, repo: &RepoId, name: &str) -> Result<(), GitError>;
    fn switch_branch(&self, repo: &RepoId, name: &str, kind: BranchKind)
        -> Result<(), GitError>;
    fn delete_branch(&self, repo: &RepoId, name: &str, force: bool) -> Result<(), GitError>;

    // Remote (M4-02, #147)
    fn fetch(&self, repo: &RepoId, progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle) -> Result<(), GitError>;
    fn pull(&self, repo: &RepoId, progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle) -> Result<(), GitError>;
    fn push(&self, repo: &RepoId, progress: &mut dyn FnMut(GitProgress),
        cancel: &CancelHandle) -> Result<(), GitError>;
}
```

`blob` gives `GitError::TooLarge` for a file over `max_bytes`; the caller
sets the limit (for example from the large-file settings, §11.4), so a
large committed file is not read into memory. `discover` takes absolute
paths only (a relative path would be read against the folder of the app).

The methods are sync (#121 Q1): each one blocks until git answers, so the
caller runs it on the gpui background executor, as `sprig-search` does. No
async runtime, no `async_trait`, and the trait stays `dyn`-compatible.

M3 has the read methods only (#121 Q2). M4-01 (#146) adds the local
write methods above and the write queue (§10.3); M4-02 (#147) adds
`fetch`, `pull` and `push` (with progress and cancel); M4-06 (#151) adds
`abort_merge` and `abort_rebase` (`git merge --abort`, `git rebase
--abort`, through the write queue) and `RepoStatus::operation`, the merge
or rebase in progress (from `MERGE_HEAD`, `rebase-merge/` and
`rebase-apply/` in the git folder, §9.4).

- Remote methods (#147): `fetch` (git chooses the remote; the user's
  `fetch.prune` applies), `pull` (the user's `pull.rebase` and `pull.ff`
  choose merge or rebase) and `push` of the current branch. A branch with
  no upstream is pushed with `-u` to `branch.<name>.pushRemote`, else
  `remote.pushDefault`, else the only remote, else `origin`; with none,
  `Refusal::NoPushRemote` with the remote names (OQ-2). No force push
  (OQ-3). `progress` (a callback, OQ-1) gets each stderr line on the
  calling thread as `GitProgress::Phase { name, remote, percent, done }`
  or `GitProgress::Text`; the caller forwards it to the UI and keeps the
  last value per frame; if it panics, git is killed and reaped, then the
  panic goes on. `CancelHandle::cancel` (from another thread) stops the
  command: `GitError::Cancelled`. A call that waits in the write queue
  sees the cancel only when its turn comes (after the earlier write
  ends). No timeout: a large fetch can take long, and the user can
  cancel.

- Paths of `stage`, `unstage`, `discard` are relative to the root, with no
  `.` or `..` parts (else `GitError::Path`). An empty list runs nothing
  (`git reset` with no paths would unstage all files). For a staged rename
  the caller gives both paths. `discard` is for tracked files only:
  untracked files go to the Trash in the UI (M4-03).
- `branches`: local branches, then remote-tracking ones, each newest
  commit first; no symbolic refs (`origin/HEAD`). `Branch` has the short
  name (`main`, `origin/main`), the kind (`BranchKind::Local` or
  `Remote`), the commit, the upstream of a local branch, the committer
  date (Unix seconds) and whether it is the current branch.
- `create_branch` makes the branch at `HEAD` and switches to it.
  `switch_branch` with `BranchKind::Remote` makes a local branch that
  tracks the remote one (`git switch --track`). `delete_branch` without
  `force` refuses a branch that is not merged.
- `last_commit_message` (for amend) is a read: no queue. `None` before the
  first commit.
- Errors: `GitError::Refused { command, reason, message }` for the known
  cases that the UI explains with a hint (#146 OQ-2); `reason` is a
  `Refusal`: `Locked` (a lock file such as `index.lock` exists),
  `NothingToCommit`, `NothingToAmend`, `EmptyMessage`, `NoIdentity`,
  `HookFailed`, `LocalChanges` (a switch would overwrite them),
  `NotMerged`, `BranchExists`, `InvalidName`; for remote commands (#147)
  `AuthFailed`, `HostKeyUnknown` (not for a changed host key: that is
  `Failed` with ssh's warning, so the UI gives no "accept the key" hint),
  `RemoteNotFound`, `PushRejected` (only "non-fast-forward" and "fetch
  first": "pull first"), `Conflicts` (the pull stopped in a merge or rebase),
  `Diverged` (no `pull.rebase`, or `pull.ff=only`), `NoUpstream`,
  `NoPushRemote`, and `Locked` and `LocalChanges` for a pull too.
  `message` is git's text (stderr, then stdout; for a remote command the
  stderr lines that are not progress). Other failures stay `GitError::Failed` with git's
  text. `GitError::Cancelled`: the write did not run (its window closed
  first).
- `FakeGitBackend`: the write methods change the status in memory as git
  does in the usual cases, record each call (`write_calls`, `WriteCall`),
  and fail the next write with a given error (`fail_next_write`). Branches
  and the last message are set by the test (`set_branches`,
  `set_last_commit_message`); the fake has no merge state, so tests get
  `NotMerged` with `fail_next_write`. Remote calls (`WriteCall::Fetch`,
  `Pull`, `Push`) send the progress of `set_remote_script`, then set its
  status. As the real backend: a cancel before the call gives `Cancelled`
  and records no call; a cancel from the progress callback gives it before
  the next line, not after the last one. `fail_next_write` fails them too.

`RepoId` is the work tree root as git gives it (`--show-toplevel`:
symbolic links resolved, for example `/private/var/...` for `/var/...`).
`RepoStatus` holds the branch (commit id, or none before the first commit;
branch name or detached; upstream with ahead/behind, or no counts when the
upstream branch is gone) and the entries in git order: tracked entries in
path order, then untracked ones.

`CliGitBackend` is the v1.0 implementation. `FakeGitBackend` (in
`sprig-test-support`) holds repositories, status and blobs in memory for UI
tests, and counts the calls. A `gix` backend for reads can come later if
profiling shows a need (PRD §5).

### 10.2 Finding git

- macOS GUI apps get a short `PATH`. At startup, on the background
  executor, run the login shell once (`$SHELL -l -c 'command -v git'`) with
  a 2 s timeout (`LOGIN_SHELL_TIMEOUT`). The shell writes to a temp file,
  not a pipe, and the app waits for the shell process to end: a background
  job that the profile starts would keep a pipe open. The last output line
  that is an absolute path counts (profile scripts can print other lines;
  an alias is not a path). csh and tcsh are skipped (log line): tcsh takes
  `-l` only as its only flag, and csh has no `command -v`. Then also try `/opt/homebrew/bin/git`, `/usr/local/bin/git`.
- For `/usr/bin/git` (also when the login shell gives it): first run
  `xcode-select -p`. If it fails, the Command Line Tools are not installed;
  do not run `/usr/bin/git` (it opens the Apple install dialog).
- Run `git --version` on each candidate in that order. The first git of
  2.30 or later (`MIN_GIT_VERSION`, R-5) wins; an older one is skipped for
  a later candidate. If all are older, git features are off with "too old"
  and the first one found.
- The setting `git.path` overrides all of this, with no fallback: a
  `git.path` that does not run or is too old turns git features off with
  that reason.
- Git features off (`GitUnavailable`: not found, no Command Line Tools,
  bad `git.path`, too old): the Git panel (M3-04) shows the reason and the
  `git.path` setting (#121 Q3). No alert at start-up; the log has each
  candidate.

### 10.3 Running commands

- Every command: `git -C <repo>` with `--no-pager`, `-c color.ui=false`,
  `-c core.quotepath=false`, env `LC_ALL=C`, `GIT_TERMINAL_PROMPT=0`.
  Read commands also set `GIT_OPTIONAL_LOCKS=0`, so status does not fight
  with the user's terminal for `index.lock`.
- Remove the variables that choose a repository, an index or an object
  store, or pass config from a parent git (`REPO_LOCAL_ENV`: `git rev-parse
  --local-env-vars` of git 2.30 to 2.56, for example `GIT_DIR`,
  `GIT_INDEX_FILE`, `GIT_CONFIG_PARAMETERS`). git sets them for hooks and
  aliases; if the app starts from one, they would win over `-C <repo>`.
- Inherit the rest of the environment. macOS gives GUI apps
  `SSH_AUTH_SOCK`, so the SSH agent works. HTTPS uses the user's
  credential helper (G-18). There are no interactive prompts in v1.0; an
  auth error shows the git message and a hint.
- Status: `git status --porcelain=v2 --branch -z --untracked-files=all`.
  The parser reads branch, upstream, ahead/behind, and entries (ordinary,
  renamed, unmerged, untracked, ignored). (G-2, G-3) A rename can be in
  the index (`R.`) or in the work tree (`.R`: a file added with
  `git add -N`, git 2.18+). Unknown header lines are skipped.
- Blobs: one long-lived `git cat-file --batch` process per repository for
  `HEAD:path` and `:0:path` (index, stage 0; `:0:` so that a path like
  `1:x` is not read as a stage). This is much faster than one process per
  blob. Restart it if it dies. `cat-file` reads the index once and keeps
  it (`HEAD` it reads again for each name, checked in a test), so the
  backend records the index file (inode, time, size; from `rev-parse
  --git-path index`) when the process starts, and starts a new process
  before an index read when the index changed. A name with no file, a
  folder or a submodule gives `None`. Paths must be relative to the root,
  with no `..` and no line break.
- Diff: we do not parse `git diff` output. We get both blobs and diff them
  in `sprig-diff`. This gives one code path for the diff view, the gutter
  and dirty buffers.
- Write commands (#146): no `GIT_OPTIONAL_LOCKS=0` (a write takes the
  locks it needs); `GIT_LITERAL_PATHSPECS=1`, so a file named `*.md` or
  `:(glob)x` is a name, not a pattern; `GIT_EDITOR=:`, so no command waits
  for an editor; stdin is empty, except the paths and the commit message.
  - Stage: `git add`; unstage: `git reset -q` (works also before the
    first commit, where `git restore --staged` has no `HEAD`); discard:
    `git restore --worktree`. Each one reads its paths from stdin
    (`--pathspec-from-file=- --pathspec-file-nul`, git 2.26+): no limit on
    the number of paths, any byte in a path.
  - Commit: `git commit -F -` (the message on stdin, as typed; the user's
    `commit.cleanup` applies, so `#` lines stay), `--amend` when asked.
    git runs the hooks and signs as the user's config says.
  - `last_commit_message`: `git rev-parse -q --verify HEAD^{commit}`
    (fails with no output before the first commit), then `git log -1
    --no-show-signature --encoding=UTF-8 --pretty=format:%B HEAD --`: no
    signature lines with `log.showSignature`, and UTF-8 with any
    `i18n.logOutputEncoding`, as amend saves this text (#154 review).
  - Branches: `git for-each-ref --sort=-committerdate` on `refs/heads` and
    `refs/remotes`, fields split by `%00` (a ref name has no NUL and no
    line break). `git switch <name>`, `git switch --track <remote>/<name>`,
    `git switch -c <name>`, `git branch -d` / `-D`. A name that is empty or
    starts with `-` is refused before git runs (`Refusal::InvalidName`);
    git checks the other rules.
  - Known errors are read from git's English text (`LC_ALL=C`), with parts
    that are the same from git 2.30 to the latest git (`write.rs`
    `REFUSALS`). Each reason is looked for only in the output of the
    commands that can give it. `git commit` that ends with exit status 1
    stopped for a reason of its own: a stderr line that is exactly
    "Aborting commit due to empty commit message." is `EmptyMessage`,
    "nothing to commit" (and the like) in stdout is `NothingToCommit`, else
    a hook failed (git writes no text of its own then): `HookFailed`, with
    the hook's output as the message. So the text of a hook never gives
    another reason (#154 review). The fatal errors of `commit` (`Locked`,
    `NoIdentity`, `NothingToAmend`) end with status 128.
- Write commands go through a per-repository queue (`WriteQueue`): one at
  a time, in the order they came (tickets), also from two windows. The
  last write of a repository removes its line, so the queue holds only
  repositories with writes. A write must not start another write of the
  same repository (it would wait for itself). Reads
  do not wait for it and run in parallel with each other and with a
  write. The window keeps its own order too (`GitStore::write`, §9.4).
- Remote commands (#147, G-17, G-18): `git fetch --progress`, `git pull
  --progress --no-edit` (the user's `pull.rebase` and `pull.ff` apply; a
  merge commit gets git's message), `git push --progress` (first push of a
  branch with no upstream: `git push --progress -u <remote> HEAD`, remote
  as in §10.1; the push reads `symbolic-ref -q HEAD`, `config --get
  branch.<name>.merge`, `branch.<name>.pushRemote`, `remote.pushDefault`
  and `git remote` first). They have the environment of write commands,
  go through the write queue (a pull changes the index and the work tree;
  a local write waits for a running fetch or push, which the user can
  cancel), and stdin is empty.
  - Progress: stderr is read on the calling thread, cut into lines at `\r`
    and `\n` (`progress.rs`). A line "<phase>: <n>% (<a>/<b>)[, ...][,
    done.]" or "<phase>: <n>[, done.]", with or without "remote: " (and
    the spaces or `ESC[K` that git adds after a remote line), is a phase;
    other lines are text; ", completed with N local objects." also ends a
    phase. A line longer than `MAX_LINE_BYTES` (64 KiB) is cut. stdout is
    read on a second thread. The text lines and stdout are the error
    message (no progress lines in it). If the callback panics, the backend
    sends `SIGKILL` to the group before it waits for the stdout thread.
  - Cancel (`CancelHandle`): the command runs in a process group of its
    own (`process_group(0)`), so cancel reaches git and what it started
    (`ssh`, credential helpers, hooks): `SIGTERM` to the group, so git
    removes its lock files, then `SIGKILL` after `CANCEL_GRACE` (2 s) if
    the group is still there (checked and sent under the handle's lock).
    A cancel before the start keeps the command
    from starting. The backend waits for git with `waitid(WNOWAIT)` (not
    reaped yet, so its id cannot go to another process), tells the handle
    that the command ended, then reaps it: a late cancel never signals
    another process. `rustix` (`process` feature; already in the tree
    through `tempfile`) gives the signal and the wait with no `unsafe`.
  - Auth: the user's setup (`SSH_AUTH_SOCK`, credential helpers,
    `core.sshCommand`, askpass programs) is inherited. With
    `GIT_TERMINAL_PROMPT=0` and empty stdin, git never waits for a user
    name or password: it fails at once (`AuthFailed`). An app started
    from the Dock or Finder has no terminal, so ssh cannot ask either
    (unknown host key: `HostKeyUnknown`). Known limit: an app started from
    a terminal (development) gives ssh that terminal; as the process group
    is not in front, an ssh prompt stops it until the user cancels.
  - Known errors are read from git's and ssh's English text, per command
    (`remote.rs` `REMOTE_REFUSALS`), as for the local writes;
    `Conflicts` also from stdout ("CONFLICT ("). A pre-push hook cannot
    give `Conflicts`, a fetch cannot give `PushRejected`. Lines that start
    with "remote: " (server text, such as a hook's) are not read for a
    reason. ssh's "REMOTE HOST IDENTIFICATION HAS CHANGED" gives no reason
    (#155 review).
- Discard (G-14) after confirm: tracked file → `git restore --worktree`
  (back to the index; a staged change stays staged); untracked file →
  move to Trash, not delete (M4-03, §9.4). The UI asks first.

### 10.4 Repository discovery (G-1)

`git rev-parse --show-toplevel --absolute-git-dir` for each workspace root
and for each open file outside a workspace (a file: its folder). Cache by
folder; `CliGitBackend::clear_discovered` empties the cache (for example
when a `.git` folder is made or deleted). A folder in no work tree (outside
all repositories, in a `.git` folder, a bare repository) gives `None`;
other `rev-parse` errors (for example an unsafe owner) are errors. Support
many repositories in one window (nested repos and submodules show as
separate repos). In the status of the outer repository, a nested repository
is one untracked entry (`inner/`) and a submodule is one entry with its
submodule state.

## 11. Performance approach (PRD §8.1)

### 11.1 Threads

- UI thread: input, layout, paint. No file I/O, no process spawn, no parse.
- Background executor: everything else. Results go back with
  `cx.spawn` / `update`.
- Work that a new change makes old is cancelled (drop the task) or its
  result is dropped by version check.

### 11.2 Start time (P-1)

- Show the window first, then restore the session. Load file text and tree
  roots in parallel on the background executor.
- Load the theme and settings synchronously (small files), so the first
  frame has the right colors.
- Find git and build the file index after the first frame.
- The log has a `first frame` line with the time from the start of `main`.
  Spot check (#56, release, Apple silicon): a 10-tab session gives the
  first frame in 386–412 ms after a warm start, the same as no session
  (386–389 ms). The first start of a new binary took 817 ms (macOS
  checks the binary on its first run).
- The file tree state (#88) restores after the first frame: its folders
  are read on the background executor, at most `MAX_RESTORED_FOLDERS`.

### 11.3 Frame time (P-2, P-4, P-8)

- Virtual lists everywhere: preview (`list`), diff (`uniform_list`), tree
  and search results (`uniform_list`).
- Cache heavy results by content hash (code fence highlight, images,
  diffs).
- No timers that redraw when nothing changes (P-8). gpui draws only on
  demand: on macOS 14+ the `CADisplayLink` pauses when no frame is needed
  (spike S-08: 0 frames/s idle). The only idle wake source in `Input` is
  the cursor blink: the default (500 ms, never stops, also when the window
  is not active) draws 2 frames/s, 1.3–1.7% CPU with a 1 MB file. At
  start-up set `Theme::cursor_blink` to
  `CursorBlink::default().with_idle_timeout(5 s)` (C-12): idle CPU then
  0.01%, 0 frames/s, in all cases (focused, unfocused, not active,
  hidden, minimized, blurred backdrop).
- "Idle" notice (#174, `sprig-ui/src/idle.rs`): while the cursor of the
  editor does not blink, the status bar shows "Idle" (first on the right,
  `warning` color, tooltip with the timeout), so that a stopped cursor
  does not look like a bug. Only when the editor shows and has the focus
  in the active window. The blink state is private in gpui-base
  (`BlinkCursor` is `pub(crate)`), so `EditorIdle` keeps a copy: it starts
  its time again on the events that start the blink again (a keystroke in
  the focused editor, also one that a key binding takes; a mouse-down in
  the editor; an edit; a cursor move; the editor focus, also
  `EditorState::focus` on a focused editor; a window activation; a
  `set_value`, which sends no event), and it stops on blur. As gpui-base,
  only the focus and a window activation arm it: other input while the
  editor has no focus starts no timer. Its time is the idle timeout of `Theme::cursor_blink`
  (`CURSOR_BLINK_IDLE_TIMEOUT`, the same value as the blink). One timer
  that runs once: when "Idle" shows, nothing runs (P-8).
- Status bar warning notices ("Unsaved changes", "Read-only", the
  large-file notice, the session notice, settings warnings) use one
  helper, `status_warning`, for the theme `warning` color (#174). A
  settings error uses `danger`.
- Our own code follows the same rule: no repeating timers, event-driven
  file watcher, animations stop when done. The Search panel takes results
  every `SEARCH_RESULTS_INTERVAL` only while a search runs (§8.4).
- Measured after a search ends (M2-05, #109): release build, `mdn/content`
  (§8.4), 15 s after the start, then 60 s with `top -stats
  cpu,idlew,power`, and the frames counted with a log line in the root
  `render` (a local build only). No search, `WebAssembly` and `browser`:
  0.0% CPU, power 0.0, 0 frames in the 60 s. Idle wakeups: 1 with no
  search, 23–43 after a search (the M1 check had 28–42); they cause no
  frame and no CPU use.
- Frame rate counter (#140, `sprig-ui/src/frame_rate.rs`): a status bar
  item, last on the right, for example "120 fps · 4.1 ms": the frames
  that the window drew in the last second (`FRAME_RATE_WINDOW`) and the
  slowest of them. Off by default (`ui.show_fps`, View ▸ Show Frame Rate
  with a checkmark); each window has its own counter, and a window with
  the counter off has no counter object.
  - It counts frames, it does not ask for them. The item has a paint
    callback (a `canvas`). gpui draws all views that are not cached on
    each frame, and no view above the status bar is cached, so the
    callback runs once for each frame that the window draws (checked in a
    spike on #140: one paint per draw, also when only the editor, a
    cached view, changed). A frame that gpui shows again with no new draw
    has no new content and is not counted.
  - Frame time: from the start of the render of `WorkspaceView` (just
    below the window's `Root`) to the paint of the counter. This is the
    UI thread time of the frame; GPU time and the deferred draws (menus,
    tooltips) are not in it.
  - When drawing stops, one timer at `FRAME_RATE_WINDOW` after the last
    frame draws the window once more, so the counter shows "0 fps". That
    frame is not counted and starts no timer, so an idle window stays at
    0 frames/s (P-8). While frames come, the same timer waits again; it
    never runs when the window is idle.
  - Measured (release): scroll frames of `diff_timing` and keystroke
    frames of `gutter_timing` are the same with the counter on and off
    (differences of ±0.03 ms median, in the noise; both examples run each
    case with the counter off and on). Idle app, the §11.3 method (15 s
    after the start, then 60 s of `top`, frames counted with a local log
    line), a 1 MB file: counter off and on both 0.0% CPU, power 0.0,
    0 frames in the 60 s. With the counter on, the app drew 1 more frame
    at the start: the "0 fps" frame of the timer.
- Closed risk: on macOS 13 gpui uses `CVDisplayLink`, which ticks while
  the window is visible (frames are skipped, but the app wakes each
  refresh). The minimum is macOS 14 (#60), where gpui uses
  `CADisplayLink`, so this does not apply.

### 11.4 Large files (P-3)

Two limits, settings in the `large_files` group (§12.2), in MB (1 MB =
1,048,576 bytes), range 1–100. A file over a limit keeps all other
features. The limits are independent.

- Over `large_files.preview_on_save_mb` (default 5): the file opens in
  Source mode (E-1a), with a notice in the status bar. The user can still
  switch to Read or Split. Then the preview updates only on save or by
  View ▸ Refresh Preview (⌘R); ⌘R is enabled only in this state. Git
  gutter off.
- Over `large_files.plain_source_mb` (default 10): the editor shows block
  styles only, no inline styles; the notice says so. With
  `editor.markdown_highlighting` off, this limit does nothing for Markdown.
  A code file (F-3) shows no colors over it, with its own notice; it has no
  preview, so `preview_on_save_mb` gives it no notice.

How it works (M1-04):

- The limits compare the size of the text in bytes (with `"\n"` line
  endings, C-7), not the file on disk. They apply to the text as it is now:
  an edit that takes the text over or under a limit changes the behavior,
  and so does a new setting.
- Source mode on open applies to a file that opens in a new tab. A reopened
  tab (⌘⇧T) keeps its own mode, and so does a reload. Opening a file does
  not move the focus (the file tree keeps it), as for other files.
- In Source mode the preview does not update after an edit, as for other
  files (E-1a). For a large file, the parse after an edit does not run at
  all: the preview and the word count keep the last parse until a save or
  ⌘R. A save with no change runs no parse.
- The status bar notice (`large-file`) names the limits that apply: the
  preview limit, the plain source limit, or both.
- The editor highlighter checks `plain_source_mb` at each paint, against
  the size of its tree's text: the block parse still runs, only the inline
  pass stops.
- The git gutter does not exist yet (M1). When it comes, it must be off
  over `preview_on_save_mb`.
- A file that opens in Source mode and is over `preview_on_save_mb` is
  not parsed in the load (#74): it shows first, then the parse runs on the
  background executor. Its result goes to the word count, and to the
  preview when the preview shows. Until that parse ends, the status bar
  shows no word count (not "0 words", #133). An edit before that parse
  ends drops the parse, so no word count shows until save or ⌘R: a count
  then would be for old text. A load that opens in Read or
  Split mode (a reopened tab, a reload) still parses.
- A load that runs for longer than `LOADING_INDICATOR_DELAY` (150 ms)
  shows a spinner and "Loading…" over the document pane, a spinner in its
  tab, and "Loading…" in the status bar (#74). A shorter load shows
  nothing, so small files do not flash. While a shorter load runs, the
  status bar keeps the values of the tab that it showed before (word
  count, line ending, encoding, cursor and the others), so it changes
  once, when the file shows (#133). A first tab, with no values before,
  shows its values when they are there. The spinner icon is
  `LoaderCircle` (`LOADING_ICON`): the default icon has 8 equal rays, so
  its turn is hard to see. The tab shows the name of the file that loads
  from the start of the load. When the load ends, one frame shows the
  indicator without its spinners, and the file shows in the next frame:
  the first editor layout of a large file stops all drawing for a short
  time, and a spinner that stops looks like a hang.
- A large file (over `preview_on_save_mb`) has no soft wrap, whatever the
  `editor.soft_wrap` setting is. The wrap of all its lines runs in the
  first editor layout and stops all drawing (#74; 10 MB: 139 → 67 ms,
  60 MB: 500 → 98 ms, release build). Soft wrap goes off before the new
  text goes into the editor, because a change of soft wrap wraps the text
  that is there at once.

Measured in #49 (release build, M-class Mac,
`crates/sprig-ui/examples/preview_timing.rs`): the preview parse after
each edit takes about 17 ms per MB for normal text and 55 ms per MB for
the dense fixture corpus, so at 5 MB 90–340 ms. The first preview frame
blocked the UI thread while all blocks were measured: 55–70 ms at 5 MB for
normal text, 0.4–0.8 s for dense text. Since #67 only the visible blocks
are measured over 3,000 blocks: the first frame is under 1 ms at 1–20 MB,
an edit frame 1–2.5 ms (`SPRIG_MEASURE_ALL=1` gives the old numbers).
The load of a 10 MB file (read, decode) takes about 10 ms in a release
build and 0.2 s in a debug build; with the preview parse it took 0.2–0.6 s
and 1.4–3.6 s (#74).

### 11.5 Measure

- `criterion` benchmarks: parse 100 KB and 1 MB, block model build, token
  pass, diff of 1 MB with 1% changes, git status parse of 100,000 entries,
  search in a 10,000-file fixture (`sprig-search/benches/search.rs`, §8.4).
- `tracing` spans with timing on key paths (open, parse, save, status).
  In dev builds, export to Instruments with signposts.
- Typing latency (P-2): a dev-only overlay that logs key event time to
  frame present time; check by hand on an M1 before each release.

## 12. Themes and settings

### 12.1 Theme model (sprig-theme)

```rust
pub struct Theme {
    pub name: String, pub appearance: Appearance,   // Light | Dark
    pub ui: BTreeMap<String, Color>,          // gpui-component `colors` keys
    pub editor: BTreeMap<String, Color>,      // gpui-component `highlight` keys
    pub syntax: BTreeMap<String, TokenStyle>, // code highlight capture names
    markdown: BTreeMap<MdToken, TokenStyle>,  // A-3a; read with markdown(token)
    diff: BTreeMap<DiffColor, Color>,         // added, removed, word marks, filler
    git: BTreeMap<GitColor, Color>,           // badges, gutter marks
}
pub struct TokenStyle {
    pub fg: Option<Color>, pub bg: Option<Color>,
    pub weight: Option<u16>, pub italic: Option<bool>,
    pub underline: Option<bool>, pub strikethrough: Option<bool>,
}
```

- No gpui types: `Color` is 8-bit RGBA. `sprig-ui` converts (`hsla`,
  `highlight_style`). `MdToken`, `DiffColor` and `GitColor` are enums with
  one file key each; `sprig-highlight` (M1) uses `MdToken` from here.
- File format: a gpui-component theme set (`{ "name", "themes": [...] }`).
  Each theme has `name`, `mode`, `colors` and `highlight` (gpui-component
  keys) and our own `"sprigphora"` object with `markdown`, `diff` and `git`.
  gpui-component ignores `"sprigphora"`, so the file also loads there.
  Colors are hex (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`). A token style has
  the gpui-component (Zed) names `color`, `font_style`, `font_weight`, plus
  `background_color`, `underline`, `strikethrough`. Font keys are ignored:
  fonts come from the settings (§12.2).
- Built-in themes (A-1) are JSON files in `assets/themes/`, embedded with
  `include_str!`. They use the same loader that user themes will use in
  v1.1 (A-3), so the file format gets tested from day one.
- Missing keys fall back to the base light or dark theme (A-5 is v1.1, but
  the fallback code is needed for the built-ins anyway). The built-ins are
  the base themes, so they must set every key of the key lists
  (`UI_COLOR_KEYS`, `EDITOR_COLOR_KEYS`, `SYNTAX_KEYS` and the enums).
  Unknown `"sprigphora"` keys give warnings; a bad color, a font weight
  outside 100–900 or bad JSON is an error.
- gpui-component key names: its own default theme uses 5 old `colors` names
  that it ignores (for example `drag_border` for `drag.border`) and
  `comment.doc` for `comment_doc`. Our files use the names it reads; a test
  reads our files back through gpui-component to check every key. Without
  its `tree-sitter` feature (M0), gpui-component has a stub highlight style
  that does not read the `editor.*` and status keys. M1-04 (#49) turns
  the feature on (with the YAML and TOML grammars, for front matter).
- Apply: `ThemeStore` (a gpui global in `sprig-ui`) holds Default Light and
  Default Dark. It puts both into the gpui-component theme global as its
  light and dark configs, calls `Theme::change` for the active mode (which
  refreshes all windows), then puts the settings fonts back
  (`apply_to_theme`). The editor highlighter and the preview read token
  styles from `ThemeStore::theme`.
- Appearance (A-2): light, dark, or follow macOS (`"system"`). Light and
  dark also set the app appearance (`App::set_window_appearance`), so the
  window frame matches; "system" clears it. Each workspace window observes
  its appearance (`observe_window_appearance`) and tells the store; the
  store uses it only with "system". In v1.0, "follow macOS" always uses
  Default Light and Default Dark (the picker of A-2a is v1.1).

### 12.2 Settings (sprig-settings)

- File: `~/Library/Application Support/Sprigphora/settings.json`. JSON with
  `//` and `/* */` comments and trailing commas. A pass replaces comments
  and trailing commas with spaces (lines and columns stay), then
  `serde_json` parses the text, so errors have the line and column of the
  user's file.
- Groups are nested objects with `snake_case` keys
  (`"editor": { "font_size": 14 }`).
- Typed struct with `serde` defaults for every field. A missing or empty
  file (or one with only comments) gives the defaults. Unknown keys: warn,
  do not fail (`serde_ignored`). Bad values (wrong type, out of range) are
  errors with line and column.
- Keys and defaults. All defaults are named constants in `sprig-settings`,
  and only there. Themes (§12.1) do not hold fonts; views read them from
  the settings.

  | Key | Default |
  | --- | --- |
  | `appearance` | `"system"` (`"light"`, `"dark"`, `"system"`) |
  | `ui.font_family`, `ui.font_size` | `"system"` (the macOS system font), 13 |
  | `ui.mode_switch` | `"icons"` (`"icons"`: the mode name is in the tooltip; `"icons_and_labels"`). Title bar mode switch, §9.3. |
  | `ui.show_fps` | `false`. The frame rate counter in the status bar (§11.3, #140). The start value of each window; View ▸ Show Frame Rate turns it on or off in one window, and a change of the setting applies to all windows. |
  | `ui.show_zoom` | `true`. The zoom item of the status bar, when the zoom is not 100 % (E-12, POL-06). A change applies to all windows. |
  | `ui.show_word_count` | `true`. The word count / file size item of the status bar (POL-06). A change applies to all windows. |
  | `ui.word_count_item` | `"words"` (`"size"`). What the word count / file size item of a Markdown file shows in a new window. A click changes it in one window only (not written, F-11); a change of the setting applies to all windows. |
  | `view.open_file_mode` | `"read"` (`"split_vertical"`, `"split_horizontal"`, `"source"`). Mode of a Markdown file that opens in a new tab (PRD §7.4, #58 Q2). F-3 files and large files open in Source mode. Was `view.default_mode` before #172; the old key is not read (unknown-key warning). |
  | `view.new_file_mode` | `"split_vertical"` (`"split_horizontal"`, `"source"`). Mode of a new untitled file (⌘N, #172). No `"read"`: a new file must show the editor, so `"read"` is a bad value (K-2). |
  | `editor.font_family`, `editor.font_size` | `"system"` (the macOS system monospaced font, SF Mono; #173), 14 |
  | `editor.soft_wrap`, `editor.line_numbers` | `true`, `true` |
  | `editor.scroll_sync` | `true` (E-3: split mode scroll sync) |
  | `editor.markdown_highlighting` | `true` (M-7). `false`: plain text in one color, in all modes. |
  | `preview.font_family`, `preview.font_size` | `"system"`, 16 |
  | `preview.content_width` | 10000, the largest value (points): the content fills the pane. A smaller value makes a centered column. |
  | `preview.block_remote_images` | `false` (M-5). `true`: no request to any image server; a placeholder shows. §9.1. |
  | `large_files.preview_on_save_mb`, `large_files.plain_source_mb` | 5, 10 (MB, range 1–100). §11.4. |
  | `files.open_outside_workspace` | `"tab"` (`"parent_folder"`). A file that no open workspace holds: a tab only, or its parent folder as a workspace first. §12.5, #89. |
  | `git.path` | `null` (the app finds git), or the path of a git program. §10.2, #121. |

- Apply: `SettingsStore` (a gpui global in `sprig-ui`) holds the last good
  settings and the current problem. It puts the UI font into the
  gpui-component theme (window font, rem size) and the editor font into
  the theme mono font. A theme change (M0-10) must apply them again.
- Fonts that are not installed: after start-up, the store lists the
  installed families on the background executor (about 0.2 s, so not
  before the first frame), then checks each family. Until then gpui uses
  its own fallback for a missing family. A missing family falls back: editor to Menlo (on every
  Mac), UI and preview to the system font. A missing family that the
  user chose gives a warning.
- `"system"` (#173): the UI and the preview get the system font
  (`.SystemUIFont`, SF Pro); the editor gets the system monospaced font
  (`.AppleSystemUIFontMonospaced`, SF Mono), so editor columns align. Code
  in the preview and the diff view use the editor font, so they get it too. Both
  are on every Mac but not in the list of installed families, so the
  check counts them as installed. The editor default was `"SF Mono"`: that
  name loads only when the user installed the font (from Apple's
  developer site), so most Macs showed Menlo.
- K-1 (M1-13, #58): `settings.json` is a normal file in a normal tab, with
  no special case in the view. ⌘, opens it through the normal open path
  (`app::open_paths`): in the front window, as a loose tab when no
  workspace holds it. It is a JSON file, so the F-3 path shows it (Source
  mode only, JSON colors, §7.3).
- Apply: `SettingsStore::reload` reads the file on the background
  executor and applies it if the text changed. Two things call it:
  - our save of the file: `DocumentEvent::Saved` of any tab whose path is
    the settings file (`SettingsStore::is_settings_file`), at once;
  - the watch of the store: one non-recursive watch of the folder of the
    file (`SettingsStore::watch`), so a change by another app applies
    also when no tab shows the file. Events of other files in the folder
    (`session.json`) are skipped; a `Rescan` reads the file. The watch
    starts when the app sets its watcher, or after ⌘, made the folder.
  The M0 path (read the file when a window becomes active, and the
  `FileOpener` global) is gone.
- If the file does not exist when the user presses ⌘,, the app makes it
  with a short comment header and `{}`. The user asked for it, so this is
  not a passive edit. Apart from this, the app never writes to
  `settings.json` (F-11 also covers this file).
- K-2: on error, keep the last good settings (at start-up: the defaults)
  and show the error with the line and column in the status bar. A click
  on it opens the file. Unknown keys show as a warning there.
- "Default Settings" (app menu) writes all keys with their defaults and a
  comment for each to `~/Library/Caches/Sprigphora/default-settings.json`,
  makes it read-only and opens it in a tab, as ⌘, does. The tab is
  read-only through a generic rule, not a special case: a file with no
  write permission loads read-only (`ReadOnlyReason::NoWritePermission`,
  `sprig_document::load`), and the status bar shows "Read-only" for any
  read-only document. A test checks that this text gives exactly the
  defaults and has all keys.

### 12.3 Session state (F-9)

- File: `~/Library/Application Support/Sprigphora/session.json`. This is
  app state, not user text, so the app writes it. The model, read and
  atomic write are in `sprig-workspace` (`session.rs`, no gpui).
- Content: a format `version`; windows in the order they opened (frame
  and state: normal, maximized, full screen; workspace root; sidebar
  shown; sidebar panel; zoom; scroll sync; file tree state, §8.1), the
  active window, tabs with a file (path,
  mode, both split layouts, cursor or selection as byte
  offsets, editor scroll, preview top block and offset), the active tab,
  the view states of closed tabs (`view_states`, at most
  `MAX_VIEW_STATES`, POL-07; a value of the wrong type gives an empty
  list), the recent lists (F-7), and the state of closed workspace windows (see
  below). Untitled tabs are not kept.
- Read: once at start, before the first window (a small file, as the
  settings; the windows need their frames). A missing file is the first
  start. A bad file or another `version` gives the default start (one
  empty window) and a log line, no crash. Values out of range take their
  defaults.
- Write: 1 s after the last change of a window, a tab or the recent
  items (each change starts the time again), and on quit (`on_app_quit`,
  after the F-6 guard, while the windows still exist). Only a text that
  is not the same as the last one is written; after a failed write the
  next save writes again. Writes run in order on the background
  executor: a temporary file in the same folder, then a rename. The
  active window is the workspace window that was active last, also when
  the app is not in front. The session holds only saved state; unsaved buffers are lost
  after the guard (#56 Q4; recovery is v1.1, PRD §8.2).
- Restore (§11.2): each window opens with its frame (the default frame
  if the saved one is on no display now), then checks on the background
  executor which tab files exist, then loads them in parallel. A window
  whose workspace folder is gone does not open (log line). Missing files
  are skipped; a tab that the user opens during the check stays active;
  the status bar says how many (tooltip: the paths) until a
  click hides it. Restore never writes a document file (F-11). A start
  with a path (command line, M1-12) restores the session first, then
  opens the path (#56 Q3).
- File tree state (#88): the expanded folders, the selected row and the
  top row, as paths relative to the workspace folder (§8.1). The sidebar
  panel is saved too (`files` now), so M2 and M3 need no format change
  (#88 Q3); a panel name that this version does not know gives Files.
  M3 adds `git` and the optional `git` scroll place (#124). An
  entry of the tree state that is not valid is skipped; the other entries
  restore. A tree or panel value of the wrong JSON type gives its default,
  not the default session. Files of an older session have no tree state: the tree starts
  collapsed.
- Search panel (#106 Q3): the panel name `search`, and `search`: the
  query, the three options, the include and exclude globs and whether
  the filter fields show. Not the results: the query runs again when the
  Search panel first shows after the restore. A field of the wrong type
  is empty or off; the other fields stay. An older file has an empty
  panel.
- Git panel (#124): the panel name `git`, and `git.top`: the row at the
  top of the list (repository root, group, file path relative to the
  root; no group: the section title; no path: the group title). Not the
  rows: they come with the status. When the status of that repository
  arrives and the row is in the list, it scrolls to the top; when every
  repository has its status (or its status failed) and the row is gone,
  the list stays at the top. While git is off the place is kept. A value of the wrong type is the top of the list. An older file
  has no `git` (the top of the list).
- Commit drafts (#149 OQ-4): `git.drafts`, a list of `{repo, summary,
  description}` (repository root, the fields as typed), sorted by root.
  A repository with empty fields has no entry. The amend state is not
  kept: after a start the fields show the draft. An entry that is not
  valid (not an object, a relative root, a field of the wrong type) is
  skipped; the other entries stay. An older file has no drafts.
- Closed windows: when a workspace window closes (not on quit), its
  state (frame as last seen, sidebar, zoom, scroll sync, file tree, tabs) is kept
  for its folder, at most one per folder and 10 in all. When the folder
  opens again (Open Recent, Open Folder, a drop, the command line) in a
  new window, the window gets that frame and its tabs come back as on
  restore. In an empty window that shows already, the tabs and view
  settings come back, but the window keeps its frame. A move, resize,
  maximize or full screen change saves the session as any other change.
  gpui on macOS reports a maximized (zoomed) window as a normal window
  with the size of the screen; it comes back with that size.
- Recent items (F-7): 10 workspaces and 10 files, the newest first. A
  workspace enters when it opens; a file when it opens in a tab, comes
  back with ⌘⇧T or is saved to a new path. Not on restore (the order
  stays). macOS gets each item too (`add_recent_document`: Dock menu,
  Apple menu ▸ Recent Items; #56 Q2). File ▸ Open Recent lists
  workspaces, then files, then Clear Menu (our lists only; gpui has no
  API to clear the macOS list). An item that is gone shows an alert and
  leaves the lists. A recent file opens as any other file (§12.5). The
  empty Quick Open list shows the recent files of the workspace (#55 Q2).

### 12.4 UI text

All UI strings are in one module, `sprig-ui/src/strings.rs`, so that
translation is easy later (PRD §2.2).

### 12.5 Open files and the app bundle (F-1, F-2)

- One open path for all sources: File ▸ Open… (⌘O, a file picker with
  more than one selection), a drop on a window, Finder "Open With", a
  double-click, a drop on the Dock icon, File ▸ Open Recent and the
  command line (`sprigphora <path>...`). `app::open_paths` makes each path
  canonical (a missing path: log only), opens the folders first as
  workspaces (W-1), then the files.
- A file opens as a tab in the window whose workspace holds it (the
  deepest one). Else it opens in the drop window or the front window
  (active window, else the top of the window stack), and the file tree
  does not change (#57 Q1). With no window, a new window with no folder
  opens, with the sidebar hidden. The files of one open go to one window.
- `files.open_outside_workspace` = `"parent_folder"` (#89): for a file that
  no open workspace holds, its parent folder first opens by the Open Folder
  rule (the window that has it, else a window with no folder and no tabs,
  else a new window; W-1), then the file opens there by the rule above. A
  file directly in the disk root opens only as a tab (the root as a
  workspace would walk the whole disk). A
  file in a subfolder of an open workspace stays in that workspace (#89
  Q2). The setting is read at each open (also Open Recent), so a change
  applies with no restart.
- `settings.json` and Default Settings are not files of a workspace: for
  all ways to open them (⌘,, the menu, ⌘O, Open Recent, Finder, Dock, a
  drop, the command line) and for all values of
  `files.open_outside_workspace`, they open as tabs of a window with no
  folder (the active one first), else of a new window with the sidebar
  hidden (#89).
- A window with no folder holds its tabs in the view (`loose_tabs`).
  A folder opens only in a window with no folder and no tabs; else it
  opens in a new window. So a file that opened alone (for example
  `settings.json`) never joins a workspace and its saved session (owner
  decision, 2026-12-07, after a bug found by hand). A folder that opens
  shows the sidebar, also in a window that hid it for a file. The
  breadcrumb of a window with no folder shows the file name only.
- gpui's file picker has no file type filter: it shows all files. A file
  that is not Markdown opens as text (F-3).
- Finder and the Dock send `file://` URLs (`App::on_open_urls`). At
  launch macOS sends them before the app is ready, so they wait in a
  channel; the app opens them after session restore, with the command line
  paths, and opens no empty window if they opened one. Later URLs open
  as they come, and the app comes to the front.
- `.txt` opens as Markdown in v1.0 (#57 Q2). No shell command such as
  `sprig` in v1.0 (#57 Q3): the README shows `open -a Sprigphora` and the
  binary path.
- Bundle: `bundle/Info.plist` (bundle ID, `LSMinimumSystemVersion` 14.0,
  `CFBundleIconName`, `CFBundleIconFile`), `bundle/Assets.car` and
  `bundle/Sprigphora.icns`. Document types, both
  with role Editor: Markdown (`net.daringfireball.markdown`, imported
  type for `.md`, `.markdown`, `.mdown`, `.mkd`; rank Default) and plain
  text (`public.plain-text`, `.txt`; rank Alternate, so the app does not
  ask to be the default text editor). A third type, folders
  (`public.folder`, role Viewer, rank Alternate), lets the Dock icon take
  a dropped folder (also a drop on the app icon in Finder); Finder stays
  the default app for folders. Finder has no "Open With" for a plain
  folder in any app, so a folder opens from the Dock, ⌘⇧O, a drop on a
  window, `open -a` or the command line.
- `scripts/build-app.sh`: release build for `aarch64` and `x86_64` with
  `MACOSX_DEPLOYMENT_TARGET` from the Info.plist, `lipo`, the bundle, the
  version from `Cargo.toml`, an ad-hoc signature (no Developer ID in
  v1.0, PRD §5), and a zip (`ditto`) that keeps the file modes.
- App icon, two files (#92): macOS 26 and later read `CFBundleIconName`
  and show the Icon Composer icon from `Assets.car` (Liquid Glass, with
  the default, dark, clear and tinted looks). macOS 14 and 15 read
  `CFBundleIconFile` and show `Sprigphora.icns`. A plain `.icns` alone
  shows on macOS 26 smaller, in a grey frame. The source is
  `bundle/icon/Sprigphora.icon`; `Assets.car` is compiled from it with
  Xcode 26 or later `actool` and is in git, so that CI and
  `scripts/build-app.sh` need no Xcode (`bundle/icon/README.md` has the
  command). The CI universal build checks that the bundle has
  `Assets.car` and `CFBundleIconName`.

## 13. Test strategy

### 13.1 Layers

| Layer | What | Tools | Runs |
| --- | --- | --- | --- |
| Unit | Pure logic in core crates | `cargo test` | Every push |
| Snapshot | Block model, tokens, git parsers, diff output | `insta` | Every push |
| Property | F-11 round trip, line endings, diff invariants | `proptest` | Every push |
| Git integration | `CliGitBackend` against real temp repos | `tempfile` + system git | macOS job (§13.8) |
| UI / end-to-end | Views, actions, keys, flows, headless | gpui `TestAppContext`, `VisualTestContext` | macOS job (§13.8) |
| Screenshot | A few: themes, preview, diff | Real window + image compare | macOS job (§13.8), small set |
| Benchmark | P-2, P-3, P-5, P-6 paths | `criterion` | Main branch; warn on regression |
| Manual smoke | What automation cannot cover | Checklist in `docs/` | Before each release |

### 13.2 UI and end-to-end tests (most e2e coverage)

We test the app the same way Zed tests its own UI: with gpui's test
support, in Rust, with no real window server.

- Enable the gpui `test-support` feature in `dev-dependencies`.
- Tests use `#[gpui::test]`. They create the app state and a window
  (`cx.add_window(...)`, then `VisualTestContext`), send keys
  (`cx.simulate_keystrokes("cmd-s")`), dispatch actions, run all ready
  tasks (`cx.run_until_parked()`), and move the fake clock
  (`cx.executor().advance_clock(...)`) for debounces.
- The test executor is deterministic, so tests do not depend on timing.
- Real files in a `tempfile` folder; the fake `Watcher` and
  `FakeGitBackend` from `sprig-test-support`, so events come exactly when
  the test sends them.
- Assertions read view and model state (open tabs, dirty flags, preview
  blocks, selected tree node, file bytes on disk), not pixels.

Example flows (one test each, at minimum):

1. Open workspace → tree loads → open file → tab shows → no write to disk.
2. Type → dirty dot → ⌘S → bytes on disk equal buffer → clean.
3. External change, clean buffer → reload, cursor kept.
4. External change, dirty buffer → bar shows → each choice does the right
   thing.
5. Close dirty tab / window / quit → guard shows (F-6,
   `guard_flow_tests.rs`).
6. Mode cycle ⌘E, swap ⌥⌘E, divider drag and reset.
7. Scroll sync both ways.
8. Quick Open, workspace search stream and open at match.
9. Git: status, badges, Git panel, gutter marks, diffs (M3); stage,
   unstage, commit, branch switch (M4). Real git on a temp repository in
   the F-11 test, the fake backend elsewhere.
10. Session restore: quit → start → same tabs, modes, cursors.

### 13.3 F-11 tests (no passive edits)

These tests are required and block a merge when they fail.

- **Round trip corpus:** for each file in `fixtures/roundtrip/` (LF, CRLF,
  BOM, no final newline, trailing spaces, tabs, unaligned tables, mixed
  list markers, NFD Unicode, very long lines): load → save (forced) →
  bytes are identical. Files in `fixtures/roundtrip/read-only/` (mixed
  endings, Latin-1) must open read-only and never save.
- **Property:** random UTF-8 text with random line ending style, BOM and
  final newline: `encode(decode(b)) == b`. (A text that starts with U+FEFF
  reads back as a BOM: the bytes stay the same, the text loses that char.)
- **No write without edit:** open, switch modes, scroll, reload, restore
  session, run git status → file mtime and bytes do not change.
- **Edit locality:** type one character → the saved file differs from the
  original only at that position.
- **UI level:** an e2e test that runs flows 1–10 and checks the hash of
  every fixture file at the end.

The corpus, property and edit locality tests are in
`crates/sprig-document/tests/f11.rs` (core crate: the fast CI job runs
them). The save flows (flow 2, no write without edit, the disk change
alert, Save As) are in `crates/sprigphora/src/save_flow_tests.rs`.
The UI-level test is in `crates/sprigphora/src/f11_e2e_tests.rs` (macOS
job): flows 1–10 on a copy of the corpus in a temp git repository (one
commit; `.gitattributes` `* -text`, so a user's `core.autocrlf` does not
change the index), with the real git CLI found as the app finds it.
Flow 9 (#128, read part): after flows 2–5 the scratch file differs from
the commit, so it has the `M` badge and is the only row of the Git panel;
no corpus file has a badge; the status bar branch is `main`; a click on
the row opens its Index ↔ Working Tree diff; the scratch file has gutter
marks and `bom-crlf.md` none; Git ▸ Compare with HEAD on `bom-crlf.md`
shows "No changes." (BOM and CRLF through `cat-file` and decode). At the
end of flow 9 the git index has the same bytes and modification time as
before the app started (`GIT_OPTIONAL_LOCKS=0`, §10.3). Flow 9 (#153,
write part): the setup makes a second branch `other` with plain git,
where only the scratch file has other text (#153 OQ-1), and gives the
repository a fixed identity, no signing and an empty hooks folder, so the
user's git config does not change the app's commit. The app stages the
scratch file with its row button (the row moves to Staged Changes),
unstages and stages it again with Git ▸ Unstage File and Git ▸ Stage File
(its tab active), and commits it from the commit box (Summary, ⌘↩):
`HEAD` has the summary and the bytes of the scratch file, and the Git
panel has no row for it. Then the branch picker (⌃⇧B) switches to
`other` and back to `main`: each time the status bar shows the branch,
the scratch file has git's bytes, and its clean tab shows that text after
the watcher event. The writes change the index, so the index check is at
the end of the read part; the corpus check (bytes and modification time)
is after all of flow 9. Flow 8
(#109): Quick Open activates the tab of a corpus file; a search for "Last
line" streams in (running and no results before the panel takes them,
then one match in each of the 7 "Round trip" files); the result in
`bom-crlf.md` (BOM and CRLF) opens at its match in Split mode, the editor
selects the match and the find bar has the query. It compares the full
bytes of each corpus file, not a hash.

### 13.4 Git integration tests

- Each test makes a temp repo with the real `git` CLI, makes the needed
  state (commits, branches, staged files, conflicts, renames, unicode
  paths), then calls `CliGitBackend`.
- Remote tests use a local bare repo as `origin` (no network).
  `tests/remote.rs` (#147): fetch with progress, pull fast-forward, merge
  and rebase (`pull.rebase`), conflicts, local changes, diverged with no
  config (git 2.33+ refuses; older git merges), no upstream; push with
  progress, first push sets the upstream, the first push remote from the
  config or `NoPushRemote`, push rejected; a remote that is gone. A script
  as `GIT_SSH_COMMAND` gives the ssh errors (auth, host key) and a slow
  ssh with a child process for cancel (both must be gone, within
  `CANCEL_GRACE`), the same ssh that ignores `SIGTERM` (gone after
  `SIGKILL`), and a progress callback that panics (git is stopped and the
  write queue is free again). A remote helper script (`git-remote-<scheme>`) that runs
  `git credential fill` checks that git fails at once instead of asking.
- Progress parser tests use saved stderr of fetch, pull and push
  (`fixtures/git/progress/<command>.<version>.txt`, made by
  `scripts/git-progress-fixtures.sh <git>`), with the temp folder path
  replaced by `/work`.
- Write tests (`tests/write.rs`, #146) use `Sandbox::backend()`: the
  backend with the environment of the setup commands (`HOME` in the
  sandbox, no system config, fixed author and time; `CliGitBackend::
  with_env`). `backend_without_identity()` has no author, for the
  `NoIdentity` test (with `user.useConfigOnly`). Each write test also
  checks that files the command does not name keep their bytes and
  modification time (F-11).
- Parser snapshot tests use saved `porcelain=v2` output from several git
  versions (2.30.0, Homebrew 2.43.0, Apple git 2.54.0, latest 2.56.1),
  stored in `fixtures/git/` (`<scenario>.<version>.z`).
  `scripts/git-status-fixtures.sh <git>` makes them from fixed repositories
  (fixed author, time, content and a relative submodule URL), so all gits
  give the same bytes. All must parse to the same status, which is the
  insta snapshot.
- Find git: fake `git`, shell and `xcode-select` scripts in a temp folder
  (missing git, below 2.30, `git.path`, slow shell, no Command Line Tools).
- The tests run the git on `PATH`, with no system or user config.
- CI runs the integration tests with the git that each runner has (Linux
  fast job, macOS job), plus the job "Git 2.30" in `ci.yml`: git 2.30.0
  built from source on Linux (cached by version), first on `PATH`, then
  `cargo test -p sprig-git` (R-5).

### 13.5 Screenshot tests (few)

- Scope: each built-in theme × (Read mode, Split mode) with one fixture
  document that has every token type; the side-by-side diff view; GFM
  alerts and front matter. About 8 images.
- Capture (C-11, from spike S-07): render offscreen through gpui, with no
  window server and no window. `HeadlessAppContext::with_platform` with the
  macOS text system (CoreText) and `current_headless_renderer()` (Metal),
  then `capture_screenshot(window)` gives an `RgbaImage`. Needs the
  `test-support` feature (dev-dependencies only). The pixels are the same
  as a real window. No Screen Recording (TCC) permission, no `.app`.
- The test window has a fixed scale factor of 2.0, so the images do not
  depend on the display.
- The macOS platform must be made on the main thread, so the screenshot
  tests are one `[[test]]` target with `harness = false` and a `fn main()`:
  `crates/sprig-ui/tests/screenshots.rs`. The compare is
  `sprig_test_support::golden`; a failed test writes the new image and the
  diff image to `target/tmp/screenshots/`.
- M0 goldens: Read mode with `fixtures/preview/read-mode.md` × Default
  Light and Default Dark (`read-mode-{light,dark}.png`), in a window tall
  enough to show every block. The test sets the appearance after the
  window opens (a new window reports its own appearance).
- Find goldens (`find-preview-{light,dark}.png`, V1.0-06): the fixture
  `fixtures/preview/find.md` in Read mode with the find bar, matches in a
  paragraph (one over a style), a table cell, a list item and a code
  block, and the current match in the table cell. The fixture is in a
  workspace of its own, so the file tree of the other goldens stays.
- Split and Source goldens (`split-mode-*`, `source-mode-*`) show the start
  of the fixture down to its code fence (1300 pt high), so they show code
  colors in the editor and the preview (M-8). A colored fence changes less
  than 0.1 % of the pixels, so the tolerance alone does not catch lost
  colors: the gpui tests of M1-05 do.
- Git goldens (M3, M4): the file tree with badges (`git-tree-light`), the
  Git panel (`git-panel-light`, `git-panel-commit-light`) and the diff
  view (`diff-side-by-side-light`, `diff-inline-light`). V1.0-05 (#164)
  adds the Git panel and the side-by-side diff in the dark theme
  (`git-panel-dark`, `diff-side-by-side-dark`), the gutter marks in Split
  mode with the tree badges (`gutter-split-{light,dark}`), and the hunk
  popover of a changed line (`hunk-popover-light`, opened by a mouse
  event sent to the window).
- Before each capture: `run_until_parked`, `advance_clock` (for debounced
  work such as the inline highlight), then `render_frame`.
- CoreGraphics (`CGWindowListCreateImage`), `screencapture` and
  ScreenCaptureKit are not used: without the Screen Recording permission
  they give NULL or a blank image.
- Compare with a tolerance: a pixel differs when one channel moves more
  than 24 of 255; an image fails when more than 0.1 % of pixels differ or
  the size differs. On a fail, write a diff image. Local runs are exact; the
  tolerance is for other GPUs and small font changes. Golden images are in
  `fixtures/golden/`. An env var (`SPRIG_UPDATE_GOLDEN=1`) writes new
  goldens; a person reviews them in the PR. A missing golden is a fail.
- Fonts come from the system, so pin the CI runner image (for example
  `macos-15`) and change it only with a golden update.
- Checked in CI (GitHub-hosted arm64 runners `macos-15` and
  `macos-latest`): the Metal headless renderer works, the images are stable
  run to run, and goldens made on a dev Mac pass (exact on the same macOS
  version, max channel delta 1 on macOS 15). So goldens can be made on a
  dev Mac.

### 13.6 Why not XCUITest or Appium

gpui gives only limited macOS accessibility data, so XCUITest and Appium
cannot find most controls. Such tests are fragile and slow. We do not use
them. The gpui headless tests cover the flows, and the manual checklist
covers the rest.

### 13.7 Manual smoke checklist (before each release)

Only what a test cannot do: Finder, the Dock and Launch Services ("Open
With", drag and drop, command-line open), real keyboards, VoiceOver
labels, Reduce motion and Increase contrast, real credentials (push and
pull with SSH and HTTPS remotes), first start on a Mac without Command
Line Tools, speed on a real display (typing latency P-2 on an Apple
silicon and an Intel Mac, P-7 and P-8 on the repository of
`scripts/make-p7-repo.sh`, §9.4), a real repo with `node_modules/`, the
real Trash, `index.lock` held by Terminal, and one look at the real menu
bar per release.

V1.0-05 (#164) moved into tests the steps that tests can check: the
batches of the real watcher (FSEvents) for file and git operations
(`sprig-workspace/tests/watch_tree.rs`), a `git checkout` during a search,
the menu bar as a pure function (`menus::menu_bar`, `menus_tests.rs`;
gpui's test platform drops the menus), tooltips (a tooltip of
`sprig_ui::tooltips::text_tooltip` has a debug selector with its text), a
submodule section in the Git panel, signed commits with an SSH key (`sprig-git/tests/write.rs`,
skipped before git 2.34), and the dark git views, gutter marks and hunk
popover (goldens, §13.5). The steps, expected results and results are in
`docs/smoke-checklist.md`. The real-watcher tests sync before each step:
they write a new marker file and wait for its event. `Real::new` syncs two
times, because the first marker event can come from the history replay of
the stream (§8.2, #198).

### 13.8 CI (GitHub Actions)

macOS runners are slow, so the macOS jobs do not run on PRs to `dev`.
Workflows: `.github/workflows/ci.yml`, `macos.yml` and `release-build.yml`.

- Triggers: PRs to `dev` and `main`, and pushes to `dev` and `main`. No CI
  on pushes to feature branches. Docs, `*.md` and `spikes/` changes start no
  job on a PR or push. A new push cancels the old run of the same PR or
  branch.
- Fast job (`ubuntu-latest`), on each PR update and push: `cargo fmt
  --check`, `cargo deny check`, `scripts/notices.sh --check` (fails when
  `THIRD_PARTY_NOTICES.md` is not current), `cargo clippy
  -D warnings` and `cargo test` for the core crates (all except `sprig-ui`
  and `sprigphora`). This also guards §2 rule 4: a core crate with gpui does
  not build on Linux.
- macOS job (`macos-15`, pinned for C-11), in `macos.yml`: `cargo clippy
  --workspace -D warnings` and `cargo test --workspace`, with the gpui UI
  tests and the screenshot tests. Debug build. It runs:
  - on each push to `dev` (after a merge);
  - on PRs to `main` that are not drafts (the release gate);
  - by hand (`workflow_dispatch`), on any branch.
- Only runs on `dev` save the macOS build cache. `dev` is the default
  branch, so other runs can restore it. They do not upload.
- Universal build (`macos-15`), on push to `main` and by hand: release build
  for `aarch64` and `x86_64`, then `lipo` and the `.app` bundle
  (`scripts/build-app.sh`, §12.5). It checks the bundle with `plutil -lint`
  and `lipo`, and uploads the binary and the zipped `.app`.
- Local: `scripts/check.sh` runs the fast and macOS job commands. It needs
  `cargo-deny` and `cargo-about`, at the versions in `ci.yml`:
  `cargo install --locked cargo-deny@0.22.3` and
  `cargo install --locked cargo-about@0.9.3 --features cli`.
- After a dependency change, run `scripts/notices.sh` and commit
  `THIRD_PARTY_NOTICES.md`. If `cargo-about` reads a wrong file as a
  crate's license, add a `clarify` entry in `about.toml`.
- No branch protection. Merge only with green checks; if the PR branch is
  out of date, update it and wait for the checks first.
- Before the merge of a PR to `dev` that changes UI code, git integration or
  dependencies, update the branch and run `scripts/check.sh` on a Mac, or
  start the macOS job by hand. This includes the F-11 UI test (§13.3).
- If the macOS job fails on `dev`, fix it with a new PR before other merges.
- Git 2.30 job (`ubuntu-latest`, in `ci.yml`, same triggers as the fast
  job): `cargo test -p sprig-git` with git 2.30.0 built from source (§13.4).
  The first run builds git (about 2 minutes); later runs restore it from
  the cache.
- Later: benchmarks on `main` only, warn (do not fail) on a regression over
  10% (with the first `criterion` benchmark).

## 14. Design decisions

These choices were accepted on 2026-12-03.

| ID | Question | Options | Decision |
| --- | --- | --- | --- |
| C-1 | Who owns the live text? | (a) `Input` rope, `Document` keeps snapshots; (b) own rope in `Document`, mirrored into `Input` | (a): one buffer, no sync bugs. Live mode (v1.1) moves ownership to `sprig-document` behind the same snapshot API. |
| C-2 | How to get M-7 styles into `Input`? | (1) own tree-sitter queries in gpui-component injection layers, (2) small vendored patch with a highlight hook, (3) custom editor element, (1b) own `InputHighlighter` through the public factory API (gpui-component 0.12) | (1b), from spike S-01: block parse per edit, lazy cached inline and code per visible range. (1) was correct but too slow and capped for Markdown. (2) is not needed: 0.12 has the hook. (3) not needed for v1.0. |
| C-3 | Preview renderer | (a) own renderer from the block model; (b) gpui-component `TextView` | (a): needed for scroll sync, token styles, alerts, and later Live mode and rendered diff. |
| C-4 | Code fence highlighter | (a) gpui-component tree-sitter highlighter; (b) `syntect` + `two-face` | (a), from spike S-05: one highlighter and one theme format for editor and preview. Bundled grammars give only 30 languages, but `LanguageRegistry::register` takes our own grammar crates, so we reach 46 (§7.3). (b) not needed. |
| C-5 | Files with mixed or `\r`-only line endings | (a) open read-only with a notice; (b) keep a per-line ending table and restore it on save | (a) for v1.0: rare files, zero F-11 risk. (b) later if users ask. |
| C-6 | Crate layout | (a) core crates + one `sprig-ui` crate (§3); (b) one crate per feature with UI inside | (a): fast core tests, simple start. Split `sprig-ui` later if build time grows. |
| C-7 | Line endings in the editor | (A) keep `"\r\n"` in the rope as on disk; (B) normalize to `"\n"` on load, restore on save | (B), from spike S-02: `Input` keeps `"\r\n"`, but Enter inserts `"\n"` and Paste keeps `"\r\n"`, so (A) needs our own Enter and Paste and `"\r"` handling in all parsers. (B) needs one transform at the edge and a Paste guard. Round trip exact on all fixtures. |
| C-8 | How to draw git gutter marks (G-4)? | (1) gutter hook in `Input`, (2) own column next to `Input` that scrolls with it, (3) hook in a vendored patch | (1), from spike S-03: gpui-base 0.12 `GutterDecorationCollection` (bars, deleted-line boundaries, edit tracking, soft wrap) and `OverviewRulerDecorationCollection` for the scrollbar, with our bucketing. (2) and (3) not needed. |
| C-9 | Find and replace (E-8) | (a) built-in `Input` search and panel; (b) own find bar in `sprig-ui`: own `regex` matcher on the snapshot, driving `EditorState` through public API | (b), from spike S-04: the built-in search has no regex, no whole word, ASCII-only case, and a closed panel and matcher. (b) needs no fork; replace one and replace all are one undo step each. |
| C-10 | GFM extended autolinks (M-2) | (a) own pass on `Text` runs in `sprig-markdown`, GFM rules on source bytes; (b) `linkify` crate on the same runs; (c) other parser with GFM autolinks (`comrak`) | (a), from spike S-06: pulldown-cmark 0.13.6 has no extended autolinks. (a) passes all 11 GFM spec examples, keeps exact source ranges, costs about 3 ms at 1 MB, no new dependency. (b) does not follow GFM (8/24 cases wrong). (c) would move the whole block model and C-2 off pulldown-cmark for one feature. |
| C-11 | How do screenshot tests capture pixels (§13.5)? | (a) offscreen through gpui: `HeadlessAppContext` + Metal headless renderer; (b) real window, `Window::render_to_image`; (c) real window, CoreGraphics / `screencapture` / ScreenCaptureKit | (a), from spike S-07: real Metal and CoreText pixels, same as a real window, deterministic, no window server and no TCC permission. (b) works but needs a GUI session. (c) gives NULL or blank images without Screen Recording permission. Checked on GitHub-hosted `macos-15` and `macos-latest` runners: works, stable, dev-Mac goldens pass. |
| C-12 | Cursor blink and idle CPU (P-8) | (a) gpui-component default: blink every 500 ms forever; (b) blink, stop 5 s after the last activity (`CursorBlink::with_idle_timeout`); (c) no blink (`CursorBlink::steady()`) | (b), from spike S-08: (a) draws 2 frames/s and uses 1.3–1.7% CPU when idle, also when the window is not active. (b) and (c) are 0.01% CPU, 0 frames/s. (b) keeps the blink that users expect while they work. Public API, no patch. |
| C-13 | Quit guard (F-6) for Dock ▸ Quit, logout and restart | (a) add `applicationShouldTerminate:` to gpui's `GPUIApplicationDelegate` class at run time (objc2, `sprigphora/src/terminate.rs`); (b) guard only ⌘Q and the app menu, known limit | (a), owner choice on #48: gpui 0.3.15 has no cancellable quit hook (`on_app_quit` cannot cancel). The method answers `NSTerminateLater`, runs the guard, then `replyToApplicationShouldTerminate:`. If a newer gpui adds the method, ours is not added and a warning is logged: check F-6 again on each gpui update. |
| C-14 | How does workspace search read and match files (S-1, #105)? | (a) `grep-searcher` + `grep-regex` line search, then `find::Matcher` on each found line; (b) `decode` (§5.3) and `find::Matcher` (C-9) on the whole text of each file, own worker threads | (b), owner decision on #105: the same text and matches as the editor and the find bar by design (whole-word rule, matches across lines, UTF-16 and F-10 encodings). (a) has other whole-word rules, no matches across lines, and searches F-10 files as bytes. (b) needs no new crate (`globset` comes with `ignore`); a file is at most 20 MB, so reading it whole is fine. P-6 met (§8.4). |

## 15. Seams for v1.1

| Feature | Seam in v1.0 |
| --- | --- |
| Live mode | Block model with source ranges (§6); snapshot API on `Document` (§5.1); preview block renderer (§9.1). |
| Mermaid | Preview block renderer has a `Code{lang}` path with an async image slot (same as images). v1.1 pipeline: Ondine compiles the source to SVG, we set theme colors and the app font in the SVG, `resvg` rasterizes it at the display scale on a background worker. Cache by hash of (source, theme, scale). One job queue per window with a limit; drop stale jobs when the source changes. |
| Outline | `MdDoc.headings` (§6.2). |
| Minimap | Token list from `sprig-highlight`; gutter mark list (§9.6). |
| Multiple workspaces | `WorkspaceState` struct per workspace (§8.1). |
| User themes | Built-ins already use the JSON loader (§12.1). |
| Rendered diff | Block model + `sprig-diff` word diff. |
| Blame, history | `GitBackend` trait gets new methods; CLI impl adds parsers. |

## 16. Milestone mapping

| Milestone | Technical work |
| --- | --- |
| M0 | Workspace setup, CI, `cargo-deny`. App shell, tree, Read and Split modes, settings, two themes. **Spikes:** C-2 highlight path (done, S-01), `Input` line-ending behavior (done, S-02, C-7), gutter hook (done, S-03, C-8), find/replace options (done, S-04, C-9), language count (done, S-05, C-4), autolinks (done, S-06, C-10), screenshot capture (done, S-07, C-11), idle CPU (done, S-08, C-12). |
| M1 | Document load/save with F-11 tests, tabs, Quick Open, Source mode (E-1a), M-7 highlighting, code fences, highlighting of other text files (F-3), find/replace, Markdown commands and list continuation (E-10), auto indent and bracket pairs (E-7), zoom (E-12) and the scroll sync toggle (E-3), watcher and reload, unsaved-changes guard (F-6, C-13), settings tab and default view mode (K-1, K-2), large files (§11.4), session restore and recent items (F-7), open files (F-1) and the `.app` bundle (F-2), remote images in the preview (M-5, `sprig-images`). Close-out (#60): minimum macOS 14, F-11 UI-level test (§13.3), spot checks P-1, P-3, P-8 (start-up misses → #100, v1.0), manual smoke checklist (§13.7). |
| M2 | Workspace search: engine (`sprig-search`, C-14), Search panel, open at match and current results (§8.4). Close-out (#109): F-11 flow 8 (§13.3), P-6 in the app (§8.4) and P-8 after a search (§11.3) met, manual smoke checklist M2 part (§13.7). |
| M3 | `CliGitBackend` reads (§10), status, badges and the Git panel (§9.4), gutter marks (§9.6), source diff views and Compare in the disk-change bar (§9.5, §8.3), no status for events in ignored folders (#132), frame rate counter (#140). Close-out (#128): F-11 flow 9 read part (§13.3), P-7 in the app (§9.4), manual smoke checklist M3 part (§13.7). |
| M4 | Git writes, progress, errors. M4-01 (#146): local write methods, `Refusal` errors, `WriteQueue` (§10.1, §10.3), `GitStore::write` (§9.4). M4-02 (#147): `fetch`, `pull`, `push`, `GitProgress`, `CancelHandle`, remote `Refusal` errors (§10.1, §10.3, §13.4). M4-03 (#148): stage, unstage and discard in the Git panel (untracked files to the Trash), the Git menu (§9.4). M4-04 (#149): commit box, amend, drafts in the session (§9.4, §12.3). M4-05 (#150): branch picker: list, create, switch, delete (§9.4). M4-06 (#151): fetch, pull and push in the UI with progress, cancel and errors, Abort Merge (§9.4). M4-07 (#152): revert a hunk from the gutter (§9.6). Close-out (#153): F-11 flow 9 write part (§13.3), P-7 for writes (§9.4), manual smoke checklist M4 part (§13.7). |
| v1.0 | Benchmarks against §8.1, accessibility pass, manual checklist, tagged source release. |
