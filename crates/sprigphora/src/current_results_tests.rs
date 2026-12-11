//! The Search panel keeps its results current (issue #108, S-3, TDD §8.4):
//! a watch batch or an edit searches only the changed files again and puts
//! their groups in place; a root ignore file change searches all again; a
//! hidden panel does no work until it shows. The app writes nothing (F-11);
//! the tests change files on disk as another app would.

use std::{fs, path::Path, process::Command};

use gpui::{TestAppContext, VisualTestContext};
use sprig_search::{MAX_SEARCH_MATCHES, SearchSummary};
use sprig_ui::{
    SearchStatus, ViewMode,
    search_panel::{SEARCH_DEBOUNCE, SEARCH_RESULTS_INTERVAL},
    strings,
};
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

    flow.keys("cmd-b", cx);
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

/// The files of the checkout test: enough that the checkout happens while
/// the search runs.
const CHECKOUT_FILES: usize = 120;
/// On the branch `other`, the files before this one have no match...
const CHANGED_ON_OTHER: usize = 40;
/// ...and the files from [`CHANGED_ON_OTHER`] to this one are gone.
const REMOVED_ON_OTHER: usize = 50;

/// The fixed author and config of the test git commands: no user or
/// system config (no signing, no hooks), the same branch name on each git.
const GIT_ENV: &[(&str, &str)] = &[
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
    ("GIT_CONFIG_NOSYSTEM", "1"),
    ("GIT_CONFIG_GLOBAL", "/dev/null"),
];
const GIT_CONFIG: &[&str] = &[
    "-c",
    "init.defaultBranch=main",
    "-c",
    "commit.gpgSign=false",
    "-c",
    "core.hooksPath=",
];

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(root)
        .envs(GIT_ENV.iter().copied())
        .args(GIT_CONFIG)
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn checkout_file(ix: usize) -> String {
    format!("f{ix:03}.md")
}

/// Smoke 8.10 (#164): `git checkout` of another branch while a search
/// runs. The watch batch of the checkout comes; the search ends with no
/// error, and its results are those of the files of the new branch.
#[gpui::test]
fn a_git_checkout_during_a_search_ends_with_the_new_branch(cx: &mut TestAppContext) {
    let names: Vec<String> = (0..CHECKOUT_FILES).map(checkout_file).collect();
    let texts: Vec<String> = (0..CHECKOUT_FILES)
        .map(|ix| format!("alpha {ix}\n"))
        .collect();
    let files: Vec<(&str, &str)> = names
        .iter()
        .zip(&texts)
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let flow = open_with(&files, cx);
    let root = flow.root.clone();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "main"]);
    git(&root, &["checkout", "-q", "-b", "other"]);
    for name in &names[..CHANGED_ON_OTHER] {
        fs::write(root.join(name), "beta\n").unwrap();
    }
    for name in &names[CHANGED_ON_OTHER..REMOVED_ON_OTHER] {
        fs::remove_file(root.join(name)).unwrap();
    }
    fs::write(root.join("new.md"), "alpha new\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "other"]);
    git(&root, &["checkout", "-q", "main"]);

    // Start the search, and check out while it runs.
    flow.keys("cmd-shift-f", cx);
    flow.type_text("alpha", cx);
    cx.executor().advance_clock(SEARCH_DEBOUNCE);
    flow.draw(cx);
    let panel = flow.panel(cx);
    assert!(
        cx.read(|cx| panel.read(cx).is_busy()),
        "the search runs at the checkout"
    );
    git(&root, &["checkout", "-q", "other"]);
    cx.executor().advance_clock(SEARCH_RESULTS_INTERVAL);
    flow.draw(cx);
    // The batch of the checkout, as FSEvents gives it.
    let mut batch: Vec<FsEvent> = names[..CHANGED_ON_OTHER]
        .iter()
        .map(|name| FsEvent::Modified(root.join(name)))
        .collect();
    batch.extend(
        names[CHANGED_ON_OTHER..REMOVED_ON_OTHER]
            .iter()
            .map(|name| FsEvent::Removed(root.join(name))),
    );
    batch.push(FsEvent::Created(root.join("new.md")));
    batch.push(FsEvent::Modified(root.join(".git/HEAD")));
    batch.push(FsEvent::Modified(root.join(".git/index")));
    flow.watcher.send(batch);
    flow.wait(cx);

    let summary = flow.done(cx);
    assert_eq!(summary.unreadable, 0, "no error: {summary:?}");
    let mut expected: Vec<(String, Vec<usize>)> = names[REMOVED_ON_OTHER..]
        .iter()
        .map(|name| result(name, &[1]))
        .chain([result("new.md", &[1])])
        .collect();
    expected.sort();
    let mut results = flow.results(cx);
    results.sort();
    assert_eq!(results, expected, "the files of the new branch");
    assert_eq!(summary.files_with_matches, expected.len());
}
