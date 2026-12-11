use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{
    App, AppContext as _, Context, Div, ElementId, Entity, ExternalPaths, FocusHandle,
    Focusable as _, Global, InteractiveElement as _, IntoElement, ModifiersChangedEvent,
    ParentElement as _, PromptButton, PromptLevel, Render, ScrollHandle, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, WeakEntity, Window, WindowId,
    deferred, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, TitleBar,
    breadcrumb::{Breadcrumb, BreadcrumbItem},
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::DropdownMenu as _,
    status_bar::StatusBar,
    tooltip::Tooltip,
    v_flex,
};

use gpui_kit::assets::IconName;
use sprig_git::{BranchStatus, GitBackend, GitError, Head, Refusal, RepoId, RepoOperation};
use sprig_settings::{DiffLayout, ModeSwitch, WordCountItem};
use sprig_workspace::{
    ClosedTabs, DiffTarget, FsEvent, Tab, TabId, TabSession, ViewStates, WindowFrame,
    WindowSession, Workspace, WorkspaceState, changed_targets, same_file, tab_bar_details,
};

use crate::{
    actions::{
        AbortMerge, ActivateTab, AmendLastCommit, CloseAllTabs, CloseTab, Commit, CompareWithHead,
        CycleViewMode, DiscardChanges, Fetch, Find, FindAndReplace, FindNext, FindPrevious,
        NewFile, NextTab, OpenFolder, OpenPaths, OpenSettings, PreviousTab, Pull, Push, QuickOpen,
        RefreshPreview, ReopenClosedTab, ResetZoom, Save, SaveAs, SearchWorkspace, ShowGitPanel,
        StageFile, SwapSplitSides, SwitchBranch, SwitchTabBackward, SwitchTabForward,
        ToggleDiffLayout, ToggleFrameRate, ToggleScrollSync, ToggleSidebar, UnstageFile, ZoomIn,
        ZoomOut,
    },
    assets::icons,
    branch_picker::{BranchPicker, BranchPickerEvent},
    diff_view::{self, BufferText, DiffView, DiffViewEvent},
    document_view::{
        DocumentEvent, DocumentView, MatchTarget, OtherTabCheck, ViewMode, loading_spinner,
    },
    file_tree::{FileTreeEvent, FileTreeView},
    find_bar::FindMemory,
    frame_rate::{self, FrameRate},
    git_actions::{ActionError, FileAction, FileActionKind, error_detail},
    git_panel::{GitPanel, GitPanelEvent},
    git_remote::RemoteKind,
    git_store::{GitGroup, GitStore, GitStoreEvent, branch_name_text, branch_status_text},
    idle::CURSOR_BLINK_IDLE_TIMEOUT,
    layout,
    preview::PreviewView,
    quick_open::{FileIndexModel, QuickOpenEvent, QuickOpenView},
    recent::RecentItems,
    search_panel::{OpenTexts, SearchPanel, SearchPanelEvent},
    session,
    settings::{SettingsProblem, SettingsStore},
    strings,
    theme::ThemeStore,
    watch::WindowWatches,
    zoom::Zoom,
};

/// The checkmarks of the menu bar, from the active window. The app makes
/// the menus again when this global changes: macOS menu items have no
/// checkmark callback.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MenuChecks {
    /// View ▸ Scroll Sync (E-3).
    pub scroll_sync: bool,
    /// View ▸ Show Frame Rate (#140).
    pub show_fps: bool,
    /// Git ▸ Amend Last Commit (#149): amend is on in the commit box.
    pub amend: bool,
}

impl gpui::Global for MenuChecks {}

/// The workspace window that was active last. The session saves it as the
/// active window (F-9) also when the app is not in front.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct LastActiveWorkspace(pub Option<gpui::AnyWindowHandle>);

impl gpui::Global for LastActiveWorkspace {}

/// The panels of the left sidebar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SidebarPanel {
    /// Workspace and file tree (W-4, M0-05).
    #[default]
    Files,
    /// Workspace search (S-1 to S-3, M2-02).
    Search,
    /// The changed files of the repositories (G-2, M3-04).
    Git,
}

impl SidebarPanel {
    /// All panels, in the order of the switch.
    pub const ALL: [SidebarPanel; 3] =
        [SidebarPanel::Files, SidebarPanel::Search, SidebarPanel::Git];

    fn label(self) -> &'static str {
        match self {
            SidebarPanel::Files => strings::PANEL_FILES,
            SidebarPanel::Search => strings::PANEL_SEARCH,
            SidebarPanel::Git => strings::PANEL_GIT,
        }
    }

    /// The id and debug selector of its button in the switch.
    fn button_id(self) -> &'static str {
        match self {
            SidebarPanel::Files => "panel-files",
            SidebarPanel::Search => "panel-search",
            SidebarPanel::Git => "panel-git",
        }
    }
}

/// The tabs of a session restore while it checks which files exist.
struct RestoringTabs {
    /// The tabs of the session.
    tabs: Vec<TabSession>,
    /// The index in `tabs` of the active tab of the session.
    active_tab: Option<usize>,
    /// The active tab when the restore started. If the user made another
    /// tab active meanwhile, that tab stays active.
    active_before: Option<TabId>,
}

/// An answer to the unsaved-changes dialog (F-6). The order of the
/// variants is the order of the buttons in [`WorkspaceView::guard_tabs`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum GuardAnswer {
    Save,
    Cancel,
    DontSave,
    DontSaveAll,
}

impl GuardAnswer {
    const BUTTONS: [GuardAnswer; 4] = [
        GuardAnswer::Save,
        GuardAnswer::Cancel,
        GuardAnswer::DontSave,
        GuardAnswer::DontSaveAll,
    ];

    /// The answer of the button at `index`. No answer (the dialog went
    /// away) is Cancel: nothing is lost.
    fn from_index(index: Option<usize>) -> Self {
        index
            .and_then(|ix| Self::BUTTONS.get(ix).copied())
            .unwrap_or(GuardAnswer::Cancel)
    }
}

/// How the unsaved-changes guard (F-6) ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuardResult {
    /// The user cancelled, a save failed, or a guard runs already.
    Stop,
    /// All changes of the asked tabs are saved or dropped.
    Close,
    /// "Don't Save All": drop all changes that are left, also in the windows
    /// that a quit did not ask about yet.
    DropAll,
}

/// The root view of a workspace window (PRD §6): title bar, left sidebar,
/// content area with the tab bar, and status bar. A window has at most one
/// workspace folder (W-1). With no folder it shows the empty state with an
/// "Open Folder" button.
pub struct WorkspaceView {
    root: Option<PathBuf>,
    workspace: Option<Entity<Workspace>>,
    /// The tabs while no folder is open: files from Finder or the Dock
    /// (#57 Q1). They move to the workspace when a folder opens.
    loose_tabs: Entity<WorkspaceState>,
    file_tree: Option<Entity<FileTreeView>>,
    /// The file index for Quick Open (T-6), while a folder is open.
    file_index: Option<Entity<FileIndexModel>>,
    /// The Quick Open panel, while it shows.
    quick_open: Option<Entity<QuickOpenView>>,
    /// The branch picker (#150), while it shows. It and Quick Open do not
    /// show at the same time.
    branch_picker: Option<Entity<BranchPicker>>,
    /// The Search panel (M2-02), while a folder is open. It lives as long
    /// as the window, so its query and results stay when another panel
    /// shows.
    search_panel: Option<Entity<SearchPanel>>,
    /// The Git panel (M3-04). It lives as long as the window: it also lists
    /// the repositories of open files outside a workspace.
    git_panel: Entity<GitPanel>,
    /// The document of each open tab. The tab order and the active tab are
    /// in the [`WorkspaceState`] of the workspace.
    documents: HashMap<TabId, Entity<DocumentView>>,
    /// The documents again, for the Search panel: it reads the dirty tabs
    /// while this view can be in an update, so it cannot read this view.
    /// A closed tab's document is gone and does not upgrade.
    shared_documents: Rc<RefCell<Vec<WeakEntity<DocumentView>>>>,
    /// The document of the active tab.
    active_document: Option<Entity<DocumentView>>,
    /// The diff view of each open diff tab (G-7, G-8). A tab has a document
    /// or a diff view, not both.
    diffs: HashMap<TabId, Entity<DiffView>>,
    /// The diff view of the active tab, if it is a diff tab.
    active_diff: Option<Entity<DiffView>>,
    /// The tabs that the user closed, for ⌘⇧T (T-1): the file and its
    /// view state (a document) or its target and layout (a diff).
    closed_tabs: ClosedTabs<TabSession>,
    /// The view states of the tabs that closed, for a file that opens again
    /// (POL-07). More than the ⌘⇧T stack, and the session keeps them.
    view_states: ViewStates,
    /// The last find query and options, shared by the find bars of all
    /// tabs (E-8, #51 Q3).
    find_memory: FindMemory,
    tab_scroll: ScrollHandle,
    /// The unsaved-changes guard (F-6) shows its dialogs. A second close
    /// or quit does nothing meanwhile.
    guarding: bool,
    /// The guard let the window close: the red button and ⌘⇧W close it
    /// with no new dialog.
    close_approved: bool,
    /// Split-mode scroll sync of this window (E-3, #53 Q3). Starts from
    /// `editor.scroll_sync`; View ▸ Scroll Sync turns it off or on.
    scroll_sync: bool,
    /// `editor.scroll_sync` as last read. When the setting changes, the
    /// window takes the new value.
    scroll_sync_setting: bool,
    /// The editor and preview zoom of this window (E-12, #53 Q2).
    zoom: Zoom,
    /// The watches of the workspace folder and of the folders of open
    /// files outside it (W-7, F-5).
    watches: WindowWatches,
    /// The git state of the window (TDD §9.4).
    git: Entity<GitStore>,
    /// The next frame focuses the active document (a tab became active).
    focus_active: bool,
    /// The next frame scrolls the tab bar to the active tab.
    reveal_active: bool,
    sidebar_visible: bool,
    sidebar_panel: SidebarPanel,
    /// The "edited" mark of the window (the dot in the close button), as
    /// last set.
    window_edited: bool,
    /// The window frame as last seen, for the session (F-9). Kept here,
    /// so that the state of a window that closes still has it.
    frame: WindowFrame,
    /// Files of the last session that were not found (F-9). The status bar
    /// tells the user until a click hides it.
    missing_session_files: Vec<PathBuf>,
    /// The session restore checks which files exist.
    restore_task: Option<Task<()>>,
    /// The tabs of the session while the restore checks them: a session
    /// save meanwhile keeps them.
    restoring_tabs: Option<RestoringTabs>,
    focus_handle: FocusHandle,
    /// The values that the status bar showed last. While a new tab's file
    /// loads, the status bar keeps them (#133).
    last_status: Option<StatusValues>,
    /// The frame rate counter of the status bar and the observer that
    /// draws the window when its timer ends (#140). `None` while it does
    /// not show: then nothing of it runs.
    frame_rate: Option<(Entity<FrameRate>, Subscription)>,
    /// `ui.show_fps` as last read. When the setting changes, the window
    /// takes the new value.
    show_fps_setting: bool,
    /// What the word count / file size item of the status bar shows in
    /// this window (POL-06 OQ-2). A click changes it; the app does not
    /// write `settings.json` (F-11).
    word_count_item: WordCountItem,
    /// `ui.word_count_item` as last read. When the setting changes, the
    /// window takes the new value.
    word_count_item_setting: WordCountItem,
    _subscriptions: Vec<Subscription>,
}

/// The values of the status bar items of the active tab.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusValues {
    /// "Ln 3, Col 4", in modes that show the editor.
    pub cursor: Option<String>,
    /// The file has a word count: it is Markdown (F-3). Other files show
    /// their size in place of it, with no click (POL-06 OQ-5).
    pub has_word_count: bool,
    /// "1,204 words", for Markdown, after the first parse.
    pub words: Option<String>,
    /// "12.4 KB": the size of the file as a save writes it now (POL-06).
    pub file_size: Option<String>,
    /// The file loads for longer than the loading indicator delay.
    pub loading: bool,
    /// The tab has unsaved changes.
    pub dirty: bool,
    /// The file cannot be edited.
    pub read_only: bool,
    /// The large-file notice (TDD §11.4).
    pub large_file: Option<&'static str>,
    /// The language of a file that is not Markdown (F-3).
    pub language: Option<&'static str>,
    /// LF, CRLF or mixed.
    pub line_ending: Option<&'static str>,
    /// The encoding.
    pub encoding: Option<String>,
    /// The active tab is a diff tab: the status bar shows "Diff" (POL-06
    /// OQ-4). Other tabs show no view mode: the title bar shows it.
    pub diff: bool,
}

