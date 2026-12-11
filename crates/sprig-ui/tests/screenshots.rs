//! Screenshot tests (TDD §13.5, C-11): render a window offscreen with the
//! real text system (CoreText) and the Metal headless renderer, and compare
//! it with a golden image in `fixtures/golden/`.
//!
//! The macOS platform must be made on the main thread, so this target has
//! `harness = false` and its own `main`. `SPRIG_UPDATE_GOLDEN=1` writes new
//! goldens; review them in the PR. Metal does not work in a macOS sandbox
//! (for example the Claude Code sandbox): run it in a normal shell.

use anyhow::Context as _;
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point};
use gpui_base::input::{GutterColumn, InputHit, InputHitArea};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, HeadlessAppContext, WindowAppearance, WindowBounds,
    WindowOptions, px, size,
};
use sprig_git::{
    AheadBehind, BlobRev, BranchStatus, Change, Conflict, EntryKind, Head, RepoStatus, StatusEntry,
    Upstream,
};
use sprig_settings::DiffLayout;
use sprig_test_support::{FakeGitBackend, golden};
use sprig_ui::{Git, GitRow, SettingsStore, SidebarPanel, ThemeStore, ViewMode, WorkspaceView};
use sprig_workspace::DiffTarget;

/// Window width in points. The test window has a scale factor of 2, so the
/// image is twice as large in pixels. With the sidebar, the content is
/// about 700 pt wide (the default content width fills the pane).
const WINDOW_WIDTH: f32 = 1000.;
/// Window height in points: tall enough to show every block of the fixture
/// (about 1,750 pt), so the 2 goldens cover all block kinds.
const WINDOW_HEIGHT: f32 = 1800.;

/// Window height of the Split and Source mode goldens: the panes show the
/// start of the fixture, down to the code fence (M-8: colored code in both
/// panes); the Read mode goldens cover every block.
const SPLIT_WINDOW_HEIGHT: f32 = 1300.;

/// Window height of the Search panel golden: the panel with its results
/// is at the top of the sidebar.
const SEARCH_WINDOW_HEIGHT: f32 = 600.;

/// A deleted file in the Git panel golden: not on disk.
const GIT_PANEL_DELETED_FILE: &str = "docs/old.md";

/// The folder that the git golden opens, to show a badge in it.
const GIT_OPEN_FOLDER: &str = "images";

/// Changes from the `HEAD` version of the fixture to the file on disk, for
/// the diff goldens (#126): `(in HEAD, on disk)`. A changed word, a removed
/// line and an added line.
const DIFF_HEAD_CHANGES: [(&str, &str); 3] = [
    ("title: Preview fixture", "title: Read mode fixture"),
    (
        "# Read mode\n\nA line that the working tree removed.\n\n",
        "# Read mode\n\n",
    ),
    ("- First bullet\n", "- First bullet\n- Second bullet\n"),
];

/// Window height of the gutter goldens: the top of the fixture, with the
/// lines of [`DIFF_HEAD_CHANGES`].
const GUTTER_WINDOW_HEIGHT: f32 = 600.;

/// The editor line (from 0) whose mark the hunk popover golden clicks: the
/// changed `title:` line of the front matter (the first change of
/// [`DIFF_HEAD_CHANGES`]).
const GUTTER_POPOVER_LINE: usize = 1;

/// The query of the Search panel golden: it is in both fixture files.
const SEARCH_QUERY: &str = "link";

/// How long the Search panel golden sleeps between two looks at the
/// search, which runs on its own threads.
const SEARCH_WAIT_STEP: Duration = Duration::from_millis(5);

/// Most looks before the Search panel golden gives up (10 s in all).
const SEARCH_MAX_WAIT_STEPS: usize = 2_000;

/// Rounds of "run tasks, move the fake clock, draw" before the capture: the
/// file load, the image decode and the font list each need a round.
const SETTLE_ROUNDS: usize = 3;

/// How far the fake clock moves in each round: past every debounce.
const SETTLE_CLOCK_STEP: Duration = Duration::from_secs(1);

