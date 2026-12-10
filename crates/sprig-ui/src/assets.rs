//! The asset source of the app: the gpui-kit component icons, and the extra
//! Lucide icons that our views use. gpui-kit embeds only the component
//! icons by default; the full catalog is about 1 MiB, so we embed only the
//! icons that we name here.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};
use gpui_kit::assets::{Assets, IconName, icon_assets};

icon_assets!(
    ExtraIcons,
    [
        // GFM alerts (M-3), with the GitHub icons.
        Lightbulb,
        MessageSquareWarning,
        OctagonAlert,
        // Done task item (M-1).
        SquareCheck,
        // Image placeholder (M-5).
        ImageOff,
        // Title bar mode switch (E-1, E-2, E-2a, E-1a).
        Glasses,
        Columns2,
        Rows2,
        CodeXml,
        // Find bar options and replace all (E-8).
        WholeWord,
        Regex,
        ReplaceAll,
        // Save buttons (F-4, #54).
        Save,
        // Branch in the status bar (G-3, #123).
        GitBranch,
        // Open File button of a Git panel row (G-2, #124).
        FileText,
        // Inline layout button of the diff view (G-8, #126).
        List,
        // Diff tab in the tab bar (#126).
        GitCompare,
        // Move to Trash button of an untracked file in the Git panel (#148).
        Trash,
        // Branch picker: the Create row and a remote branch (G-16, #150).
        GitBranchPlus,
        Cloud,
        // Fetch, pull and push (G-17, #151).
        RefreshCw,
        ArrowDownToLine,
        ArrowUpFromLine,
        ArrowUpDown,
    ]
);

/// Extra icons of the preview, by use. A test checks that the asset source
/// has each of them.
pub mod icons {
    use super::IconName;

    /// GFM alert `[!NOTE]`.
    pub const ALERT_NOTE: IconName = IconName::Info;
    /// GFM alert `[!TIP]`.
    pub const ALERT_TIP: IconName = IconName::Lightbulb;
    /// GFM alert `[!IMPORTANT]`.
    pub const ALERT_IMPORTANT: IconName = IconName::MessageSquareWarning;
    /// GFM alert `[!WARNING]`.
    pub const ALERT_WARNING: IconName = IconName::TriangleAlert;
    /// GFM alert `[!CAUTION]`.
    pub const ALERT_CAUTION: IconName = IconName::OctagonAlert;
    /// Open task item.
    pub const TASK_OPEN: IconName = IconName::Square;
    /// Done task item.
    pub const TASK_DONE: IconName = IconName::SquareCheck;
    /// Open front matter box.
    pub const EXPANDED: IconName = IconName::ChevronDown;
    /// Collapsed front matter box.
    pub const COLLAPSED: IconName = IconName::ChevronRight;
    /// Image placeholder.
    pub const IMAGE: IconName = IconName::ImageOff;
    /// Close button of a tab (T-1).
    pub const TAB_CLOSE: IconName = IconName::Close;
    /// Copy button of a preview code block (M-8).
    pub const COPY: IconName = IconName::Copy;

    /// Mode switch: Read mode (E-1).
    pub const MODE_READ: IconName = IconName::Glasses;
    /// Mode switch: Split, when the last split is vertical (E-2).
    pub const MODE_SPLIT_VERTICAL: IconName = IconName::Columns2;
    /// Mode switch: Split, when the last split is horizontal (E-2a).
    pub const MODE_SPLIT_HORIZONTAL: IconName = IconName::Rows2;
    /// Mode switch: Source mode (E-1a).
    pub const MODE_SOURCE: IconName = IconName::CodeXml;

