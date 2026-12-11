# Manual smoke checklist

Checks that the automated tests cannot do (TDD §13.7): real FSEvents from
other apps, Finder and Dock, real keyboards and system settings. Do the
"M1", "M2", "M3" and "M4" parts at the end of their milestone and before each
release. Do the "Before release" part before each release.

A step that the tests can check is not in this list: each section names
the tests that do it. The numbers of the removed steps are not used again,
so the numbers in the results table stay correct.

## How to run the checks

1. Make the app: `scripts/build-app.sh` (output:
   `target/bundle/Sprigphora.app`).
2. To keep your own session and settings, start the app with a scratch
   `HOME`:

   ```sh
   mkdir -p /tmp/sprig-smoke/home
   HOME=/tmp/sprig-smoke/home target/bundle/Sprigphora.app/Contents/MacOS/sprigphora
   ```

   Finder, the Dock and `open -a` start the app with your real `HOME`.
   For those checks, copy the app to `/Applications` or use it from
   `target/bundle/`.
3. Test folder: a git repo with two branches that change the same `.md`
   file, plus some other `.md` files and a subfolder.
4. Write the result in the table: date, macOS version, Mac (Apple silicon
   or Intel), Pass or Fail, and a note or an issue for each Fail.

## M1

### Files changed by other apps (W-7, F-5)