impl WorkspaceView {
    /// Make a workspace view, with or without a workspace folder, and focus
    /// it, so that window key bindings (for example ⌘B) reach it.
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                cx.set_global(LastActiveWorkspace(Some(window.window_handle())));
                this.publish_menu_checks(cx);
                // Another app (a terminal) may have changed the repository
                // (TDD §9.4).
                this.git.update(cx, |git, cx| git.refresh_all(cx));
            } else {
                // The ⌃ release goes to the other window: end the ⌃Tab
                // tab switch now (POL-05).
                this.end_tab_switch(cx);
            }
        });
        let git = cx.new(GitStore::new);
        let git_events = cx.subscribe(&git, Self::on_git_event);
        // Branch and ahead/behind show in the status bar.
        let git_changed = cx.observe(&git, |_, _, cx| cx.notify());
        let git_panel = cx.new(|cx| GitPanel::new(git.clone(), window, cx));
        // In the window: a discard asks the user first (#148).
        let git_panel_events = cx.subscribe_in(&git_panel, window, Self::on_git_panel_event);
        // Git ▸ Amend Last Commit has the checkmark of the commit box (#149).
        let commit_box = git_panel.read(cx).commit_box().clone();
        let commit_box_changed = cx.observe_in(&commit_box, window, |this, _, window, cx| {
            if window.is_window_active() {
                this.publish_menu_checks(cx);
            }
        });
        // The focused element is gone (it does not draw any more, or it is
        // an element of another window): keys and menu checks would go to
        // the window root, which has none of our actions (#118). Take the
        // focus back. gpui calls this only after a frame, so no idle work.
        let focus_lost = cx.on_focus_lost(window, |this, window, cx| {
            tracing::debug!("focus lost: back to the active tab or the window");
            this.focus_active_tab(window, cx);
        });
        // The drop feedback moves to another window: draw again, so that
        // this window shows or hides its overlay.
        let drop_window = cx.observe_global::<ExternalDropWindow>(|_, cx| cx.notify());
        // A change of `editor.scroll_sync`, `ui.show_fps` or
        // `ui.word_count_item` in the settings file applies to the window:
        // the user changed it on purpose.
        let settings = cx.observe_global_in::<SettingsStore>(window, |this, window, cx| {
            let setting = SettingsStore::global(cx).settings().editor.scroll_sync;
            if setting != this.scroll_sync_setting {
                this.scroll_sync_setting = setting;
                this.set_scroll_sync(setting, window, cx);
            }
            let show_fps = SettingsStore::global(cx).settings().ui.show_fps;
            if show_fps != this.show_fps_setting {
                this.show_fps_setting = show_fps;
                this.set_show_fps(show_fps, window, cx);
            }
            let word_count_item = SettingsStore::global(cx).settings().ui.word_count_item;
            if word_count_item != this.word_count_item_setting {
                this.word_count_item_setting = word_count_item;
                this.word_count_item = word_count_item;
            }
            // `ui.show_zoom` and `ui.show_word_count` are read when the
            // status bar draws.
            cx.notify();
        });
        let scroll_sync = SettingsStore::global(cx).settings().editor.scroll_sync;
        let show_fps = SettingsStore::global(cx).settings().ui.show_fps;
        let word_count_item = SettingsStore::global(cx).settings().ui.word_count_item;
        // A-2: with "follow macOS", the theme follows the appearance.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            ThemeStore::system_appearance_changed(window.appearance(), cx);
        });
        // The window frame is part of the session (F-9): the app observes
        // this view to save the session.
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            this.frame = session::window_frame(window.window_bounds());
            cx.notify();
        });
        // F-6: the red button asks first if a tab has unsaved changes.
        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.should_close_window(window, cx))
                .unwrap_or(true)
        });
        let mut this = Self {
            root: None,
            workspace: None,
            loose_tabs: cx.new(|_| WorkspaceState::default()),
            file_tree: None,
            file_index: None,
            quick_open: None,
            branch_picker: None,
            search_panel: None,
            git_panel,
            documents: HashMap::new(),
            shared_documents: Rc::default(),
            active_document: None,
            diffs: HashMap::new(),
            active_diff: None,
            closed_tabs: ClosedTabs::default(),
            view_states: ViewStates::default(),
            find_memory: FindMemory::default(),
            tab_scroll: ScrollHandle::new(),
            guarding: false,
            close_approved: false,
            scroll_sync,
            scroll_sync_setting: scroll_sync,
            zoom: Zoom::default(),
            watches: WindowWatches::new(cx, Self::on_watch_batch),
            git,
            focus_active: false,
            reveal_active: false,
            sidebar_visible: true,
            sidebar_panel: SidebarPanel::default(),
            window_edited: false,
            frame: session::window_frame(window.window_bounds()),
            missing_session_files: Vec::new(),
            restore_task: None,
            restoring_tabs: None,
            focus_handle,
            last_status: None,
            frame_rate: None,
            show_fps_setting: show_fps,
            word_count_item,
            word_count_item_setting: word_count_item,
            _subscriptions: vec![
                activation,
                focus_lost,
                settings,
                appearance,
                bounds,
                drop_window,
                git_events,
                git_changed,
                git_panel_events,
                commit_box_changed,
            ],
        };
        if show_fps {
            this.frame_rate = Some(Self::new_frame_rate(cx));
        }
        // A new window comes to the front.
        this.publish_menu_checks(cx);
        if let Some(root) = root {
            this.set_root(root, window, cx);
        }
        this
    }

    /// The workspace folder of this window, if one is open.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Open `root` as the workspace folder of this window. `root` must be a
    /// canonical folder path. The window title becomes the folder name, the
    /// sidebar shows (a window for a file alone hides it), and the file tree
    /// starts to load. A restored session sets the sidebar after this.
    pub fn set_root(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(&workspace_name(&root));
        self.sidebar_visible = true;
        // The open tabs stay open: they move to the workspace.
        let tabs = self.loose_tabs.update(cx, |tabs, _| std::mem::take(tabs));
        let workspace = cx.new(|_| {
            let mut workspace = Workspace::with_canonical_root(root.clone());
            *workspace.state_mut() = tabs;
            workspace
        });
        let git = self.git.clone();
        let file_tree = cx.new(|cx| {
            let mut tree = FileTreeView::new(workspace.clone(), window, cx);
            tree.set_git_store(git.clone(), cx);
            tree
        });
        git.update(cx, |git, cx| git.set_workspace(root.clone(), cx));
        cx.subscribe(&file_tree, Self::on_file_tree_event).detach();
        // The tree state is part of the session (#88).
        cx.observe(&file_tree, |_, _, cx| cx.notify()).detach();
        // The first walk runs on the background executor (TDD §8.1).
        let file_index = cx.new(|cx| FileIndexModel::new(root.clone(), cx));
        let open_texts = self.open_texts(root.clone());
        let search_panel =
            cx.new(|cx| SearchPanel::new(root.clone(), file_index.clone(), open_texts, window, cx));
        // With the window: a result opens with its find bar in the same
        // frame (V1.0-09).
        cx.subscribe_in(&search_panel, window, Self::on_search_panel_event)
            .detach();
        self.search_panel = Some(search_panel);
        self.watches.watch_root(&root, cx);
        self.file_index = Some(file_index);
        self.root = Some(root);
        self.workspace = Some(workspace);
        self.file_tree = Some(file_tree);
        cx.notify();
    }

    /// The workspace model of this window, if a folder is open.
    pub fn workspace(&self) -> Option<&Entity<Workspace>> {
        self.workspace.as_ref()
    }

    /// The git state of the window.
    pub fn git(&self) -> &Entity<GitStore> {
        &self.git
    }

    fn on_git_event(&mut self, _: Entity<GitStore>, event: &GitStoreEvent, cx: &mut Context<Self>) {
        if *event != GitStoreEvent::ReposChanged {
            return;
        }
        let dirs = self.git.read(cx).outside_git_dirs();
        self.watches.set_git_dirs(dirs, cx);
    }

    /// The file tree of this window, if a folder is open.
    pub fn file_tree(&self) -> Option<&Entity<FileTreeView>> {
        self.file_tree.as_ref()
    }

    /// The file index of Quick Open, if a folder is open.
    pub fn file_index(&self) -> Option<&Entity<FileIndexModel>> {
        self.file_index.as_ref()
    }

    /// The Quick Open panel, while it shows.
    pub fn quick_open_panel(&self) -> Option<&Entity<QuickOpenView>> {
        self.quick_open.as_ref()
    }

    /// The branch picker, while it shows (#150).
    pub fn branch_picker(&self) -> Option<&Entity<BranchPicker>> {
        self.branch_picker.as_ref()
    }

    /// The Search panel, while a folder is open (also when another panel
    /// shows).
    pub fn search_panel(&self) -> Option<&Entity<SearchPanel>> {
        self.search_panel.as_ref()
    }

    /// The Git panel.
    pub fn git_panel(&self) -> &Entity<GitPanel> {
        &self.git_panel
    }

    fn on_git_panel_event(
        &mut self,
        _: &Entity<GitPanel>,
        event: &GitPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            // A click on a row opens its diff (#124 Q1). A conflict has no
            // two versions to compare in M3: the file opens.
            GitPanelEvent::OpenDiff { path, group } => match diff_target(*group) {
                Some(target) => {
                    self.open_diff(path.clone(), target, cx);
                }
                None => self.open_file(path.clone(), None, cx),
            },
            GitPanelEvent::OpenFile(path) => self.open_file(path.clone(), None, cx),
            GitPanelEvent::Action(action) => self.run_file_action(action.clone(), window, cx),
            // The top row is part of the session.
            GitPanelEvent::SessionChanged => cx.notify(),
            GitPanelEvent::Remote { repo, kind } => {
                self.run_remote(repo.clone(), *kind, window, cx)
            }
            GitPanelEvent::Abort { repo, operation } => {
                self.confirm_abort(repo.clone(), *operation, window, cx);
            }
        }
    }

    /// Fetch, pull or push `repo` (G-17, #151). The command runs in the
    /// write queue of the repository; its progress shows in the status bar
    /// and in the section title of the Git panel. A failure shows an alert
    /// with a hint and git's text; a command that the user stopped shows
    /// none. A pull that stops with conflicts leaves the merge or rebase in
    /// progress: the bar of the Git panel shows it (OQ-2). Nothing happens
    /// while a remote command of `repo` runs (one at a time).
    pub fn run_remote(
        &mut self,
        repo: RepoId,
        kind: RemoteKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self
            .git
            .update(cx, |git, cx| git.start_remote(&repo, kind, cx))
        else {
            return;
        };
        cx.spawn_in(window, async move |_, cx| {
            let Err(err) = task.await else {
                return;
            };
            tracing::warn!(?kind, "git remote command failed: {err:?}");
            let _ = cx.update(|window, cx| show_git_error(kind.failed(), &err, window, cx));
        })
        .detach();
    }

    /// The repository of the status bar branch: the target of the Git menu
    /// items Fetch, Pull, Push and of the sync item (#151).
    fn status_repo(&self, cx: &App) -> Option<RepoId> {
        let path = self.status_path(cx);
        self.git
            .read(cx)
            .branch_repo(path.as_deref())
            .map(|(repo, _)| repo.clone())
    }

    /// Git ▸ Fetch, Pull, Push: run the command on the repository of the
    /// status bar branch.
    fn run_status_remote(&mut self, kind: RemoteKind, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(repo) = self.status_repo(cx) {
            self.run_remote(repo, kind, window, cx);
        }
    }

    fn fetch(&mut self, _: &Fetch, window: &mut Window, cx: &mut Context<Self>) {
        self.run_status_remote(RemoteKind::Fetch, window, cx);
    }

    fn pull(&mut self, _: &Pull, window: &mut Window, cx: &mut Context<Self>) {
        self.run_status_remote(RemoteKind::Pull, window, cx);
    }

    fn push(&mut self, _: &Push, window: &mut Window, cx: &mut Context<Self>) {
        self.run_status_remote(RemoteKind::Push, window, cx);
    }

    /// A click on the sync item of the status bar while a command runs:
    /// stop it, with no alert (#151 OQ-1).
    pub fn cancel_status_remote(&mut self, cx: &mut Context<Self>) {
        if let Some(repo) = self.status_repo(cx) {
            self.git.update(cx, |git, cx| git.cancel_remote(&repo, cx));
        }
    }

    /// Git ▸ Abort Merge… (#161 review): abort the merge or rebase of the
    /// repository of the status bar branch, after a confirm.
    fn abort_merge(&mut self, _: &AbortMerge, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.status_repo(cx) else {
            return;
        };
        if let Some(operation) = self.git.read(cx).operation(&repo) {
            self.confirm_abort(repo, operation, window, cx);
        }
    }

    /// Ask before an abort of the merge or rebase of `repo` (#151 OQ-2):
    /// the user's conflict resolutions are lost. Cancel (or Esc) does
    /// nothing; so does the abort button when the status no longer shows
    /// that merge or rebase.
    pub fn confirm_abort(
        &mut self,
        repo: RepoId,
        operation: RepoOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (message, detail, button) = match operation {
            RepoOperation::Merge => (
                strings::GIT_ABORT_MERGE_CONFIRM,
                strings::GIT_ABORT_MERGE_DETAIL,
                strings::GIT_ABORT_MERGE,
            ),
            RepoOperation::Rebase => (
                strings::GIT_ABORT_REBASE_CONFIRM,
                strings::GIT_ABORT_REBASE_DETAIL,
                strings::GIT_ABORT_REBASE,
            ),
        };
        let answers = [
            PromptButton::new(button),
            PromptButton::cancel(strings::CANCEL),
        ];
        let answer = window.prompt(PromptLevel::Warning, message, Some(detail), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() != Some(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                // The user can have ended the merge or rebase in Terminal
                // while the alert showed (#161 review): then there is
                // nothing to abort, and git's error would only confuse.
                if this.git.read(cx).operation(&repo) == Some(operation) {
                    this.abort_operation(&repo, operation, window, cx);
                }
            });
        })
        .detach();
    }

    /// Run `git merge --abort` or `git rebase --abort` in the write queue
    /// of `repo`; a failure shows an alert with git's text.
    fn abort_operation(
        &mut self,
        repo: &RepoId,
        operation: RepoOperation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = repo.clone();
        let failed = match operation {
            RepoOperation::Merge => strings::GIT_ABORT_MERGE_FAILED,
            RepoOperation::Rebase => strings::GIT_ABORT_REBASE_FAILED,
        };
        let op = move |git: &dyn GitBackend| match operation {
            RepoOperation::Merge => git.abort_merge(&target),
            RepoOperation::Rebase => git.abort_rebase(&target),
        };
        let Some(task) = self.git.update(cx, |git, cx| git.write(repo, op, cx)) else {
            log_write_not_started(repo);
            return;
        };
        cx.spawn_in(window, async move |_, cx| {
            if let Err(err) = task.await {
                tracing::warn!("git abort failed: {err:?}");
                let _ = cx.update(|window, cx| show_git_error(failed, &err, window, cx));
            }
        })
        .detach();
    }

    /// Stage, unstage or discard (#148). A discard or a move to the Trash
    /// asks first (G-14); Cancel does nothing. The write runs in the write
    /// queue of the repository; a failure shows an alert with git's text.
    /// The app does not change an open buffer: a clean tab reloads when the
    /// watcher reports the change, a tab with unsaved changes shows the
    /// disk bar (F-5).
    pub fn run_file_action(
        &mut self,
        action: FileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(confirm) = action.confirm() else {
            self.start_file_action(action, window, cx);
            return;
        };
        let answers = [
            PromptButton::new(confirm.button),
            PromptButton::cancel(strings::CANCEL),
        ];
        let answer = window.prompt(
            PromptLevel::Warning,
            &confirm.message,
            Some(&confirm.detail),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() != Some(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.start_file_action(action, window, cx);
            });
        })
        .detach();
    }

    fn start_file_action(
        &mut self,
        action: FileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = action.kind;
        // The files to move to the Trash: their tabs close when they are
        // gone (#156 smoke 10.1).
        let trash_paths: Vec<PathBuf> = match kind {
            FileActionKind::Trash => action
                .files
                .iter()
                .map(|file| action.repo.root().join(&file.path))
                .collect(),
            _ => Vec::new(),
        };
        let (repo, rows, op) = action.into_write(cx);
        let Some(task) = self
            .git
            .update(cx, |git, cx| git.write_files(&repo, rows, op, cx))
        else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = ActionError::from_result(task.await);
            if !trash_paths.is_empty() {
                // Also after a failure: the files before it are in the
                // Trash.
                let gone = cx
                    .background_spawn(async move {
                        trash_paths
                            .into_iter()
                            .filter(|path| fs::symlink_metadata(path).is_err())
                            .collect::<HashSet<PathBuf>>()
                    })
                    .await;
                let _ = this.update(cx, |this, cx| this.close_tabs_of_trashed(&gone, cx));
            }
            let Err(err) = result else {
                return;
            };
            tracing::warn!(?kind, "git write failed: {err:?}");
            if !err.shows() {
                return;
            }
            let (title, detail) = err.alert(kind);
            let _ = cx.update(|window, cx| {
                // The answer is not needed: there is only OK.
                drop(window.prompt(
                    PromptLevel::Warning,
                    title,
                    Some(&detail),
                    &[strings::OK],
                    cx,
                ));
            });
        })
        .detach();
    }

    /// The files `gone` were moved to the Trash from the app: close their
    /// tabs, as other apps do for a delete that the user asked for (#156
    /// smoke 10.1). A document tab with unsaved changes stays open with the
    /// deleted-file bar, so its text is not lost; so does its Compare tab
    /// (it compares that text). The closed tabs do not go on the ⌘⇧T stack
    /// (their files are gone), and the focus stays where it is.
    fn close_tabs_of_trashed(&mut self, gone: &HashSet<PathBuf>, cx: &mut Context<Self>) {
        if gone.is_empty() {
            return;
        }
        // A tab path can have a symlink in its folder (`/tmp`); the trashed
        // paths are under the real root of the repository. The file is
        // gone, so only its folder can be resolved.
        let is_gone = |path: &Path| {
            gone.contains(path)
                || path
                    .parent()
                    .zip(path.file_name())
                    .and_then(|(folder, name)| Some(fs::canonicalize(folder).ok()?.join(name)))
                    .is_some_and(|real| gone.contains(&real))
        };
        let mut kept: HashSet<PathBuf> = HashSet::new();
        let mut close: Vec<TabId> = Vec::new();
        for (id, document) in &self.documents {
            let document = document.read(cx);
            let Some(path) = document.path().filter(|path| is_gone(path)) else {
                continue;
            };
            if document.is_dirty() {
                kept.insert(path.to_path_buf());
            } else {
                close.push(*id);
            }
        }
        for (id, diff) in &self.diffs {
            let diff = diff.read(cx);
            let compare_kept =
                diff.target() == DiffTarget::DiskToWorkingTree && kept.contains(diff.path());
            if is_gone(diff.path()) && !compare_kept {
                close.push(*id);
            }
        }
        for id in close {
            self.close_tab_now(id, false, false, cx);
        }
    }

    /// The action of `kind` on the file of the active tab (Git menu, when
    /// the Git panel list does not have focus). `None` when the file has
    /// no change that `kind` acts on, or a write of it is pending.
    fn active_file_action(&self, kind: FileActionKind, cx: &App) -> Option<FileAction> {
        let document = self.active_document.as_ref()?.read(cx);
        let git = self.git.read(cx);
        let (repo, relative) = git.repo_path(document.path()?)?;
        if git.is_pending(&repo, &relative) {
            return None;
        }
        let groups = git.groups(&repo)?;
        groups.rows_of(&relative).find_map(|(group, entry)| {
            [false, true]
                .into_iter()
                .filter_map(|discard| FileActionKind::of_row(group, discard))
                .find(|found| {
                    *found == kind
                        || (kind == FileActionKind::Discard && *found == FileActionKind::Trash)
                })
                .map(|found| FileAction {
                    kind: found,
                    repo: repo.clone(),
                    files: vec![entry.clone()],
                })
        })
    }

    /// Git ▸ Stage File for the active tab.
    fn stage_active_file(&mut self, _: &StageFile, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = self.active_file_action(FileActionKind::Stage, cx) {
            self.run_file_action(action, window, cx);
        }
    }

    /// Git ▸ Unstage File for the active tab.
    fn unstage_active_file(
        &mut self,
        _: &UnstageFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = self.active_file_action(FileActionKind::Unstage, cx) {
            self.run_file_action(action, window, cx);
        }
    }

    /// Git ▸ Discard Changes… for the active tab.
    fn discard_active_file(
        &mut self,
        _: &DiscardChanges,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = self.active_file_action(FileActionKind::Discard, cx) {
            self.run_file_action(action, window, cx);
        }
    }

    /// Show the sidebar and the Git panel, and focus the summary field of
    /// the commit box (#149).
    fn focus_commit_box(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = true;
        self.show_sidebar_panel(SidebarPanel::Git, cx);
        let commit_box = self.git_panel.read(cx).commit_box().clone();
        commit_box.update(cx, |commit_box, cx| commit_box.focus_summary(window, cx));
    }

    /// Git ▸ Commit (G-15, #149): commit with the message of the commit
    /// box. When the box cannot commit (no summary, nothing staged), show
    /// it and focus the summary field.
    fn commit(&mut self, _: &Commit, window: &mut Window, cx: &mut Context<Self>) {
        let commit_box = self.git_panel.read(cx).commit_box().clone();
        if !commit_box.update(cx, |commit_box, cx| commit_box.commit(window, cx)) {
            self.focus_commit_box(window, cx);
        }
    }

    /// Git ▸ Amend Last Commit (#149): turn amend on or off, show the commit
    /// box and focus the summary field.
    fn amend_last_commit(
        &mut self,
        _: &AmendLastCommit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let commit_box = self.git_panel.read(cx).commit_box().clone();
        commit_box.update(cx, |commit_box, cx| commit_box.toggle_amend(window, cx));
        self.focus_commit_box(window, cx);
    }

    /// Git ▸ Switch Branch… (⌃⇧B, G-16, #150): show the branch picker.
    fn switch_branch(&mut self, _: &SwitchBranch, window: &mut Window, cx: &mut Context<Self>) {
        self.open_branch_picker(window, cx);
    }

    /// Show the branch picker of the repository of the status bar branch
    /// (#150), or focus its field if it shows for that repository. A
    /// picker of another repository (the active tab changed) is replaced
    /// (#160 review). Quick Open closes: one panel shows at a time.
    pub fn open_branch_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.status_path(cx);
        let Some((repo, detached)) =
            self.git
                .read(cx)
                .branch_repo(path.as_deref())
                .map(|(repo, branch)| {
                    let detached =
                        (branch.head == Head::Detached).then(|| branch_name_text(branch));
                    (repo.clone(), detached)
                })
        else {
            return;
        };
        if let Some(picker) = self
            .branch_picker
            .as_ref()
            .filter(|picker| picker.read(cx).repo() == &repo)
        {
            picker.update(cx, |picker, cx| picker.focus(window, cx));
            return;
        }
        self.quick_open = None;
        let picker = cx.new(|cx| BranchPicker::new(repo, detached, window, cx));
        cx.subscribe_in(&picker, window, Self::on_branch_picker_event)
            .detach();
        self.branch_picker = Some(picker);
        cx.notify();
    }

    /// Close the branch picker; the active tab gets the focus again.
    fn close_branch_picker(&mut self, cx: &mut Context<Self>) {
        if self.branch_picker.take().is_some() {
            self.focus_active = true;
            cx.notify();
        }
    }

    /// Switch and create close the picker and run in the write queue of
    /// the repository. The app changes no buffer and writes no file
    /// (F-11): git changes the files, then the watcher reloads the clean
    /// tabs, and a tab with unsaved changes shows the disk bar (F-5, #150
    /// OQ-2). A delete asks first and keeps the picker open.
    fn on_branch_picker_event(
        &mut self,
        picker: &Entity<BranchPicker>,
        event: &BranchPickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = picker.read(cx).repo().clone();
        match event {
            BranchPickerEvent::Close => self.close_branch_picker(cx),
            BranchPickerEvent::Switch { name, kind } => {
                self.close_branch_picker(cx);
                let (name, kind) = (name.clone(), *kind);
                let target = repo.clone();
                self.run_branch_write(
                    &repo,
                    strings::BRANCH_SWITCH_FAILED,
                    move |git| git.switch_branch(&target, &name, kind),
                    window,
                    cx,
                );
            }
            BranchPickerEvent::Create(name) => {
                self.close_branch_picker(cx);
                let name = name.clone();
                let target = repo.clone();
                self.run_branch_write(
                    &repo,
                    strings::BRANCH_CREATE_FAILED,
                    move |git| git.create_branch(&target, &name),
                    window,
                    cx,
                );
            }
            BranchPickerEvent::Delete(name) => {
                self.confirm_delete_branch(repo, name.clone(), window, cx);
            }
        }
    }

    /// Run a branch write in the write queue of `repo`; a failure shows an
    /// alert titled `failed`, with a hint (local changes: "commit or
    /// discard first", #150) and git's text. A picker of `repo` that was
    /// opened while the write ran loads the list again when it ends: its
    /// first load does not wait for the queue (#160 review).
    fn run_branch_write(
        &mut self,
        repo: &RepoId,
        failed: &'static str,
        op: impl FnOnce(&dyn GitBackend) -> Result<(), GitError> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(task) = self.git.update(cx, |git, cx| git.write(repo, op, cx)) else {
            log_write_not_started(repo);
            return;
        };
        let repo = repo.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.reload_branch_picker(&repo, cx));
            if let Err(err) = result {
                tracing::warn!("git branch write failed: {err:?}");
                let _ = cx.update(|window, cx| show_git_error(failed, &err, window, cx));
            }
        })
        .detach();
    }

    /// Load the list of the branch picker again, if it shows for `repo`.
    fn reload_branch_picker(&mut self, repo: &RepoId, cx: &mut Context<Self>) {
        if let Some(picker) = self
            .branch_picker
            .clone()
            .filter(|picker| picker.read(cx).repo() == repo)
        {
            picker.update(cx, |picker, cx| picker.reload(cx));
        }
    }

    /// The confirm alert of a delete (G-16). Cancel (or Esc) does nothing.
    fn confirm_delete_branch(
        &mut self,
        repo: RepoId,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answers = [
            PromptButton::new(strings::BRANCH_DELETE_BUTTON),
            PromptButton::cancel(strings::CANCEL),
        ];
        let answer = window.prompt(
            PromptLevel::Warning,
            &strings::branch_delete_confirm(&name),
            Some(strings::BRANCH_DELETE_DETAIL),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() != Some(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.delete_branch(repo, name, false, window, cx);
            });
        })
        .detach();
    }

    /// Delete the branch (`force`: also when it is not merged). When git
    /// refuses a branch that is not merged, a second alert asks again
    /// (Delete Anyway: `force`). The picker of `repo`, if it still shows,
    /// loads the list again.
    fn delete_branch(
        &mut self,
        repo: RepoId,
        name: String,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let op = {
            let (repo, name) = (repo.clone(), name.clone());
            move |git: &dyn GitBackend| git.delete_branch(&repo, &name, force)
        };
        let Some(task) = self.git.update(cx, |git, cx| git.write(&repo, op, cx)) else {
            log_write_not_started(&repo);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reload_branch_picker(&repo, cx);
                match result {
                    Ok(()) => {}
                    Err(GitError::Refused {
                        reason: Refusal::NotMerged,
                        message,
                        ..
                    }) if !force => this.confirm_force_delete(repo, name, &message, window, cx),
                    Err(err) => {
                        tracing::warn!("git branch delete failed: {err:?}");
                        show_git_error(strings::BRANCH_DELETE_FAILED, &err, window, cx);
                    }
                }
            });
        })
        .detach();
    }

    /// The second alert of a delete: the branch is not merged (#150).
    fn confirm_force_delete(
        &mut self,
        repo: RepoId,
        name: String,
        message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answers = [
            PromptButton::new(strings::BRANCH_DELETE_ANYWAY),
            PromptButton::cancel(strings::CANCEL),
        ];
        let detail = format!("{}\n\n{message}", strings::BRANCH_NOT_MERGED_DETAIL);
        let answer = window.prompt(
            PromptLevel::Warning,
            &strings::branch_not_merged(&name),
            Some(&detail),
            &answers,
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await.ok() != Some(0) {
                return;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.delete_branch(repo, name, true, window, cx);
            });
        })
        .detach();
    }

    /// ⌃⇧G: show the sidebar and the Git panel and focus its list (G-2).
    fn show_git_panel(&mut self, _: &ShowGitPanel, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = true;
        self.show_sidebar_panel(SidebarPanel::Git, cx);
        self.git_panel
            .update(cx, |panel, cx| panel.focus_list(window, cx));
    }

    /// For the Search panel: the text of each tab with unsaved changes in
    /// the workspace, by path relative to the root (#105 Q1).
    fn open_texts(&self, root: PathBuf) -> OpenTexts {
        let documents = self.shared_documents.clone();
        Rc::new(move |cx| {
            documents
                .borrow()
                .iter()
                .filter_map(WeakEntity::upgrade)
                .map(|document| document.read(cx))
                .filter(|document| document.is_dirty())
                .filter_map(|document| {
                    let doc = document.document()?;
                    let relative = doc.path()?.strip_prefix(&root).ok()?.to_path_buf();
                    Some((relative, doc.text().to_string().into()))
                })
                .collect()
        })
    }

    fn on_search_panel_event(
        &mut self,
        _: &Entity<SearchPanel>,
        event: &SearchPanelEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SearchPanelEvent::Open {
                path,
                line,
                range,
                query,
            } => {
                let target = MatchTarget {
                    line: *line,
                    range: range.clone(),
                    query: query.clone(),
                };
                self.open_at_match(path.clone(), target, window, cx);
            }
            // The query is part of the session.
            SearchPanelEvent::SessionChanged => cx.notify(),
        }
    }

    /// ⌘⇧F: show the sidebar and the Search panel and focus its query
    /// field. A one-line selection in the focused editor goes in the field
    /// (the ⌘F rule, TDD §7.1).
    fn search_workspace(
        &mut self,
        _: &SearchWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.search_panel.clone() else {
            return;
        };
        let selection = self
            .active_document
            .as_ref()
            .and_then(|document| document.read(cx).selected_line_text(window, cx))
            .filter(|text| !panel.read(cx).matches_whole(text));
        // The selection goes in first: it replaces a restored query that
        // has not run yet, so that query does not run when the panel shows.
        if let Some(text) = &selection {
            panel.update(cx, |panel, cx| panel.set_literal_query(text, window, cx));
        }
        self.sidebar_visible = true;
        self.show_sidebar_panel(SidebarPanel::Search, cx);
        panel.update(cx, |panel, cx| panel.focus_query(window, cx));
    }

    /// Show `panel` in the sidebar. The Search panel runs a restored query
    /// when it first shows (#106 Q3).
    pub fn show_sidebar_panel(&mut self, panel: SidebarPanel, cx: &mut Context<Self>) {
        self.sidebar_panel = panel;
        self.panel_shown(cx);
        cx.notify();
    }

    /// The sidebar or its panel changed: tell the Search panel whether it
    /// shows.
    fn panel_shown(&mut self, cx: &mut Context<Self>) {
        let visible = self.sidebar_visible && self.sidebar_panel == SidebarPanel::Search;
        if let Some(panel) = &self.search_panel
            && panel.read(cx).is_visible() != visible
        {
            panel.update(cx, |panel, cx| panel.set_visible(visible, cx));
        }
    }

    /// The text of `document` changed (an edit, a reload, or a dirty tab
    /// that closed with no save): the Search panel searches its file again
    /// (S-3).
    fn search_text_changed(&self, document: &Entity<DocumentView>, cx: &mut Context<Self>) {
        let Some(path) = document.read(cx).path().map(Path::to_path_buf) else {
            return;
        };
        if let Some(panel) = &self.search_panel {
            panel.update(cx, |panel, cx| panel.text_changed(&path, cx));
        }
    }

    /// The document of the active tab, if a tab is open.
    pub fn document(&self) -> Option<&Entity<DocumentView>> {
        self.active_document.as_ref()
    }

    /// The diff view of the active tab, if it is a diff tab.
    pub fn diff(&self) -> Option<&Entity<DiffView>> {
        self.active_diff.as_ref()
    }

    /// The diff views of all diff tabs, in tab bar order.
    pub fn tab_diffs(&self, cx: &App) -> Vec<Entity<DiffView>> {
        self.state(cx)
            .map(|state| {
                state
                    .tabs()
                    .iter()
                    .filter_map(|tab| self.diffs.get(&tab.id).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The documents of all tabs, in tab bar order.
    pub fn tab_documents(&self, cx: &App) -> Vec<Entity<DocumentView>> {
        self.state(cx)
            .map(|state| {
                state
                    .tabs()
                    .iter()
                    .filter_map(|tab| self.documents.get(&tab.id).cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The index of the active tab, if a tab is open.
    pub fn active_tab_index(&self, cx: &App) -> Option<usize> {
        self.state(cx)?.active_index()
    }

    /// The number of closed tabs that ⌘⇧T can open again.
    pub fn closed_tab_count(&self) -> usize {
        self.closed_tabs.len()
    }

    /// Whether a tab has unsaved changes.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.documents.values().any(|d| d.read(cx).is_dirty())
    }

    /// The number of tabs with unsaved changes.
    pub fn dirty_count(&self, cx: &App) -> usize {
        self.documents
            .values()
            .filter(|d| d.read(cx).is_dirty())
            .count()
    }

    /// Whether the unsaved-changes guard (F-6) shows its dialogs.
    pub fn is_guarding(&self) -> bool {
        self.guarding
    }

    /// The preview of the active tab, if a tab is open.
    pub fn preview(&self, cx: &App) -> Option<Entity<PreviewView>> {
        Some(self.active_document.as_ref()?.read(cx).preview().clone())
    }

    /// The tab state: of the workspace, or the loose tabs if no folder is
    /// open.
    fn state<'a>(&self, cx: &'a App) -> Option<&'a WorkspaceState> {
        Some(match &self.workspace {
            Some(workspace) => workspace.read(cx).state(),
            None => self.loose_tabs.read(cx),
        })
    }

    fn update_state<R>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut WorkspaceState) -> R,
    ) -> Option<R> {
        let tabs = match self.workspace.clone() {
            Some(workspace) => workspace,
            None => {
                let result = self.loose_tabs.update(cx, |tabs, _| f(tabs));
                cx.notify();
                return Some(result);
            }
        };
        Some(tabs.update(cx, |workspace, cx| {
            let result = f(workspace.state_mut());
            cx.notify();
            result
        }))
    }

    /// The tab of `document`.
    fn tab_of(&self, document: &Entity<DocumentView>) -> Option<TabId> {
        self.documents
            .iter()
            .find(|(_, d)| *d == document)
            .map(|(id, _)| *id)
    }

    /// A file was opened in the tree.
    fn on_file_tree_event(
        &mut self,
        _: Entity<FileTreeView>,
        event: &FileTreeEvent,
        cx: &mut Context<Self>,
    ) {
        let FileTreeEvent::OpenFile(path) = event;
        self.open_file(path.clone(), None, cx);
    }

    fn on_document_event(
        &mut self,
        document: Entity<DocumentView>,
        event: &DocumentEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::TextChanged => {
                self.search_text_changed(&document, cx);
                self.document_text_changed(&document, cx);
            }
            // A link in the preview opens another file (M-6).
            DocumentEvent::OpenFile { path, anchor } => {
                self.open_file(path.clone(), anchor.clone(), cx);
            }
            // Compare in the disk bar (F-5): the disk against the tab text.
            DocumentEvent::CompareWithDisk { path } => {
                self.open_diff(path.clone(), DiffTarget::DiskToWorkingTree, cx);
            }
            // A save of `settings.json` applies it at once (K-1). The watch
            // of the store would see it too, a little later.
            DocumentEvent::Saved { path } => {
                if SettingsStore::global(cx).is_settings_file(path) {
                    SettingsStore::reload(cx).detach();
                }
                // A save in a tracked file changes its status (TDD §9.4).
                self.git.update(cx, |git, cx| git.refresh_path(path, cx));
                // The tab is clean: its diff tabs read the disk.
                self.buffer_changed(path, cx);
            }
            // Save As: the user agreed to replace a file that another tab
            // shows (#46 Q3), so that tab closes. It does not go on the
            // stack of closed tabs: its file has new content now. A tab that
            // got unsaved changes during the write stays; its next save
            // finds that the file changed.
            DocumentEvent::PathChanged { old, new } => {
                // The tab text is now the file at `new`, not at `old`.
                if let Some(old) = old {
                    self.buffer_changed(old, cx);
                }
                let Some(id) = self.tab_of(&document) else {
                    return;
                };
                // The paths of the tab state include tabs that still load.
                let replaced: Vec<TabId> = self
                    .state(cx)
                    .into_iter()
                    .flat_map(WorkspaceState::tabs)
                    .filter(|tab| tab.id != id)
                    .filter(|tab| tab.document_path().is_some_and(|p| same_file(p, new)))
                    .map(|tab| tab.id)
                    .filter(|other| {
                        let document = self.documents.get(other);
                        !document.is_some_and(|d| d.read(cx).is_dirty())
                    })
                    .collect();
                self.update_state(cx, |state| {
                    for other in &replaced {
                        state.close(*other);
                    }
                    state.set_path(id, new.clone());
                });
                RecentItems::add_file(new, cx);
                for other in replaced {
                    self.documents.remove(&other);
                }
                self.buffer_changed(new, cx);
                self.tab_changed(false, cx);
            }
        }
    }

    /// Open the file at `path` and scroll to the heading `anchor` if one is
    /// given. If a tab shows the file, that tab becomes active; else the
    /// file opens in a new tab after the active tab (T-1). The file loads
    /// on the background executor; it is only read (F-11).
    pub fn open_file(&mut self, path: PathBuf, anchor: Option<String>, cx: &mut Context<Self>) {
        self.open_tab(path, anchor, false, cx);
    }

    /// [`Self::open_file`]; the tab of the file, if there is a workspace
    /// state. `focus` focuses the tab. A new tab of a file that closed in
    /// this window gets back its view state (POL-07).
    fn open_tab(
        &mut self,
        path: PathBuf,
        anchor: Option<String>,
        focus: bool,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let (id, new) = self.update_state(cx, |state| state.open_file(path.clone()))?;
        RecentItems::add_file(&path, cx);
        if new {
            let view = self.take_view_state(&path, None, cx);
            let document = self.make_document(id, cx);
            document.update(cx, |document, cx| {
                if let Some(view) = view {
                    document.restore_view(session::view_state(&view), cx);
                }
                document.open_file(path, anchor, cx);
            });
        } else if let Some(anchor) = anchor
            && let Some(document) = self.documents.get(&id)
        {
            let preview = document.read(cx).preview().clone();
            preview.update(cx, |preview, cx| preview.scroll_to_anchor(&anchor, cx));
        }
        self.tab_changed(focus, cx);
        Some(id)
    }

    /// The view state for a new tab of the file at `path` (POL-07): of its
    /// document tab if `target` is `None`, else of its diff tab with
    /// `target`. Its entries leave the ⌘⇧T stack and the kept view states
    /// (#182 OQ-2), also when `view.restore_view_state` is off: then the
    /// tab opens as a new tab does, and this gives `None`.
    fn take_view_state(
        &mut self,
        path: &Path,
        target: Option<DiffTarget>,
        cx: &App,
    ) -> Option<TabSession> {
        let closed = self.closed_tabs.take_newest(|tab| tab.is_for(path, target));
        let kept = self.view_states.take(path, target);
        // The kept entry is the newest: each close replaces it, while the
        // stack can hold an older close of the same file (two tabs of one
        // file). The stack holds fewer entries than the kept states, so an
        // entry on it is also kept, unless an open took it.
        kept.or(closed)
            .filter(|_| SettingsStore::global(cx).settings().view.restore_view_state)
    }

    /// Open the file at `path` as [`Self::open_file`] does, and go to the
    /// search result `target` in it (S-4). The tab keeps its mode. The find
    /// bars get the query (#107 Q2), so ⌘G goes to the next match. The
    /// focus goes to the tab: its editor if it shows, else its preview
    /// (#107 Q1).
    pub fn open_at_match(
        &mut self,
        path: PathBuf,
        target: MatchTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.active_document.clone();
        let Some(document) = self
            .open_tab(path, None, false, cx)
            .and_then(|id| self.documents.get(&id).cloned())
        else {
            return;
        };
        // Only when a tab opens: else ⌘G would get a query with no file.
        *self.find_memory.borrow_mut() = target.query.clone();
        // A tab that was active shows at its width now (V1.0-09).
        let shown = active.as_ref() == Some(&document);
        document.update(cx, |document, cx| {
            document.go_to_match(target, shown, window, cx)
        });
        self.focus_active = true;
        cx.notify();
    }

    /// Open the diff of the file at `path` with `target` (G-7, G-8). If a
    /// tab shows it, that tab becomes active; else a diff tab opens after
    /// the active tab, in the `diff.layout` layout, or in the layout of
    /// its closed tab in this window (POL-07). The versions are only read
    /// (F-11).
    pub fn open_diff(
        &mut self,
        path: PathBuf,
        target: DiffTarget,
        cx: &mut Context<Self>,
    ) -> Option<TabId> {
        let (id, new) = self.update_state(cx, |state| state.open_diff(path.clone(), target))?;
        if new {
            let layout = self
                .take_view_state(&path, Some(target), cx)
                .and_then(|tab| tab.diff)
                .map_or(SettingsStore::global(cx).settings().diff.layout, |diff| {
                    session::diff_layout(diff.layout)
                });
            self.make_diff(id, path, target, layout, cx);
        }
        self.tab_changed(true, cx);
        Some(id)
    }

    /// Make the diff view of a new diff tab.
    fn make_diff(
        &mut self,
        id: TabId,
        path: PathBuf,
        target: DiffTarget,
        layout: DiffLayout,
        cx: &mut Context<Self>,
    ) -> Entity<DiffView> {
        let git = self.git.clone();
        let zoom = self.zoom;
        let buffer = self.dirty_text(&path, cx);
        let diff = cx.new(|cx| {
            // The first load reads the buffer, with no debounce.
            let mut diff = DiffView::new(path, target, layout, buffer, git, cx);
            diff.set_zoom(zoom, cx);
            diff
        });
        cx.subscribe(&diff, Self::on_diff_event).detach();
        self.diffs.insert(id, diff.clone());
        diff
    }

    /// The text of a tab of the file at `path` with unsaved changes: the
    /// working tree of a diff (G-10). A rope clone is cheap; the diff makes
    /// a string of it on the background executor.
    fn dirty_text(&self, path: &Path, cx: &App) -> Option<BufferText> {
        self.documents
            .values()
            .map(|document| document.read(cx))
            .filter(|document| document.is_dirty())
            .filter_map(DocumentView::document)
            .find(|doc| doc.path().is_some_and(|p| same_file(p, path)))
            .map(|doc| BufferText {
                text: doc.text().clone(),
                format: doc.format(),
            })
    }

    /// The diff tabs of the file at `path`.
    fn diffs_of(&self, path: &Path, cx: &App) -> Vec<Entity<DiffView>> {
        self.diffs
            .values()
            .filter(|diff| same_file(diff.read(cx).path(), path))
            .cloned()
            .collect()
    }

    /// The text of the file at `path` changed in a tab, or a tab of it was
    /// saved or closed: its diff tabs get the new working tree (G-10).
    fn buffer_changed(&mut self, path: &Path, cx: &mut Context<Self>) {
        let diffs = self.diffs_of(path, cx);
        if diffs.is_empty() {
            return;
        }
        let buffer = self.dirty_text(path, cx);
        for diff in diffs {
            let buffer = buffer.clone();
            diff.update(cx, |diff, cx| diff.set_buffer(buffer, cx));
        }
    }

    /// The working tree of the diff tabs of `document` changed: an edit, a
    /// reload, a save, or a close with no save.
    fn document_text_changed(&mut self, document: &Entity<DocumentView>, cx: &mut Context<Self>) {
        if let Some(path) = document.read(cx).path().map(Path::to_path_buf) {
            self.buffer_changed(&path, cx);
        }
    }

    fn on_diff_event(
        &mut self,
        _: Entity<DiffView>,
        event: &DiffViewEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DiffViewEvent::OpenFile(path) => self.open_file(path.clone(), None, cx),
            // The layout is part of the session.
            DiffViewEvent::LayoutChanged => cx.notify(),
        }
    }

    /// View ▸ Toggle Diff Layout (⌘E in a diff tab).
    fn toggle_diff_layout(&mut self, _: &ToggleDiffLayout, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(diff) = self.active_diff.clone() {
            diff.update(cx, DiffView::toggle);
        }
    }

    /// File ▸ Compare with HEAD: the diff of the active file against the
    /// last commit (G-10, #126).
    fn compare_with_head(&mut self, _: &CompareWithHead, _: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .active_document
            .as_ref()
            .and_then(|document| document.read(cx).path().map(Path::to_path_buf));
        if let Some(path) = path {
            self.open_diff(path, DiffTarget::HeadToWorkingTree, cx);
        }
    }

    /// Make the document of a new tab.
    fn make_document(&mut self, id: TabId, cx: &mut Context<Self>) -> Entity<DocumentView> {
        let root = self.root.clone();
        let check = self.other_tab_check(cx);
        let find_memory = self.find_memory.clone();
        let (scroll_sync, zoom) = (self.scroll_sync, self.zoom);
        let git = self.git.clone();
        let document = cx.new(|cx| {
            let mut document = DocumentView::new(root, cx);
            document.set_other_tab_check(check);
            document.set_find_memory(find_memory);
            document.set_scroll_sync(scroll_sync, cx);
            document.set_zoom(zoom, cx);
            document.set_git_store(git, cx);
            document
        });
        cx.subscribe(&document, Self::on_document_event).detach();
        // Mode, cursor and dirty state show in the tab bar, the title bar
        // and the status bar.
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        self.documents.insert(id, document.clone());
        let mut shared = self.shared_documents.borrow_mut();
        shared.retain(|document| document.upgrade().is_some());
        shared.push(document.downgrade());
        drop(shared);
        document
    }

    /// For Save As: whether a tab other than the asking one shows a file,
    /// and if so, whether it has unsaved changes.
    fn other_tab_check(&self, cx: &Context<Self>) -> OtherTabCheck {
        let this = cx.entity().downgrade();
        Rc::new(move |path, asker, cx| {
            let this = this.upgrade()?;
            this.read(cx)
                .documents
                .values()
                .filter(|document| document.entity_id() != asker)
                .map(|document| document.read(cx))
                .filter(|document| document.path().is_some_and(|p| same_file(p, path)))
                .map(DocumentView::is_dirty)
                // Dirty if one of the tabs of that file is.
                .reduce(|a, b| a || b)
        })
    }

    /// The active tab or the tabs changed: show the active document, scroll
    /// the tab bar to it, and focus it if `focus`.
    fn tab_changed(&mut self, focus: bool, cx: &mut Context<Self>) {
        let active = self
            .state(cx)
            .and_then(WorkspaceState::active_tab)
            .map(|tab| tab.id);
        self.active_document = active.and_then(|id| self.documents.get(&id).cloned());
        self.active_diff = active.and_then(|id| self.diffs.get(&id).cloned());
        self.reveal_active = true;
        self.focus_active |= focus;
        self.watch_outside_folders(cx);
        cx.notify();
    }

    /// Watch the folder of each open file outside the workspace (#54 Q2).
    /// A watch stops when the last tab of its folder closes.
    fn watch_outside_folders(&mut self, cx: &mut Context<Self>) {
        let root = self.root.clone();
        let files: Vec<PathBuf> = self
            .state(cx)
            .into_iter()
            .flat_map(WorkspaceState::tabs)
            .filter_map(|tab| tab.path.clone())
            .filter(|path| root.as_deref().is_none_or(|root| !path.starts_with(root)))
            .collect();
        let folders = files
            .iter()
            .filter_map(|path| path.parent().map(Path::to_path_buf))
            .collect();
        self.watches.set_folders(folders, cx);
        // The repositories of these files show their branch (G-1).
        self.git
            .update(cx, |git, cx| git.set_outside_files(&files, cx));
    }

    /// A batch of the watcher: the tree and the file index follow it (W-7),
    /// and each tab whose file it touches checks the disk (F-5).
    fn on_watch_batch(&mut self, batch: Vec<FsEvent>, cx: &mut Context<Self>) {
        let documents: Vec<_> = self
            .documents
            .values()
            .filter(|document| {
                document.read(cx).path().is_some_and(|path| {
                    let path = self.watches.event_path(path);
                    batch.iter().any(|event| event.touches(&path))
                })
            })
            .cloned()
            .collect();
        for document in documents {
            document.update(cx, |document, cx| document.check_disk(cx));
        }
        // A diff tab with the disk as its working tree diffs again.
        let diffs: Vec<_> = self
            .diffs
            .values()
            .filter(|diff| {
                let path = self.watches.event_path(diff.read(cx).path());
                batch.iter().any(|event| event.touches(&path))
            })
            .cloned()
            .collect();
        for diff in diffs {
            diff.update(cx, DiffView::disk_changed);
        }
        if let Some(index) = &self.file_index {
            let batch = batch.clone();
            index.update(cx, |index, cx| index.apply_batch(batch, cx));
        }
        // After the index got the batch: the panel waits for its update.
        if let (Some(panel), Some(root)) = (&self.search_panel, &self.root) {
            let targets = changed_targets(&batch, root);
            if !targets.is_empty() {
                panel.update(cx, |panel, cx| panel.files_changed(targets, cx));
            }
        }
        self.git.update(cx, |git, cx| git.apply_batch(&batch, cx));
        if let Some(tree) = &self.file_tree {
            tree.update(cx, |tree, cx| tree.apply_batch(batch, cx));
        }
    }

    /// ⌘P: show the Quick Open panel (T-6), or focus its field if it shows.
    fn quick_open(&mut self, _: &QuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = &self.quick_open {
            panel.update(cx, |panel, cx| panel.focus(window, cx));
            return;
        }
        let (Some(root), Some(index)) = (self.root.clone(), self.file_index.clone()) else {
            return;
        };
        let recent = RecentItems::files_in(&root, cx);
        // One panel at a time: the new one has the focus.
        self.branch_picker = None;
        let panel = cx.new(|cx| QuickOpenView::new(root, index, recent, window, cx));
        cx.subscribe(&panel, Self::on_quick_open_event).detach();
        self.quick_open = Some(panel);
        cx.notify();
    }

    fn on_quick_open_event(
        &mut self,
        _: Entity<QuickOpenView>,
        event: &QuickOpenEvent,
        cx: &mut Context<Self>,
    ) {
        self.close_quick_open(cx);
        if let QuickOpenEvent::Open(path) = event {
            self.open_file(path.clone(), None, cx);
        }
    }

    /// Close the Quick Open panel; the active tab gets the focus again.
    fn close_quick_open(&mut self, cx: &mut Context<Self>) {
        if self.quick_open.take().is_some() {
            self.focus_active = true;
            cx.notify();
        }
    }

    /// ⌘N: a new untitled document in a new tab.
    fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.update_state(cx, |state| state.insert(None)) else {
            return;
        };
        let document = self.make_document(id, cx);
        document.update(cx, |document, cx| document.new_untitled(window, cx));
        self.tab_changed(true, cx);
    }

    /// ⌘W: close the active tab.
    fn close_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        let active = self.state(cx).and_then(WorkspaceState::active_tab);
        if let Some(id) = active.map(|tab| tab.id) {
            self.close_tab_id(id, window, cx);
        }
    }

    /// ⌥⌘W: close all tabs of the window; the window stays open. The guard
    /// (F-6) asks about each tab with unsaved changes first. On Cancel no
    /// tab closes. The tabs go on the ⌘⇧T stack in tab order, so ⌘⇧T opens
    /// the last tab first.
    fn close_all_tabs(&mut self, _: &CloseAllTabs, window: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<TabId> = self
            .state(cx)
            .map(|state| state.tabs().iter().map(|tab| tab.id).collect())
            .unwrap_or_default();
        let guard = self.confirm_close(ids.clone(), 0, window, cx);
        cx.spawn(async move |this, cx| {
            if guard.await != GuardResult::Stop {
                let _ = this.update(cx, |this, cx| {
                    // One tab_changed for all tabs: it sets the watches and
                    // the git state again.
                    let mut closed = false;
                    for id in ids {
                        closed |= this.drop_tab(id, true, cx);
                    }
                    if closed {
                        this.tab_changed(true, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Close the tab `id`. For a tab with unsaved changes the guard (F-6)
    /// asks first: Save, Don't Save or Cancel.
    pub fn close_tab_id(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        // A diff tab has nothing to save.
        if self.diffs.contains_key(&id) {
            return self.remove_tab(id, cx);
        }
        let Some(document) = self.documents.get(&id) else {
            return;
        };
        if !document.read(cx).is_dirty() {
            return self.remove_tab(id, cx);
        }
        let guard = self.confirm_close(vec![id], 0, window, cx);
        cx.spawn(async move |this, cx| {
            if guard.await != GuardResult::Stop {
                let _ = this.update(cx, |this, cx| this.remove_tab(id, cx));
            }
        })
        .detach();
    }

    /// Close the window (⌘⇧W, the red button) if the guard (F-6) lets it.
    /// Returns `true` if it can close now. Else the guard asks about each
    /// tab with unsaved changes, and closes the window if no answer is
    /// Cancel.
    pub fn should_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.close_approved || !self.is_dirty(cx) {
            return true;
        }
        let guard = self.confirm_close_all(0, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if guard.await != GuardResult::Stop {
                let _ = this.update_in(cx, |this, window, _| {
                    this.close_approved = true;
                    window.remove_window();
                });
            }
        })
        .detach();
        false
    }

    /// The guard (F-6) for all tabs, in tab order: for each tab with unsaved
    /// changes, ask Save, Don't Save or Cancel. If the result is not
    /// [`GuardResult::Stop`], the tabs can close. `later` is the number of
    /// dirty tabs that the caller asks about after these (a quit: the other
    /// windows).
    pub fn confirm_close_all(
        &mut self,
        later: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<GuardResult> {
        let ids = self
            .state(cx)
            .map(|state| state.tabs().iter().map(|tab| tab.id).collect())
            .unwrap_or_default();
        self.confirm_close(ids, later, window, cx)
    }

    /// The guard (F-6) for the tabs `ids`, as [`Self::confirm_close_all`].
    fn confirm_close(
        &mut self,
        ids: Vec<TabId>,
        later: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<GuardResult> {
        if self.guarding {
            return Task::ready(GuardResult::Stop);
        }
        let dirty: Vec<TabId> = ids
            .into_iter()
            .filter(|id| {
                self.documents
                    .get(id)
                    .is_some_and(|d| d.read(cx).is_dirty())
            })
            .collect();
        if dirty.is_empty() {
            return Task::ready(GuardResult::Close);
        }
        self.guarding = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = Self::guard_tabs(this.clone(), dirty, later, cx).await;
            let _ = this.update(cx, |this, _| this.guarding = false);
            result
        })
    }

    /// Ask about each tab of `dirty` in turn (F-6). With 2 or more tabs
    /// left (`later` included), the dialog also has "Don't Save All".
    async fn guard_tabs(
        this: WeakEntity<Self>,
        dirty: Vec<TabId>,
        later: usize,
        cx: &mut gpui::AsyncWindowContext,
    ) -> GuardResult {
        for (ix, id) in dirty.iter().copied().enumerate() {
            let left = dirty.len() - ix + later;
            // The tab may be closed or saved meanwhile.
            let asked = this.update_in(cx, |this, window, cx| {
                let document = this.documents.get(&id)?.clone();
                if !document.read(cx).is_dirty() {
                    return Some(None);
                }
                this.activate_tab_id(id, cx);
                let mut answers = vec![
                    PromptButton::new(strings::SAVE),
                    PromptButton::cancel(strings::CANCEL),
                    PromptButton::new(strings::DONT_SAVE),
                ];
                if left > 1 {
                    answers.push(PromptButton::new(strings::DONT_SAVE_ALL));
                }
                let answer = window.prompt(
                    PromptLevel::Warning,
                    &strings::save_changes(&document.read(cx).name()),
                    Some(strings::SAVE_CHANGES_DETAIL),
                    &answers,
                    cx,
                );
                Some(Some((document, answer)))
            });
            let Ok(Some(Some((document, answer)))) = asked else {
                // Gone or clean now: nothing to ask.
                continue;
            };
            match GuardAnswer::from_index(answer.await.ok()) {
                GuardAnswer::Save => {
                    let saved = cx.update(|window, cx| {
                        document.update(cx, |document, cx| document.save_and_wait(window, cx))
                    });
                    let Ok(saved) = saved else {
                        return GuardResult::Stop;
                    };
                    // A dropped sender (the document is gone) is not a save.
                    if !saved.await.unwrap_or(false) {
                        return GuardResult::Stop;
                    }
                }
                GuardAnswer::DontSave => {}
                GuardAnswer::DontSaveAll => return GuardResult::DropAll,
                GuardAnswer::Cancel => return GuardResult::Stop,
            }
        }
        GuardResult::Close
    }

    /// Close the tab `id` now, with no guard. It goes on the ⌘⇧T stack,
    /// but a Compare tab (F-5) does not: it shows unsaved text and a change
    /// on disk, which are gone later (as in the session).
    fn remove_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.close_tab_now(id, true, true, cx);
    }

    /// [`Self::remove_tab`]: `remember` puts the tab on the ⌘⇧T stack,
    /// `focus` focuses the tab that becomes active.
    fn close_tab_now(&mut self, id: TabId, remember: bool, focus: bool, cx: &mut Context<Self>) {
        if self.drop_tab(id, remember, cx) {
            self.tab_changed(focus, cx);
        }
    }

    /// [`Self::close_tab_now`] with no [`Self::tab_changed`]: the caller
    /// calls it. Returns `true` if the tab `id` was there and is closed.
    fn drop_tab(&mut self, id: TabId, remember: bool, cx: &mut Context<Self>) -> bool {
        // The entry of the tab, while its view is there. The path is the
        // one of the tab state: the document may still be loading. A
        // Compare tab (F-5) has none.
        let closed = self
            .state(cx)
            .and_then(|state| state.tabs().iter().find(|tab| tab.id == id))
            .filter(|_| remember)
            .and_then(|tab| self.tab_session(tab, cx));
        if self.diffs.remove(&id).is_some() {
            self.update_state(cx, |state| state.close(id));
            self.remember_closed(closed);
            return true;
        }
        let Some(document) = self.documents.get(&id).cloned() else {
            return false;
        };
        // The tab's unsaved text goes: the file has its disk text again.
        if document.read(cx).is_dirty() {
            self.search_text_changed(&document, cx);
        }
        let dirty = document.read(cx).is_dirty();
        self.update_state(cx, |state| state.close(id));
        self.documents.remove(&id);
        // The diff tabs of the file read the disk again.
        if dirty {
            self.document_text_changed(&document, cx);
        }
        self.remember_closed(closed);
        true
    }

    /// Put the entry of a closed tab on the ⌘⇧T stack and in the kept view
    /// states (POL-07).
    fn remember_closed(&mut self, closed: Option<TabSession>) {
        if let Some(closed) = closed {
            self.view_states.remember(closed.clone());
            self.closed_tabs.push(closed);
        }
    }

    /// ⌘⇧T: open the last closed tab again. With `view.restore_view_state`
    /// on, it gets back its mode, split layout, cursor and scroll, or its
    /// diff layout; off, it opens as a new tab does (#182 OQ-1).
    fn reopen_closed_tab(&mut self, _: &ReopenClosedTab, _: &mut Window, cx: &mut Context<Self>) {
        let Some(closed) = self.closed_tabs.pop() else {
            return;
        };
        let (path, target) = (closed.path.clone(), closed.diff.map(|diff| diff.target));
        // A tab that shows the file already (it got the path by Save As)
        // only becomes active: the entry is used up, and the kept state of
        // the same close goes too (#182 OQ-2).
        let open = self.state(cx).is_some_and(|state| match target {
            Some(target) => state.find_diff(&path, target).is_some(),
            None => state.find_path(&path).is_some(),
        });
        if open {
            self.view_states.take(&path, target);
        } else {
            // The open takes the view state from the kept states. It
            // replaces the entry of the same close there.
            self.view_states.remember(closed);
        }
        match target {
            Some(target) => {
                self.open_diff(path, target, cx);
            }
            None => {
                self.open_tab(path, None, true, cx);
            }
        }
    }

    fn next_tab(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        self.update_state(cx, WorkspaceState::activate_next);
        self.tab_changed(true, cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, _: &mut Window, cx: &mut Context<Self>) {
        self.update_state(cx, WorkspaceState::activate_previous);
        self.tab_changed(true, cx);
    }

    fn switch_tab_forward(
        &mut self,
        _: &SwitchTabForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_tab(true, window, cx);
    }

    fn switch_tab_backward(
        &mut self,
        _: &SwitchTabBackward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.switch_tab(false, window, cx);
    }

    /// ⌃Tab / ⌃⇧Tab (POL-05): one step of a tab switch. While ⌃ is held
    /// the switch goes on; the ⌃ release ends it (see
    /// [`Self::on_modifiers_changed`]). macOS reports ⌃ down before the
    /// Tab key; if ⌃ is not down now, the step is a tap and ends at once.
    fn switch_tab(&mut self, forward: bool, window: &Window, cx: &mut Context<Self>) {
        let held = window.modifiers().control;
        self.update_state(cx, |state| {
            if held {
                state.switch_tab(forward);
            } else {
                state.tap_switch_tab(forward);
            }
        });
        self.tab_changed(true, cx);
    }

    /// ⌃ released: the tab switch ends, and its tab becomes the most
    /// recently used one (POL-05).
    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !event.modifiers.control {
            self.end_tab_switch(cx);
        }
    }

    /// End a running ⌃Tab tab switch (POL-05). Nothing happens if none
    /// runs.
    fn end_tab_switch(&mut self, cx: &mut Context<Self>) {
        let switching = self.state(cx).is_some_and(WorkspaceState::in_tab_switch);
        if switching {
            self.update_state(cx, WorkspaceState::end_tab_switch);
        }
    }

    /// The tab bar indices of the tabs, most recently used first
    /// (POL-05). During a ⌃Tab switch, the order from before the switch.
    pub fn recent_tab_indices(&self, cx: &App) -> Vec<usize> {
        self.state(cx)
            .map(|state| {
                state
                    .recent_tabs()
                    .iter()
                    .filter_map(|id| state.index_of(*id))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn activate_tab(&mut self, action: &ActivateTab, _: &mut Window, cx: &mut Context<Self>) {
        self.update_state(cx, |state| state.activate_number(action.number));
        self.tab_changed(true, cx);
    }

    /// Make the tab `id` active (a click on the tab).
    pub fn activate_tab_id(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.update_state(cx, |state| state.activate(id));
        self.tab_changed(true, cx);
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.save(window, cx));
        }
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.save_as(window, cx));
        }
    }

    fn cycle_view_mode(&mut self, _: &CycleViewMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.cycle_mode(window, cx));
        }
    }

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.show_find(false, window, cx));
        }
    }

    fn find_and_replace(
        &mut self,
        _: &FindAndReplace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.show_find(true, window, cx));
        }
    }

    fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.find_next(window, cx));
        }
    }

    fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.find_previous(window, cx));
        }
    }

    fn refresh_preview(&mut self, _: &RefreshPreview, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.refresh_preview(cx));
        }
    }

    fn swap_split_sides(&mut self, _: &SwapSplitSides, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.active_document {
            document.update(cx, |document, cx| document.swap_sides(cx));
        }
    }

    /// Whether split-mode scroll sync is on in this window (E-3).
    pub fn scroll_sync(&self) -> bool {
        self.scroll_sync
    }

    /// Turn split-mode scroll sync of this window off or on, in all its
    /// tabs (E-3). The app does not write `settings.json` (F-11).
    pub fn set_scroll_sync(&mut self, on: bool, window: &Window, cx: &mut Context<Self>) {
        self.scroll_sync = on;
        for document in self.documents.values() {
            document.update(cx, |document, cx| document.set_scroll_sync(on, cx));
        }
        // The menu bar shows the active window only. An inactive window
        // publishes when it becomes active (see the activation observer).
        if window.is_window_active() {
            self.publish_menu_checks(cx);
        }
        cx.notify();
    }

    /// Whether the status bar of this window shows the frame rate counter
    /// (#140).
    pub fn show_fps(&self) -> bool {
        self.frame_rate.is_some()
    }

    /// The frame rate counter of this window while it shows (for tests).
    pub fn frame_rate(&self) -> Option<&Entity<FrameRate>> {
        self.frame_rate.as_ref().map(|(frame_rate, _)| frame_rate)
    }

    /// Show or hide the frame rate counter of this window (#140). A counter
    /// that shows again starts with no frames. The app does not write
    /// `settings.json` (F-11).
    pub fn set_show_fps(&mut self, on: bool, window: &Window, cx: &mut Context<Self>) {
        if on == self.show_fps() {
            return;
        }
        self.frame_rate = on.then(|| Self::new_frame_rate(cx));
        if window.is_window_active() {
            self.publish_menu_checks(cx);
        }
        cx.notify();
    }

    /// A new counter. Its timer notifies it when drawing stopped: the
    /// window draws once more, so the counter shows 0.
    fn new_frame_rate(cx: &mut Context<Self>) -> (Entity<FrameRate>, Subscription) {
        let frame_rate = cx.new(|_| FrameRate::default());
        let observer = cx.observe(&frame_rate, |_, _, cx| cx.notify());
        (frame_rate, observer)
    }

    /// The editor and preview zoom of this window (E-12).
    pub fn zoom(&self) -> Zoom {
        self.zoom
    }

    /// Zoom the editor and the preview of all tabs of this window (E-12).
    /// The app does not write `settings.json` (F-11).
    pub fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        self.zoom = zoom;
        for document in self.documents.values() {
            document.update(cx, |document, cx| document.set_zoom(zoom, cx));
        }
        for diff in self.diffs.values() {
            diff.update(cx, |diff, cx| diff.set_zoom(zoom, cx));
        }
        cx.notify();
    }

    /// Show the checkmarks of this window in the menu bar. Only a change
    /// makes the menus again.
    fn publish_menu_checks(&self, cx: &mut App) {
        let checks = MenuChecks {
            scroll_sync: self.scroll_sync,
            show_fps: self.show_fps(),
            amend: self.git_panel.read(cx).commit_box().read(cx).is_amend(),
        };
        if cx.try_global::<MenuChecks>() != Some(&checks) {
            cx.set_global(checks);
        }
    }

    fn toggle_scroll_sync(
        &mut self,
        _: &ToggleScrollSync,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_scroll_sync(!self.scroll_sync, window, cx);
    }

    fn toggle_frame_rate(
        &mut self,
        _: &ToggleFrameRate,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_show_fps(!self.show_fps(), window, cx);
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom.zoomed_in(), cx);
    }

    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(self.zoom.zoomed_out(), cx);
    }

    fn reset_zoom(&mut self, _: &ResetZoom, _: &mut Window, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::default(), cx);
    }

    /// The session state of this window (F-9): workspace, sidebar, zoom,
    /// scroll sync, the tabs with a file, and the frame as last seen.
    pub fn session(&self, cx: &App) -> WindowSession {
        let mut tabs = Vec::new();
        let mut active_tab = None;
        // While a restore checks its files: the tabs of the session first,
        // then the tabs that the user opened meanwhile.
        if let Some(restoring) = &self.restoring_tabs {
            tabs.clone_from(&restoring.tabs);
            active_tab = restoring.active_tab;
        }
        if let Some(state) = self.state(cx) {
            let active_id = state.active_tab().map(|tab| tab.id);
            let user_activated = self
                .restoring_tabs
                .as_ref()
                .is_none_or(|restoring| restoring.active_before != active_id);
            // The active tab is not kept (untitled, Compare): the next kept
            // tab becomes the active one, else the kept tab before it.
            let mut active_skipped = false;
            let mut last_ix = None;
            for tab in state.tabs() {
                let is_active = user_activated && active_id == Some(tab.id);
                let Some(entry) = self.tab_session(tab, cx) else {
                    // Untitled tabs have no file to open again.
                    active_skipped |= is_active;
                    continue;
                };
                let ix = match tabs
                    .iter()
                    .position(|t| t.path == entry.path && t.diff == entry.diff)
                {
                    Some(ix) => ix,
                    None => {
                        tabs.push(entry);
                        tabs.len() - 1
                    }
                };
                if is_active || active_skipped {
                    active_tab = Some(ix);
                    active_skipped = false;
                }
                last_ix = Some(ix);
            }
            if active_skipped && last_ix.is_some() {
                active_tab = last_ix;
            }
        }
        WindowSession {
            frame: Some(self.frame),
            root: self.root.clone(),
            sidebar_visible: self.sidebar_visible,
            zoom_percent: Some(self.zoom.percent()),
            scroll_sync: Some(self.scroll_sync),
            tabs,
            active_tab,
            sidebar_panel: self.sidebar_panel.into(),
            tree: self
                .file_tree
                .as_ref()
                .map(|tree| tree.read(cx).session(cx))
                .unwrap_or_default(),
            search: self
                .search_panel
                .as_ref()
                .map(|panel| panel.read(cx).session())
                .unwrap_or_default(),
            git: self.git_panel.read(cx).session(cx),
            view_states: self.view_states.clone(),
        }
    }

    /// The session entry of `tab`: its document view state, or its diff.
    fn tab_session(&self, tab: &Tab, cx: &App) -> Option<TabSession> {
        let path = tab.path.clone()?;
        if let Some(diff) = self.diffs.get(&tab.id) {
            let diff = diff.read(cx);
            // A Compare tab (F-5) shows unsaved text: not kept.
            if !diff.target().in_session() {
                return None;
            }
            return Some(session::diff_tab_session(
                path,
                diff.target(),
                diff.layout(),
            ));
        }
        let view = self.documents.get(&tab.id)?.read(cx).view_state(cx);
        Some(session::tab_session(path, &view))
    }

    /// Restore the state of `session` in this new window (F-9, TDD §11.2):
    /// sidebar, zoom and scroll sync now; the file tree state (#88) and the
    /// tabs after reads on the background executor (the tabs: a check of
    /// which files exist). Missing files are skipped,
    /// and the status bar tells the user. The files load in parallel on
    /// the background executor; they are only read (F-11).
    pub fn restore_session(
        &mut self,
        session: WindowSession,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar_visible = session.sidebar_visible;
        if let Some(percent) = session.zoom_percent {
            self.set_zoom(Zoom::from_percent(percent), cx);
        }
        if let Some(on) = session.scroll_sync {
            self.set_scroll_sync(on, window, cx);
        }
        let WindowSession {
            tabs,
            active_tab,
            sidebar_panel,
            tree,
            search,
            git,
            view_states,
            ..
        } = session;
        self.view_states = view_states;
        self.git_panel
            .update(cx, |panel, cx| panel.restore(git, cx));
        if let Some(file_tree) = &self.file_tree {
            file_tree.update(cx, |file_tree, cx| file_tree.restore(tree, cx));
        }
        if let Some(panel) = &self.search_panel {
            panel.update(cx, |panel, cx| panel.restore(search, window, cx));
        }
        self.show_sidebar_panel(sidebar_panel.into(), cx);
        if tabs.is_empty() {
            cx.notify();
            return;
        }
        // A diff tab opens also when its file is gone from disk (a deleted
        // file has a diff): `None` needs no check.
        let paths: Vec<Option<PathBuf>> = tabs
            .iter()
            .map(|tab| tab.diff.is_none().then(|| tab.path.clone()))
            .collect();
        self.restoring_tabs = Some(RestoringTabs {
            tabs: tabs.clone(),
            active_tab,
            active_before: self
                .state(cx)
                .and_then(WorkspaceState::active_tab)
                .map(|tab| tab.id),
        });
        let check = cx.background_spawn(async move {
            paths
                .iter()
                .map(|path| path.as_ref().is_none_or(|path| path.is_file()))
                .collect::<Vec<_>>()
        });
        self.restore_task = Some(cx.spawn(async move |this, cx| {
            let found = check.await;
            let _ = this.update(cx, |this, cx| {
                this.restore_task = None;
                let active_before = this
                    .restoring_tabs
                    .take()
                    .and_then(|restoring| restoring.active_before);
                this.restore_tabs(tabs, active_tab, active_before, found, cx);
            });
        }));
    }

    /// Open the tabs of the session whose file is `found`. The active tab
    /// of the session becomes active, unless the user made another tab
    /// active since the restore started (`active_before`).
    fn restore_tabs(
        &mut self,
        tabs: Vec<TabSession>,
        active_tab: Option<usize>,
        active_before: Option<TabId>,
        found: Vec<bool>,
        cx: &mut Context<Self>,
    ) {
        let user_active = self
            .state(cx)
            .and_then(WorkspaceState::active_tab)
            .map(|tab| tab.id)
            .filter(|id| Some(*id) != active_before);
        let mut active = None;
        let mut missing = Vec::new();
        for (ix, (tab, found)) in tabs.into_iter().zip(found).enumerate() {
            if !found {
                missing.push(tab.path);
                continue;
            }
            if let Some(diff) = tab.diff {
                let Some((id, new)) =
                    self.update_state(cx, |state| state.open_diff(tab.path.clone(), diff.target))
                else {
                    return;
                };
                if new {
                    let layout = session::diff_layout(diff.layout);
                    self.make_diff(id, tab.path, diff.target, layout, cx);
                }
                if Some(ix) == active_tab {
                    active = Some(id);
                }
                continue;
            }
            let Some((id, new)) = self.update_state(cx, |state| state.open_file(tab.path.clone()))
            else {
                return;
            };
            if new {
                let document = self.make_document(id, cx);
                let view = session::view_state(&tab);
                document.update(cx, |document, cx| {
                    document.restore_view(view, cx);
                    document.open_file(tab.path, None, cx);
                });
            }
            if Some(ix) == active_tab {
                active = Some(id);
            }
        }
        if let Some(id) = user_active.or(active) {
            self.update_state(cx, |state| state.activate(id));
        }
        // The session does not keep the recent-tab order (#180 OQ-4).
        self.update_state(cx, WorkspaceState::reset_recent);
        if !missing.is_empty() {
            tracing::info!(
                count = missing.len(),
                "files of the last session were not found"
            );
            self.missing_session_files = missing;
        }
        self.tab_changed(true, cx);
    }

    /// Whether the session restore still checks which files exist.
    pub fn is_restoring(&self) -> bool {
        self.restore_task.is_some()
    }

    /// The notice about files of the last session that were not found, if
    /// it shows.
    pub fn session_notice(&self) -> Option<String> {
        (!self.missing_session_files.is_empty())
            .then(|| strings::session_files_missing(self.missing_session_files.len()))
    }

    fn render_session_notice(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let notice = self.session_notice()?;
        let paths: Vec<String> = self
            .missing_session_files
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        let tooltip: SharedString = strings::session_files_missing_tooltip(&paths).into();
        Some(
            status_warning("session-notice", cx)
                .cursor_pointer()
                .child(notice)
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.missing_session_files.clear();
                    cx.notify();
                })),
        )
    }

    /// Whether the left sidebar is visible.
    pub fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    /// The panel that the sidebar shows.
    pub fn sidebar_panel(&self) -> SidebarPanel {
        self.sidebar_panel
    }

    /// Show or hide the left sidebar.
    pub fn set_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.sidebar_visible = visible;
        self.panel_shown(cx);
        cx.notify();
    }

    /// Focus the active tab, else the window itself.
    fn focus_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(diff) = &self.active_diff {
            window.focus(&diff.focus_handle(cx), cx);
            return;
        }
        match self.active_document.clone() {
            Some(document) => document.update(cx, |d, cx| d.focus(window, cx)),
            // No tab is left: keep the keys (⌘⇧T) in this window.
            None => window.focus(&self.focus_handle, cx),
        }
    }

    /// Whether a panel of the sidebar (file tree, Search or Git) has the
    /// focus.
    fn sidebar_contains_focus(&self, window: &Window, cx: &App) -> bool {
        self.file_tree
            .as_ref()
            .is_some_and(|tree| tree.read(cx).contains_focus(window, cx))
            || self
                .search_panel
                .as_ref()
                .is_some_and(|panel| panel.read(cx).contains_focus(window, cx))
            || self.git_panel.read(cx).contains_focus(window, cx)
    }

    fn toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.set_sidebar_visible(!self.sidebar_visible, cx);
    }

    /// Folders and files dropped on the window (W-1, F-1). The app opens
    /// them, and uses this window first.
    fn drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        // The drag ends: the next drag starts with no drop window.
        clear_external_drop_window(window.window_handle().window_id(), cx);
        let paths = paths.paths().to_vec();
        if !paths.is_empty() {
            let target = Some(window.window_handle());
            window.dispatch_action(Box::new(OpenPaths { paths, target }), cx);
        }
    }

    /// The mode switch of the title bar (Read | Split V | Split H | Source,
    /// #172), once a file is open. The `ui.mode_switch` setting says if the
    /// buttons show their label, or show the mode name in a tooltip only. A
    /// file that is not Markdown has Source mode only, so it has no switch
    /// (F-3).
    fn render_mode_switch(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let document = self.active_document.clone()?;
        let mode = {
            let document = document.read(cx);
            if document.kind().source_only() {
                return None;
            }
            document.mode()
        };
        let labels =
            SettingsStore::global(cx).settings().ui.mode_switch == ModeSwitch::IconsAndLabels;
        Some(
            h_flex()
                .id("mode-switch")
                .debug_selector(|| "mode-switch".into())
                .gap(px(layout::BAR_GAP))
                .children(MODE_BUTTONS.map(|button| {
                    let document = document.clone();
                    mode_button(button, mode == button.mode, labels, move |window, cx| {
                        document.update(cx, |doc, cx| doc.set_mode(button.mode, window, cx));
                    })
                })),
        )
    }

    /// The title bar Save button, while the document has unsaved changes
    /// (PRD §4.1).
    fn render_save_button(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let document = self.active_document.as_ref()?.read(cx);
        // A file deleted on disk can be saved with no changes: the save
        // creates it again (TDD §8.3 step 6, #54). Not a read-only one:
        // it cannot be saved.
        let deleted = document.is_deleted_on_disk() && !document.is_read_only();
        if !document.is_dirty() && !deleted {
            return None;
        }
        Some(
            div().debug_selector(|| "save-button".into()).child(
                Button::new("save")
                    .ghost()
                    .icon(icons::SAVE)
                    .label(strings::SAVE_BUTTON)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Save), cx)),
            ),
        )
    }

    /// The parts of the title bar breadcrumb: workspace › folders › file of
    /// the active tab (PRD §4.1, §6). A file outside the workspace, and a
    /// file in a window with no folder, shows its name only.
    pub fn breadcrumb_parts(&self, cx: &App) -> Vec<String> {
        // A diff tab shows its file and its title.
        let active = match &self.active_diff {
            Some(diff) => {
                let diff = diff.read(cx);
                Some((Some(diff.path().to_path_buf()), diff.title()))
            }
            None => self.active_document.as_ref().map(|document| {
                let document = document.read(cx);
                (document.path().map(Path::to_path_buf), document.name())
            }),
        };
        let Some(root) = self.root.as_deref() else {
            return active.into_iter().map(|(_, name)| name).collect();
        };
        let mut parts = vec![workspace_name(root)];
        if let Some((path, name)) = active {
            match path.as_deref().map(|path| path.strip_prefix(root)) {
                Some(Ok(relative)) => {
                    let mut names: Vec<String> = relative
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    if self.active_diff.is_some() {
                        names.pop();
                        names.push(name);
                    }
                    parts.extend(names);
                }
                _ => parts.push(name),
            }
        }
        parts
    }

    fn breadcrumb(&self, cx: &App) -> Option<Breadcrumb> {
        let parts = self.breadcrumb_parts(cx);
        (!parts.is_empty()).then(|| {
            parts.into_iter().fold(Breadcrumb::new(), |crumbs, part| {
                crumbs.child(BreadcrumbItem::new(part))
            })
        })
    }

    fn render_title_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        TitleBar::new().child(
            h_flex()
                .id("title-bar-content")
                .flex_1()
                .min_w_0()
                .justify_between()
                .pr(px(layout::BAR_PADDING_X))
                .child(
                    div()
                        .id("breadcrumb")
                        .min_w_0()
                        .overflow_hidden()
                        .children(self.breadcrumb(cx)),
                )
                .child(
                    h_flex()
                        .flex_none()
                        .gap(px(layout::BAR_GAP))
                        .children(self.render_save_button(cx))
                        .children(self.render_mode_switch(cx)),
                ),
        )
    }

    /// The branch of the active file's repository (with no file, of the
    /// workspace repository), with commits ahead and behind, as the status
    /// bar shows it (G-3).
    pub fn status_branch(&self, cx: &App) -> Option<String> {
        self.status_branch_status(cx).map(branch_status_text)
    }

    fn status_branch_status<'a>(&self, cx: &'a App) -> Option<&'a BranchStatus> {
        self.git.read(cx).branch(self.status_path(cx).as_deref())
    }

    /// The file whose repository the status bar branch shows: the file of
    /// the active tab. `None` with no file: the workspace repository.
    fn status_path(&self, cx: &App) -> Option<PathBuf> {
        match &self.active_diff {
            Some(diff) => Some(diff.read(cx).path().to_path_buf()),
            None => self
                .active_document
                .as_ref()
                .and_then(|document| document.read(cx).path().map(Path::to_path_buf)),
        }
    }

    fn render_status_branch(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let branch = self.status_branch_status(cx)?;
        let text = branch_status_text(branch);
        let tooltip = strings::git_branch_tooltip(
            branch
                .upstream
                .as_ref()
                .map(|upstream| upstream.name.as_str()),
        );
        Some(
            h_flex()
                .id("git-branch")
                .debug_selector(|| "git-branch".into())
                .cursor_pointer()
                // The branch picker of this repository (#150).
                .on_click(cx.listener(|this, _, window, cx| this.open_branch_picker(window, cx)))
                .gap(px(layout::ICON_TEXT_GAP))
                .child(Icon::new(icons::GIT_BRANCH).xsmall())
                .child(text)
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx)),
        )
    }

    /// The text of the sync item of the status bar while a fetch, pull or
    /// push of its repository runs ("Pulling… 45%"). `None` when none runs
    /// (tests).
    pub fn status_remote(&self, cx: &App) -> Option<String> {
        let repo = self.status_repo(cx)?;
        Some(self.git.read(cx).remote_progress(&repo)?.text())
    }

    /// The sync item of the status bar (#151), after the branch: a button
    /// with a menu of Fetch, Pull and Push; while a command of the
    /// repository runs, a spinner with its progress, and a click stops it
    /// (OQ-1). Shown when the status bar shows a branch.
    fn render_status_sync(&self, cx: &Context<Self>) -> Option<gpui::AnyElement> {
        let repo = self.status_repo(cx)?;
        if let Some(progress) = self.git.read(cx).remote_progress(&repo) {
            return Some(
                h_flex()
                    .id("git-sync")
                    .debug_selector(|| "git-sync".into())
                    .cursor_pointer()
                    .gap(px(layout::ICON_TEXT_GAP))
                    .child(loading_spinner().xsmall())
                    .child(progress.text())
                    .tooltip(|window, cx| {
                        Tooltip::new(strings::GIT_SYNC_CANCEL_TOOLTIP).build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_status_remote(cx)))
                    .into_any_element(),
            );
        }
        let focus = self.focus_handle.clone();
        Some(
            div()
                .debug_selector(|| "git-sync".into())
                .child(
                    Button::new("git-sync")
                        .ghost()
                        .xsmall()
                        .icon(icons::GIT_SYNC)
                        .tooltip(strings::GIT_SYNC_TOOLTIP)
                        .accessibility_label(strings::GIT_SYNC_TOOLTIP)
                        // The status bar is at the bottom: the menu opens
                        // above the button.
                        .dropdown_menu_with_anchor(gpui::Anchor::BottomLeft, move |menu, _, _| {
                            menu.action_context(focus.clone())
                                .menu(strings::MENU_FETCH, Box::new(Fetch))
                                .menu(strings::MENU_PULL, Box::new(Pull))
                                .menu(strings::MENU_PUSH, Box::new(Push))
                        }),
                )
                .into_any_element(),
        )
    }

    fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let switch = h_flex()
            .id("sidebar-switch")
            .debug_selector(|| "sidebar-switch".into())
            .h(px(layout::SIDEBAR_SWITCH_HEIGHT))
            .px(px(layout::BAR_PADDING_X))
            .gap(px(layout::BAR_GAP))
            .border_t_1()
            .border_color(theme.sidebar_border)
            .children(SidebarPanel::ALL.map(|panel| {
                let id = panel.button_id();
                div().debug_selector(move || id.into()).child(
                    Button::new(id)
                        .ghost()
                        .label(panel.label())
                        .selected(panel == self.sidebar_panel)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.show_sidebar_panel(panel, cx)),
                        ),
                )
            }));
        let content = match self.sidebar_panel {
            SidebarPanel::Files => self.file_tree.clone().map(|tree| tree.into_any_element()),
            SidebarPanel::Search => self
                .search_panel
                .clone()
                .map(|panel| panel.into_any_element()),
            SidebarPanel::Git => Some(self.git_panel.clone().into_any_element()),
        };
        v_flex()
            .id("sidebar")
            .w(px(layout::SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                div()
                    .id("sidebar-panel")
                    .flex_1()
                    .min_h_0()
                    .children(content),
            )
            .child(switch)
    }

    /// The tab bar (T-1): one tab for each open document, with its name, a
    /// part of its folder path when two tabs have the same name, the dirty
    /// dot and the close button. Tabs get narrower as more open, down to a
    /// minimum width; then the bar scrolls (#47 Q3).
    fn render_tab_bar(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let state = self.state(cx)?;
        if state.tabs().is_empty() {
            return None;
        }
        let details = tab_bar_details(state.tabs());
        let active = state.active_index();
        let tabs: Vec<_> = state
            .tabs()
            .iter()
            .zip(details)
            .enumerate()
            .filter_map(|(ix, (tab, detail))| {
                let label = self.tab_label(tab.id, cx)?;
                Some(self.render_tab(ix, tab.id, label, detail, active == Some(ix), cx))
            })
            .collect();
        let theme = cx.theme();
        Some(
            h_flex()
                .id("tab-bar")
                .debug_selector(|| "tab-bar".into())
                .flex_none()
                .w_full()
                .h(px(layout::TAB_BAR_HEIGHT))
                .bg(theme.tab_bar)
                .border_b_1()
                .border_color(theme.border)
                .overflow_x_scroll()
                .track_scroll(&self.tab_scroll)
                .children(tabs),
        )
    }

    /// What the tab `id` shows in the tab bar.
    fn tab_label(&self, id: TabId, cx: &App) -> Option<TabLabel> {
        if let Some(diff) = self.diffs.get(&id) {
            let diff = diff.read(cx);
            return Some(TabLabel {
                name: diff.name(),
                tooltip: Some(diff.tooltip().into()),
                diff: Some(diff.target()),
                dirty: false,
                loading: false,
                deleted: false,
            });
        }
        let doc = self.documents.get(&id)?.read(cx);
        let deleted = doc.is_deleted_on_disk();
        Some(TabLabel {
            name: doc.name(),
            diff: None,
            tooltip: doc.tooltip().map(Into::into),
            dirty: doc.is_dirty(),
            loading: doc.shows_spinner(cx),
            deleted,
        })
    }

    fn render_tab(
        &self,
        ix: usize,
        id: TabId,
        label: TabLabel,
        detail: Option<String>,
        active: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let TabLabel {
            name,
            diff,
            tooltip,
            dirty,
            loading,
            deleted,
        } = label;
        let group = SharedString::from(format!("tab-{ix}"));
        let detail = match diff {
            Some(target) => Some(strings::diff_tab_detail(
                diff_view::target_word(target),
                detail.as_deref(),
            )),
            None => detail,
        };
        let label = h_flex()
            .flex_1()
            .min_w_0()
            .gap(px(layout::BAR_GAP))
            .overflow_hidden()
            .when(diff.is_some(), |label| {
                label.child(
                    div()
                        .debug_selector(move || format!("tab-diff-{ix}"))
                        .flex_none()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(icons::DIFF_TAB).xsmall()),
                )
            })
            .when(loading, |label| {
                label.child(
                    div()
                        .debug_selector(move || format!("tab-loading-{ix}"))
                        .flex_none()
                        .child(loading_spinner().xsmall()),
                )
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    // A file deleted on disk (TDD §8.3 step 6).
                    .when(deleted, |name| {
                        name.line_through()
                            .debug_selector(move || format!("tab-deleted-{ix}"))
                    })
                    .child(name),
            )
            .when_some(detail, |label, detail| {
                label.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.muted_foreground)
                        .child(detail),
                )
            });
        // The dirty dot and the close button share one place. The close
        // button shows on the active clean tab and on hover; on hover it
        // takes the place of the dot.
        let close = div()
            .id(ElementId::NamedInteger("tab-close".into(), ix as u64))
            .debug_selector(move || format!("tab-close-{ix}"))
            .absolute()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .hover(|style| style.bg(theme.secondary_hover))
            .child(Icon::new(icons::TAB_CLOSE).xsmall())
            .tooltip(|window, cx| Tooltip::new(strings::CLOSE_TAB).build(window, cx))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.close_tab_id(id, window, cx);
            }))
            .when(dirty || !active, |close| {
                close
                    .invisible()
                    .group_hover(group.clone(), |style| style.visible())
            });
        let dot = dirty.then(|| {
            div()
                .debug_selector(move || format!("tab-dirty-{ix}"))
                .absolute()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .group_hover(group.clone(), |style| style.invisible())
                .child(
                    div()
                        .size(px(layout::TAB_DIRTY_DOT_SIZE))
                        .rounded_full()
                        .bg(theme.tab_active_foreground),
                )
        });
        h_flex()
            .id(ElementId::NamedInteger("tab".into(), ix as u64))
            .debug_selector(move || format!("tab-{ix}"))
            .group(group.clone())
            // All tabs give up width at the same rate (1 is the CSS
            // default), down to their minimum width.
            .flex_shrink(1.)
            .flex_basis(px(layout::TAB_MAX_WIDTH))
            .min_w(px(layout::TAB_MIN_WIDTH))
            .max_w(px(layout::TAB_MAX_WIDTH))
            .h_full()
            .px(px(layout::TAB_PADDING_X))
            .gap(px(layout::BAR_GAP))
            .border_r_1()
            .border_color(theme.border)
            .map(|tab| {
                if active {
                    tab.bg(theme.tab_active)
                        .text_color(theme.tab_active_foreground)
                } else {
                    tab.bg(theme.tab).text_color(theme.tab_foreground)
                }
            })
            .cursor_pointer()
            .when_some(tooltip, |tab, path| {
                tab.tooltip(move |window, cx| Tooltip::new(path.clone()).build(window, cx))
            })
            .on_click(cx.listener(move |this, _, _, cx| this.activate_tab_id(id, cx)))
            .child(label)
            .child(
                div()
                    .relative()
                    .flex_none()
                    .size(px(layout::TAB_CLOSE_SIZE))
                    .children(dot)
                    .child(close),
            )
    }

    /// Quick Open or the branch picker over the window, at the top of the
    /// content area. A click outside the panel closes it.
    fn render_overlay(
        &self,
        id: &'static str,
        panel: impl IntoElement,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        deferred(
            div()
                .id(id)
                .absolute()
                .inset_0()
                .pt(px(layout::TITLE_BAR_HEIGHT + layout::QUICK_OPEN_TOP))
                .flex()
                .justify_center()
                .items_start()
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.close_quick_open(cx);
                        this.close_branch_picker(cx);
                    }),
                )
                .child(panel),
        )
    }

    fn render_content(&self, cx: &Context<Self>) -> impl IntoElement {
        let content = v_flex().id("content").flex_1().min_w_0().h_full();
        if self.root.is_some() || !self.documents.is_empty() || !self.diffs.is_empty() {
            return content.children(self.render_tab_bar(cx)).child(
                div()
                    .id("document-area")
                    .flex_1()
                    .min_h_0()
                    .children(self.active_document.clone())
                    .children(self.active_diff.clone()),
            );
        }
        let muted = cx.theme().muted_foreground;
        content.child(
            v_flex()
                .id("empty-state")
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(layout::BAR_GAP))
                .child(div().text_color(muted).child(strings::NO_FOLDER_OPEN))
                .child(
                    Button::new("open-folder")
                        .primary()
                        .label(strings::OPEN_FOLDER_BUTTON)
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(OpenFolder), cx);
                        }),
                )
                .child(div().text_color(muted).child(strings::DROP_TIP)),
        )
    }

    /// The problem with the settings file, as the status bar shows it (K-2).
    pub fn settings_status(&self, cx: &App) -> Option<String> {
        SettingsStore::global(cx)
            .problem()
            .as_ref()
            .map(SettingsProblem::message)
    }

    fn render_settings_status(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let problem = SettingsStore::global(cx).problem()?;
        let error = matches!(problem, SettingsProblem::Error(_));
        Some(
            status_warning("settings-status", cx)
                // An error, not a warning.
                .when(error, |item| item.text_color(cx.theme().danger))
                .cursor_pointer()
                .child(problem.message())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
        )
    }

    /// The values of the status bar items, from the active tab now.
    fn current_status(&self, cx: &App) -> StatusValues {
        if self.active_diff.is_some() {
            return StatusValues {
                diff: true,
                ..StatusValues::default()
            };
        }
        let Some(document) = self.active_document.as_ref().map(|d| d.read(cx)) else {
            return StatusValues::default();
        };
        StatusValues {
            cursor: document.cursor_position(cx).map(|pos| {
                strings::cursor_position(pos.line as usize + 1, pos.character as usize + 1)
            }),
            has_word_count: !document.kind().source_only(),
            words: document.word_count(cx).map(strings::word_count),
            file_size: document.file_size().map(strings::file_size),
            loading: document.is_loading(cx),
            dirty: document.is_dirty(),
            // A file that cannot be edited. A tab with no preview (Source
            // mode, F-3) has no other place that says so.
            read_only: document
                .document()
                .is_some_and(|document| document.read_only().is_some()),
            large_file: document.large_file_notice(cx),
            // A file that is not Markdown shows its language (F-3).
            language: document.kind().label(),
            line_ending: document.line_ending_label(),
            encoding: document.encoding_label(),
            diff: false,
        }
    }

    /// The values that the status bar shows: the ones of the active tab,
    /// or the last ones while the active tab's values are not there yet
    /// (its file loads, up to the loading indicator delay): so the status
    /// bar changes once, with no flash (#133).
    pub fn status_values(&self, cx: &App) -> StatusValues {
        let pending = self
            .active_document
            .as_ref()
            .is_some_and(|document| document.read(cx).status_pending(cx));
        match &self.last_status {
            Some(last) if pending => last.clone(),
            _ => self.current_status(cx),
        }
    }

    /// What the word count / file size item of this window shows now
    /// (POL-06).
    pub fn word_count_item(&self) -> WordCountItem {
        self.word_count_item
    }

    /// Show the other value in the word count / file size item of this
    /// window (a click on it).
    pub fn toggle_word_count_item(&mut self, cx: &mut Context<Self>) {
        self.word_count_item = self.word_count_item.toggled();
        cx.notify();
    }

    /// The word count / file size item (POL-06): the word count or the file
    /// size of a Markdown file, as the window chose; a click shows the
    /// other. A file that is not Markdown shows its size, and a click does
    /// nothing (OQ-5). `None` while the value is not known yet.
    fn render_word_count(
        &self,
        has_word_count: bool,
        words: Option<String>,
        file_size: Option<String>,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement> {
        if !SettingsStore::global(cx).settings().ui.show_word_count {
            return None;
        }
        let (text, tooltip) = match (has_word_count, self.word_count_item) {
            (false, _) => (file_size?, strings::STATUS_FILE_SIZE_ONLY_TOOLTIP),
            (true, WordCountItem::Words) => (words?, strings::STATUS_WORD_COUNT_TOOLTIP),
            (true, WordCountItem::Size) => (file_size?, strings::STATUS_FILE_SIZE_TOOLTIP),
        };
        Some(
            div()
                .id("word-count")
                .debug_selector(|| "word-count".into())
                .child(text)
                .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
                .when(has_word_count, |item| {
                    item.cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_word_count_item(cx)))
                }),
        )
    }

    /// The zoom of the window (E-12, POL-06 OQ-1), when it is not 100% and
    /// `ui.show_zoom` is on. A click resets it, as ⌘0 does.
    fn render_zoom(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        if self.zoom.is_default() || !SettingsStore::global(cx).settings().ui.show_zoom {
            return None;
        }
        Some(
            div()
                .id("zoom")
                .debug_selector(|| "zoom".into())
                .cursor_pointer()
                .child(strings::zoom_percent(self.zoom.percent()))
                .tooltip(|window, cx| Tooltip::new(strings::STATUS_ZOOM_TOOLTIP).build(window, cx))
                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(Zoom::default(), cx))),
        )
    }

    /// The status bar for the active tab (PRD §6): cursor, word count or
    /// file size, unsaved state; zoom, line endings and encoding on the
    /// right. A diff tab shows "Diff".
    fn render_status_bar(
        &self,
        status: StatusValues,
        idle: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let StatusValues {
            cursor,
            has_word_count,
            words,
            file_size,
            loading,
            dirty,
            read_only,
            large_file,
            language,
            line_ending,
            encoding,
            diff,
        } = status;
        StatusBar::new()
            .h(px(layout::STATUS_BAR_HEIGHT))
            .px(px(layout::BAR_PADDING_X))
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_color(theme.muted_foreground)
            .left(
                h_flex()
                    .gap(px(layout::STATUS_ITEM_GAP))
                    .children(self.render_status_branch(cx))
                    .children(self.render_status_sync(cx))
                    .when(diff, |bar| {
                        bar.child(
                            div()
                                .id("status-diff")
                                .debug_selector(|| "status-diff".into())
                                .child(strings::STATUS_DIFF),
                        )
                    })
                    .when_some(cursor, |bar, cursor| {
                        bar.child(div().id("cursor-position").child(cursor))
                    })
                    .children(self.render_word_count(has_word_count, words, file_size, cx))
                    .when(loading, |bar| {
                        bar.child(
                            div()
                                .id("status-loading")
                                .debug_selector(|| "status-loading".into())
                                .child(strings::LOADING),
                        )
                    })
                    .when(dirty, |bar| {
                        bar.child(status_warning("unsaved", cx).child(strings::UNSAVED_CHANGES))
                    })
                    // Edits do not work: a warning too (#174 OQ-1).
                    .when(read_only, |bar| {
                        bar.child(status_warning("read-only", cx).child(strings::READ_ONLY))
                    })
                    .when_some(large_file, |bar, notice| {
                        bar.child(status_warning("large-file", cx).child(notice))
                    }),
            )
            .right(
                h_flex()
                    .gap(px(layout::STATUS_ITEM_GAP))
                    // About the app, not the document: first on the right
                    // (#174 OQ-3).
                    .when(idle, |bar| bar.child(render_idle(cx)))
                    .children(self.render_session_notice(cx))
                    .children(self.render_settings_status(cx))
                    .children(self.render_zoom(cx))
                    .when_some(language, |bar, language| {
                        bar.child(
                            div()
                                .id("language")
                                .debug_selector(|| "language".into())
                                .child(language),
                        )
                    })
                    .when_some(line_ending, |bar, line_ending| {
                        bar.child(div().id("line-ending").child(line_ending))
                    })
                    .when_some(encoding, |bar, encoding| {
                        bar.child(div().id("encoding").child(encoding))
                    })
                    .children(self.render_frame_rate(cx)),
            )
    }

    /// Whether the status bar shows "Idle": the editor of the active tab
    /// has stopped its cursor blink (P-8, #174).
    fn editor_idle(&self, window: &Window, cx: &App) -> bool {
        self.active_diff.is_none()
            && self
                .active_document
                .as_ref()
                .is_some_and(|document| document.read(cx).editor_idle(window, cx))
    }

    /// The frame rate counter, last on the right (#140, TDD §11.3).
    fn render_frame_rate(&self, cx: &App) -> Option<impl IntoElement> {
        Some(frame_rate::counter(self.frame_rate()?, cx))
    }
}