/// The fixture file of the Read mode goldens.
const FIXTURE_FILE: &str = "read-mode.md";

/// The files of `fixtures/preview/` that the workspace gets. Only these, so
/// that other files in the folder cannot change the file tree in the image.
const FIXTURE_FILES: [&str; 3] = [FIXTURE_FILE, SECOND_TAB_FILE, "images/sprig.png"];

/// The file of the inactive tab in the images.
const SECOND_TAB_FILE: &str = "other.md";

/// Name of the workspace folder: the title bar shows it.
const WORKSPACE_NAME: &str = "preview";

/// The fixture of the find goldens (V1.0-06, #81): matches in a paragraph
/// (one over a style), a table cell, a list item and a code block. It is
/// in a workspace of its own, so the file tree of the other goldens does
/// not change.
const FIND_FIXTURE_FILE: &str = "find.md";

/// Name of the workspace folder of the find goldens.
const FIND_WORKSPACE_NAME: &str = "find";

/// The query of the find goldens: it is in each block of the fixture.
const FIND_QUERY: &str = "sprig";

/// ⌘G steps after the query (which makes the first match current): the
/// current match is the third. In Read mode it is the one in the table
/// cell; in a split mode the editor has no match over the style, so it is
/// the one in the list item.
const FIND_NEXT_STEPS: usize = 2;

/// Window height of the find goldens: the whole fixture shows.
const FIND_WINDOW_HEIGHT: f32 = 700.;

fn repo_path(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn context() -> HeadlessAppContext {
    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(sprig_ui::SprigAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(|cx| {
        gpui_kit::init(cx);
        // No settings file: the default settings (K-1).
        SettingsStore::init(None, cx);
        ThemeStore::init(cx);
    });
    cx
}

fn settle(cx: &mut HeadlessAppContext, handle: AnyWindowHandle) -> anyhow::Result<()> {
    for _ in 0..SETTLE_ROUNDS {
        cx.run_until_parked();
        cx.advance_clock(SETTLE_CLOCK_STEP);
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))?;
    }
    Ok(())
}

/// A copy of the fixture files in a folder with a fixed name.
fn fixture_workspace(temp: &Path) -> anyhow::Result<PathBuf> {
    let root = temp.join(WORKSPACE_NAME);
    for file in FIXTURE_FILES {
        let to = root.join(file);
        std::fs::create_dir_all(to.parent().unwrap_or(&root))?;
        std::fs::copy(repo_path("fixtures/preview").join(file), to)?;
    }
    Ok(std::fs::canonicalize(root)?)
}

