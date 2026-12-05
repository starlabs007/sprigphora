use std::path::{Path, PathBuf};

use gpui::{
    App, AppContext as _, Context, Entity, ExternalPaths, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Selectable as _, TitleBar,
    breadcrumb::{Breadcrumb, BreadcrumbItem},
    button::{Button, ButtonVariants as _},
    h_flex,
    status_bar::StatusBar,
    v_flex,
};

use sprig_workspace::Workspace;

use crate::{
    actions::{
        CycleViewMode, NewFile, OpenFolder, OpenFolderPaths, OpenSettings, Save, SaveAs,
        SwapSplitSides, ToggleSidebar,
    },
    document_view::{DocumentEvent, DocumentView, ViewMode},
    file_tree::{FileTreeEvent, FileTreeView},
    layout,
    preview::PreviewView,
    settings::{SettingsProblem, SettingsStore},
    strings,
    theme::ThemeStore,
};

/// The panels of the left sidebar. Git (M3) and Search (M2) come later;
/// until then the switch shows only Files.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum SidebarPanel {
    /// Workspace and file tree (W-4, M0-05).
    #[default]
    Files,
}

impl SidebarPanel {
    /// All panels, in the order of the switch.
    pub const ALL: [SidebarPanel; 1] = [SidebarPanel::Files];

    fn label(self) -> &'static str {
        match self {
            SidebarPanel::Files => strings::PANEL_FILES,
        }
    }
}

