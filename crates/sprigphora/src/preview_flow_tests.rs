//! UI flow of Read mode (issue #26, TDD §13.2 flow 1): open workspace →
//! open a file from the tree → the preview shows the blocks → no write to
//! disk (F-11). Also links (M-6), the scroll anchor, front matter, the
//! read-only notices (F-10, C-5) and the Read mode scroll keys (POL-09).

use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{
    DocumentView, FileTreeView, PreviewView, SettingsStore, ThemeStore, ViewMode, WorkspaceView,
    code::{self, CodeKey},
    preview::{self, LinkTarget, Node},
    strings,
};
use tempfile::TempDir;

use crate::app::{init, open_folders, open_workspace_window};

/// The Read mode fixture folder (`fixtures/preview/`).
fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/preview")
}

/// A workspace with the Read mode fixture and the files of `extra`.
fn workspace(extra: &[(&str, &[u8])]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = fixture_dir();
    fs::create_dir_all(dir.path().join("images")).unwrap();
    for file in ["read-mode.md", "other.md", "images/sprig.png"] {
        fs::copy(src.join(file), dir.path().join(file)).unwrap();
    }
    for (name, bytes) in extra {
        fs::write(dir.path().join(name), bytes).unwrap();
    }
    dir
}

/// Bytes and modification time of every file below `root`.
fn disk_state(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    let mut files: Vec<_> =
        sprig_workspace::walk_files(root, sprig_workspace::IgnoredFiles::Include)
            .into_iter()
            .map(|p| {
                let path = root.join(&p);
                let mtime = fs::metadata(&path).unwrap().modified().unwrap();
                (p, fs::read(&path).unwrap(), mtime)
            })
            .collect();
    files.sort();
    files
}

struct Flow {
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    tree: Entity<FileTreeView>,
    root: PathBuf,
}

fn open(dir: &TempDir, cx: &mut TestAppContext) -> Flow {
    cx.update(init);
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let tree = cx
        .read(|cx| view.read(cx).file_tree().cloned())
        .expect("the tree exists");
    Flow {
        handle,
        view,
        tree,
        root: fs::canonicalize(dir.path()).unwrap(),
    }
}

impl Flow {
    /// Open `name` (a file in the workspace folder) as the tree does.
    fn open_file(&self, name: &str, cx: &mut TestAppContext) {
        let path = self.root.join(name);
        self.view
            .update(cx, |view, cx| view.open_file(path, None, cx));
        self.draw(cx);
    }

    fn draw(&self, cx: &mut TestAppContext) {
        cx.run_until_parked();
        cx.update(|cx| {
            self.handle
                .update(cx, |_, window, cx| window.render_frame(cx))
                .unwrap()
        });
        cx.run_until_parked();
    }

    fn preview(&self, cx: &TestAppContext) -> Entity<PreviewView> {
        cx.read(|cx| self.view.read(cx).preview(cx))
            .expect("a file is open")
    }

    fn preview_path(&self, cx: &TestAppContext) -> Option<PathBuf> {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).path().map(Path::to_path_buf))
    }

    fn top_item(&self, cx: &TestAppContext) -> usize {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).scroll_top().item_ix)
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a file is open")
    }

    /// The notice of the active document (read-only or cannot open).
    fn notice(&self, cx: &TestAppContext) -> Option<String> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).notice().map(|n| n.to_string()))
    }

    fn set_mode(&self, mode: ViewMode, cx: &mut TestAppContext) {
        let document = self.document(cx);
        document.update_in(&mut self.visual(cx), |document, window, cx| {
            document.set_mode(mode, window, cx);
        });
        self.draw(cx);
    }

    fn bounds(
        &self,
        selector: &'static str,
        cx: &TestAppContext,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.visual(cx).debug_bounds(selector)
    }

    /// Give the preview the focus, as in Read mode after a click.
    fn focus_preview(&self, cx: &mut TestAppContext) {
        let preview = self.preview(cx);
        cx.update(|cx| {
            self.handle.update(cx, |_, window, cx| {
                let handle = gpui::Focusable::focus_handle(preview.read(cx), cx);
                window.focus(&handle, cx);
            })
        })
        .unwrap();
    }

    fn mode(&self, cx: &TestAppContext) -> ViewMode {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).mode())
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn scroll_offset(&self, cx: &TestAppContext) -> gpui::Pixels {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).scroll_offset())
    }

    /// One line of body text in the preview, at its font size and zoom.
    fn text_line(&self, cx: &TestAppContext) -> gpui::Pixels {
        let preview = self.preview(cx);
        cx.read(|cx| {
            let font_size = px(SettingsStore::global(cx).settings().preview.font_size);
            preview::text_line_height(preview.read(cx).zoom().apply(font_size))
        })
    }

    fn editor_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    fn max_scroll_offset(&self, cx: &TestAppContext) -> gpui::Pixels {
        let preview = self.preview(cx);
        cx.read(|cx| preview.read(cx).max_scroll_offset())
    }
}

