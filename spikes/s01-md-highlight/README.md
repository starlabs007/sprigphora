# S-01 (Spike): Markdown source highlighting in gpui-component Input (C-2)

Issue: #2. Throwaway code. Not part of the app workspace.

## Result

**Decision: v1.0 uses the gpui-component code editor (`EditorState` + `Editor`)
with our own `InputHighlighter`. No fork, no vendored patch, no custom editor
element.** All M-7 tokens show with their own styles, and typing stays far
under the P-2 budget on a 1 MB file.

This is a new path, "1b", between TDD §7.2 path 1 and path 2: gpui-component
0.12 now has the hook that path 2 wanted to add, as a public API.

## What changed since TDD v0.2

TDD §7.2 was written for gpui-component 0.5.x. The current release is
**0.12.0** (with `gpui-pre` 0.3.15). Relevant changes:

- The code editor is `gpui_component::input::{EditorState, Editor}`
  (from `gpui-base`).
- `EditorState::set_highlighter_factory(InputHighlighterFactory)` installs an
  app-owned `InputHighlighter` (trait: `update`, `styles`, `fold_ranges`).
  The built-in tree-sitter highlighter is only a default.
- `InputHighlighter::styles` returns `Vec<(Range<usize>, HighlightStyle)>`,
  so our highlighter can return any style (color, background, weight,
  italic, underline, strikethrough), A-3a complete.
- Also there, for later spikes: `TextDecorationCollection` (app style
  ranges), `LineDecorationProvider` and gutter columns (S-03), editor
  search (S-04).

## Two designs tried

### A. Our queries in gpui-component's injection layers

Our own `md.*` queries registered in `LanguageRegistry`, with the inline
grammar as an injected layer. Our `InputHighlighter` wraps
`SyntaxHighlighter` and resolves `md.*` names with our style table. (The
editor's own resolver, the gpui-component `HighlightTheme`, knows only 41
fixed names, so a wrapper is needed in any case.)

Token coverage: complete (after `highlight.allow-overlap` on inline
patterns; without it, injected layers drop nested captures).

Performance and limits: **fails.** gpui-component runs the injection query
over the whole document on every edit, and caps injections (4096 combined
ranges, 512 KB, 16k lazy layers):

| 1 MB, per keystroke (p50) | Inline styles at end of file |
| --- | --- |
| Ours, combined inline layer: 177 ms | lost after about 250 KB |
| Ours, separate inline layers: 56 ms | lost at 1 MB |
| gpui-component's own `markdown`: 373 ms | (not checked) |

The built-in adapter hides some of this with a 2 ms sync budget and a
background reparse, but highlights then lag, and the caps stay.

### B. Block parse per edit, lazy inline (chosen)

`src/lazy.rs`. Our own `InputHighlighter`:

1. On each edit: incremental tree-sitter-md **block** parse only (through
   gpui-component's `SyntaxHighlighter`, no injections).
2. On `styles(range)`: walk the block tree for the visible range. Parse
   each `inline` / `pipe_table_cell` node with the inline grammar (included
   ranges skip `> ` and list indents). Highlight fenced code and front
   matter with gpui-component's highlighter for that language. Cache all
   of these by content hash, with positions relative to the node, so edits
   elsewhere keep the cache.
3. Lay the inline/code runs over the block runs (field-by-field merge, so
   strong inside a heading keeps the heading color and adds bold).

Measured (release build, `bench` mode, typing in the middle of the file):

| Size | Keystroke p50 / p95 | Styles for visible range | Inline at end |
| --- | --- | --- | --- |
| 100 KB | 0.13 / 0.16 ms | 0.19 ms | yes |
| 1 MB | 0.48 / 0.85 ms | 0.21 ms | yes |
| 10 MB | 6.9 / 12 ms | 0.67 ms | yes |

Initial full parse: 20 ms (100 KB), 200 ms (1 MB), 2 s (10 MB). Cold
scroll windows: max about 3.5–4 ms. (The bench file repeats one fixture, so
the content cache hits more often than in a real file. The cold maximum is
the honest number.)

Visual check in the real editor window: every M-7 token is styled
(heading marker and text per level, emphasis, strong, strikethrough, inline
code with background, link text/URL/title, images, list and task markers,
quotes, table pipes and header, HTML, footnotes, dim syntax markers),
plus YAML/TOML front matter (M-10), Rust/Python fences (M-8) and the GFM
alert label (M-3). Re-highlighting after a change works.

## Follow-ups for M1 (not done in the spike)

- **Initial parse off the UI thread.** 200 ms at 1 MB blocks P-3 if done
  synchronously. Show the text first, highlight when the background parse
  ends. Also a sync time budget per edit with a background fallback above
  a size limit (10 MB p95 is 12 ms on an M-class Mac; slower Macs need it).
- **Theme reload:** the style table is captured at creation; reinstall the
  factory (or read a shared theme handle) on theme change.
- **Fold ranges:** returns none now; derive from headings and fences if
  wanted (E-11 is P2).
- **Footnotes and alerts** come from text patterns on shortcut links
  (`[^x]`, `[!NOTE]`). tree-sitter-md has no footnote node. Good enough for
  source colors; the preview uses pulldown-cmark.
- **Code fence highlight cost** per distinct fence is one
  `SyntaxHighlighter` parse; cached. Large fences may need the same
  background treatment.
- The language config for editing rules (auto indent, pairs, list
  continuation) is a separate `LanguageConfig` in `gpui_base::input`; not
  looked at here.
- Dependency licenses: `tree-sitter-md` (MIT), `gpui-component`/`gpui-base`
  (Apache-2.0). OK under the TDD license rule.

## Run

```bash
cargo run --release                       # demo window (design B)
cargo run --release -- FILE --injections  # demo window (design A)
cargo run --release -- check              # compile the queries
cargo run --release -- dump [FILE] [DESIGN]
cargo run --release -- bench FILE MB [DESIGN]   # DESIGN: lazy | sprig-md | sprig-md-separate | sprig-md-blockonly | markdown
```