/// A status bar item in the theme `warning` color: each warning notice
/// uses this, so that a new one has the same color (#174). `id` is also
/// its debug selector, for tests.
fn status_warning(id: &'static str, cx: &App) -> Stateful<Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .text_color(cx.theme().warning)
}

/// "Idle": the cursor of the editor stopped blinking to save power (P-8,
/// #174 OQ-4).
fn render_idle(cx: &App) -> impl IntoElement {
    let tooltip: SharedString =
        strings::status_idle_tooltip(CURSOR_BLINK_IDLE_TIMEOUT.as_secs()).into();
    status_warning("status-idle", cx)
        .child(strings::STATUS_IDLE)
        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
}

/// The name of a workspace, as the title bar and the window title show it:
/// the last part of the folder path.
pub fn workspace_name(root: &Path) -> String {
    root.file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy()
        .into_owned()
}

impl Render for WorkspaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The frame time of the counter starts here: this view is just
        // below the window's `Root`, so its render is at the start of the
        // frame (#140).
        if let Some(frame_rate) = self.frame_rate() {
            FrameRate::start_frame(frame_rate, cx);
        }
        let drop_over_this_window = cx.has_active_drag()
            && cx.try_global::<ExternalDropWindow>().and_then(|w| w.0)
                == Some(window.window_handle().window_id());
        // A tab that is not active any more does not draw. If it has the
        // focus (a ⌘-click on a link in it), keys would reach no view, so
        // the focus goes to the active tab. The last frame still has the
        // old tab, so its focus can be seen here.
        // The status bar values of this frame, kept for the next one.
        let status = self.status_values(cx);
        self.last_status = Some(status.clone());
        let active = self.active_document.as_ref().map(Entity::entity_id);
        let active_diff = self.active_diff.as_ref().map(Entity::entity_id);
        let focus_hidden = self.documents.values().any(|document| {
            Some(document.entity_id()) != active
                && document.focus_handle(cx).contains_focused(window, cx)
        }) || self.diffs.values().any(|diff| {
            Some(diff.entity_id()) != active_diff
                && diff.focus_handle(cx).contains_focused(window, cx)
        });
        // A hidden sidebar does not draw either (#115): with the focus in
        // it, a second ⌘B would reach no view.
        let sidebar_focus_hidden = !self.sidebar_visible && self.sidebar_contains_focus(window, cx);
        let quick_open_focused =
            self.quick_open
                .as_ref()
                .is_some_and(|panel| panel.read(cx).input().focus_handle(cx).is_focused(window))
                || self.branch_picker.as_ref().is_some_and(|picker| {
                    picker.read(cx).input().focus_handle(cx).is_focused(window)
                });
        if (std::mem::take(&mut self.focus_active) || focus_hidden || sidebar_focus_hidden)
            && !quick_open_focused
        {
            self.focus_active_tab(window, cx);
        }
        if std::mem::take(&mut self.reveal_active)
            && let Some(ix) = self.active_tab_index(cx)
        {
            self.tab_scroll.scroll_to_item(ix);
        }
        // The dot in the close button of the window (macOS): some tab has
        // unsaved changes.
        let dirty = self.is_dirty(cx);
        if dirty != self.window_edited {
            self.window_edited = dirty;
            window.set_window_edited(dirty);
        }
        let preview_on_save = self
            .active_document
            .as_ref()
            .is_some_and(|d| d.read(cx).preview_on_save(cx));
        let active_path = self
            .active_document
            .as_ref()
            .and_then(|document| document.read(cx).path().map(Path::to_path_buf));
        let has_file = active_path.is_some();
        // The Git menu acts on the active document tab's file when the
        // file has a row for the item (#156 smoke 10.8), and the Git panel
        // list does not have focus: there the list handles the items for
        // its selected row (#148).
        let list_focused = self.git_panel.read(cx).contains_focus(window, cx);
        let [can_stage, can_unstage, can_discard] = [
            FileActionKind::Stage,
            FileActionKind::Unstage,
            FileActionKind::Discard,
        ]
        .map(|kind| !list_focused && self.active_file_action(kind, cx).is_some());
        let commit_box = self.git_panel.read(cx).commit_box().read(cx);
        let can_commit = commit_box.target().is_some() && !commit_box.is_committing();
        let can_amend = commit_box.can_toggle_amend();
        let has_branch = self.status_branch_status(cx).is_some();
        // Fetch, Pull, Push (#151): one remote command per repository at a
        // time; AbortMerge with a merge or rebase in progress.
        let status_repo = self.status_repo(cx);
        let can_remote = status_repo
            .as_ref()
            .is_some_and(|repo| self.git.read(cx).remote_progress(repo).is_none());
        let can_abort = status_repo
            .as_ref()
            .is_some_and(|repo| self.git.read(cx).operation(repo).is_some());
        let theme = cx.theme();
        v_flex()
            .id("workspace")
            .relative()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_sidebar))
            .on_action(cx.listener(Self::show_git_panel))
            .on_action(cx.listener(Self::toggle_scroll_sync))
            .on_action(cx.listener(Self::toggle_frame_rate))
            // Zoom (E-12): a menu item is disabled where it changes nothing.
            .when(self.zoom.can_zoom_in(), |this| {
                this.on_action(cx.listener(Self::zoom_in))
            })
            .when(self.zoom.can_zoom_out(), |this| {
                this.on_action(cx.listener(Self::zoom_out))
            })
            .when(!self.zoom.is_default(), |this| {
                this.on_action(cx.listener(Self::reset_zoom))
            })
            // Enabled only when a tab is open (menu items too).
            .when(
                self.active_document.is_some() || self.active_diff.is_some(),
                |this| {
                    this.on_action(cx.listener(Self::close_tab))
                        .on_action(cx.listener(Self::close_all_tabs))
                        .on_action(cx.listener(Self::next_tab))
                        .on_action(cx.listener(Self::previous_tab))
                        .on_action(cx.listener(Self::switch_tab_forward))
                        .on_action(cx.listener(Self::switch_tab_backward))
                        .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
                        .on_action(cx.listener(Self::activate_tab))
                },
            )
            // A diff tab: ⌘E and View ▸ Toggle Diff Layout (#126).
            .when(self.active_diff.is_some(), |this| {
                this.key_context(diff_view::TAB_KEY_CONTEXT)
                    .on_action(cx.listener(Self::toggle_diff_layout))
            })
            // A file of a document tab can be compared with HEAD (G-10).
            .when(has_file, |this| {
                this.on_action(cx.listener(Self::compare_with_head))
            })
            .when(can_stage, |this| {
                this.on_action(cx.listener(Self::stage_active_file))
            })
            .when(can_unstage, |this| {
                this.on_action(cx.listener(Self::unstage_active_file))
            })
            .when(can_discard, |this| {
                this.on_action(cx.listener(Self::discard_active_file))
            })
            // Git ▸ Commit and Amend Last Commit (#149): the commit box has
            // a target repository; amend needs its commit.
            .when(can_commit, |this| this.on_action(cx.listener(Self::commit)))
            .when(can_amend, |this| {
                this.on_action(cx.listener(Self::amend_last_commit))
            })
            // Git ▸ Switch Branch… (#150): the status bar shows a branch.
            .when(has_branch, |this| {
                this.on_action(cx.listener(Self::switch_branch))
            })
            .when(can_remote, |this| {
                this.on_action(cx.listener(Self::fetch))
                    .on_action(cx.listener(Self::pull))
                    .on_action(cx.listener(Self::push))
            })
            .when(can_abort, |this| {
                this.on_action(cx.listener(Self::abort_merge))
            })
            // Enabled only for a document tab: a diff tab is read-only.
            .when(self.active_document.is_some(), |this| {
                this.on_action(cx.listener(Self::cycle_view_mode))
                    .on_action(cx.listener(Self::swap_split_sides))
                    .on_action(cx.listener(Self::save))
                    .on_action(cx.listener(Self::save_as))
                    .on_action(cx.listener(Self::find))
                    .on_action(cx.listener(Self::find_and_replace))
                    .on_action(cx.listener(Self::find_next))
                    .on_action(cx.listener(Self::find_previous))
            })
            // ⌘R only for a large file (TDD §11.4).
            .when(preview_on_save, |this| {
                this.on_action(cx.listener(Self::refresh_preview))
            })
            .when(!self.closed_tabs.is_empty(), |this| {
                this.on_action(cx.listener(Self::reopen_closed_tab))
            })
            .when(self.root.is_some(), |this| {
                this.on_action(cx.listener(Self::new_file))
                    .on_action(cx.listener(Self::quick_open))
                    .on_action(cx.listener(Self::search_workspace))
            })
            .on_drop(cx.listener(Self::drop_paths))
            .on_drag_move::<ExternalPaths>(|event, window, cx| {
                let id = window.window_handle().window_id();
                if event.bounds.contains(&event.event.position) {
                    set_external_drop_window(id, cx);
                } else {
                    clear_external_drop_window(id, cx);
                }
            })
            .size_full()
            // Opaque in M0. The translucent backdrop is A-10 (v1.1).
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_title_bar(cx))
            .child(
                h_flex()
                    .id("body")
                    .flex_1()
                    .min_h_0()
                    .when(self.sidebar_visible, |this| {
                        this.child(self.render_sidebar(cx))
                    })
                    .child(self.render_content(cx)),
            )
            .child(self.render_status_bar(status, self.editor_idle(window, cx), cx))
            .when_some(self.quick_open.clone(), |this, panel| {
                this.child(self.render_overlay("quick-open-backdrop", panel, cx))
            })
            .when_some(self.branch_picker.clone(), |this, picker| {
                this.child(self.render_overlay("branch-picker-backdrop", picker, cx))
            })
            // Last, so it is on top of the panes, which draw their own
            // background over the one of this view.
            .when(drop_over_this_window, |this| this.child(drop_overlay()))
    }
}