/// The fixture document in `mode` (Read E-1, Split E-2), in one
/// appearance, in a window `height` points high.
fn capture(
    cx: &mut HeadlessAppContext,
    root: &Path,
    appearance: WindowAppearance,
    mode: ViewMode,
    height: f32,
) -> anyhow::Result<image::RgbaImage> {
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(height)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    // The default `appearance` setting follows macOS. Set it after the
    // window opens: a new window reports its own appearance (light in the
    // headless platform).
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    // Two tabs (T-1): the fixture is the active one.
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(SECOND_TAB_FILE), None, cx);
            view.open_file(root.join(FIXTURE_FILE), None, cx);
        })
    });
    settle(cx, handle)?;
    if mode != ViewMode::Read {
        cx.update_window(handle, |_, window, cx| {
            let document = view.read(cx).document().cloned();
            if let Some(document) = document {
                document.update(cx, |document, cx| document.set_mode(mode, window, cx));
            }
        })?;
        settle(cx, handle)?;
    }
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The find fixture in `mode`, with all matches marked and the third one
/// current (V1.0-06, #81). In Read mode the find bar is on the
/// preview; in a split mode it is on the editor, and the preview marks the
/// editor matches (PR #167).
fn capture_find(
    cx: &mut HeadlessAppContext,
    temp: &Path,
    appearance: WindowAppearance,
    mode: ViewMode,
) -> anyhow::Result<image::RgbaImage> {
    let root = temp.join(FIND_WORKSPACE_NAME);
    std::fs::create_dir_all(&root)?;
    std::fs::copy(
        repo_path("fixtures/preview").join(FIND_FIXTURE_FILE),
        root.join(FIND_FIXTURE_FILE),
    )?;
    let root = std::fs::canonicalize(root)?;
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(FIND_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(FIND_FIXTURE_FILE), None, cx)
        })
    });
    settle(cx, handle)?;
    cx.update_window(handle, |_, window, cx| -> anyhow::Result<()> {
        let document = view
            .read(cx)
            .document()
            .cloned()
            .context("the fixture is open")?;
        document.update(cx, |document, cx| {
            document.set_mode(mode, window, cx);
            document.show_find(false, window, cx);
        });
        let bar = document
            .read(cx)
            .find_bar()
            .cloned()
            .context("the find bar is open")?;
        bar.update(cx, |bar, cx| {
            bar.set_query_text(FIND_QUERY, window, cx);
            for _ in 0..FIND_NEXT_STEPS {
                bar.find_next(cx);
            }
        });
        Ok(())
    })??;
    settle(cx, handle)?;
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The Search panel (M2-02) with the results of [`SEARCH_QUERY`], in the
/// light theme, next to the fixture document in Read mode.
fn capture_search(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(SEARCH_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(WindowAppearance::Light, cx));
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(FIXTURE_FILE), None, cx);
            view.show_sidebar_panel(SidebarPanel::Search, cx);
        })
    });
    settle(cx, handle)?;
    let panel = cx
        .update(|cx| view.read(cx).search_panel().cloned())
        .ok_or_else(|| anyhow::anyhow!("no Search panel"))?;
    cx.update_window(handle, |_, window, cx| {
        panel.update(cx, |panel, cx| {
            panel.set_literal_query(SEARCH_QUERY, window, cx)
        });
    })?;
    for _ in 0..SEARCH_MAX_WAIT_STEPS {
        settle(cx, handle)?;
        if !cx.update(|cx| panel.read(cx).is_busy()) {
            break;
        }
        std::thread::sleep(SEARCH_WAIT_STEP);
    }
    if cx.update(|cx| panel.read(cx).is_busy()) {
        anyhow::bail!("the search did not end");
    }
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The git status of the Git panel golden (#124): a staged file that is
/// changed again, a conflict, a deleted file and an untracked file, so
/// that each group shows.
fn git_panel_status() -> RepoStatus {
    let mut status = git_status();
    let entry = |path: &str, kind| StatusEntry {
        path: PathBuf::from(path),
        kind,
    };
    status.entries = vec![
        entry(
            "images/sprig.png",
            EntryKind::Ordinary {
                index: Change::Added,
                worktree: Change::Modified,
                submodule: None,
            },
        ),
        entry(
            FIXTURE_FILE,
            EntryKind::Unmerged {
                conflict: Conflict::BothModified,
                submodule: None,
            },
        ),
        entry(
            GIT_PANEL_DELETED_FILE,
            EntryKind::Ordinary {
                index: Change::Unmodified,
                worktree: Change::Deleted,
                submodule: None,
            },
        ),
        entry(SECOND_TAB_FILE, EntryKind::Untracked),
    ];
    status
}

/// The git status of the git golden (#123): one file of each badge kind
/// that the fixture has room for, a folder dot, and a branch one commit
/// ahead of its upstream.
fn git_status() -> RepoStatus {
    let entry = |path: &str, kind| StatusEntry {
        path: PathBuf::from(path),
        kind,
    };
    let ordinary = |index, worktree| EntryKind::Ordinary {
        index,
        worktree,
        submodule: None,
    };
    RepoStatus {
        branch: BranchStatus {
            oid: None,
            head: Head::Branch("main".into()),
            upstream: Some(Upstream {
                name: "origin/main".into(),
                ahead_behind: Some(AheadBehind {
                    ahead: 1,
                    behind: 0,
                }),
            }),
        },
        entries: vec![
            entry(
                "images/sprig.png",
                ordinary(Change::Added, Change::Unmodified),
            ),
            entry(FIXTURE_FILE, ordinary(Change::Unmodified, Change::Modified)),
            entry(SECOND_TAB_FILE, EntryKind::Untracked),
        ],
        operation: None,
    }
}

/// The file tree with git badges and a folder dot, and the branch in the
/// status bar (#123), in the light theme. The fake git
/// backend gives [`git_status`]; the window keeps it after the capture.
fn capture_git(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(root);
    git.set_status(&repo, git_status());
    cx.update(|cx| cx.set_global(Git(git)));
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(SEARCH_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(WindowAppearance::Light, cx));
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(FIXTURE_FILE), None, cx);
        })
    });
    settle(cx, handle)?;
    let tree = cx
        .update(|cx| view.read(cx).file_tree().cloned())
        .ok_or_else(|| anyhow::anyhow!("no file tree"))?;
    cx.update(|cx| {
        tree.update(cx, |tree, cx| {
            let folder = tree
                .workspace()
                .read(cx)
                .tree()
                .find(Path::new(GIT_OPEN_FOLDER));
            if let Some(folder) = folder {
                tree.expand(folder, cx);
            }
        })
    });
    settle(cx, handle)?;
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The Git panel with each group, in the light theme (#124). The first
/// file row is selected, so its Open File button shows. The commit box is
/// at the top (#149); with a merge conflict, Commit is off.
fn capture_git_panel(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    capture_git_panel_in(cx, root, WindowAppearance::Light)
}

/// [`capture_git_panel`] in the dark theme (smoke 9.33, #164).
fn capture_git_panel_dark(
    cx: &mut HeadlessAppContext,
    root: &Path,
) -> anyhow::Result<image::RgbaImage> {
    capture_git_panel_in(cx, root, WindowAppearance::Dark)
}

/// The Git panel golden in `appearance`.
fn capture_git_panel_in(
    cx: &mut HeadlessAppContext,
    root: &Path,
    appearance: WindowAppearance,
) -> anyhow::Result<image::RgbaImage> {
    let (handle, view) = open_git_panel(cx, root, git_panel_status(), appearance)?;
    let panel = cx.update(|cx| view.read(cx).git_panel().clone());
    cx.update(|cx| {
        panel.update(cx, |panel, cx| {
            if let Some(ix) = panel
                .rows()
                .iter()
                .position(|row| matches!(row, GitRow::File(..)))
            {
                panel.select(ix, cx);
            }
        })
    });
    settle(cx, handle)?;
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The commit box with a message (#149): a summary over
/// `COMMIT_SUMMARY_WARN_LIMIT` characters (the counter in the warning
/// color) and a description, with staged files, in the light theme.
fn capture_git_panel_commit(
    cx: &mut HeadlessAppContext,
    root: &Path,
) -> anyhow::Result<image::RgbaImage> {
    let (handle, view) = open_git_panel(cx, root, git_commit_status(), WindowAppearance::Light)?;
    let commit_box = cx.update(|cx| view.read(cx).git_panel().read(cx).commit_box().clone());
    cx.update_window(handle, |_, window, cx| {
        commit_box.update(cx, |commit_box, cx| {
            commit_box.summary_input().clone().update(cx, |input, cx| {
                input.set_value(COMMIT_GOLDEN_SUMMARY, window, cx);
            });
            commit_box
                .description_input()
                .clone()
                .update(cx, |input, cx| {
                    input.set_value(COMMIT_GOLDEN_DESCRIPTION, window, cx);
                });
        });
    })?;
    settle(cx, handle)?;
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

/// The summary of the commit box golden: longer than
/// `COMMIT_SUMMARY_WARN_LIMIT` (72), so the counter has the warning color.
const COMMIT_GOLDEN_SUMMARY: &str =
    "Add the commit box to the Git panel, with amend and a summary counter too";

/// The description of the commit box golden: two paragraphs and a `#`
/// line (kept as typed).
const COMMIT_GOLDEN_DESCRIPTION: &str =
    "The draft of each repository is in the session.\n\n# This line is kept.";

/// The status of the commit box golden: a staged file, a staged new file
/// and an untracked file. No conflict: Commit is on.
fn git_commit_status() -> RepoStatus {
    let mut status = git_status();
    let entry = |path: &str, kind| StatusEntry {
        path: PathBuf::from(path),
        kind,
    };
    status.entries = vec![
        entry(
            "images/sprig.png",
            EntryKind::Ordinary {
                index: Change::Added,
                worktree: Change::Unmodified,
                submodule: None,
            },
        ),
        entry(
            FIXTURE_FILE,
            EntryKind::Ordinary {
                index: Change::Modified,
                worktree: Change::Unmodified,
                submodule: None,
            },
        ),
        entry(SECOND_TAB_FILE, EntryKind::Untracked),
    ];
    status
}

/// A window on `root` with the fake git backend and `status`, the fixture
/// open, the Git panel shown, in `appearance`.
fn open_git_panel(
    cx: &mut HeadlessAppContext,
    root: &Path,
    status: RepoStatus,
    appearance: WindowAppearance,
) -> anyhow::Result<(AnyWindowHandle, gpui_kit::Entity<WorkspaceView>)> {
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(root);
    git.set_status(&repo, status);
    cx.update(|cx| cx.set_global(Git(git)));
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(SEARCH_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(FIXTURE_FILE), None, cx);
            view.show_sidebar_panel(SidebarPanel::Git, cx);
        })
    });
    settle(cx, handle)?;
    Ok((handle, view))
}

