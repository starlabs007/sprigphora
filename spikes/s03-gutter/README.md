# S-03 (Spike): git gutter marks in the Input gutter (G-4)

Issue: #4. Throwaway code. Not part of the app workspace.

## Result

**Decision (C-8): draw git marks with gpui-base 0.12's public
`GutterDecorationCollection` on our `EditorState`, and scrollbar marks with
`OverviewRulerDecorationCollection`. No column next to `Input`, no vendored
patch.** Issue options 2 and 3 are not needed. Option 1 exists, as a public
API made for this use.

![demo](screenshot.jpg)

Demo window (dark theme, soft wrap, line numbers, 720 px): line 9
modified (blue), lines 11–12 added (green), line 14 modified and wrapped to
4 rows (one bar over all 4 rows), two deleted lines (red pill on the line
boundary above line 18). The right edge shows the same marks on the
scrollbar track.

## What the API gives (gpui-base 0.12.0, `gpui_base::input`)

Three things look like gutter hooks. Only the first one fits git marks:

| API | What it is | Fit for G-4 |
| --- | --- | --- |
| `EditorState::create_gutter_decorations_collection(Vec<GutterDecoration>)` | Monaco `linesDecorationsClassName`: a colored bar in a strip before the line numbers. `GutterDecoration::new(byte_range).with_color(c)`. Its doc says: "such as added, modified, and deleted lines in a version-control diff". | **Yes** |
| `create_line_decorations_collection(Rc<dyn LineDecorationProvider>)` | Per-frame provider: row background band and/or an SVG icon in `GutterColumn::Icons`. Rows are **not** tracked across edits. Icon is square, one per row. | No: no edit tracking, no boundary mark, no thin bar over wrapped rows. |
| `GutterColumn` + `gutter_order(...)` | Order of the gutter columns (`LineNumbers`, `FoldIcons`, `Icons`, `Decorations`). | Optional: moves the strip. Default order is OK. |

`GutterDecoration` facts (from the source and its upstream tests):

- A non-empty byte range marks every line it touches. A range that ends at
  the start of a line does not touch that line.
- An **empty** range is a line boundary (our `Deleted` mark): at a line
  start, a pill (8 px high, rounded) on the boundary above that line; at
  the end of a text without a final newline, below the last line.
- Ranges are **tracked across edits** (like Monaco
  `NeverGrowsWhenTypingAtEdges`). Empty ranges are kept; a range that an
  edit empties becomes a boundary. So marks stay on their lines between two
  diffs. We call `set` with the whole list after each diff.
- Soft wrap: bars cover all display rows of their lines
  (`buffer_line_to_display_row_range`). Folds: a mark that starts in a fold
  paints on the fold row (`with_folded_color`).
- Only visible marks are queried each frame (interval index).
- The strip is reserved while a collection exists, even an empty one, so
  the text does not move when marks come and go. Width default 3 px,
  `gutter_decorations_width(px)` to change it.
- Colors are app-owned `Hsla` (from our theme, §12.1).
- The strip is drawn only with line numbers on (E-7: they are on).

## What we tried

`src/lib.rs`: `diff_marks(base, buffer)` (line diff with `similar`; insert →
`Added`, replace → `Modified`, delete → `Deleted` boundary), `to_gutter`,
`to_overview`, `to_overview_bucketed`. `src/main.rs`: demo window with the
TDD §9.6 flow: on `InputEvent::Change`, debounce 300 ms, diff a snapshot on
the background executor, drop a stale result, `set` both collections.

`tests/editor.rs` drives a real `EditorState` (Markdown, line numbers, soft
wrap) in the gpui test context:

| Test | Checks |
| --- | --- |
| `marks_land_on_lines` | Diff → byte ranges → lines 1, 3–4, boundary at 6. |
| `marks_follow_edits_until_next_diff` | Enter at top moves all marks down one line. Typing at the start of a marked line keeps the line marked. Deleting all added lines turns their mark into a boundary. Undo restores text but not the mark shape (stays a boundary) until the next diff. The next diff makes marks exact again. |
| `soft_wrap_and_scroll_paint_without_error` | 200 lines that wrap, page down, typing: marks stay on their lines. |
| `large_file_cost` | Numbers below. |
| `ruler_frames` | Frame times for the scrollbar marks (see "Gotcha"). |

Geometry (bar position and height, boundary position, strip width) is
checked by the upstream test
`gutter_decorations_reserve_a_strip_and_mark_lines_and_boundaries` (it uses
private layout data). The screenshot shows it with soft wrap.

Not done: live typing in the demo window (needs full-screen control). The
tests cover edits.

## Cost on a large file

`cargo test --release`, test platform, 100k lines (5.1 MB), a change every
20 lines: 5000 marks (modified, added, deleted mixed).

| Step | Time |
| --- | --- |
| `diff_marks` (`similar`, background) | 100–130 ms |
| `to_gutter` + `to_overview` | 2.5 ms |
| `set` gutter + bucketed ruler | 1.4 ms |
| Keystroke + frame, no marks | 0.16 ms (p50) |
| Keystroke + frame, 5000 gutter marks, all shift | 0.19 ms |
| Keystroke + frame, 5000 gutter marks + bucketed ruler | 0.45 ms |
| Keystroke + frame, 5000 gutter marks + **unbucketed** ruler | **35 ms** |

Gutter marks cost almost nothing (edit tracking is one pass over the marks
after the edit point, frames query only visible rows).

**Gotcha, scrollbar marks:** the editor merges only touching ruler marks of
the same color. 5000 mixed marks stay about 5000 quads (6 px minimum
height, all overlapped on an 800 px track), and the frame cost is ~32 ms on
every frame, also with no edit. Fix in our code: `to_overview_bucketed`
puts the marks in about 400 buckets (one decoration per bucket, strongest
kind wins: deleted, then modified, then added). Result: 0.45 ms. Same-kind
marks (all modified) merge by themselves and were fast without buckets.

`diff_marks` time is for the spike's `similar` line diff on the background
executor, after the 300 ms debounce. It is not on the frame path.
`sprig-diff` chooses its diff later.

## Rules for the app (§9.6)

- One `GutterDecorationCollection` and one
  `OverviewRulerDecorationCollection` per `EditorView`, made when the file
  opens (strip reserved at once, no shift when the first diff arrives).
- After each diff: `set` with the whole list. Drop a result whose snapshot
  is older than the buffer.
- Between diffs the editor moves the marks. Small errors (undo, typing in
  a marked line edge, new lines from Enter at a mark end) last at most until
  the next diff (300 ms debounce).
- Ruler: bucket to about 400 entries before `set`.
- Colors from the theme; strip width 3 px (default) or 4 px, decide in UI
  polish.
- File not in git, or no repository: no collections (no strip).

## Run

```bash
cargo test --release -- --nocapture --test-threads 1   # tests and numbers
UNBUCKETED=1 KINDS=1 cargo test --release ruler_frames -- --nocapture
cargo run --release              # demo window (720 px wide)
cargo run --release -- 500       # narrower, more wrap
```

For a window screenshot with computer-use, wrap the binary in a minimal
`.app` (`Contents/MacOS/s03-gutter` + `Info.plist` with
`CFBundleExecutable` and `CFBundleIdentifier`), then `open` it.
