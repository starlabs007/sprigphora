//! UI flows of save (issue #46, TDD §13.2 flow 2, §13.3): type → dirty →
//! ⌘S → the bytes on disk equal the buffer → clean. Also no write without an
//! edit, edit locality, the alert for a file that another app changed, save
//! errors, Save As and the untitled document (⌘N).

use std::{
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    time::SystemTime,
};

use gpui::{TestAppContext, VisualTestContext};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity};
use sprig_ui::{DocumentView, ViewMode, WorkspaceView, strings};
use tempfile::TempDir;

use crate::app::{AppPaths, init_with, open_folders, open_workspace_window};

/// A UTF-8 BOM and CRLF line endings: a save must keep both (F-11).
const CRLF_BOM: &[u8] = b"\xEF\xBB\xBF# Title\r\n\r\nFirst line.\r\nSecond line.\r\n";

struct Flow {
    _dirs: [TempDir; 2],
    handle: AnyWindowHandle,
    view: Entity<WorkspaceView>,
    root: PathBuf,
}

/// Open a workspace with `doc.md` (`bytes`) and open the file.
fn open(bytes: &[u8], cx: &mut TestAppContext) -> Flow {
    let dir = tempfile::tempdir().unwrap();
    let support = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("doc.md"), bytes).unwrap();
    let paths = AppPaths {
        settings: None,
        default_settings: None,
        session: None,
    };
    cx.update(|cx| init_with(paths, cx));
    let (handle, view) = cx
        .update(|cx| open_workspace_window(None, cx))
        .expect("the window opens");
    cx.update(|cx| open_folders(vec![dir.path().to_path_buf()], cx));
    cx.run_until_parked();
    let root = fs::canonicalize(dir.path()).unwrap();
    let flow = Flow {
        _dirs: [dir, support],
        handle,
        view,
        root,
    };
    let path = flow.path();
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    flow
}