/// The `HEAD` version of the fixture: [`DIFF_HEAD_CHANGES`] undone.
fn fixture_head(root: &Path) -> anyhow::Result<String> {
    let mut head = std::fs::read_to_string(root.join(FIXTURE_FILE))?;
    for (in_head, on_disk) in DIFF_HEAD_CHANGES {
        anyhow::ensure!(head.contains(on_disk), "the fixture has no {on_disk:?}");
        head = head.replacen(on_disk, in_head, 1);
    }
    Ok(head)
}

/// A diff tab of the fixture, `HEAD` against the working tree, in
/// `layout`, in `appearance` (#126).
fn capture_diff(
    cx: &mut HeadlessAppContext,
    root: &Path,
    layout: DiffLayout,
    appearance: WindowAppearance,
) -> anyhow::Result<image::RgbaImage> {
    let head = fixture_head(root)?;
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(root);
    git.set_status(&repo, git_status());
    git.set_blob(&repo, BlobRev::Head, FIXTURE_FILE, Some(head.as_bytes()));
    cx.update(|cx| cx.set_global(Git(git)));
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(SEARCH_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    settle(cx, handle)?;
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_diff(root.join(FIXTURE_FILE), DiffTarget::HeadToWorkingTree, cx);
        })
    });
    settle(cx, handle)?;
    let diff = cx
        .update(|cx| view.read(cx).diff().cloned())
        .ok_or_else(|| anyhow::anyhow!("no diff tab"))?;
    cx.update(|cx| diff.update(cx, |diff, cx| diff.set_layout(layout, cx)));
    settle(cx, handle)?;
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