/// Paragraphs to put below a link target, so that the list can scroll the
/// target to the top (the list does not scroll past the end).
fn filler() -> String {
    "Some text.\n\n".repeat(80)
}

/// The kind name of each top-level item.
fn kinds(preview: &PreviewView) -> Vec<&'static str> {
    preview
        .document()
        .items
        .iter()
        .map(|item| match item.node {
            Node::FrontMatter { .. } => "front matter",
            Node::Heading { .. } => "heading",
            Node::Paragraph(_) => "paragraph",
            Node::Code { .. } => "code",
            Node::List(_) => "list",
            Node::Quote { alert: None, .. } => "quote",
            Node::Quote { alert: Some(_), .. } => "alert",
            Node::Table { .. } => "table",
            Node::Html { .. } => "html",
            Node::FootnoteDef { .. } => "footnote",
            Node::Rule => "rule",
        })
        .collect()
}

#[gpui::test]
fn open_from_tree_shows_the_preview_and_writes_nothing(cx: &mut TestAppContext) {
    let dir = workspace(&[]);
    let before = disk_state(dir.path());
    let flow = open(&dir, cx);

    // Tree rows: images/, other.md, read-mode.md. Select read-mode.md, ⏎.
    let focus = flow.tree.clone();
    cx.update(|cx| {
        flow.handle.update(cx, |_, window, cx| {
            let handle = gpui::Focusable::focus_handle(focus.read(cx), cx);
            window.focus(&handle, cx);
        })
    })
    .unwrap();
    cx.simulate_keystrokes(flow.handle, "down down down enter");
    flow.draw(cx);

    let file = flow.root.join("read-mode.md");
    assert_eq!(flow.preview_path(cx), Some(file.clone()));
    let active = cx.read(|cx| {
        let ws = flow.view.read(cx).workspace().unwrap().read(cx);
        ws.state().active_file().map(Path::to_path_buf)
    });
    assert_eq!(active, Some(file));
    let preview = flow.preview(cx);
    cx.read(|cx| {
        let preview = preview.read(cx);
        assert_eq!(
            kinds(preview),
            [
                "front matter",
                "heading",
                "paragraph",
                "heading",
                "list",
                "list",
                "heading",
                "quote",
                "alert",
                "alert",
                "alert",
                "alert",
                "alert",
                "heading",
                "code",
                "heading",
                "table",
                "heading",
                "paragraph",
                "paragraph",
                "heading",
                "html",
                "rule",
                "footnote",
            ]
        );
    });

    // Scroll through the whole document, so every block renders once.
    let count = cx.read(|cx| preview.read(cx).document().items.len());
    for ix in 0..count {
        preview.update(cx, |preview, cx| preview.scroll_to_item(ix, cx));
        flow.draw(cx);
    }
    assert_eq!(disk_state(dir.path()), before, "F-11: no write to disk");
}

#[gpui::test]
fn command_click_on_a_relative_link_opens_the_file_at_the_anchor(cx: &mut TestAppContext) {
    let long_doc = format!("# First\n\n{}## Second\n\n{}", filler(), filler());
    let dir = workspace(&[
        ("links.md", b"[Go to second](long.md#second)\n"),
        ("long.md", long_doc.as_bytes()),
    ]);
    let flow = open(&dir, cx);
    flow.open_file("links.md", cx);

    let mut visual = flow.visual(cx);
    let bounds = visual
        .debug_bounds("preview-block-0")
        .expect("the first block is drawn");
    // A point on the first letters of the link text.
    let on_link = bounds.origin + point(px(4.), px(4.));

    // A plain click does nothing (M-6: links open with ⌘-click).
    visual.simulate_click(on_link, Modifiers::none());
    flow.draw(cx);
    assert_eq!(flow.preview_path(cx), Some(flow.root.join("links.md")));

    let mut visual = flow.visual(cx);
    visual.simulate_click(on_link, Modifiers::command());
    flow.draw(cx);
    assert_eq!(flow.preview_path(cx), Some(flow.root.join("long.md")));
    let preview = flow.preview(cx);
    let second = cx.read(|cx| preview.read(cx).document().anchors["second"]);
    assert_eq!(flow.top_item(cx), second);
}