impl Flow {
    fn path(&self) -> PathBuf {
        self.root.join("doc.md")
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

    fn document(&self, cx: &TestAppContext) -> Entity<DocumentView> {
        cx.read(|cx| self.view.read(cx).document().cloned())
            .expect("a document is open")
    }

    fn dirty(&self, cx: &TestAppContext) -> bool {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).is_dirty())
    }

    fn document_path(&self, cx: &TestAppContext) -> Option<PathBuf> {
        let document = self.document(cx);
        cx.read(|cx| document.read(cx).path().map(Path::to_path_buf))
    }

    fn keys(&self, keys: &str, cx: &mut TestAppContext) {
        cx.simulate_keystrokes(self.handle, keys);
        self.draw(cx);
    }

    fn visual(&self, cx: &TestAppContext) -> VisualTestContext {
        VisualTestContext::from_window(self.handle, cx)
    }

    fn type_text(&self, text: &str, cx: &mut TestAppContext) {
        self.visual(cx).simulate_input(text);
        self.draw(cx);
    }

    fn shows(&self, selector: &'static str, cx: &TestAppContext) -> bool {
        self.visual(cx).debug_bounds(selector).is_some()
    }

    fn editor_text(&self, cx: &TestAppContext) -> String {
        let document = self.document(cx);
        cx.read(|cx| {
            let editor = document.read(cx).editor().expect("the editor exists");
            editor.read(cx).text().to_string()
        })
    }

    /// Show the editor and put the cursor at byte `offset` of the text.
    fn edit_at(&self, offset: usize, cx: &mut TestAppContext) {
        if !self.document(cx).read_with(cx, |d, _| d.mode().is_split()) {
            self.keys("cmd-e", cx);
        }
        let document = self.document(cx);
        let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
        editor.update(cx, |editor, cx| {
            editor.set_selected_range(offset..offset, cx)
        });
    }

    fn mtime(&self) -> SystemTime {
        fs::metadata(self.path()).unwrap().modified().unwrap()
    }

    /// The names of the files in the workspace folder (no temp files left).
    fn files(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

#[gpui::test]
fn type_save_and_clean(cx: &mut TestAppContext) {
    let flow = open(CRLF_BOM, cx);
    assert!(!flow.dirty(cx));
    assert!(!flow.shows("save-button", cx));

    // Type one character in the middle of "First line." (TDD §13.3 edit
    // locality). Offsets are in the "\n" text, with no BOM.
    let at = "# Title\n\nFirst".len();
    flow.edit_at(at, cx);
    flow.type_text("X", cx);
    assert!(flow.dirty(cx));
    assert!(flow.shows("save-button", cx));
    assert!(flow.shows("unsaved", cx));
    assert_eq!(
        fs::read(flow.path()).unwrap(),
        CRLF_BOM,
        "no write before ⌘S"
    );

    flow.keys("cmd-s", cx);
    let saved = fs::read(flow.path()).unwrap();
    assert_eq!(
        saved,
        b"\xEF\xBB\xBF# Title\r\n\r\nFirstX line.\r\nSecond line.\r\n"
    );
    // The bytes on disk are the buffer, in the byte form of the file.
    let buffer = flow.editor_text(cx).replace('\n', "\r\n");
    assert_eq!(&saved[3..], buffer.as_bytes());
    assert!(!flow.dirty(cx));
    assert!(!flow.shows("save-button", cx));
    assert!(!flow.shows("unsaved", cx));
    assert_eq!(flow.files(), ["doc.md"]);
}

#[gpui::test]
fn save_button_saves(cx: &mut TestAppContext) {
    let flow = open(b"a\n", cx);
    flow.edit_at(1, cx);
    flow.type_text("b", cx);
    let button = flow.visual(cx).debug_bounds("save-button").unwrap();
    flow.visual(cx)
        .simulate_click(button.center(), gpui::Modifiers::none());
    flow.draw(cx);
    assert_eq!(fs::read(flow.path()).unwrap(), b"ab\n");
    assert!(!flow.dirty(cx));
}

#[gpui::test]
fn no_write_without_an_edit(cx: &mut TestAppContext) {
    let flow = open(CRLF_BOM, cx);
    let mtime = flow.mtime();
    // Save in Read mode, after mode changes and after a cursor move.
    flow.keys("cmd-s", cx);
    flow.keys("cmd-e", cx);
    flow.keys("cmd-e", cx);
    flow.edit_at(3, cx);
    flow.keys("right right", cx);
    flow.keys("cmd-s", cx);
    flow.keys("cmd-e", cx);
    flow.keys("cmd-s", cx);
    assert_eq!(fs::read(flow.path()).unwrap(), CRLF_BOM);
    assert_eq!(flow.mtime(), mtime);
    assert!(!cx.has_pending_prompt());
    assert!(!cx.did_prompt_for_new_path());
}

#[gpui::test]
fn undo_to_the_saved_text_is_clean(cx: &mut TestAppContext) {
    let flow = open(b"abc\n", cx);
    flow.edit_at(3, cx);
    flow.type_text("d", cx);
    assert!(flow.dirty(cx));
    flow.keys("cmd-z", cx);
    assert_eq!(flow.editor_text(cx), "abc\n");
    assert!(!flow.dirty(cx));
    // After a save, undo makes it dirty again.
    flow.type_text("d", cx);
    flow.keys("cmd-s", cx);
    flow.keys("cmd-z", cx);
    assert!(flow.dirty(cx));
}

#[gpui::test]
fn changed_on_disk_asks_before_it_overwrites(cx: &mut TestAppContext) {
    let flow = open(b"mine\n", cx);
    flow.edit_at(4, cx);
    flow.type_text("!", cx);
    fs::write(flow.path(), b"another app wrote this\n").unwrap();

    // Cancel: nothing is written, the document stays dirty.
    flow.keys("cmd-s", cx);
    let (message, _) = cx.pending_prompt().expect("the alert shows");
    assert_eq!(message, strings::changed_on_disk("doc.md"));
    cx.simulate_prompt_answer(strings::CANCEL);
    flow.draw(cx);
    assert_eq!(fs::read(flow.path()).unwrap(), b"another app wrote this\n");
    assert!(flow.dirty(cx));

    // Overwrite: the buffer is written.
    flow.keys("cmd-s", cx);
    cx.simulate_prompt_answer(strings::OVERWRITE);
    flow.draw(cx);
    assert_eq!(fs::read(flow.path()).unwrap(), b"mine!\n");
    assert!(!flow.dirty(cx));

    // Reload: the file from disk replaces the buffer.
    flow.type_text("?", cx);
    fs::write(flow.path(), b"newer text from disk\n").unwrap();
    flow.keys("cmd-s", cx);
    cx.simulate_prompt_answer(strings::RELOAD);
    flow.draw(cx);
    assert_eq!(flow.editor_text(cx), "newer text from disk\n");
    assert_eq!(fs::read(flow.path()).unwrap(), b"newer text from disk\n");
    assert!(!flow.dirty(cx));
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn same_bytes_on_disk_is_not_a_change(cx: &mut TestAppContext) {
    let flow = open(b"one\n", cx);
    // Another app writes the same bytes (a new mtime).
    fs::write(flow.path(), b"one\n").unwrap();
    flow.edit_at(3, cx);
    flow.type_text("!", cx);
    flow.keys("cmd-s", cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(fs::read(flow.path()).unwrap(), b"one!\n");
}

#[gpui::test]
fn save_error_shows_and_keeps_the_changes(cx: &mut TestAppContext) {
    let flow = open(b"text\n", cx);
    flow.edit_at(4, cx);
    flow.type_text("!", cx);
    // No permission to make the temp file in the folder.
    let permissions = fs::metadata(&flow.root).unwrap().permissions();
    fs::set_permissions(&flow.root, fs::Permissions::from_mode(0o555)).unwrap();
    flow.keys("cmd-s", cx);
    fs::set_permissions(&flow.root, permissions).unwrap();

    let (message, detail) = cx.pending_prompt().expect("the error shows");
    assert_eq!(message, strings::save_failed("doc.md"));
    assert!(detail.contains("ermission"), "{detail}");
    cx.simulate_prompt_answer(strings::OK);
    flow.draw(cx);
    assert!(flow.dirty(cx));
    assert_eq!(fs::read(flow.path()).unwrap(), b"text\n");
    assert_eq!(flow.files(), ["doc.md"]);

    // The next save works.
    flow.keys("cmd-s", cx);
    assert_eq!(fs::read(flow.path()).unwrap(), b"text!\n");
    assert!(!flow.dirty(cx));
}

#[gpui::test]
fn save_as_keeps_the_byte_form(cx: &mut TestAppContext) {
    let flow = open(CRLF_BOM, cx);
    flow.edit_at(0, cx);
    flow.type_text("#", cx);
    flow.keys("cmd-shift-s", cx);
    assert!(cx.did_prompt_for_new_path());
    let copy = flow.root.join("copy.md");
    cx.simulate_new_path_selection(|dir| {
        assert_eq!(dir, flow.root.as_path());
        Some(copy.clone())
    });
    flow.draw(cx);
    assert_eq!(
        fs::read(&copy).unwrap(),
        b"\xEF\xBB\xBF## Title\r\n\r\nFirst line.\r\nSecond line.\r\n"
    );
    assert_eq!(
        fs::read(flow.path()).unwrap(),
        CRLF_BOM,
        "the old file stays"
    );
    assert_eq!(flow.document_path(cx), Some(copy.clone()));
    assert!(!flow.dirty(cx));
    let active = cx.read(|cx| {
        let workspace = flow.view.read(cx).workspace().unwrap().read(cx);
        workspace.state().active_file().map(Path::to_path_buf)
    });
    assert_eq!(active, Some(copy));

    // A cancelled panel writes nothing.
    flow.keys("cmd-shift-s", cx);
    cx.simulate_new_path_selection(|_| None);
    flow.draw(cx);
    assert_eq!(flow.files(), ["copy.md", "doc.md"]);
}

#[gpui::test]
fn new_untitled_document_saves_as(cx: &mut TestAppContext) {
    let flow = open(b"a\n", cx);
    flow.keys("cmd-n", cx);
    let document = flow.document(cx);
    assert_eq!(flow.document_path(cx), None);
    assert_eq!(cx.read(|cx| document.read(cx).name()), strings::UNTITLED);
    assert_eq!(
        cx.read(|cx| document.read(cx).mode()),
        ViewMode::SplitVertical
    );
    assert_eq!(flow.editor_text(cx), "");
    assert!(!flow.dirty(cx));

    flow.type_text("# New", cx);
    assert!(flow.dirty(cx));
    flow.keys("cmd-s", cx);
    let new = flow.root.join("new.md");
    cx.simulate_new_path_selection(|dir| {
        assert_eq!(dir, flow.root.as_path());
        Some(new.clone())
    });
    flow.draw(cx);
    assert_eq!(fs::read(&new).unwrap(), b"# New");
    assert_eq!(flow.document_path(cx), Some(new));
    assert!(!flow.dirty(cx));
    assert_eq!(fs::read(flow.path()).unwrap(), b"a\n");
}

#[gpui::test]
fn read_only_documents_do_not_save(cx: &mut TestAppContext) {
    let flow = open(b"a\r\nb\n", cx);
    flow.keys("cmd-s", cx);
    flow.keys("cmd-shift-s", cx);
    assert!(!cx.did_prompt_for_new_path());
    assert!(!cx.has_pending_prompt());
    assert_eq!(fs::read(flow.path()).unwrap(), b"a\r\nb\n");
}