fn diff_side_by_side(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    capture_diff(cx, root, DiffLayout::SideBySide, WindowAppearance::Light)
}

/// The side-by-side diff in the dark theme (smoke 9.33, #164).
fn diff_side_by_side_dark(
    cx: &mut HeadlessAppContext,
    root: &Path,
) -> anyhow::Result<image::RgbaImage> {
    capture_diff(cx, root, DiffLayout::SideBySide, WindowAppearance::Dark)
}

fn diff_inline(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    capture_diff(cx, root, DiffLayout::Inline, WindowAppearance::Light)
}

/// The fixture in Split mode with git marks in the gutter (smoke 9.18,
/// #164): a changed line, a removed line and an added line, with the badges
/// in the file tree. With `popover`, a click on the mark of the changed
/// line shows its hunk popover (smoke 10.25).
fn capture_gutter(
    cx: &mut HeadlessAppContext,
    root: &Path,
    appearance: WindowAppearance,
    popover: bool,
) -> anyhow::Result<image::RgbaImage> {
    let head = fixture_head(root)?;
    let git = Arc::new(FakeGitBackend::new());
    let repo = git.add_repo(root);
    git.set_status(&repo, git_status());
    git.set_blob(&repo, BlobRev::Index, FIXTURE_FILE, Some(head.as_bytes()));
    git.set_blob(&repo, BlobRev::Head, FIXTURE_FILE, Some(head.as_bytes()));
    cx.update(|cx| cx.set_global(Git(git)));
    let root = root.to_path_buf();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Default::default(),
            size: size(px(WINDOW_WIDTH), px(GUTTER_WINDOW_HEIGHT)),
        })),
        focus: false,
        show: false,
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| {
        let root = root.clone();
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| WorkspaceView::new(Some(root), window, cx))
        })
    })?;
    let handle: AnyWindowHandle = handle;
    cx.run_until_parked();
    cx.update(|cx| ThemeStore::system_appearance_changed(appearance, cx));
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.open_file(root.join(FIXTURE_FILE), None, cx);
        })
    });
    settle(cx, handle)?;
    let document = cx
        .update(|cx| view.read(cx).document().cloned())
        .ok_or_else(|| anyhow::anyhow!("no document"))?;
    cx.update_window(handle, |_, window, cx| {
        document.update(cx, |document, cx| {
            document.set_mode(ViewMode::SplitVertical, window, cx)
        });
    })?;
    settle(cx, handle)?;
    if popover {
        let at = cx
            .update(|cx| {
                let editor = document.read(cx).editor()?.read(cx);
                let row = editor.row_bounds(GUTTER_POPOVER_LINE)?;
                let y = row.center().y;
                (0..(row.size.width / px(1.)) as i32)
                    .map(|x| point(row.origin.x + px(x as f32), y))
                    .find(|at| {
                        matches!(
                            editor.hit_test(*at),
                            Some(InputHit {
                                area: InputHitArea::Gutter {
                                    column: Some(GutterColumn::Decorations),
                                    ..
                                },
                                ..
                            })
                        )
                    })
            })
            .ok_or_else(|| anyhow::anyhow!("no mark on line {GUTTER_POPOVER_LINE}"))?;
        cx.update_window(handle, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    button: MouseButton::Left,
                    position: at,
                    modifiers: Modifiers::none(),
                    click_count: 1,
                }),
                cx,
            );
        })?;
        settle(cx, handle)?;
        let open = cx.update(|cx| document.read(cx).hunk_popover().is_some());
        anyhow::ensure!(open, "the hunk popover shows");
    }
    let image = cx.capture_screenshot(handle)?;
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    Ok(image)
}

