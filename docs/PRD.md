# Sprigphora: Product Requirements Document

| Field | Value |
| --- | --- |
| Status | Draft v0.26 (V1.0-07: E-14 select and copy in the preview, #166) |
| Date | 2026-12-10 |
| License | MIT (public, free, open source) |
| Platform | macOS 14 Sonoma or later (Apple silicon and Intel) |
| Stack | Rust, gpui, gpui-component |
| Technical design | [TDD.md](TDD.md) |
| Bundle ID | `io.github.starlabs007.sprigphora` |

## 1. Summary

Sprigphora is a native macOS text editor for Markdown. It is fast and it is
small. It shows Markdown well and it edits Markdown well. It has git support
for writers who keep their notes and docs in git.

Sprigphora uses the look, the layout and the basic functions of
[Markforge](https://github.com/rescenedev/markforge) as its model. It
adds features that [Moeka](https://github.com/MoekaProject/moeka) has:
better Markdown syntax highlighting, themes, multiple workspaces, Mermaid,
outline and minimap.

Sprigphora is a new code base. We do not copy code from Markforge or Moeka.
We use them only to learn how features look and how they work.

## 2. Goals and non-goals

### 2.1 Goals

1. **Fast.** Open, scroll and type with no visible delay, also on large files.
2. **Native.** A real macOS app. No Electron. No web view for the main UI.
3. **Good Markdown.** Show and edit CommonMark + GFM correctly.
4. **Git built in.** Read and write git from the app: status, diff, blame,
   history, stage, commit, branch, push.
5. **Your own look.** Built-in themes, plus themes that the user loads from files.
6. **Open source.** Easy to build, easy to contribute to.

### 2.2 Non-goals (for v1)

- Planned for v1.1, not in the MVP: Live (WYSIWYG-like) editing mode,
  Mermaid diagrams, outline, minimap, more than one workspace per window,
  user theme files and more built-in themes, rendered Markdown diff, and all
  items marked v1.1 in §7.
- Windows and Linux.
- Export (HTML, PDF, PNG).
- Image paste and attachment management.
- AI features.
- More Markdown extensions. Planned after v1, in this order: emoji
  shortcodes, wiki links, math (KaTeX/LaTeX). pulldown-cmark parses all of
  them; math is last because it also needs a renderer.
- Localization. v1 is English only. Keep all UI text in one module, so that
  translation is easy to add later.
- Mac App Store release. (Possible later.)
- General code editor or IDE features (LSP, debugger, terminal).

## 3. Users

| User | Need |
| --- | --- |
| Developer | Reads and edits README files and docs in git repos. Wants diffs and commits without a terminal. |
| Technical writer | Writes long docs in several repos. Needs outline, search, tabs and Mermaid. |
| Note taker | Keeps notes in folders (often in git). Wants a calm, themed, fast place to read and write. |

## 4. References and what we take from them

**Rule for both references:** Sprigphora is a new, clean code base. Do not
copy or reuse code from Markforge or Moeka. Use their descriptions,
screenshots and behavior to learn what to build. You may read their code to
learn how they solve a problem, then write our own solution.

### 4.1 Markforge (MIT): model for look, layout and basic functions

Markforge is a gpui + gpui-component Markdown viewer and editor. We use it as
the model for how Sprigphora looks and for its basic functions. We do not
reuse its code.

Take these features and design ideas from Markforge:

- The window layout: custom title bar, left sidebar file tree, content area.
- The title bar: sidebar toggle, breadcrumb (folder › file), Edit/Preview
  toggle, Save button when the file is dirty, Open button.
- The translucent window backdrop with blur, and the more translucent sidebar
  (`backdrop_opacity` setting).
- The preview: rendered Markdown, with syntax highlighting in code fences.
- The source editor: a code editor with Markdown syntax highlighting.
- Live reload of files and folders that change on disk (debounced). For example, a folder that another app creates in a workspace appears in the tree.
- Zoom (⌘+ / ⌘- / ⌘0) for editor and preview.
- Light, dark and "follow system" appearance.
- Recent files, drag and drop, open from the command line.
- Settings as a JSON file in `~/Library/Application Support/Sprigphora/`,
  which the app opens in itself and applies on save.
- Unsaved-changes guard on close, quit, open and reload.
- Git through the system `git` CLI. This keeps SSH agents and credential
  helpers working the same as in the terminal.
- File tree git badges (M, A, U, !) and dots on folders with changes.
- The keyboard shortcuts in §7.12.

Do not take from Markforge (out of scope): docx/hwpx/pdf import, JSON
pretty-print view, Apple Notes import, auto-commit on save.

### 4.2 Moeka (GPL-3.0): reference for features only

Moeka is a large gpui Markdown editor. Its license is GPL-3.0 and
Sprigphora is MIT, so copied code would also be a license problem. Use Moeka
only to study behavior and design.

Study in Moeka:

- **Syntax highlighting.** Moeka parses Markdown with `pulldown-cmark` and
  colors inline syntax (markers, emphasis, links, code) in the source view.
  Code fences use `syntect` + `two-face` (many languages).
- **Themes.** 32 built-in themes (16 light, 16 dark), defined in Rust code.
  There are no user theme files. Each theme has a full color set for UI,
  text, Markdown syntax, code syntax (also used for diagrams), minimap and
  terminal. In "auto" mode it follows macOS, with a separate light theme and
  dark theme. A switch sets colorful or monochrome Markdown source colors,
  separately for light and dark.
- **Multiple workspaces.** Many workspace roots in one file tree. One root is
  open at a time; the others stay above or below as headers. Each workspace
  keeps its own tabs, splits, tree state and scroll position.
- **Mermaid.** Ondine (pure Rust) compiles Mermaid to SVG. Moeka sets theme
  colors in the SVG, rasterizes it with `resvg` on a background worker, and
  keeps a cache. One job per window, with a queue limit.
- **Outline.** Heading tree with collapse, kept per tab.
- **Minimap.** Left, right or off. Shows the viewport, and git change marks.
- **Workspace search, tabs, split panes, command palette.**

Do not copy this Moeka behavior: on save, Moeka adds whitespace and
formatting that the user did not type (for example, it aligns Markdown
tables). Sprigphora must never do this (see F-11).

## 5. Platform and technical constraints

This section has only the decisions that set what we build. The technical
design (crates, libraries, document model, git backend, file watch,
rendering, performance, tests) is in [TDD.md](TDD.md).

| Item | Decision |
| --- | --- |
| OS | macOS 14 Sonoma or later. Universal binary (arm64 + x86_64). |
| Language | Rust, stable toolchain, edition 2024. |
| UI | `gpui` (from Zed) and `gpui-component` (Longbridge). No web view for the main UI. |
| Markdown | CommonMark + GFM (see §7.5). |
| Mermaid | Ondine (MIT, pure Rust). Never blocks the UI. (v1.1) |
| Git | System `git` CLI (git 2.30 or later) for all git operations, read and write. When git is not installed, the editor works fully and git features are off, with a message. The app must not open the Apple "install Command Line Tools" dialog. |
| Source editor | v1.0: gpui-component `Input` (code-editor mode), if the M0 spike shows that it can show the Markdown styles of M-7. If it cannot, a custom editor element before M1. Live mode (v1.1) uses a custom element. |
| Dependencies | Only licenses that are compatible with MIT (no GPL). |
| Bundle ID | `io.github.starlabs007.sprigphora`. Do not change it: settings and saved state are stored under it. |
| Distribution | v1.0: source only. Users build the app themselves (`cargo` build steps in the README). Later, when an active Apple Developer ID is available: signed and notarized `.dmg` on GitHub Releases, and a Homebrew cask (the official cask repo requires signed and notarized apps). |
| Updates | No in-app updater in v1.0. Sparkle (or similar) only after signed releases start. |

## 6. Layout and UX

```
┌──────────────────────────────────────────────────────────────────────────┐
│ ● ● ●  [≡]  repo › docs › guide.md              [Read|Split|Source|Live] │  title bar
├───────────────┬──────────────────────────────────────────────┬─────┬─────┤
│ WORKSPACES    │ guide.md ●  │ README.md │ todo.md │          │     │     │  tabs
│ ▸ notes       ├──────────────────────────────────────────────┤ mini│ out │
│ ▾ sprigphora  │                                              │ map │ line│
│   ▸ docs   •  │   editor / preview / diff                    │     │     │
│     guide.md M│                                              │     │     │
│ ▸ blog        │                                              │     │     │
├───────────────┤                                              │     │     │
│ [Files|Git|🔍]│                                              │     │     │
├───────────────┴──────────────────────────────────────────────┴─────┴─────┤
│ main ↑1 ↓0 · 3 changes │ Ln 12, Col 4 │ 1,204 words │ 110% │ LF │ UTF-8  │  status bar
└──────────────────────────────────────────────────────────────────────────┘
```

- **Left sidebar** (⌘B): workspaces and file tree, git panel, search panel.
  A switch at the bottom (or top) selects the panel.
- **Content area**: tabs and one or more panes.
- **Right side** (v1.1): minimap next to the editor, and an outline panel (toggle).
- **Status bar**: branch and sync state, cursor position, word count (a click
  shows the file size, and a second click the word count again), notices; on
  the right the zoom (when it is not 100 %; a click resets it), the language
  of a file that is not Markdown, line endings and encoding. No view mode:
  the title bar mode switch shows it; a diff tab shows "Diff". The settings
  `ui.show_zoom`, `ui.show_word_count` and `ui.word_count_item` (K-1) control
  the zoom and word count items (POL-06).
- The look follows Markforge: translucent backdrop, quiet chrome, content first.

## 7. Functional requirements

Priority: **P0** = in v1.0 (the MVP). **v1.1** = planned for v1.1.
**P2** = later. The MVP has only P0 items, so that a working version is
ready as soon as possible.

### 7.1 Files and documents

| ID | Requirement | P |
| --- | --- | --- |
| F-1 | Open a file with ⌘O, drag and drop, Finder "Open With", or the command line. | P0 |
| F-2 | Register as an editor for `.md`, `.markdown`, `.mdown`, `.mkd`, `.txt`. | P0 |
| F-3 | Open any other text file with syntax highlighting by language (extension or file name; no match: plain text). These files open in Source mode only, with line numbers. `.txt` is plain text. A binary file does not open: a notice offers to open it with the default app. | P0 |
| F-4 | Save (⌘S), Save As (⌘⇧S). Write the file atomically (temp file + rename). | P0 |
| F-5 | Live reload when an open file changes on disk. If the buffer is dirty, ask the user. | P0 |
| F-6 | Unsaved-changes guard on close tab, close window, quit and reload. | P0 |
| F-7 | Recent files and recent workspaces (File ▸ Open Recent). | P0 |
| F-8 | New file, rename, move, delete (to Trash) from the file tree. | v1.1 |
| F-9 | Restore the session (workspace, open tabs, cursor, scroll, view mode) on restart. | P0 |
| F-10 | Keep the line endings and encoding of the file (UTF-8 required; show others read-only). | P0 |
| F-11 | **No passive edits.** Save writes exactly the text in the buffer. The app never changes the text by itself: no reformat, no table alignment, no whitespace trim, no added final newline, no change to line endings, list markers, Unicode form or encoding. A change of this type occurs only when the user starts a command for it, and the user can undo it. Reload from disk, git operations and session restore also never change file text. Reason: edits the user did not make add noise to the git diff. | P0 |

### 7.2 Workspaces and file tree

| ID | Requirement | P |
| --- | --- | --- |
| W-1 | Open a folder as the workspace of the window (⌘⇧O, drag and drop). v1.0 has one workspace for each window; open more windows for more folders. | P0 |
| W-2 | Show many workspaces in one sidebar. One workspace is expanded; the others show as headers. The user can reorder them. | v1.1 |
| W-3 | Each workspace keeps its own tabs, panes, tree expansion, selection and scroll. Switching restores them. | v1.1 |
| W-4 | File tree: lazy load folders, keyboard navigation (↑ ↓ ← → ⏎), filter by name. | P0 |
| W-5 | Hide files from `.gitignore` and hidden files (setting). Show Markdown files first or only (setting). The tree never shows `.git` and items that macOS makes (`.DS_Store`, `._*` and others, TDD §8.1). | v1.1 |
| W-6 | Show git badges on files and change dots on folders. | P0 |
| W-7 | Watch each workspace folder (recursive). When another app creates, deletes, renames or moves a file or folder, update the tree (debounced). Keep expansion and selection. | P0 |
| W-8 | Reveal current file in tree. Reveal in Finder. Copy path. | v1.1 |
| W-9 | Starred files across workspaces. | P2 |

### 7.3 Tabs and panes

| ID | Requirement | P |
| --- | --- | --- |
| T-1 | Open each document in a tab. Show a dirty dot. Close (⌘W), reopen closed (⌘⇧T). A file that closed in the window and opens again (⌘⇧T, the file tree, Quick Open, ⌘O, a search result, a link, Open Recent) gets back its view state: mode, split layouts, cursor and scroll; a diff tab its layout. The window keeps the last 50 of these states, also after a restart (session). Setting `view.restore_view_state` (default on); off, these opens are as for a new tab (POL-07). | P0 |
| T-2 | Next/previous tab in bar order (⌘⇧[ / ⌘⇧]), go to tab 1–9 (⌘1–⌘9). ⌃Tab (POL-05): a tap goes to the last used tab, so taps swap the last two tabs. With ⌃ held, the first Tab goes to the last used tab and each next Tab to the tab on the right. ⌃⇧Tab goes to the tab on the left (tap or held). Both wrap around. After ⌃ is released, the tab where the switch started is the last used tab. No switcher panel. The last-used order is per window and not saved with the session. | P0 |
| T-3 | Reorder tabs with drag. Pin a tab. | v1.1 |
| T-4 | Preview tab: a single click in the tree opens a temporary tab; edit or double click keeps it. | v1.1 |
| T-5 | Split the editor area into two panes (left/right). Each pane can use Split mode. No free grid splits; add them only if users ask. | v1.1 |
| T-6 | Quick Open (⌘P): find files in all workspaces by a part of their path (substring match, not fuzzy). Files that `.gitignore` ignores do not show. | P0 |
| T-7 | Command palette (⌘⇧P) for all actions. | v1.1 |

### 7.4 Editing and view modes

Sprigphora has these view modes for a Markdown document: Read, Split
vertical, Split horizontal and Source in v1.0, and Live in v1.1. The user switches
with the title bar control or shortcuts. The choice is per tab, and a default is in settings.

**Mode changes come from the user only.** Only a mode command (the title bar
control, ⌘E, the View menu) changes the mode of an open tab. No other
feature changes the mode as a side effect. A feature that needs a pane that
the mode does not show (the editor or the preview) works in the pane that
shows, or it is disabled. A file opens in a new tab in the default mode of
opened files, and a new file (⌘N) in the default mode of new files, which
shows the editor (K-2, settings `view.open_file_mode` and
`view.new_file_mode`), except files that open in Source mode (F-3, P-3).
A reopened or restored tab keeps its own mode (T-1, F-9). A reopened tab
is a file that closed in the window and opens again, in any way; with the
setting `view.restore_view_state` off, it opens as a new tab does. A tab
restored at launch always keeps its mode. For example,
find (E-8) works in the preview in Read mode, and in the editor in a split
mode, where the preview marks the matches too.

| ID | Requirement | P |
| --- | --- | --- |
| E-1 | **Read mode**: rendered preview only, full width (Markforge viewer). | P0 |
| E-1a | **Source mode**: source editor only, full width, no preview. The preview does not update while the tab is in Source mode. | P0 |
| E-2 | **Vertical split** (left/right): source editor and rendered preview side by side. Default: editor left, preview right, 50% each. | P0 |
| E-2a | **Horizontal split** (top/bottom): preview and source editor stacked. Default: preview on top at 30% of the height, editor below at 70%. | P0 |
| E-2b | In both splits, the user drags the divider to change the sizes. Keep a minimum size for each side. Double-click the divider to reset to the default. | P0 |
| E-2c | In both splits, the user can swap the two sides (editor left/right, preview top/bottom). | P0 |
| E-2d | Remember the split direction, sizes and side order as the default for new tabs (settings). | v1.1 |
| E-3 | Split mode: scroll sync between source and preview (by block / source line). On by default; the user can turn it off. View ▸ Scroll Sync (checkmark) turns it off or on for the window; a new window starts from the setting. | P0 |
| E-4 | Split mode: preview updates after a short debounce (about 100 ms) and does not block typing. | P0 |
| E-5 | **Live mode** (WYSIWYG-like, as in Typora/Moeka): one editable surface. Blocks show rendered; the block (or inline span) under the cursor shows its Markdown source. | v1.1 |
| E-6 | Live mode: tables, task lists, code blocks and Mermaid render in place. Click a task box to toggle it. | v1.1 |
| E-7 | Source editor: line numbers, soft wrap, current line highlight, auto indent, bracket pairs. Enter keeps the indent of the line and adds no level (4 spaces make a code block). Bracket pairs: `()`, `[]`, `{}` only; not `*` and `_` (list markers; emphasis is a command), not quotes, not `` ` `` (a typed fence would get a fourth backtick). | P0 |
| E-8 | Undo/redo, find and replace in file (⌘F / ⌥⌘F) with case, whole word and regex options. In Read mode, find searches the text that the preview shows (link labels, code, table cells; not link URLs, image alt text in paragraphs or collapsed front matter) and the mode stays Read; replace is disabled there (the preview cannot be edited). In a split mode, find searches the editor (the editor keeps the focus; a click in the preview does not take it), and the preview marks the editor matches whose text it shows; it scrolls with the editor only if scroll sync is on. ⌘F and ⌥⌘F put the selected text (one line) in the find field; with no selection, the find field keeps the last query. There is no separate Use Selection for Find command (macOS uses ⌘E for it, which is Cycle view mode). The find bar keeps the last query and options per window. | P0 |
| E-9 | Multiple cursors (⌥-click, ⌘D add next match). | v1.1 |
| E-10 | Markdown commands: bold, italic, code, link, heading level, list, task, quote. List continuation on Enter. Markers: `**` and `*`. A command with a selection wraps or toggles it; with no selection, it inserts the markers with the cursor between them. List and quote commands toggle all selected lines. Enter after a list item inserts the next marker (same bullet; next number, other lines are not renumbered; `[ ] ` after a task); Enter on an empty item removes its marker. Tab / ⇧Tab indent / outdent a list item with its child lines. Format menu. Heading 1–6 set the level; Remove Heading makes heading lines paragraphs, and is enabled only when a selected line is a heading. | P0 |
| E-11 | Folding of headings and code blocks. | P2 |
| E-12 | Zoom editor and preview (⌘+ / ⌘- / ⌘0): 10 % steps from 50 % to 300 %, per window. The UI font does not change. The zoom is not written to the settings file. | P0 |
| E-13 | Find history: ↑ / ↓ in the find field show earlier queries. | v1.1 |
| E-14 | Read mode and the preview of split modes: select text with the mouse (drag, double-click word, triple-click paragraph, shift-click) and ⌘A. ⌘C copies the selected text as plain text: the rendered text with no Markdown markers and no formatting. | P0 |

### 7.5 Markdown support and syntax highlighting

| ID | Requirement | P |
| --- | --- | --- |
| M-1 | Full CommonMark (current spec). | P0 |
| M-2 | GFM: tables (with alignment), task lists, strikethrough, autolinks, footnotes. | P0 |
| M-3 | GFM alerts (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`). | P0 |
| M-4 | Raw HTML: render safe inline/block HTML subset; never run scripts. | v1.1 |
| M-5 | Images: show local and remote images in preview. Relative paths resolve from the document folder. Remote images load by default; a setting blocks them. Formats: PNG, JPEG, GIF (also animated), WebP; local images also SVG, BMP, ICO and TIFF; remote SVG not in v1.0. Images over the size limits (TDD §9.1) show a placeholder. | P0 |
| M-6 | Links: ⌘-click opens a relative `.md` link in a tab, a heading anchor in place, and a URL in the browser. | P0 |
| M-7 | **Source highlighting**: color each Markdown element in the source: heading markers and text by level, emphasis, strong, strikethrough, inline code, links (text, URL, title separate), images, lists and task markers, quotes, tables (pipes, header), HTML, footnotes, and dim syntax markers. Quality target: as good as Moeka. | P0 |
| M-8 | Code fences: highlight by language in source and preview. Support at least 40 common languages. In the preview, a code block shows its language name and a copy button. | P0 |
| M-9 | Highlighting is incremental (only changed region) and never blocks typing. | P0 |
| M-10 | Front matter: a YAML (`---`) or TOML (`+++`) block at the start of the file. The source editor highlights it as YAML/TOML. The preview shows it as a dim, collapsible block, not as normal text. | P0 |

Note on M-7: block-level highlighting alone is not sufficient. Moeka is
better because it also colors inline structure (emphasis, links, code). We
must do the same. The method is in TDD §7.2.

### 7.6 Mermaid diagrams (v1.1)

This whole section moves to v1.1. The MVP does not include it.

| ID | Requirement | P |
| --- | --- | --- |
| D-1 | Render ```` ```mermaid ```` fences in the preview (and in Live mode from v1.1). | v1.1 |
| D-2 | Renderer: Ondine (pure Rust) compiles source to SVG. `resvg` rasterizes the SVG to an image at the display scale. | v1.1 |
| D-3 | Theme the diagram with the app theme colors (background, foreground, lines, accents, series colors) and the app font. Re-render on theme change. | v1.1 |
| D-4 | Run all rendering on a background worker. Show a placeholder while it runs. Never block the UI thread. | v1.1 |
| D-5 | Cache results by hash of (source, theme, scale). Limit the queue; drop stale jobs when the source changes. | v1.1 |
| D-6 | On error, show the error message and the source in the block. Do not crash. | v1.1 |
| D-7 | Zoom and pan a diagram in a modal view. Copy diagram as SVG/PNG. | P2 |
| D-8 | Fallback renderer (WKWebView + mermaid.js, offscreen) for diagram types Ondine does not support. | P2 |

### 7.7 Outline (v1.1)

This whole section moves to v1.1. The MVP does not include it.

| ID | Requirement | P |
| --- | --- | --- |
| O-1 | Show a heading tree (H1–H6) for the active document in a side panel (toggle ⌥⌘O). | v1.1 |
| O-2 | Click a heading to scroll the editor and preview to it. | v1.1 |
| O-3 | Highlight the heading at the current scroll position. | v1.1 |
| O-4 | Collapse and expand sections. Keep the state per tab. | v1.1 |
| O-5 | Update the outline after edits (debounced, background parse). | v1.1 |
| O-6 | Filter headings by text. Drag headings to move sections. | P2 |

### 7.8 Minimap (v1.1)

This whole section moves to v1.1. The MVP does not include it.

| ID | Requirement | P |
| --- | --- | --- |
| N-1 | Show a minimap of the source next to the editor. Setting: left, right or off. | v1.1 |
| N-2 | Show the visible region. Click or drag to scroll. | v1.1 |
| N-3 | Use syntax colors in the minimap. | v1.1 |
| N-4 | Show git change marks (added, modified, deleted) and search matches. | v1.1 |
| N-5 | Show heading names as labels in the minimap (optional). | P2 |
| N-6 | Render the minimap from a cached snapshot so it stays fast on large files. | v1.1 |

### 7.9 Workspace search

| ID | Requirement | P |
| --- | --- | --- |
| S-1 | Search text in the workspace of the window (⌘⇧F). Options: case, whole word, regex. | P0 |
| S-2 | Respect `.gitignore`. Include/exclude glob filters. | P0 |
| S-3 | Stream results as they come, grouped by file, with line preview and match highlight. | P0 |
| S-4 | Click a result to open the file at the match. An open tab keeps its mode: each pane that shows (editor, preview) scrolls to the match (§7.4). In a split mode with scroll sync off, the preview of a tab that already shows the file does not scroll; it marks the match, as for find (E-8). | P0 |
| S-5 | Search and replace across files, with preview and confirm. | v1.1 |
| S-6 | Search across workspaces: all workspaces of the window (with W-2), with a toggle for the current workspace only. | v1.1 |

### 7.10 Git

All git commands run in the background. The UI never waits for git.

**Read**

| ID | Requirement | P |
| --- | --- | --- |
| G-1 | Find the repository for each workspace and file. Support many repos in one session. | P0 |
| G-2 | Status: show staged, unstaged, untracked and conflicted files in a Git panel and as tree badges. Refresh on file events and on window focus. | P0 |
| G-3 | Branch and sync state (ahead/behind) in the status bar. (Not also in the title bar: the same text twice, #123.) | P0 |
| G-4 | Gutter marks in the editor for added, modified and deleted lines vs. HEAD (or index). In Read mode there is no editor, so there are no marks; the mode does not change (§7.4). | P0 |
| G-5 | Blame: show author, date and message per line (toggle, as a gutter or on hover). | v1.1 |
| G-6 | History: list commits for the file or the repository. Open a file at a revision read-only, in a new tab in the default mode (§7.4). | v1.1 |

**Diff**

| ID | Requirement | P |
| --- | --- | --- |
| G-7 | Source diff, **side by side**: old left, new right, aligned lines, word-level changes. | P0 |
| G-8 | Source diff, **inline** (unified): one column with removed and added lines. | P0 |
| G-9 | **Rendered Markdown diff**: show the rendered document with added blocks marked green, removed blocks red, and changed blocks with word-level marks. Side by side and inline. Build block marks first, then word marks. | v1.1 |
| G-10 | Diff targets: working tree vs. index, index vs. HEAD, working tree vs. HEAD, any commit vs. its parent, two commits. | P0 (first three), v1.1 (rest) |
| G-11 | Navigate hunks (next/previous). Toggle whitespace changes. | v1.1 |

**Write**

| ID | Requirement | P |
| --- | --- | --- |
| G-12 | Stage and unstage files. | P0 |
| G-13 | Stage and unstage hunks (and lines) from the diff view. | v1.1 |
| G-14 | Discard changes to a file, with confirm (an untracked file goes to the Trash). Revert a hunk from the gutter: an edit of the buffer that undo takes back, so no confirm, and nothing is written before a save (#152). | P0 |
| G-15 | Commit with a message editor (summary + body). Amend last commit. | P0 |
| G-16 | Branches: list, create, switch (checkout), delete (with confirm). | P0 |
| G-17 | Fetch, pull (fast-forward or rebase per git config), push. Set upstream on first push. No force push and no automatic fetch (#151). Abort a merge or rebase in progress, with confirm (#161). | P0 |
| G-18 | Show progress and errors for remote operations. Auth uses the user's git config (SSH agent, credential helper). | P0 |
| G-19 | Conflicts: mark conflicted files; open them with conflict highlight in the editor. A new tab opens in the default mode, and an open tab keeps its mode (§7.4). | v1.1 |
| G-20 | Stash, tags, merge, rebase UI. | P2 |

### 7.11 Themes and appearance

| ID | Requirement | P |
| --- | --- | --- |
| A-1 | Built-in themes in v1.0: Default Light and Default Dark. | P0 |
| A-1a | More built-in themes: at least 8, light and dark (for example Default Light, Default Dark, Solarized, Nord, Catppuccin, Gruvbox, Tokyo Night, One Dark). Default Light and Default Dark are our own designs. Adapt the others from gpui-component's bundled themes (Apache-2.0, list in `THIRD_PARTY_NOTICES.md`) and add our Markdown and diff keys. | v1.1 |
| A-2 | Appearance setting: light, dark, or "follow macOS". | P0 |
| A-2a | For "follow macOS": the user picks one light theme and one dark theme. The app changes between them when macOS changes appearance. | v1.1 |
| A-2b | Markdown source colors: "colorful" or "monochrome" switch, set separately for the light and the dark theme. | v1.1 |
| A-3 | **User themes from files**: load JSON theme files from `~/Library/Application Support/Sprigphora/themes/`. Use the gpui-component theme format (UI colors + `highlight` syntax colors) with Sprigphora extension keys (Markdown tokens, minimap, diff, Mermaid). | v1.1 |
| A-3a | **Markdown token styles**: each Markdown token of M-7 has its own theme key: heading markers and text for each level (H1–H6), emphasis, strong, strikethrough, inline code, link text, link URL, link title, image, list marker, task marker (open and done), quote, table pipes and header, HTML, footnote, front matter, and syntax markers. Each key can set foreground color, background color, font weight, italic, underline and strikethrough. Example: strong text can be bold and also have its own color. The preview uses the same keys where they apply (for example strong, emphasis, links, inline code). Built-in themes use this token model from v1.0. Users change it with theme files (A-3, v1.1). | P0 |
| A-4 | Watch the themes folder. Reload a theme when its file changes (hot reload). | v1.1 |
| A-5 | Validate theme files. Show errors in a notification. Fill missing keys from the base light/dark theme. | v1.1 |
| A-6 | Publish a JSON schema for theme files, and document every key. | v1.1 |
| A-7 | Theme picker with live preview (from command palette). | v1.1 |
| A-8 | Import VS Code color themes (`.json`) with a converter. | P2 |
| A-9 | Fonts: separate settings for UI, editor and preview fonts and sizes. Content width for preview. | P0 |
| A-10 | Window backdrop opacity and blur (Markforge style). | v1.1 |

### 7.12 Settings and keyboard

| ID | Requirement | P |
| --- | --- | --- |
| K-1 | Settings in a JSON file (Markforge style). ⌘, opens it in a tab, as any other JSON file. Changes apply on save, and when another app changes the file. | P0 |
| K-2 | Show errors for invalid settings. Keep the last good values. | P0 |
| K-3 | Settings UI panel for common settings. | P2 |
| K-4 | User key bindings in a JSON file. | v1.1 |
| K-5 | Default shortcuts follow macOS and Markforge (table below). | P0 |

Default shortcuts (draft):

| Action | Key |
| --- | --- |
| Open file / Add workspace folder | ⌘O / ⌘⇧O |
| Quick Open / Command palette (v1.1) | ⌘P / ⌘⇧P |
| Toggle sidebar | ⌘B |
| Cycle view mode (Read / Split vertical / Split horizontal / Source; Live from v1.1) | ⌘E |
| Swap split sides | ⌥⌘E |
| Toggle scroll sync | View menu |
| Toggle outline / minimap (v1.1) | ⌥⌘O / ⌥⌘M |
| Find / Replace / Search workspace | ⌘F / ⌥⌘F / ⌘⇧F |
| Find next / previous | ⌘G / ⌘⇧G |
| Git panel / Diff current file | ⌃⇧G / ⌘D |
| Save / Save As | ⌘S / ⌘⇧S |
| Close tab / Close all tabs / Reopen closed tab | ⌘W / ⌥⌘W / ⌘⇧T |
| Zoom in / out / reset | ⌘+ / ⌘- / ⌘0 |
| Read mode: start / end of document | ⌘↑ or Home / ⌘↓ or End |
| Read mode: page up / down; line up / down | Page Up or ⇧Space / Page Down or Space; ↑ / ↓ |
| Settings | ⌘, |
| Bold / Italic / Inline code / Link | ⌘⇧B / ⌘I / ⌘⇧C / ⌘K |
| Heading 1–6 / Remove heading | ⌥⌘1–⌥⌘6 / ⌥⌘0 |
| Bullet / Numbered / Task list | ⌘⇧8 / ⌘⇧7 / ⌘⇧9 |
| Quote | ⌘⇧. |

## 8. Non-functional requirements

### 8.1 Performance targets

Measure on a base Apple silicon Mac (M1, 8 GB) unless noted.

| ID | Target |
| --- | --- |
| P-1 | Cold start to first frame: under 400 ms. Under 700 ms with last session restore. |
| P-2 | Typing latency (key to pixel): under 16 ms at the 95th percentile in a 1 MB Markdown file. Support 120 Hz ProMotion. |
| P-3 | Open a 1 MB Markdown file: editable in under 200 ms. 10 MB file: opens, may turn off some features (show a notice). |
| P-4 | Scroll at full display frame rate in editor, preview and diff. |
| P-5 | Split-mode preview update: under 100 ms after the debounce for a 100 KB file. |
| P-6 | Workspace search: first results in under 100 ms in a 10,000-file workspace. |
| P-7 | Git status refresh does not drop frames. Large repos (100,000 files) stay usable. |
| P-8 | Idle CPU near 0%. No redraw when nothing changes. |
| P-9 | Memory: under 200 MB with 3 workspaces and 10 tabs open. |
| P-10 | App bundle: under 40 MB (compressed `.dmg`). |

### 8.2 Quality

- **No passive edits.** The app never adds an edit that the user did not start or approve (see F-11). Reason: such edits put changes in the git diff that the user did not make, and these hide the real changes. Tests check that open + save without edits gives a byte-identical file.
- **No data loss.** Atomic saves. Never overwrite a file that changed on
  disk without asking. Crash recovery for unsaved buffers (v1.1).
- **Stable.** A bad Markdown file, theme or diagram never crashes the app.
- **Accessible.** VoiceOver labels on controls (as far as gpui allows),
  full keyboard use, respect "Reduce motion" and "Increase contrast".
- **Private.** No telemetry. No network calls except git remotes and remote
  images (setting to block).
- **Secure.** No script execution from documents. Sanitize HTML. Image data
  from documents and servers is decoded only by memory-safe decoders, with
  size limits (#59).

### 8.3 Engineering

- CI on GitHub Actions: format, lint (no warnings), tests, release build.
- Automatic tests for F-11 (no passive edits) block a merge when they fail.
- Benchmarks for P-2, P-3, P-5. CI warns on regression.
- Release (v1.0): tagged source release with build steps. CI builds a universal binary to prove the build works.
- Release (later, needs an active Developer ID): signed, notarized, universal binary, `.dmg`, Homebrew cask.
- `THIRD_PARTY_NOTICES.md` for all dependencies.
- Test strategy, tools and layers: TDD §13.

## 9. Architecture

The architecture, the crate layout and the design rules are in
[TDD.md](TDD.md) (§2 and §3).

## 10. Milestones

| Milestone | Content |
| --- | --- |
| M0 Foundation | Repo setup, CI, app shell in the Markforge style: window, title bar, one workspace, file tree, Read and Split modes, settings, built-in light/dark. Spikes: inline Markdown styles (M-7) in gpui-component `Input`, and the other spikes in TDD §16. |
| M1 Editor core | Tabs, Quick Open, Source mode (E-1a), Markdown source highlighting (M-7), code fence highlighting, syntax highlighting of other text files (F-3), find/replace, Markdown commands and list continuation (E-10), auto indent and bracket pairs (E-7), zoom (E-12) and the scroll sync toggle (E-3), live reload, the unsaved-changes guard (F-6), settings in a tab and the default view mode (K-1, K-2), large files (§8.1 P-3: Source mode and a notice), session restore, recent items (F-7), open files from ⌘O, drops, Finder, the Dock and the command line (F-1), the `.app` bundle with document types (F-2), remote images in the preview (M-5), no-passive-edit tests (F-11) with an end-to-end test of the M1 flows, the manual smoke checklist. Minimum macOS 14. |
| M2 Search | Workspace search in the workspace of the window (S-1 to S-4): results that stream in and stay current, open at a match, and the end-to-end test of the search flow (F-11). Search across workspaces (S-6) is v1.1. |
| M3 Git read | Status, badges, the Git panel, gutter marks, side-by-side and inline source diff, Compare (disk ↔ buffer) in the bar of F-5, the end-to-end test of the git read flow (F-11), and P-7 on a 100,000-file repository. |
| M4 Git write | Stage/unstage, discard (an untracked file to the Trash), commit and amend, branches (list, create, switch, delete), fetch/pull/push with progress and errors, hunk revert from the gutter, the Git menu, the end-to-end test of the git write flow (F-11), and P-7 for writes on a 100,000-file repository. |
| v1.0 | Performance pass against §8.1 (first: start-up P-1 and a large file opened at start-up P-3, #100), accessibility pass, tagged source release with build steps. (Signed `.dmg` and Homebrew cask when a Developer ID is active.) |
| v1.1 | Live mode (E-5, E-6, see risk R-1), Mermaid (§7.6), outline (§7.7), minimap (§7.8), multiple workspaces, user themes, rendered diff, blame, history, command palette, and the other v1.1 items in §7. |

Design work for Live mode (block model, editor element) can start during
M2–M4, because it is the largest single piece.

## 11. Risks

| ID | Risk | Mitigation |
| --- | --- | --- |
| R-1 | **Live mode is large work.** gpui-component `Input` is a code editor and `TextView` is read-only. Neither does WYSIWYG. Moeka built a custom editor element (very large). | Decided: Live mode moves to v1.1. v1.0 ships Read and Split modes. Build Live mode as a custom gpui element on our block model. |
| R-2 | gpui has no stable API and changes often. | Pin gpui and gpui-component revisions. Update on a schedule. Vendor and patch when needed. |
| R-3 | Ondine does not support every Mermaid diagram type or option. | Show a clear message for unsupported types. Track coverage. WKWebView fallback (D-8) later. |
| R-4 | Code copied from a reference app brings its design problems, and Moeka code (GPL-3.0) would force GPL on Sprigphora. | Decided: no code from Markforge or Moeka. Study behavior and look only. Code review rule. |
| R-5 | Git CLI output parsing is fragile across git versions. | Use porcelain v2 / `-z` formats. Require git ≥ 2.30. Test against several versions. |
| R-6 | Inline Markdown highlighting on every key press is slow in big files. | Incremental re-parse of the changed block only; cap features above a size limit (P-3). |
| R-7 | Translucent backdrop costs GPU time on older Intel Macs. | Setting to turn it off; auto-off when "Reduce transparency" is on. |

## 12. Open questions

None at this time. All earlier questions are resolved in this document.