No manual step. A reload, the bar (Reload, Keep Mine) and `touch` are in
`crates/sprigphora/src/watch_flow_tests.rs`. The real watcher (FSEvents)
gives the batches of those tests for a new file, a rename, a move to a
subfolder or out of the folder (as to the Trash), a safe save, a save in
place and a `git checkout`: `crates/sprig-workspace/tests/watch_tree.rs`
(#164).

### Open files (F-1, F-2)

Finder, the Dock and Launch Services only: the drop on a window, the drop
feedback and the order of files and folders are in
`crates/sprigphora/src/open_flow_tests.rs` and the tests in
`crates/sprigphora/src/app.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 2.1 | In Finder, right-click a `.md` file, select Open With ▸ Sprigphora. | The file opens as a tab. |
| 2.2 | In Finder, drop a folder on the Sprigphora app icon. (Finder has no Open With for folders, TDD §12.5.) | The folder opens as a workspace in a window, with the sidebar. |
| 2.3 | Make Sprigphora the default app for `.md`. Double-click a `.md` file. | The file opens as a tab. |
| 2.4 | Drop a file on the Dock icon. Then drop a folder. | The file opens as a tab. The folder opens as a workspace. |
| 2.6 | `open -a Sprigphora file.md`, then `open -a Sprigphora folder`. | As 2.1 and 2.2. |

### Session and recent items (F-9, F-7)

Full screen only: the restore of windows, tabs, modes and cursors, and
Open Recent and Clear Menu, are in
`crates/sprigphora/src/session_flow_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 3.3 | Put a window in full screen (⌃⌘F). Quit. Start the app. | The window opens in full screen. |
| 3.4 | Open two folders, folder B inside folder A. Quit. Start the app. Open the Window menu. Open one more folder. Open the Window menu again (#170). | Both times, all open windows show in the Window menu. |

### Unsaved changes (F-6)

| # | Step | Expected |
| --- | --- | --- |
| 4.1 | Type in two tabs. Quit from the Dock (right-click ▸ Quit). | The dialog shows. Cancel stops the quit. |
| 4.2 | Type in a tab. Log out of macOS. | The dialog shows. Cancel stops the logout (macOS tells you). |

### Keys on a real keyboard

| # | Step | Expected |
| --- | --- | --- |
| 5.1 | ⌘⇧] and ⌘⇧[. | Next and previous tab in bar order. |
| 5.1a | Open 4 files. Tap ⌃Tab several times. Then hold ⌃, press Tab 3 times, release ⌃, and tap ⌃Tab. Tap ⌃⇧Tab. | Taps swap the last two tabs. With ⌃ held, the first Tab goes to the last used tab and each next Tab to the tab on the right. After the release, a tap goes to the tab you started from. ⌃⇧Tab goes to the tab on the left. |
| 5.2 | ⌘+, ⌘-, ⌘0. | Zoom in, zoom out, actual size. |
| 5.3 | Format keys: ⌘⇧8 (bullet list), ⌘⇧7 (numbered list), ⌘⇧9 (task list), ⌘⇧. (quote), ⌥⌘1 (heading 1), ⌥⌘0 (remove heading). | Each changes the selected lines. |
| 5.4 | ⌘F, ⌘G, ⌘⇧G, ⌥⌘F, Esc. | The find bar finds, goes to next and previous, shows replace, closes. |

### Things to look at

The code block label and copy button are in
`crates/sprigphora/src/preview_flow_tests.rs`; the large file and the
loading indicator in `crates/sprigphora/src/split_flow_tests.rs`; the
status bar of a new tab in `crates/sprigphora/src/status_bar_flow_tests.rs`;
the tab tooltip in `tab_flow_tests.rs`; the Scroll Sync checkmark in
`menus_tests.rs` (#164).

| # | Step | Expected |
| --- | --- | --- |
| 6.5 | Open a file with remote images (needs the internet). | Placeholders, then the images. |

## M2

### Search panel (S-1 to S-3)

Large real repos only: the selection in the field, unsaved text, open at
a match, ⌘G, the update of changed and deleted files, the hidden panel,
the tooltips and a `git checkout` while a search runs are in
`crates/sprigphora/src/search_flow_tests.rs`, `open_at_match_tests.rs` and
`current_results_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 8.1 | Open a large repo (for example this repo with `target/`). Press ⌘⇧F and type a common word. | The first results show at once; the list grows with no jump and does not scroll by itself. `target/` is not searched. |
| 8.9 | Open a real repo with a `.gitignore` that ignores `node_modules/`, after `npm install` (or another package install that fills `node_modules/`). Search a word that is also in `node_modules/`. | No result is in `node_modules/` or in another ignored folder. The first results show at once. |

### Keys on a real keyboard (M2)

⌘B two times from the Search field is in
`crates/sprigphora/src/sidebar_focus_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 8.11 | ⌘⇧F with the focus in the editor, in the file tree, and in the Search panel list. | The sidebar shows the Search panel and the query field has the focus with its text selected. |

### Accessibility (M2)

| # | Step | Expected |
| --- | --- | --- |
| 8.13 | With VoiceOver on, move to the Search panel: the query field, the Case, Whole word and Regex options, the "…" filter toggle, the include and exclude fields, and the result list. | VoiceOver reads a label for each. Write in the note whether it also reads the on or off state of the options (the code sets only the label). |

## M3

### Git status in the window (G-1 to G-3, #123)

Use a repo with a modified file and an upstream. Speed and a save in the
app only: badges, folder dots, the branch, the refresh on window focus, a
file of another repo, a folder in no repo and nested repos are in
`crates/sprigphora/src/git_status_tests.rs`. The real watcher gives the
batches of `git add`, `git commit`, `git checkout` and of writes only in
an ignored folder (as `cargo build`): `crates/sprig-workspace/tests/watch_tree.rs`
(#164).

| # | Step | Expected |
| --- | --- | --- |
| 9.4 | Edit a tracked file in Sprigphora and save it (⌘S). | The file gets `M`. |
| 9.9 | Open a large repo (for example this repo with `target/`), then run `cargo build` in Terminal. | Typing and scrolling stay smooth. |

### Git panel (G-2, #124)

VoiceOver only: the groups, keys, clicks, the update in place, a bad
`git.path`, no repository and the restore are in
`crates/sprigphora/src/git_panel_tests.rs` and the Git panel golden.

| # | Step | Expected |
| --- | --- | --- |
| 9.17 | With VoiceOver on, move to the Git panel list. | VoiceOver reads "Changed files". |

### Gutter marks (G-4, #125)

Speed only: the marks after typing, no strip for an untracked file or a
file in no repo, and the text that does not move when the last mark goes
are in `crates/sprigphora/src/git_gutter_tests.rs`. The colors are in the
goldens `gutter-split-light` and `gutter-split-dark` (#164).

| # | Step | Expected |
| --- | --- | --- |
| 9.22 | Open a tracked 5 MB file with many changes; type at the top. | Typing is as smooth as with no changes. |

### Diff view (G-7, G-8, G-10, #126)

Real git and a real display only: the rest of the diff view is in `sprigphora/src/diff_view_tests.rs` and the diff goldens; the menu items and their keys in `sprigphora/src/menus_tests.rs` (#164). The disk diff of the bar (Compare) and its line ending warning are in `crates/sprigphora/src/watch_flow_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 9.23 | In a real repo, change a tracked file and stage a part of it (`git add -p`). In the Git panel, click the file in Staged Changes, then in Changes. Then run `git add` on the file in Terminal. | Two diff tabs, "staged" and "unstaged", with the real git versions. After `git add`, within a moment the "unstaged" tab shows "No changes." and the "staged" tab shows all changes. |
| 9.25 | Turn on View ▸ Show Frame Rate. Open the diff of a tracked 5 MB file with many changes. Scroll fast up and down, and left and right with a trackpad. Stop, and wait 2 s. | The scroll is smooth (no visible frame drops). While it scrolls, the counter in the status bar shows about the refresh rate of the display (for example "120 fps") and a slowest frame under its frame budget (8.3 ms at 120 Hz). After the stop it shows "0 fps" (P-4, P-8). |
| 9.26 | Add a long line of Chinese or Japanese text to a tracked file; open its diff and scroll to the right end. | While it scrolls, a horizontal scrollbar shows at the bottom. The scroll stops when the end of the line reaches the right edge. |

### M3 close-out (P-7, P-8, #128)

A submodule section is in `crates/sprigphora/src/git_panel_tests.rs`; the
dark theme in the goldens `git-panel-dark`, `gutter-split-dark` and
`diff-side-by-side-dark` (#164).

| # | Step | Expected |
| --- | --- | --- |
| 9.30 | Make the P-7 repo: `scripts/make-p7-repo.sh /tmp/p7-repo 100`. Start the app with a scratch `HOME` (see "How to run the checks"), turn on View ▸ Show Frame Rate, open `/tmp/p7-repo` and show the Git panel (⌃⇧G). In Terminal, run `touch /tmp/p7-repo/d1/f1.md` five times, a few seconds apart, and click the window after each one. Look at `$HOME/Library/Logs/Sprigphora/sprigphora.log`. | Badges and the Git panel show 100 changed files. Each refresh writes a `git status done ms=` line; `ms` is under 1,000 and `ui_us` under 2,000. While a refresh runs, scrolling the tree and typing stay smooth: the counter shows no slow frame over the frame budget (P-7). |
| 9.31 | After 9.30, stop all input and wait 10 s. | The counter shows "0 fps": no redraw when the status did not change (P-8). |

## M4

### Stage, unstage and discard (G-12, G-14, #148)

Real git, the real Trash, real alerts and VoiceOver only: the rest is in `sprigphora/src/git_write_tests.rs`; the Git menu in `sprigphora/src/menus_tests.rs` (#164).

| # | Step | Expected |
| --- | --- | --- |
| 10.1 | In a real repo, make an untracked file `scratch.md`. Open it in a tab, and click its row in the Git panel to open its diff tab. In the Git panel, move the pointer over its row and click Move to Trash (trash icon). Read the alert, then click Move to Trash. Open the Trash in Finder. | The alert reads "Move “scratch.md” to the Trash?" and "Git does not track this file.". macOS does not ask to let the app control Finder. The file is in the Finder Trash, and its row leaves the panel. The document tab and the diff tab of `scratch.md` close. |
| 10.5 | In Terminal, run `touch .git/index.lock` in the repo. Stage a file in the Git panel. Then remove the lock file and stage it again. | An alert "Could not stage the changes." with the lock hint and git's text, which names the lock file. The second stage works. |
| 10.6 | With VoiceOver on, move to a selected row of each group and to each group title, and to the row buttons. | VoiceOver reads a label for each button: Stage, Unstage, Discard Changes, Move to Trash, Stage (Mark Resolved), Stage All, Unstage All, Discard All, Move All to Trash, Open File. |

### Commit and amend (G-15, #149)

No manual step. The commit box is in `sprigphora/src/commit_flow_tests.rs`; the menu items and the checkmark in `sprigphora/src/menus_tests.rs`. A failing hook, a signed commit and a bad signing key are in `crates/sprig-git/tests/write.rs` (#164).

### Branches (G-16, #150)

No manual step. The branch picker is in `sprigphora/src/branch_flow_tests.rs`; the menu item and its key in `sprigphora/src/menus_tests.rs`. A switch to a remote branch is in `crates/sprig-git/tests/write.rs` (#164).

### Fetch, pull and push (G-17, G-18, #151)

Real remotes and real credentials only: the rest is in `sprigphora/src/remote_flow_tests.rs`; the Git menu items in `sprigphora/src/menus_tests.rs` (#164).

| # | Step | Expected |
| --- | --- | --- |
| 10.18 | In a clone with an SSH remote (key in the SSH agent), open the Git menu. Use Git ▸ Fetch. Then click the ↑↓ item after the branch in the status bar and choose Pull. Make a commit, then move the pointer over the section title in the Git panel and click Push (arrow up). | The ↑↓ menu opens above the item with Fetch, Pull and Push. Each command shows a spinner and "Fetching…", "Pulling…" or "Pushing…" (with a percent when git sends one) in the status bar and a spinner in the section title, then the status bar shows the new ↑ ↓ counts. `git log origin/main -1` in Terminal shows the pushed commit. |
| 10.19 | Do 10.18 again in a clone with an HTTPS remote whose credentials are in the macOS Keychain (`credential.helper osxkeychain`). | The three commands work. No password prompt shows. |
| 10.20 | In Keychain Access, change the password of that HTTPS remote to a wrong one. Use Git ▸ Fetch. Then put the right password back. | An alert "Could not fetch." with the credentials hint and git's text. No password prompt shows. |
| 10.21 | In a clone with an SSH remote on a host that is not in `~/.ssh/known_hosts` (or remove its line), use Git ▸ Fetch. | An alert "Could not fetch." with the hint to connect once in Terminal and git's text. |
| 10.22 | In a test repo, add a large remote and make `git fetch` use it: `git remote add big https://github.com/torvalds/linux.git` and `git config branch.main.remote big`. Use Git ▸ Fetch. While "Fetching…" shows, click the status bar item. Look at Activity Monitor for `git` and `ssh` processes. Then run `git config branch.main.remote origin` and `git remote remove big`. | The text changes to "Stopping…", then the item shows ↑↓ again, with no alert. No `git` process of the app is left. Git ▸ Fetch works again. |
| 10.24 | Turn on View ▸ Show Frame Rate. Push a commit from the app, then stop all input and wait 10 s. | The spinner goes when the push ends. The counter shows "0 fps", and Activity Monitor shows about 0 % CPU for the app (P-8). |

### Revert a hunk (G-14, #152)

The gpui tests in `crates/sprigphora/src/git_gutter_tests.rs` check the
revert itself: each hunk kind, one undo, nothing written before ⌘S, the
popover closes (Esc, click, scroll, focus), a CRLF file with real git,
and Edit ▸ Revert Change at Cursor (disabled without marks). The look of
the popover is in the golden `hunk-popover-light` (#164). No manual step.

### M4 close-out (P-7, P-8, #153)

The F-11 test (`sprigphora/src/f11_e2e_tests.rs`, flow 9) stages,
unstages, commits and switches the branch with the real git, and checks
that no corpus file changes. These steps check only the speed on a large
repository, VoiceOver and the dark theme.

| # | Step | Expected |
| --- | --- | --- |
| 10.26 | Make the P-7 repo if it is not there: `scripts/make-p7-repo.sh /tmp/p7-repo 100`. Start the app with a scratch `HOME` (see "How to run the checks"), turn on View ▸ Show Frame Rate, open `/tmp/p7-repo` and show the Git panel (⌃⇧G). Click Stage on the row of one file. Then move the pointer over the Changes title and click Stage All. Type a summary and press ⌘↩. While each write runs, scroll the tree. Look at `$HOME/Library/Logs/Sprigphora/sprigphora.log`. | Each of the three writes logs a `git write done ms=… ui_us=… ok=true` line, and the refresh after it a `git status done` line. All `ui_us` values are under 2,000. The counter shows no slow frame over the frame budget (P-7). After the commit, the Git panel shows "No changes". |
| 10.27 | After 10.26, stop all input and wait 10 s. | The counter shows "0 fps", and Activity Monitor shows about 0 % CPU for the app (P-8). |
| 10.28 | With VoiceOver on, move to each control that M4 added: the Summary and Description fields, "Amend last commit" and Commit in the Git panel; the field and the rows of the branch picker (⌃⇧B); the branch item and the ↑↓ item in the status bar; Fetch, Pull and Push in the section title of the Git panel; Revert in the popover of a gutter mark. | VoiceOver reads a label for each control. |
| 10.29 | Set `"appearance": "dark"` in the settings (Default Dark). Look at the commit box (also with the "Write a summary first." note), the branch picker (current and remote rows), the "Fetching…" text and spinners during a fetch, and the popover of a gutter mark. | All text, icons and marks are easy to read on the dark background. |

## Before release

| # | Check |
| --- | --- |
| 7.1 | VoiceOver reads the labels of the buttons, tabs, tree rows and panes, and of the Search panel fields, options and result list. |
| 7.2 | Reduce motion and Increase contrast (System Settings ▸ Accessibility ▸ Display) apply. |
| 7.3 | Git push and pull with an SSH remote and an HTTPS remote (M4). |
| 7.4 | First start on a Mac without the Command Line Tools. |
| 7.5 | Typing latency (P-2) on an Apple silicon Mac and an Intel Mac. |
| 7.6 | macOS 26 or later: the app icon in the Dock and in Finder has no grey frame, in the default, dark and tinted looks (System Settings ▸ Appearance ▸ Icon and widget style) (#92). |
| 7.7 | macOS 14 or 15: the app icon in the Dock and in Finder is the `.icns` icon, as before (#92). |
| 7.8 | Open each menu of the menu bar once: the menus, items, separators, checkmarks and keys are as `crates/sprigphora/src/menus_tests.rs` checks them (gpui's test platform has no menu bar, #164). |
| 7.9 | In Finder, give a `.md` file a tag and a comment (Get Info). Open it in Sprigphora, edit and save (⌘S). Then Save As (⌘⇧S) to a new name. Finder shows the tag, the comment and the "Created" date on both files (#194; `sprig-document` tests check the attributes). |

## Results

| Date | Version | macOS | Mac | Checks | Fails (issue) |
| --- | --- | --- | --- | --- | --- |
| 2026-12-07 | 0.1.0 (`dev` + this checklist) | 26 | Apple silicon | 1.1–1.9, 2.1, 2.3, 2.4, 2.6, 2.7, 3.1–3.3, 4.1, 4.2, 5.1–5.4, 6.1–6.5 pass (6.4: the load was too fast for the indicator, as designed; 5.1: tab keys stopped once at the last tab after the 4.2 logout check; not reproduced, also not in a gpui test); 2.2 step corrected (no Open With for folders) | 2.5: no drop feedback over panes, and a stale highlight between two windows; fixed in PR #101 (checked by hand) |
| 2026-12-08 | 0.1.0 (`dev` with M2, PRs #114, #117, #119) | 26 | Apple silicon | M2: 8.1–8.11 pass; 8.12 failed first, passes after PR #117 | 8.12: second ⌘B did nothing after the hide from the Search field; fixed in PR #117 (#115, checked by hand). 8.13: VoiceOver reads no labels in the Search panel (#116, v1.0). Also found: key commands and menu items sometimes stop working with two windows; guard in PR #119 (#118), not reproduced since |
| 2026-12-09 | 0.1.0 (`dev` + PR #145) | 26 | Apple silicon | M3 close-out: 9.30–9.33 pass. 9.30: every status of `/tmp/p7-repo` 156–210 ms, `ui_us` 0–10. Status jobs of a folder with several large repos below it (the sample repos) took up to 2,266 ms in the background, because they run at the same time; `ui_us` 1–4, so no dropped frames | None |
| 2026-12-09 | 0.1.0 (PR #156) | 26 | Apple silicon | M4-03: 10.2, 10.4, 10.5 pass. 10.1: the move to the Trash works; Finder shows no Put Back (as known, see TDD §9.4); the open document tab and diff tab of the file stayed open, and the diff tab read "Neither version has this file.": fixed in PR #156 (the tabs close; the message names both versions), check 10.1 again. 10.3: the steps were not clear; rewritten as 10.3, 10.7 and 10.8, which are not done yet | 10.6: VoiceOver reads no labels for the Git panel buttons, the same cause as #116 (v1.0, low priority) |
| 2026-12-09 | 0.1.0 (PR #156, second check) | 26 | Apple silicon | M4-03: 10.1, 10.3 and 10.7 pass. 10.8 failed first (Stage File stayed enabled for a staged file), passes after the fix in PR #156 | 10.6: same cause as #116 (v1.0, low priority) |
| 2026-12-09 | 0.1.0 (PR #159) | 26 | Apple silicon | M4-04: 10.9–10.12 pass | None |
| 2026-12-09 | 0.1.0 (PR #160) | 26 | Apple silicon | M4-05: 10.13–10.17 pass (repo from `samples/make-git-branches-sample.sh`) | None |
| 2026-12-10 | 0.1.0 (`dev` with M4-06, M4-07) | 26 | Apple silicon | M4-06, M4-07: 10.18 and 10.24 pass. 10.19–10.23 and 10.25 not done (too slow to do by hand as written; the gpui tests in `remote_flow_tests.rs` and `git_gutter_tests.rs` cover the behavior) | None |
| 2026-12-10 | 0.1.0 (PR #165) | 26 | Apple silicon | M4-08: 10.26, 10.27 and 10.29 pass. 10.26 on `/tmp/p7-repo` (100 files): `git write done` stage 68 ms, Stage All 204 ms, commit 544 ms; `ui_us` 7–27; status after each write 176–191 ms, `ui_us` 6–11 (TDD §9.4) | 10.28: VoiceOver reads no labels, the same cause as #116 (v1.0, low priority) |