/// A branch write that could not start: git is off, or the repository
/// left the window after the picker opened (rare; the user sees no alert,
/// #160 review).
fn log_write_not_started(repo: &RepoId) {
    tracing::warn!(repo = %repo.root().display(), "git branch write not started");
}

/// An error alert of a git write (Warning, OK): `title`, then a hint for
/// a known reason and git's text. A write that a closed window stopped
/// (`Cancelled`) shows nothing.
fn show_git_error(title: &str, err: &GitError, window: &mut Window, cx: &mut App) {
    if matches!(err, GitError::Cancelled) {
        return;
    }
    // The answer is not needed: there is only OK.
    drop(window.prompt(
        PromptLevel::Warning,
        title,
        Some(&error_detail(err)),
        &[strings::OK],
        cx,
    ));
}

/// The window that files or folders from another app were last dragged
/// over. gpui has one drag for the whole app, and a window keeps the last
/// pointer position that it saw: without this, a window that the drag left
/// for another window can draw the drop feedback again.
#[derive(Default)]
struct ExternalDropWindow(Option<WindowId>);

impl Global for ExternalDropWindow {}

fn set_external_drop_window(id: WindowId, cx: &mut App) {
    if cx.try_global::<ExternalDropWindow>().and_then(|w| w.0) != Some(id) {
        cx.set_global(ExternalDropWindow(Some(id)));
    }
}