#[gpui::test]
fn heading_footnote_and_url_links(cx: &mut TestAppContext) {
    let doc = format!(
        "# Read Mode\n\nA note[^1].\n\n{f}## Tables\n\n{f}[^1]: The note.\n\n{f}",
        f = filler()
    );
    let dir = workspace(&[("links.md", doc.as_bytes())]);
    let flow = open(&dir, cx);
    flow.open_file("links.md", cx);
    let preview = flow.preview(cx);
    let (tables, footnote) = cx.read(|cx| {
        let doc = preview.read(cx).document();
        (doc.anchors["tables"], doc.footnotes["1"])
    });

    let follow = |target: LinkTarget, cx: &mut TestAppContext| {
        preview.update(cx, |preview, cx| preview.follow_link(&target, cx));
        flow.draw(cx);
    };
    follow(LinkTarget::Heading("tables".into()), cx);
    assert_eq!(flow.top_item(cx), tables);
    // GitHub anchors are lower case; a link with capitals finds them too.
    follow(LinkTarget::Heading("Read-Mode".into()), cx);
    assert_eq!(flow.top_item(cx), 0);
    follow(LinkTarget::Footnote("1".into()), cx);
    assert_eq!(flow.top_item(cx), footnote);
    follow(LinkTarget::Url("https://example.com".into()), cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
    // A link to a file that is not Markdown does not open it in the app.
    follow(
        LinkTarget::File {
            path: flow.root.join("images/sprig.png"),
            anchor: None,
        },
        cx,
    );
    assert_eq!(flow.preview_path(cx), Some(flow.root.join("links.md")));
}

#[gpui::test]
fn front_matter_collapses_on_click(cx: &mut TestAppContext) {
    let dir = workspace(&[]);
    let flow = open(&dir, cx);
    flow.open_file("read-mode.md", cx);
    let preview = flow.preview(cx);
    assert!(cx.read(|cx| preview.read(cx).front_matter_open()));

    let mut visual = flow.visual(cx);
    let header = visual
        .debug_bounds("front-matter-header")
        .expect("the front matter is drawn");
    visual.simulate_click(header.center(), Modifiers::none());
    flow.draw(cx);
    assert!(!cx.read(|cx| preview.read(cx).front_matter_open()));
}

#[gpui::test]
fn a_new_version_keeps_the_scroll_anchor(cx: &mut TestAppContext) {
    let text = |extra: &str| {
        let mut text = format!("# Top\n\n{extra}");
        for n in 0..40 {
            text.push_str(&format!("## Part {n}\n\nText {n}.\n\n"));
        }
        text + &filler()
    };
    let dir = workspace(&[("parts.md", text("").as_bytes())]);
    let flow = open(&dir, cx);
    flow.open_file("parts.md", cx);
    let preview = flow.preview(cx);
    let part_20 = cx.read(|cx| preview.read(cx).document().anchors["part-20"]);
    preview.update(cx, |preview, cx| preview.scroll_to_item(part_20, cx));
    flow.draw(cx);

    // Two new blocks above: the view stays on "Part 20".
    fs::write(
        flow.root.join("parts.md"),
        text("New paragraph.\n\nAnother one.\n\n"),
    )
    .unwrap();
    // Load it again into the same document, as Reload does (the file
    // watcher is M1-09). Opening it from the tree only activates its tab.
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    let path = flow.root.join("parts.md");
    document.update(cx, |document, cx| document.open_file(path, None, cx));
    flow.draw(cx);
    assert_eq!(flow.top_item(cx), part_20 + 2);

    // Another file starts at the top.
    flow.open_file("other.md", cx);
    assert_eq!(flow.top_item(cx), 0);
}

#[gpui::test]
fn scrollbar_has_the_full_height_from_the_first_frame(cx: &mut TestAppContext) {
    let doc = format!("# Long\n\n{}", filler().repeat(3));
    let dir = workspace(&[("long.md", doc.as_bytes())]);
    let flow = open(&dir, cx);
    flow.open_file("long.md", cx);
    let preview = flow.preview(cx);
    let first = cx.read(|cx| preview.read(cx).max_scroll_offset());
    assert!(first > px(0.), "the document is longer than the view");

    // Scroll to the end: every block is drawn once. The height that the
    // scrollbar uses must not change (it did when only visible blocks were
    // measured).
    let count = cx.read(|cx| preview.read(cx).document().items.len());
    preview.update(cx, |preview, cx| preview.scroll_to_item(count - 1, cx));
    flow.draw(cx);
    let last = cx.read(|cx| preview.read(cx).max_scroll_offset());
    assert_eq!(first, last);
}

#[gpui::test]
fn read_only_notices(cx: &mut TestAppContext) {
    let dir = workspace(&[
        ("crlf.md", b"# CRLF\r\n\r\ntext\r\n"),
        ("mixed.md", b"# Mixed\r\n\ntext\n"),
        ("latin1.md", b"# Caf\xE9\n"),
    ]);
    let before = disk_state(dir.path());
    let flow = open(&dir, cx);
    let notice = |flow: &Flow, cx: &TestAppContext| flow.notice(cx);
    let items = |flow: &Flow, cx: &TestAppContext| {
        let preview = flow.preview(cx);
        cx.read(|cx| preview.read(cx).document().items.len())
    };

    flow.open_file("crlf.md", cx);
    assert_eq!(notice(&flow, cx), None);
    assert_eq!(items(&flow, cx), 2);

    flow.open_file("mixed.md", cx);
    assert_eq!(
        notice(&flow, cx).as_deref(),
        Some(strings::READ_ONLY_MIXED_LINE_ENDINGS)
    );
    assert_eq!(items(&flow, cx), 2, "a mixed file still shows");

    flow.open_file("latin1.md", cx);
    assert_eq!(
        notice(&flow, cx).as_deref(),
        Some(strings::read_only_encoding("windows-1252").as_str())
    );
    // F-10: the decoded text shows, read-only.
    assert_eq!(items(&flow, cx), 1);
    let read_only = cx.read(|cx| {
        let document = flow.view.read(cx).document().unwrap();
        document.read(cx).is_read_only()
    });
    assert!(read_only);

    flow.open_file("missing.md", cx);
    assert!(notice(&flow, cx).is_some_and(|n| n.starts_with("Cannot open")));
    assert_eq!(disk_state(dir.path()), before, "F-11: no write to disk");
}

#[gpui::test]
fn a_code_block_gets_colors_a_label_and_a_copy_button(cx: &mut TestAppContext) {
    // M-8, #50 Q1. The code is in no other test, so its colors are not in
    // the cache before the preview asks for them.
    let code = "fn preview_colors() -> u32 { 7 } // M1-05 preview";
    let markdown = format!("```Rust\n{code}\n```\n");
    let dir = workspace(&[("code.md", markdown.as_bytes())]);
    let flow = open(&dir, cx);
    let theme = cx.read(|cx| ThemeStore::global(cx).shared().code());
    let key = CodeKey::new("rust", [code, "\n"], &theme);
    assert!(code::cached(&key).is_none());

    flow.open_file("code.md", cx);
    assert!(code::cached(&key).is_some(), "the preview made the colors");
    let mut visual = flow.visual(cx);
    assert!(visual.debug_bounds("code-language").is_some());

    // The copy button shows on hover and copies the code.
    let copy = visual
        .debug_bounds("code-copy")
        .expect("the button is there");
    visual.simulate_mouse_move(copy.center(), None, Modifiers::none());
    flow.draw(cx);
    visual.simulate_click(copy.center(), Modifiers::none());
    flow.draw(cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some(code));
}

/// The read-only notice shows full width above the panes in all view
/// modes, not in the preview only (POL-09).
#[gpui::test]
fn read_only_notice_shows_in_all_modes(cx: &mut TestAppContext) {
    let dir = workspace(&[("mixed.md", b"# Mixed\r\n\ntext\n")]);
    let flow = open(&dir, cx);
    flow.open_file("mixed.md", cx);
    assert_eq!(
        flow.notice(cx).as_deref(),
        Some(strings::READ_ONLY_MIXED_LINE_ENDINGS)
    );
    for mode in [
        ViewMode::Read,
        ViewMode::SplitVertical,
        ViewMode::SplitHorizontal,
        ViewMode::Source,
    ] {
        flow.set_mode(mode, cx);
        let bar = flow.bounds("notice-bar", cx);
        assert!(bar.is_some(), "{mode:?}: the notice shows");
        if mode == ViewMode::SplitVertical {
            // Full width: wider than the preview pane at its side.
            let list = flow.bounds("preview-list", cx).unwrap();
            assert!(bar.unwrap().size.width > list.size.width, "{mode:?}");
        }
    }

    // A file that is not read-only shows no notice.
    flow.open_file("other.md", cx);
    assert_eq!(flow.notice(cx), None);
    assert!(flow.bounds("notice-bar", cx).is_none());
}

/// Read mode scroll keys (POL-09): ⌘↓ / End to the end, ⌘↑ / Home to the
/// start, page and line steps.
#[gpui::test]
fn read_mode_scroll_keys(cx: &mut TestAppContext) {
    let long = format!("# Long\n\n{}", filler().repeat(3));
    let dir = workspace(&[("long.md", long.as_bytes())]);
    let flow = open(&dir, cx);
    flow.open_file("long.md", cx);
    flow.set_mode(ViewMode::Read, cx);
    flow.focus_preview(cx);
    assert_eq!(flow.scroll_offset(cx), px(0.));

    flow.keys("cmd-down", cx);
    let max = flow.max_scroll_offset(cx);
    assert!(max > px(0.));
    assert_eq!(flow.scroll_offset(cx), max, "⌘↓ goes to the end");

    flow.keys("cmd-up", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.), "⌘↑ goes to the start");

    flow.keys("end", cx);
    assert_eq!(flow.scroll_offset(cx), max, "End goes to the end");
    flow.keys("home", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.), "Home goes to the start");

    // ↓ scrolls LINE_SCROLL_LINES lines of body text.
    let text_line = flow.text_line(cx);
    flow.keys("down", cx);
    let line = flow.scroll_offset(cx);
    assert_near(
        line,
        text_line * preview::LINE_SCROLL_LINES,
        "↓ scrolls a line step",
    );
    flow.keys("up", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.), "↑ scrolls back");

    // Page Down scrolls the view height less PAGE_OVERLAP_LINES lines.
    flow.keys("pagedown", cx);
    let page = flow.scroll_offset(cx);
    let view = flow.bounds("preview-list", cx).unwrap().size.height;
    assert_near(
        page,
        view - text_line * preview::PAGE_OVERLAP_LINES,
        "Page Down scrolls a page",
    );
    flow.keys("pageup", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.), "Page Up scrolls back");

    flow.keys("space", cx);
    assert_eq!(flow.scroll_offset(cx), page, "Space is Page Down");
    flow.keys("shift-space", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.), "⇧Space is Page Up");

    // At the start, keys up stay there.
    flow.keys("up pageup cmd-up", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.));
    // At the end, keys down stay there.
    flow.keys("cmd-down down pagedown space", cx);
    assert_eq!(flow.scroll_offset(cx), max);

    // In the find field, the keys edit the field: the preview stays.
    flow.keys("cmd-up cmd-f", cx);
    assert!(
        flow.bounds("find-status", cx).is_some(),
        "the find bar shows"
    );
    assert_eq!(flow.mode(cx), ViewMode::Read);
    flow.keys("space down end", cx);
    assert_eq!(flow.scroll_offset(cx), px(0.));
    flow.keys("escape", cx);

    // The line step grows with the zoom (E-12).
    flow.focus_preview(cx);
    flow.keys("cmd-=", cx);
    let zoomed_line = flow.text_line(cx);
    assert!(zoomed_line > text_line, "the zoom changed");
    flow.keys("down", cx);
    assert_near(
        flow.scroll_offset(cx),
        zoomed_line * preview::LINE_SCROLL_LINES,
        "↓ at a zoom",
    );
}

/// In Source mode the editor has the focus: the scroll keys of the
/// preview do not take its keys (POL-09).
#[gpui::test]
fn scroll_keys_are_for_the_preview_only(cx: &mut TestAppContext) {
    let dir = workspace(&[("short.md", b"text\n")]);
    let flow = open(&dir, cx);
    flow.open_file("short.md", cx);
    flow.set_mode(ViewMode::Source, cx);
    // ⌘↓ goes to the end of the text in the editor; Space types a space.
    flow.keys("cmd-down space", cx);
    assert_eq!(flow.editor_text(cx), "text\n ");
}

/// `actual` is `expected`, less a rounding error of the layout.
fn assert_near(actual: gpui::Pixels, expected: gpui::Pixels, what: &str) {
    // Half a pixel: the list adds item heights that are rounded to pixels.
    let tolerance = px(0.5);
    assert!(
        (actual - expected).abs() < tolerance,
        "{what}: {actual:?}, expected {expected:?}"
    );
}