/// The root view of a workspace window (PRD §6): title bar, left sidebar,
/// content area and status bar. A window has at most one workspace folder
/// (W-1). With no folder it shows the empty state with an "Open Folder"
/// button.
pub struct WorkspaceView {
    root: Option<PathBuf>,
    workspace: Option<Entity<Workspace>>,
    file_tree: Option<Entity<FileTreeView>>,
    /// The open document (preview and editor), once a file is open.
    document: Option<Entity<DocumentView>>,
    sidebar_visible: bool,
    sidebar_panel: SidebarPanel,
    /// The "edited" mark of the window (the dot in the close button), as
    /// last set.
    window_edited: bool,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    /// Make a workspace view, with or without a workspace folder, and focus
    /// it, so that window key bindings (for example ⌘B) reach it.
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        // K-1 in M0: the user edits settings.json in another app. Read it
        // again when the user comes back to a Sprigphora window.
        let activation = cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                SettingsStore::reload(cx).detach();
            }
        });
        // A-2: with "follow macOS", the theme follows the appearance.
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            ThemeStore::system_appearance_changed(window.appearance(), cx);
        });
        let mut this = Self {
            root: None,
            workspace: None,
            file_tree: None,
            document: None,
            sidebar_visible: true,
            sidebar_panel: SidebarPanel::default(),
            window_edited: false,
            focus_handle,
            _subscriptions: vec![activation, appearance],
        };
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
    /// canonical folder path. The window title becomes the folder name, and
    /// the file tree starts to load.
    pub fn set_root(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        window.set_window_title(&workspace_name(&root));
        let workspace = cx.new(|_| Workspace::with_canonical_root(root.clone()));
        let file_tree = cx.new(|cx| FileTreeView::new(workspace.clone(), window, cx));
        cx.subscribe(&file_tree, Self::on_file_tree_event).detach();
        self.root = Some(root);
        self.workspace = Some(workspace);
        self.file_tree = Some(file_tree);
        cx.notify();
    }

    /// The workspace model of this window, if a folder is open.
    pub fn workspace(&self) -> Option<&Entity<Workspace>> {
        self.workspace.as_ref()
    }

    /// The file tree of this window, if a folder is open.
    pub fn file_tree(&self) -> Option<&Entity<FileTreeView>> {
        self.file_tree.as_ref()
    }

    /// The open document, once a file is open.
    pub fn document(&self) -> Option<&Entity<DocumentView>> {
        self.document.as_ref()
    }

    /// The preview of the open file, once a file is open.
    pub fn preview(&self, cx: &App) -> Option<Entity<PreviewView>> {
        Some(self.document.as_ref()?.read(cx).preview().clone())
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

    /// A link in the preview opens another file (M-6).
    fn on_document_event(
        &mut self,
        _: Entity<DocumentView>,
        event: &DocumentEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            DocumentEvent::OpenFile { path, anchor } => {
                self.open_file(path.clone(), anchor.clone(), cx);
            }
            DocumentEvent::PathChanged { old, new } => {
                if let Some(workspace) = &self.workspace {
                    workspace.update(cx, |ws, cx| {
                        ws.state_mut().rename_open_file(old.as_deref(), new.clone());
                        cx.notify();
                    });
                }
            }
        }
    }

    /// Open the file at `path` in the content area and scroll to the heading
    /// `anchor` if one is given. M0 has no tabs: the file takes the place of
    /// the open one, in the same view mode. The file loads on the
    /// background executor; it is only read (F-11).
    pub fn open_file(&mut self, path: PathBuf, anchor: Option<String>, cx: &mut Context<Self>) {
        if let Some(workspace) = &self.workspace {
            workspace.update(cx, |ws, cx| {
                ws.state_mut().open_file(path.clone());
                cx.notify();
            });
        }
        let document = self.document_view(cx);
        document.update(cx, |document, cx| document.open_file(path, anchor, cx));
        cx.notify();
    }

    /// The document view; made on first use.
    fn document_view(&mut self, cx: &mut Context<Self>) -> Entity<DocumentView> {
        if let Some(document) = &self.document {
            return document.clone();
        }
        let root = self.root.clone();
        let document = cx.new(|cx| DocumentView::new(root, cx));
        cx.subscribe(&document, Self::on_document_event).detach();
        // Mode, cursor and dirty state show in the title and status bar.
        cx.observe(&document, |_, _, cx| cx.notify()).detach();
        self.document = Some(document.clone());
        document
    }

    /// ⌘N: a new untitled document. M0 has no tabs, so it takes the place
    /// of the open document (tabs: M1-02; unsaved-changes guard: M1-03).
    fn new_file(&mut self, _: &NewFile, window: &mut Window, cx: &mut Context<Self>) {
        let document = self.document_view(cx);
        document.update(cx, |document, cx| document.new_untitled(window, cx));
        cx.notify();
    }

    fn save(&mut self, _: &Save, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.document {
            document.update(cx, |document, cx| document.save(window, cx));
        }
    }

    fn save_as(&mut self, _: &SaveAs, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.document {
            document.update(cx, |document, cx| document.save_as(window, cx));
        }
    }

    fn cycle_view_mode(&mut self, _: &CycleViewMode, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.document {
            document.update(cx, |document, cx| document.cycle_mode(window, cx));
        }
    }

    fn swap_split_sides(&mut self, _: &SwapSplitSides, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = &self.document {
            document.update(cx, |document, cx| document.swap_sides(cx));
        }
    }

    /// Whether the left sidebar is visible.
    pub fn sidebar_visible(&self) -> bool {
        self.sidebar_visible
    }

    /// The panel that the sidebar shows.
    pub fn sidebar_panel(&self) -> SidebarPanel {
        self.sidebar_panel
    }

    fn toggle_sidebar(&mut self, _: &ToggleSidebar, _: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_visible = !self.sidebar_visible;
        cx.notify();
    }

    /// Folders dropped on the window (W-1). The app opens them, and uses
    /// this window first if it is empty.
    fn drop_paths(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        let paths: Vec<PathBuf> = paths
            .paths()
            .iter()
            .filter(|p| p.is_dir())
            .cloned()
            .collect();
        if !paths.is_empty() {
            let target = Some(window.window_handle());
            window.dispatch_action(Box::new(OpenFolderPaths { paths, target }), cx);
        }
    }

    /// The mode switch of the title bar (Read | Split), once a file is open.
    fn render_mode_switch(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let document = self.document.clone()?;
        let mode = document.read(cx).mode();
        let read = document.clone();
        Some(
            h_flex()
                .id("mode-switch")
                .gap(px(layout::BAR_GAP))
                .child(
                    div().debug_selector(|| "mode-read".into()).child(
                        Button::new("mode-read")
                            .ghost()
                            .label(strings::MODE_SWITCH_READ)
                            .selected(mode == ViewMode::Read)
                            .on_click(move |_, window, cx| {
                                read.update(cx, |doc, cx| doc.set_mode(ViewMode::Read, window, cx));
                            }),
                    ),
                )
                .child(
                    div().debug_selector(|| "mode-split".into()).child(
                        Button::new("mode-split")
                            .ghost()
                            .label(strings::MODE_SWITCH_SPLIT)
                            .selected(mode.is_split())
                            .on_click(move |_, window, cx| {
                                document.update(cx, |doc, cx| doc.show_split(window, cx));
                            }),
                    ),
                ),
        )
    }

    /// The title bar Save button, while the document has unsaved changes
    /// (PRD §4.1).
    fn render_save_button(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let document = self.document.as_ref()?;
        if !document.read(cx).is_dirty() {
            return None;
        }
        Some(
            div().debug_selector(|| "save-button".into()).child(
                Button::new("save")
                    .ghost()
                    .label(strings::SAVE_BUTTON)
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Save), cx)),
            ),
        )
    }

    fn render_title_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let breadcrumb = self
            .root
            .as_deref()
            .map(|root| Breadcrumb::new().child(BreadcrumbItem::new(workspace_name(root))));
        TitleBar::new().child(
            h_flex()
                .id("title-bar-content")
                .flex_1()
                .justify_between()
                .pr(px(layout::BAR_PADDING_X))
                .child(div().id("breadcrumb").children(breadcrumb))
                .child(
                    h_flex()
                        .gap(px(layout::BAR_GAP))
                        .children(self.render_save_button(cx))
                        .children(self.render_mode_switch(cx)),
                ),
        )
    }

    fn render_sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let switch = h_flex()
            .id("sidebar-switch")
            .h(px(layout::SIDEBAR_SWITCH_HEIGHT))
            .px(px(layout::BAR_PADDING_X))
            .gap(px(layout::BAR_GAP))
            .border_t_1()
            .border_color(theme.sidebar_border)
            .children(SidebarPanel::ALL.map(|panel| {
                Button::new(SharedString::from(panel.label()))
                    .ghost()
                    .label(panel.label())
                    .selected(panel == self.sidebar_panel)
            }));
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
                    .children(self.file_tree.clone()),
            )
            .child(switch)
    }

    fn render_content(&self, cx: &Context<Self>) -> impl IntoElement {
        let content = div().id("content").flex_1().min_w_0().h_full();
        if self.root.is_some() {
            // Tabs come with M1.
            return content.children(self.document.clone());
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
                .child(div().text_color(muted).child(strings::DROP_FOLDER_TIP)),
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
        let theme = cx.theme();
        let color = match problem {
            SettingsProblem::Error(_) => theme.danger,
            SettingsProblem::Warnings(_) => theme.warning,
        };
        Some(
            div()
                .id("settings-status")
                .debug_selector(|| "settings-status".into())
                .text_color(color)
                .cursor_pointer()
                .child(problem.message())
                .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenSettings), cx)),
        )
    }

    fn render_status_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let document = self.document.as_ref().map(|document| document.read(cx));
        let mode = document.map_or(ViewMode::Read, DocumentView::mode);
        let cursor = document
            .and_then(|document| document.cursor_position(cx))
            .map(|pos| strings::cursor_position(pos.line as usize + 1, pos.character as usize + 1));
        let dirty = document.is_some_and(DocumentView::is_dirty);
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
                    .child(div().id("view-mode").child(mode.label()))
                    .when_some(cursor, |bar, cursor| {
                        bar.child(div().id("cursor-position").child(cursor))
                    })
                    .when(dirty, |bar| {
                        bar.child(
                            div()
                                .id("unsaved")
                                .debug_selector(|| "unsaved".into())
                                .child(strings::UNSAVED_CHANGES),
                        )
                    }),
            )
            .when_some(self.render_settings_status(cx), |bar, status| {
                bar.right(status)
            })
    }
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
        // The dot in the close button of the window (macOS).
        let dirty = self
            .document
            .as_ref()
            .is_some_and(|document| document.read(cx).is_dirty());
        if dirty != self.window_edited {
            self.window_edited = dirty;
            window.set_window_edited(dirty);
        }
        let theme = cx.theme();
        v_flex()
            .id("workspace")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::toggle_sidebar))
            // Enabled only when a file is open (menu items too).
            .when(self.document.is_some(), |this| {
                this.on_action(cx.listener(Self::cycle_view_mode))
                    .on_action(cx.listener(Self::swap_split_sides))
                    .on_action(cx.listener(Self::save))
                    .on_action(cx.listener(Self::save_as))
            })
            .when(self.root.is_some(), |this| {
                this.on_action(cx.listener(Self::new_file))
            })
            .on_drop(cx.listener(Self::drop_paths))
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(cx.theme().drop_target))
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
            .child(self.render_status_bar(cx))
    }
}