fn gutter_light(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    capture_gutter(cx, root, WindowAppearance::Light, false)
}

fn gutter_dark(cx: &mut HeadlessAppContext, root: &Path) -> anyhow::Result<image::RgbaImage> {
    capture_gutter(cx, root, WindowAppearance::Dark, false)
}

fn hunk_popover_light(
    cx: &mut HeadlessAppContext,
    root: &Path,
) -> anyhow::Result<image::RgbaImage> {
    capture_gutter(cx, root, WindowAppearance::Light, true)
}

fn main() -> ExitCode {
    let golden_dir = repo_path("fixtures/golden");
    let out_dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("screenshots");
    let temp = match tempfile::tempdir() {
        Ok(temp) => temp,
        Err(err) => {
            println!("cannot make a temp folder: {err}");
            return ExitCode::FAILURE;
        }
    };
    let root = match fixture_workspace(temp.path()) {
        Ok(root) => root,
        Err(err) => {
            println!("cannot copy the fixture: {err:#}");
            return ExitCode::FAILURE;
        }
    };
    let mut cx = context();
    let mut failed = false;
    for (name, appearance, mode, height) in [
        (
            "read-mode-light",
            WindowAppearance::Light,
            ViewMode::Read,
            WINDOW_HEIGHT,
        ),
        (
            "read-mode-dark",
            WindowAppearance::Dark,
            ViewMode::Read,
            WINDOW_HEIGHT,
        ),
        (
            "split-mode-light",
            WindowAppearance::Light,
            ViewMode::SplitVertical,
            SPLIT_WINDOW_HEIGHT,
        ),
        (
            "split-mode-dark",
            WindowAppearance::Dark,
            ViewMode::SplitVertical,
            SPLIT_WINDOW_HEIGHT,
        ),
        (
            "source-mode-light",
            WindowAppearance::Light,
            ViewMode::Source,
            SPLIT_WINDOW_HEIGHT,
        ),
        (
            "source-mode-dark",
            WindowAppearance::Dark,
            ViewMode::Source,
            SPLIT_WINDOW_HEIGHT,
        ),
    ] {
        let result = capture(&mut cx, &root, appearance, mode, height)
            .map_err(|err| format!("{name}: {err:#}"))
            .and_then(|image| golden::check(&golden_dir, &out_dir, name, &image));
        match result {
            Ok(()) => println!("screenshot {name} ... ok"),
            Err(err) => {
                println!("screenshot {name} ... FAILED\n  {err}");
                failed = true;
            }
        }
    }
    for (name, appearance, mode) in [
        (
            "find-preview-light",
            WindowAppearance::Light,
            ViewMode::Read,
        ),
        ("find-preview-dark", WindowAppearance::Dark, ViewMode::Read),
        (
            "find-split-light",
            WindowAppearance::Light,
            ViewMode::SplitVertical,
        ),
        (
            "find-split-dark",
            WindowAppearance::Dark,
            ViewMode::SplitVertical,
        ),
    ] {
        let result = capture_find(&mut cx, temp.path(), appearance, mode)
            .map_err(|err| format!("{name}: {err:#}"))
            .and_then(|image| golden::check(&golden_dir, &out_dir, name, &image));
        match result {
            Ok(()) => println!("screenshot {name} ... ok"),
            Err(err) => {
                println!("screenshot {name} ... FAILED\n  {err}");
                failed = true;
            }
        }
    }
    let name = "search-panel-light";
    let result = capture_search(&mut cx, &root)
        .map_err(|err| format!("{name}: {err:#}"))
        .and_then(|image| golden::check(&golden_dir, &out_dir, name, &image));
    match result {
        Ok(()) => println!("screenshot {name} ... ok"),
        Err(err) => {
            println!("screenshot {name} ... FAILED\n  {err}");
            failed = true;
        }
    }
    // Last: they set the git backend of the app.
    for (name, capture) in [
        (
            "git-tree-light",
            capture_git as fn(&mut HeadlessAppContext, &Path) -> anyhow::Result<image::RgbaImage>,
        ),
        ("git-panel-light", capture_git_panel),
        ("git-panel-commit-light", capture_git_panel_commit),
        ("diff-side-by-side-light", diff_side_by_side),
        ("diff-inline-light", diff_inline),
        // Dark git views, gutter marks and the hunk popover (#164).
        ("git-panel-dark", capture_git_panel_dark),
        ("diff-side-by-side-dark", diff_side_by_side_dark),
        ("gutter-split-light", gutter_light),
        ("gutter-split-dark", gutter_dark),
        ("hunk-popover-light", hunk_popover_light),
    ] {
        let result = capture(&mut cx, &root)
            .map_err(|err| format!("{name}: {err:#}"))
            .and_then(|image| golden::check(&golden_dir, &out_dir, name, &image));
        match result {
            Ok(()) => println!("screenshot {name} ... ok"),
            Err(err) => {
                println!("screenshot {name} ... FAILED\n  {err}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
