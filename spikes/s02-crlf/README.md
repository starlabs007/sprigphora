# S-02 (Spike): `Input` line-ending behavior (CRLF)

Issue: #3. Throwaway code. Not part of the app workspace.

## Result

**Decision: path B. Load normalizes `"\r\n"` to `"\n"`. Save restores
`"\r\n"` for CrLf files. The editor rope never contains `"\r"`.** A small
Paste guard in our editor view keeps `"\r"` out of the rope.

`encode(decode(bytes)) == bytes` holds on all fixtures and on an exhaustive
check of all byte strings of length 6 or less over `a`, ` `, `\r`, `\n`.

## What `Input` does with `"\r\n"` (gpui-component 0.12.0)

All results come from `tests/editor.rs` (a real `EditorState` in the gpui
test context, Markdown language, code editor mode).

| Check | Result |
| --- | --- |
| Load LF, CRLF, no final newline; read rope with no edit | Bytes identical. `Input` does not change `"\r\n"`. |
| Type one character on a CRLF file | Only that character changes. |
| Undo | Restores the exact bytes. |
| Cursor: Right / Left over `"\r\n"` | Moves over `"\r\n"` as one step. |
| Shift+Right at line end | Selects `"\r\n"` (both bytes). |
| End key; set cursor between `\r` and `\n` | Cursor goes before `"\r"`. It never stops inside `"\r\n"`. |
| Up / Down | Correct. |
| Backspace at line start, Delete at line end | Removes both bytes. |
| Line count | Correct (lines split on `"\n"`). |
| Line content and length | **Include the `"\r"`.** `line(0)` of `"# T\r\n"` is `"# T\r"`. Columns and `line_len` count it. |
| **Enter on a CRLF file** | **Inserts `"\n"`, not `"\r\n"`.** The file becomes mixed. |
| **Paste of `"p\r\nq"`** | **Inserted as is.** An LF file becomes mixed. |
| Copy from CRLF text | Clipboard gets `"\r\n"`. |

## Options

- **A. Keep text as on disk (`"\r\n"` in the rope).** Needs our own Enter
  (and smart indent, bracket split, list continuation), our own Paste, and
  every parser, highlighter and search to handle `"\r"` at line end (our
  S-01 highlighter, block model, `$` in regex, column numbers). Many places
  to get wrong. Each miss is an F-11 bug.
- **B. Normalize on load, restore on save.** `Input` and all our code only
  see `"\n"`. Enter is correct with no change. One place to guard: text that
  comes into the rope with a `"\r"` (Paste). Round trip is exact because
  C-5 already opens mixed and `"\r"`-only files read-only, so a CrLf file
  has no bare `"\n"` to lose.

B wins: one transform at the edge, no `"\r"` anywhere inside.

## Path B details

- `src/lib.rs` `codec`: `decode` (BOM, UTF-8, ending detection, normalize),
  `encode` (restore, BOM), `normalize_insert` (`"\r\n"` and bare `"\r"` to
  `"\n"`).
- Paste guard (`tests/editor.rs`, `Harness::render`): a `capture_action`
  for `Paste` on the parent of `Editor`. If the clipboard text has `"\r"`,
  it calls `EditorState::replace(normalized)` and stops propagation. Else
  `Input` pastes as usual. Tested: one undo step, works with two cursors.
  The system clipboard is not changed.
- Known gap: when the clipboard has `"\r"` and the number of cursors equals
  the number of lines, `Input` would put one line per cursor. The guard
  pastes all text at each cursor. Rare; accept for v1.0.
- Other ways for `"\r"` to enter (drag and drop of text, IME, services):
  not seen in gpui-component 0.12. Safety net for the app: on each snapshot
  (C-1), `debug_assert!(!text.contains('\r'))`, and `encode` maps any
  `"\r\n"` that got in to the file's ending, so a save never writes a
  mixed file.
- Clipboard on copy: `Input` copies `"\n"` (rope text). This is what
  macOS apps expect.

## Run

```
cargo test -- --nocapture --test-threads 1
```

Needs network for the first build (crates.io) and write access to
`~/.cargo` (run outside the Claude Code sandbox).
