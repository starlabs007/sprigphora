//! The Search panel keeps its results current (issue #108, S-3, TDD §8.4):
//! a watch batch or an edit searches only the changed files again and puts
//! their groups in place; a root ignore file change searches all again; a
//! hidden panel does no work until it shows. The app writes nothing (F-11);
//! the tests change files on disk as another app would.

use std::{fs, path::Path};

use gpui::{TestAppContext, VisualTestContext};
use sprig_search::{MAX_SEARCH_MATCHES, SearchSummary};
use sprig_ui::{SearchStatus, ViewMode, search_panel::SEARCH_DEBOUNCE, strings};
use sprig_workspace::FsEvent;

use crate::search_flow_tests::{FILES, Flow, disk_of, open_with};

fn result(path: &str, lines: &[usize]) -> (String, Vec<usize>) {
    (path.to_string(), lines.to_vec())
}

/// The results of "alpha" in [`FILES`].
fn alpha_results() -> Vec<(String, Vec<usize>)> {
    vec![
        result("README.md", &[2]),
        result("docs/guide.md", &[1, 2]),
        result("notes.md", &[1, 2, 3]),
    ]
}

impl Flow {
    /// Write `text` to `name` as another app would, and send the batch.
    fn write_file(&self, name: &str, text: &str, event: fn(std::path::PathBuf) -> FsEvent) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        self.watcher.send(vec![event(path)]);
    }

    fn remove_file(&self, name: &str) {
        let path = self.root.join(name);
        fs::remove_file(&path).unwrap();
        self.watcher.send(vec![FsEvent::Removed(path)]);
    }

    fn searches(&self, cx: &TestAppContext) -> u64 {
        let panel = self.panel(cx);
        cx.read(|cx| panel.read(cx).searches_started())
    }

    fn done(&self, cx: &TestAppContext) -> SearchSummary {
        match self.status(cx) {
            SearchStatus::Done(summary) => summary,
            status => panic!("the search is not done: {status:?}"),
        }
    }

    fn counts(&self, cx: &TestAppContext) -> (usize, usize) {
        match self.status(cx) {
            SearchStatus::Done(SearchSummary {
                matches,
                files_with_matches,
                ..
            }) => (matches, files_with_matches),
            status => panic!("the search is not done: {status:?}"),
        }
    }
}

fn open(cx: &mut TestAppContext) -> Flow {
    let flow = open_with(&FILES, cx);
    flow.search("alpha", cx);
    assert_eq!(flow.results(cx), alpha_results());
    flow
}

#[gpui::test]
fn a_changed_file_updates_its_group_and_the_counts(cx: &mut TestAppContext) {
    let flow = open(cx);
    let searches = flow.searches(cx);
    flow.write_file("notes.md", "nothing\nalpha only\n", FsEvent::Modified);
    flow.wait(cx);
    let mut expected = alpha_results();
    expected[2] = result("notes.md", &[2]);
    assert_eq!(flow.results(cx), expected);
    assert_eq!(flow.counts(cx), (4, 3));
    assert_eq!(flow.summary(cx), Some(strings::search_results(4, 3)));
    assert_eq!(flow.searches(cx), searches + 1, "one search of one file");
}

#[gpui::test]
fn a_deleted_file_loses_its_group(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.remove_file("docs/guide.md");
    flow.wait(cx);
    let mut expected = alpha_results();
    expected.remove(1);
    assert_eq!(flow.results(cx), expected);
    assert_eq!(flow.counts(cx), (4, 2));
}

#[gpui::test]
fn a_new_file_with_a_match_shows_at_its_place(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.write_file("docs/new.md", "text\nnew alpha\n", FsEvent::Created);
    flow.wait(cx);
    let mut expected = alpha_results();
    expected.insert(2, result("docs/new.md", &[2]));
    assert_eq!(flow.results(cx), expected, "index order");
    assert_eq!(flow.counts(cx), (7, 4));
}

#[gpui::test]
fn a_gitignore_change_searches_all_again(cx: &mut TestAppContext) {
    let flow = open(cx);
    let searches = flow.searches(cx);
    flow.write_file(".gitignore", "target/\nnotes.md\n", FsEvent::Modified);
    flow.wait(cx);
    let mut expected = alpha_results();
    expected.pop();
    assert_eq!(flow.results(cx), expected, "notes.md is ignored now");
    assert_eq!(flow.searches(cx), searches + 1);
    assert_eq!(flow.counts(cx), (3, 2));
}

