//! The ignore rules of one git repository (#132, TDD §9.4): the git store
//! skips watch events in ignored folders (for example `target/` during a
//! build), so they start no `git status`.
//!
//! The rules are the ones that git uses for the status: the `.gitignore`
//! files of the work tree, `info/exclude` in the git folder and the global
//! excludes (`core.excludesFile`). `.ignore` files do not count: git does
//! not read them.
//!
//! The match can say "not ignored" for a path that git ignores (for
//! example a file that a deeper `.gitignore` re-includes below a folder
//! that git excludes). Then the store runs one status too many, which is
//! safe. It does not say "ignored" for a path that the rules do not
//! ignore. A tracked file that matches a rule (added with `git add -f`)
//! counts as ignored: issue #132 Q2 accepts this miss.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use ignore::{
    Match,
    gitignore::{Gitignore, GitignoreBuilder},
};

use crate::visibility::{GIT_DIR_NAME, is_never_shown};

/// The name of a git ignore file in the work tree.
pub const GITIGNORE_FILE_NAME: &str = ".gitignore";

/// The exclude file of a repository, relative to its git folder.
pub const GIT_INFO_EXCLUDE: &[&str] = &["info", "exclude"];

/// The ignore rules of one repository.
#[derive(Debug)]
pub struct RepoIgnore {
    root: PathBuf,
    /// The rules of each `.gitignore` file, by the folder that holds it.
    folders: HashMap<PathBuf, Gitignore>,
    /// `info/exclude` of the git folder.
    exclude: Gitignore,
    /// The global excludes of the user.
    global: Gitignore,
}

impl RepoIgnore {
    /// Read the rules of the repository whose work tree is at `root` and
    /// whose git folder is at `git_dir`. The walk visits the folders that
    /// are not ignored and reads the `.gitignore` of each, as git does: also
    /// when a rule matches the name `.gitignore` (review of #132). It does
    /// not go into nested repositories (they have rules of their own).
    /// Files that cannot be read give no rules.
    ///
    /// This does blocking file I/O: call it on a background thread.
    pub fn load(root: &Path, git_dir: &Path) -> Self {
        let mut builder = ignore::WalkBuilder::new(root);
        builder
            .standard_filters(false)
            .git_ignore(true)
            .git_global(true)
            .git_exclude(true)
            // A repository root: git reads no ignore file above it.
            .parents(false)
            .filter_entry(|entry| {
                if is_never_shown(entry.file_name()) {
                    return false;
                }
                // Only folders; not a nested repository or submodule.
                entry.file_type().is_some_and(|t| t.is_dir())
                    && (entry.depth() == 0
                        || entry.path().join(GIT_DIR_NAME).symlink_metadata().is_err())
            });
        let folders = builder
            .build()
            .flatten()
            .filter_map(|entry| {
                let file = entry.path().join(GITIGNORE_FILE_NAME);
                // No file (the common case) gives no rules.
                let (rules, _errors) = Gitignore::new(file);
                (!rules.is_empty()).then(|| (entry.into_path(), rules))
            })
            .collect();
        let exclude_path = GIT_INFO_EXCLUDE
            .iter()
            .fold(git_dir.to_path_buf(), |path, name| path.join(name));
        let mut exclude = GitignoreBuilder::new(root);
        // A missing exclude file gives no rules.
        let _ = exclude.add(exclude_path);
        let exclude = exclude.build().unwrap_or_else(|_| Gitignore::empty());
        let (global, _errors) = GitignoreBuilder::new(root).build_global();
        Self {
            root: root.to_path_buf(),
            folders,
            exclude,
            global,
        }
    }

    /// The root of the work tree.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether the rules ignore `path` (a full path), or a folder above it.
    /// `is_dir`: `path` is a folder. A path outside the work tree is not
    /// ignored.
    ///
    /// Only lookups and glob matches: cheap enough for the UI thread.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        if path == self.root || !path.starts_with(&self.root) {
            return false;
        }
        // The deepest `.gitignore` first: its rules win, as in git.
        let mut folder = path.parent();
        while let Some(current) = folder.filter(|f| f.starts_with(&self.root)) {
            if let Some(rules) = self.folders.get(current) {
                match rules.matched_path_or_any_parents(path, is_dir) {
                    Match::Ignore(_) => return true,
                    Match::Whitelist(_) => return false,
                    Match::None => {}
                }
            }
            folder = current.parent();
        }
        for rules in [&self.exclude, &self.global] {
            match rules.matched_path_or_any_parents(path, is_dir) {
                Match::Ignore(_) => return true,
                Match::Whitelist(_) => return false,
                Match::None => {}
            }
        }
        false
    }
}

/// Whether `path` is a `.gitignore` file: a change to it changes the rules.
/// git reads it when its folder is not ignored, also when a rule matches
/// its name.
pub fn is_gitignore(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == GITIGNORE_FILE_NAME)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn repo(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        (dir, root)
    }

    #[test]
    fn rules_of_all_ignore_files_count() {
        let (_dir, root) = repo(&[
            (".git/HEAD", "ref: refs/heads/main\n"),
            (".git/info/exclude", "*.local\n"),
            (".gitignore", "target/\n*.log\n"),
            ("docs/.gitignore", "drafts/\n!keep.log\n"),
            ("docs/guide.md", "Guide\n"),
        ]);
        let rules = RepoIgnore::load(&root, &root.join(".git"));
        let ignored = |name: &str, is_dir: bool| rules.is_ignored(&root.join(name), is_dir);
        assert!(ignored("target", true));
        assert!(ignored("target/debug/build/a.o", false));
        assert!(ignored("build.log", false));
        assert!(ignored("docs/drafts/a.md", false));
        assert!(ignored("notes.local", false));
        assert!(!ignored("docs/keep.log", false), "the deeper rule wins");
        assert!(!ignored("docs/guide.md", false));
        assert!(!ignored(".gitignore", false));
        assert!(!ignored("target", false), "a file named like a folder rule");
        assert!(!ignored("", true), "the root");
        assert!(!rules.is_ignored(Path::new("/elsewhere/a.log"), false));
    }

    #[test]
    fn ignored_folders_and_nested_repositories_are_not_read() {
        let (_dir, root) = repo(&[
            (".git/HEAD", "ref: refs/heads/main\n"),
            (".gitignore", "node_modules/\n"),
            // Rules in an ignored folder do not count.
            ("node_modules/pkg/.gitignore", "*.md\n"),
            // A nested repository has rules of its own.
            ("nested/.git/HEAD", "ref: refs/heads/main\n"),
            ("nested/.gitignore", "*.md\n"),
        ]);
        let rules = RepoIgnore::load(&root, &root.join(".git"));
        assert_eq!(rules.folders.len(), 1);
        assert!(!rules.is_ignored(&root.join("nested/a.md"), false));
    }

    #[test]
    fn a_gitignore_that_matches_its_own_name_still_counts() {
        let (_dir, root) = repo(&[
            (".git/HEAD", "ref: refs/heads/main\n"),
            (".gitignore", ".*\ntarget/\n"),
        ]);
        let rules = RepoIgnore::load(&root, &root.join(".git"));
        assert!(rules.is_ignored(&root.join("target/a.o"), false));
    }

    #[test]
    fn a_gitignore_path_is_known() {
        assert!(is_gitignore(Path::new("/w/docs/.gitignore")));
        assert!(!is_gitignore(Path::new("/w/docs/.ignore")));
    }
}