    /// Find bar: case option (E-8).
    pub const FIND_CASE: IconName = IconName::CaseSensitive;
    /// Find bar: whole word option.
    pub const FIND_WHOLE_WORD: IconName = IconName::WholeWord;
    /// Find bar: regex option.
    pub const FIND_REGEX: IconName = IconName::Regex;
    /// Find bar: previous match.
    pub const FIND_PREVIOUS: IconName = IconName::ChevronUp;
    /// Find bar: next match.
    pub const FIND_NEXT: IconName = IconName::ChevronDown;
    /// Find bar: the replace field is hidden (click shows it).
    pub const FIND_REPLACE_HIDDEN: IconName = IconName::ChevronRight;
    /// Find bar: the replace field shows (click hides it).
    pub const FIND_REPLACE_SHOWN: IconName = IconName::ChevronDown;
    /// Find bar: replace the current match.
    pub const REPLACE_ONE: IconName = IconName::Replace;
    /// Find bar: replace all matches.
    pub const REPLACE_ALL: IconName = IconName::ReplaceAll;
    /// Find bar: close.
    pub const FIND_CLOSE: IconName = IconName::Close;
    /// Save button of the title bar (F-4, #54).
    pub const SAVE: IconName = IconName::Save;
    /// Search panel: show or hide the include and exclude fields (#106 Q2).
    pub const SEARCH_FILTERS: IconName = IconName::Ellipsis;
    /// Branch in the status bar (G-3, #123).
    pub const GIT_BRANCH: IconName = IconName::GitBranch;
    /// Open File button of a Git panel row (G-2, #124).
    pub const GIT_OPEN_FILE: IconName = IconName::FileText;
    /// Diff view: side-by-side layout (G-7).
    pub const DIFF_SIDE_BY_SIDE: IconName = IconName::Columns2;
    /// Diff view: inline layout (G-8).
    pub const DIFF_INLINE: IconName = IconName::List;
    /// Diff view: open the file (#126 Q1).
    pub const DIFF_OPEN_FILE: IconName = IconName::FileText;
    /// A diff tab in the tab bar (#126).
    pub const DIFF_TAB: IconName = IconName::GitCompare;
    /// Git panel: Stage and Stage All (#148).
    pub const GIT_STAGE: IconName = IconName::Plus;
    /// Git panel: Unstage and Unstage All.
    pub const GIT_UNSTAGE: IconName = IconName::Minus;
    /// Git panel: Discard Changes and Discard All.
    pub const GIT_DISCARD: IconName = IconName::Undo2;
    /// Git panel: Move to Trash of an untracked file.
    pub const GIT_TRASH: IconName = IconName::Trash;
    /// Branch picker: a local branch and a detached `HEAD` (G-16, #150).
    pub const BRANCH_LOCAL: IconName = IconName::GitBranch;
    /// Branch picker: a remote-tracking branch.
    pub const BRANCH_REMOTE: IconName = IconName::Cloud;
    /// Branch picker: the Create row.
    pub const BRANCH_CREATE: IconName = IconName::GitBranchPlus;
    /// Branch picker: the delete button of a row.
    pub const BRANCH_DELETE: IconName = IconName::Trash;
    /// Branch picker: the mark of the current branch.
    pub const BRANCH_CURRENT: IconName = IconName::Check;
    /// Fetch (G-17, #151): the Git panel section title.
    pub const GIT_FETCH: IconName = IconName::RefreshCw;
    /// Pull: the Git panel section title.
    pub const GIT_PULL: IconName = IconName::ArrowDownToLine;
    /// Push: the Git panel section title.
    pub const GIT_PUSH: IconName = IconName::ArrowUpFromLine;
    /// The sync item of the status bar: Fetch, Pull and Push.
    pub const GIT_SYNC: IconName = IconName::ArrowUpDown;

    /// All of them, for the test.
    pub const ALL: [IconName; 47] = [
        ALERT_NOTE,
        ALERT_TIP,
        ALERT_IMPORTANT,
        ALERT_WARNING,
        ALERT_CAUTION,
        TASK_OPEN,
        TASK_DONE,
        EXPANDED,
        COLLAPSED,
        IMAGE,
        TAB_CLOSE,
        COPY,
        MODE_READ,
        MODE_SPLIT_VERTICAL,
        MODE_SPLIT_HORIZONTAL,
        MODE_SOURCE,
        FIND_CASE,
        FIND_WHOLE_WORD,
        FIND_REGEX,
        FIND_PREVIOUS,
        FIND_NEXT,
        FIND_REPLACE_HIDDEN,
        FIND_REPLACE_SHOWN,
        REPLACE_ONE,
        REPLACE_ALL,
        FIND_CLOSE,
        SAVE,
        SEARCH_FILTERS,
        GIT_BRANCH,
        GIT_OPEN_FILE,
        DIFF_SIDE_BY_SIDE,
        DIFF_INLINE,
        DIFF_OPEN_FILE,
        DIFF_TAB,
        GIT_STAGE,
        GIT_UNSTAGE,
        GIT_DISCARD,
        GIT_TRASH,
        BRANCH_LOCAL,
        BRANCH_REMOTE,
        BRANCH_CREATE,
        BRANCH_DELETE,
        BRANCH_CURRENT,
        GIT_FETCH,
        GIT_PULL,
        GIT_PUSH,
        GIT_SYNC,
    ];
}

/// The asset source of the app. Give it to `Application::with_assets`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SprigAssets;

impl AssetSource for SprigAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_of_the_views_is_embedded() {
        for icon in icons::ALL {
            let path = icon.path();
            assert!(
                SprigAssets.load(&path).unwrap().is_some(),
                "{path} is not in the asset source"
            );
        }
    }
}