/// The window that shows the drop feedback for a drag of files from
/// another app, if any (for tests).
pub fn external_drop_window(cx: &App) -> Option<WindowId> {
    cx.try_global::<ExternalDropWindow>().and_then(|w| w.0)
}

/// The drag left window `id` or dropped on it: no window shows the drop
/// feedback, if `id` is the drop window. A newer drop window stays.
fn clear_external_drop_window(id: WindowId, cx: &mut App) {
    if cx.try_global::<ExternalDropWindow>().and_then(|w| w.0) == Some(id) {
        cx.set_global(ExternalDropWindow(None));
    }
}

/// The drop feedback (F-1): an overlay on top of the whole window that
/// shows the drop color while files or folders from another app are over
/// it. Its hitbox does not block the mouse, so the elements below it keep
/// their hover state, and the drop goes to this view.
fn drop_overlay() -> impl IntoElement {
    div()
        .id("drop-overlay")
        .debug_selector(|| "drop-overlay".into())
        .absolute()
        .inset_0()
        .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
}

/// What a tab shows in the tab bar.
struct TabLabel {
    name: String,
    /// The target of a diff tab: an icon before the name and a short word
    /// after it.
    diff: Option<DiffTarget>,
    tooltip: Option<SharedString>,
    dirty: bool,
    loading: bool,
    deleted: bool,
}