#[gpui::test]
fn typing_in_a_tab_updates_its_group_after_the_debounce(cx: &mut TestAppContext) {
    let flow = open(cx);
    let before = disk_of(&flow.root, &FILES);
    let path = flow.root.join("docs/other.md");
    flow.view
        .update(cx, |view, cx| view.open_file(path, None, cx));
    flow.draw(cx);
    let document = cx
        .read(|cx| flow.view.read(cx).document().cloned())
        .unwrap();
    document.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |document, window, cx| document.set_mode(ViewMode::Source, window, cx),
    );
    flow.draw(cx);
    let editor = cx.read(|cx| document.read(cx).editor().cloned()).unwrap();
    editor.update_in(
        &mut VisualTestContext::from_window(flow.handle, cx),
        |editor, window, cx| {
            editor.set_selected_range(0..0, cx);
            editor.focus(window, cx);
        },
    );
    let searches = flow.searches(cx);
    flow.type_text("alpha typed\n", cx);
    assert_eq!(flow.results(cx), alpha_results(), "the debounce runs");
    assert_eq!(flow.searches(cx), searches);

    cx.executor().advance_clock(SEARCH_DEBOUNCE);
    flow.wait(cx);
    let mut expected = alpha_results();
    expected.insert(2, result("docs/other.md", &[1]));
    assert_eq!(flow.results(cx), expected);
    assert_eq!(flow.searches(cx), searches + 1);
    assert_eq!(disk_of(&flow.root, &FILES), before, "F-11");
}

#[gpui::test]
fn a_hidden_panel_does_no_work_and_updates_when_it_shows(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.keys("cmd-b", cx);
    let panel = flow.panel(cx);
    assert!(!cx.read(|cx| panel.read(cx).is_visible()));
    let searches = flow.searches(cx);
    flow.remove_file("notes.md");
    flow.draw(cx);
    cx.executor().advance_clock(SEARCH_DEBOUNCE);
    flow.draw(cx);
    assert_eq!(flow.searches(cx), searches, "no search while hidden");
    assert!(!cx.read(|cx| panel.read(cx).is_busy()));
    assert_eq!(flow.results(cx), alpha_results());

    // The hidden query field had the focus, so a second ⌘B reaches no
    // view in the test window: show the sidebar as the menu does.
    flow.view
        .update(cx, |view, cx| view.set_sidebar_visible(true, cx));
    flow.draw(cx);
    assert!(cx.read(|cx| panel.read(cx).is_visible()));
    flow.wait(cx);
    let mut expected = alpha_results();
    expected.pop();
    assert_eq!(flow.results(cx), expected);
    assert_eq!(flow.searches(cx), searches + 1);
}

#[gpui::test]
fn the_selected_row_stays_or_goes_to_the_nearest_row(cx: &mut TestAppContext) {
    let flow = open(cx);
    // Rows: README (0, 1), docs/guide.md (2, 3, 4), notes.md (5, 6, 7, 8).
    flow.keys("down down down down down down down down", cx);
    assert_eq!(flow.rows(cx).1, Some(7), "notes.md line 2");

    // A new match above: the selection stays on its row.
    flow.write_file("README.md", "alpha\nAlpha beta\n", FsEvent::Modified);
    flow.wait(cx);
    let (rows, selected) = flow.rows(cx);
    assert_eq!(rows.len(), 10);
    assert_eq!(selected, Some(8), "notes.md line 2 again");

    // Its row goes: the nearest row.
    flow.write_file("notes.md", "alpha one\n", FsEvent::Modified);
    flow.wait(cx);
    let (rows, selected) = flow.rows(cx);
    assert_eq!(rows.len(), 8);
    assert_eq!(selected, Some(7), "the last row");
    assert!(Path::new(&flow.results(cx)[2].0) == Path::new("notes.md"));
}

#[gpui::test]
fn the_skipped_count_follows_a_changed_file(cx: &mut TestAppContext) {
    let flow = open(cx);
    flow.write_file("data.md", "alpha\0binary\n", FsEvent::Created);
    flow.wait(cx);
    assert_eq!(flow.done(cx).skipped_binary, 1);
    assert_eq!(
        flow.results(cx),
        alpha_results(),
        "a binary file shows no group"
    );

    // The file is text now: it has a group, and it is not skipped.
    flow.write_file("data.md", "alpha text\n", FsEvent::Modified);
    flow.wait(cx);
    assert_eq!(flow.done(cx).skipped_binary, 0);
    let mut expected = alpha_results();
    expected.insert(1, result("data.md", &[1]));
    assert_eq!(flow.results(cx), expected);
    assert_eq!(flow.summary(cx), Some(strings::search_results(7, 4)));
}

#[gpui::test]
fn past_the_match_limit_the_update_is_a_full_search(cx: &mut TestAppContext) {
    let flow = open(cx);
    let searches = flow.searches(cx);
    // With the 6 matches in the list, this file goes past the limit.
    let big = "alpha\n".repeat(MAX_SEARCH_MATCHES);
    flow.write_file("big.md", &big, FsEvent::Created);
    flow.wait(cx);
    let done = flow.done(cx);
    assert!(done.limit_reached);
    assert_eq!(done.matches, MAX_SEARCH_MATCHES, "never past the limit");
    assert_eq!(
        flow.searches(cx),
        searches + 2,
        "the update, then a full search"
    );

    // A list cut at the limit: a change searches all again, and the note
    // goes when the matches go.
    flow.remove_file("big.md");
    flow.wait(cx);
    let done = flow.done(cx);
    assert!(!done.limit_reached);
    assert_eq!(flow.results(cx), alpha_results());
    assert_eq!(flow.searches(cx), searches + 3, "a full search, no update");
}
