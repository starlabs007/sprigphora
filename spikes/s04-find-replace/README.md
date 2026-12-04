# S-04 (Spike): find and replace in `Input` (E-8)

Issue: #5. Throwaway code. Not part of the app workspace.

## Result

**Decision: our own find bar in `sprig-ui`, with our own matcher (`regex`
crate) on the rope snapshot. It drives `EditorState` through public API
only: range decorations for the match highlights, `set_selected_range` for
next/previous, and `replace` on a selection for replace one and replace
all (one undo step each).** No fork, no patch. We do not use the built-in
search panel, and we do not use the built-in `SearchMatcher`.

Reason: the built-in search is literal text only. It has no regex and no
whole word, and its case folding is ASCII only. Its matcher and panel are
closed (no way to give it our own matches or add toggles).

## What the built-in search gives (gpui-component 0.12.0)

Code: `gpui_base::input::editor::search` (`SearchMatcher`, `SearchSession`)
and the panel in `gpui_component::input::search`. Results come from
`tests/editor.rs` (a real `EditorState` in the gpui test context).

| E-8 need | Built-in | Note |
| --- | --- | --- |
| Case-sensitive / insensitive | Partly | `set_search_query(q, case_insensitive)`. Folding is **ASCII only** (`AhoCorasick::ascii_case_insensitive`): `ärger` does not find `Ärger`. |
| Whole word | **No** | `foo` finds `food`. |
| Regex | **No** | `a.b` and `\w+` are literal text. The matcher is a private `AhoCorasick` over one literal pattern. |
| Next / previous (wrap) | Yes | `next_search_match` / `previous_search_match` return the range and scroll to it. They do **not** move the selection. |
| Match count, current index | Yes | `search_session().matcher.len()`, `.current()`, `.label()` (`"2/5"`). |
| Highlight all matches | Yes | While the session is active (also with no panel: `set_search_query` activates it). |
| Replace one | Yes | `replace_current_search_match`. One undo step. Literal replacement only. |
| Replace all | Yes | `replace_all_search_matches`. One undo step. It replaces the **whole document** text in one edit (undo entry holds the whole file; highlighter sees a full-file change). |
| Read-only | Yes | Replace returns 0 when the editor is read-only. |
| Custom UI | Partly | A non-`searchable` input lets ⌘F go to the parent. A custom UI can call `set_search_query`. But the matched ranges are private: we cannot give it regex or whole-word matches. |
| Built-in panel | Not usable | Has only a case toggle. Its constructor is crate-private, so we cannot add regex or whole-word toggles. |

## Our own find bar (the tested plan)

`src/lib.rs` (`find` module) is the candidate matcher. `tests/editor.rs`
part 2 drives a real `EditorState` with it.

- **Matcher.** `regex::RegexBuilder` with `case_insensitive` (Unicode
  folding) and `multi_line` (`^`/`$` at line ends). Literal mode escapes the
  query. Whole word is a check on the chars before and after the match
  (word char = alphanumeric or `_`), so it also works for regex and for
  queries that start or end with punctuation. Empty matches are skipped. A
  bad regex gives an error for the bar to show. Regex replace expands `$1`
  and `${name}`; literal replace does not.
- **Input.** The `Document` rope snapshot (C-1), copied once to a `String`
  for `regex` (the built-in search makes the same copy).
- **Highlight.** `EditorState::create_range_decorations_collection` with
  `RangeDecorationStyle::Fill` for all matches, and a second collection
  (frame) for the current match. Ranges follow edits by themselves; tested.
  `clear()` on close.
- **Next / previous.** Index into our match list with wrap, then
  `set_selected_range` (the editor scrolls to the selection).
- **Replace one.** `set_selected_range(match)` then `replace(text)`. One
  undo step; tested.
- **Replace all.** One edit over the range from the first match start to
  the last match end, with the new text for that range
  (`Matcher::replace_all_edit`), applied with `set_selected_range` +
  `replace`. One undo step and one redo step; tested. Text outside that
  range does not change, so the undo entry and the highlighter re-parse are
  smaller than with the built-in whole-document replace. (Multi-cursor
  replace, one selection per match then one `replace`, is also one undo
  step, but it gives the same text to each match, so no `$1`.)
- **Read-only.** `replace` is a programmatic API and ignores read-only
  (`with_edits_allowed`). Our bar must disable replace when the document is
  read-only (C-5, F-10).
- **Keys.** Make the `Editor` not `searchable`, so ⌘F / ⌥⌘F go to our
  `EditorView`.

Note: the `Editor` element sets its own `readonly` flag on the state on each
render. Set read-only on the element (`Editor::readonly`), not only with
`EditorState::set_readonly`.

## Speed on a 1 MB file

Release build, Apple Silicon, gpui test context. File: 1 MB Markdown,
37,261 lines (`big_doc()` in `tests/editor.rs`). Best of 5 for find.

| Step | Time |
| --- | --- |
| Rope → `String` copy | 0.10 ms |
| Own find `foo` (10,646 matches): insensitive / sensitive / whole word | 0.39 / 0.26 / 0.40 ms |
| Own find `größe` insensitive (5,323) | 0.39 ms |
| Own find regex: link `\[[^\]]*\]\([^)]*\)` / heading `^#+ .*$` | 1.84 / 0.37 ms |
| Own find regex `\b\w+\b` (170,336 matches, worst case) | 11.8 ms |
| Built-in `set_search_query("foo")` | 2.87 ms |
| Set 10,646 range decorations (highlight all) | 0.65 ms |
| Keystroke, no search | 0.17 ms |
| Keystroke, built-in search active (re-scans whole file per edit) | 2.70 ms |
| Keystroke, 10,646 of our decorations (shift per edit) | 0.29 ms |
| Own replace all, 10,646 matches: build / apply | 0.41 / 20.2 ms |
| Undo of own replace all | 19.7 ms |
| Built-in replace all / its undo | 32.7 / 23.0 ms |

All are well under one frame, except replace all and its undo (about 20
ms, one-time actions: acceptable). The test platform does not paint, so
paint cost of many highlights is not in these numbers; the editor paints
only the visible rows. While the bar is open, re-scan on each new snapshot
on the background executor and drop stale results; a match-heavy regex
(11.8 ms) must not run on the UI thread per keystroke. Cap the highlight
count (for example 10,000) and show "10000+" if needed.

## Files

- `src/lib.rs`: `find::Matcher` (options, find all, replacement with
  captures, replace-all edit) and unit tests.
- `tests/editor.rs`: built-in search checks, own find bar checks, 1 MB
  speed test.
- `Cargo.lock`: copied from `spikes/s02-crlf/` (the S-01 lock plus the
  `test-support` crates).

Run: `cargo test -- --test-threads 1` (checks) and
`cargo test --release --test editor speed -- --nocapture` (numbers).