/// The diff that a click on a Git panel row of `group` opens (#126): the
/// sides that the group compares. An untracked file has no index version,
/// so all its lines show as added. A conflict opens the file (`None`).
fn diff_target(group: GitGroup) -> Option<DiffTarget> {
    match group {
        GitGroup::Staged => Some(DiffTarget::HeadToIndex),
        GitGroup::Changes | GitGroup::Untracked => Some(DiffTarget::IndexToWorkingTree),
        GitGroup::Conflicts => None,
    }
}

/// One button of the title bar mode switch.
#[derive(Clone, Copy)]
struct ModeButton {
    /// Element id and debug selector.
    id: &'static str,
    mode: ViewMode,
    icon: IconName,
    /// The label with `ui.mode_switch: "icons_and_labels"`, and the
    /// tooltip ([`ViewMode::label`]).
    label: &'static str,
}

/// The buttons of the mode switch, in the ⌘E order ([`ViewMode::next`]).
const MODE_BUTTONS: [ModeButton; 4] = [
    ModeButton {
        id: "mode-read",
        mode: ViewMode::Read,
        icon: icons::MODE_READ,
        label: strings::MODE_SWITCH_READ,
    },
    ModeButton {
        id: "mode-split-vertical",
        mode: ViewMode::SplitVertical,
        icon: icons::MODE_SPLIT_VERTICAL,
        label: strings::MODE_SWITCH_SPLIT_VERTICAL,
    },
    ModeButton {
        id: "mode-split-horizontal",
        mode: ViewMode::SplitHorizontal,
        icon: icons::MODE_SPLIT_HORIZONTAL,
        label: strings::MODE_SWITCH_SPLIT_HORIZONTAL,
    },
    ModeButton {
        id: "mode-source",
        mode: ViewMode::Source,
        icon: icons::MODE_SOURCE,
        label: strings::MODE_SWITCH_SOURCE,
    },
];

/// The element of `button`. With `show_label`, it shows its label; else
/// the mode name is in its tooltip. Its id is also its debug selector.
fn mode_button(
    button: ModeButton,
    selected: bool,
    show_label: bool,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let ModeButton {
        id, icon, label, ..
    } = button;
    let name = button.mode.label();
    let element = Button::new(id)
        .ghost()
        .icon(icon)
        .selected(selected)
        .on_click(move |_, window, cx| on_click(window, cx));
    // A short label ("Split V") also gets the full name in a tooltip
    // (#172 OQ-2); a label that is the name needs no tooltip.
    let element = match (show_label, label == name) {
        (true, true) => element.label(label),
        (true, false) => element.label(label).tooltip(name),
        (false, _) => element.tooltip(name),
    };
    div().debug_selector(move || id.into()).child(element)
}

#[cfg(test)]
mod tests {
    use gpui::{Styled as _, TestAppContext};
    use gpui_component::ActiveTheme as _;

    use super::status_warning;

    #[gpui::test]
    fn a_status_warning_has_the_warning_color(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let mut item = status_warning("large-file", cx);
            assert_eq!(item.style().text.color, Some(cx.theme().warning));
        });
    }
}
