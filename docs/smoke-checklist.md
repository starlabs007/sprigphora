# Manual smoke checklist

Checks that the automated tests cannot do (TDD §13.7): real FSEvents from
other apps, Finder and Dock, real keyboards and system settings. Do the
"M1", "M2", "M3" and "M4" parts at the end of their milestone and before each
release. Do the "Before release" part before each release.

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

| # | Step | Expected |
| --- | --- | --- |
| 1.1 | In Finder, make a new file in the workspace folder. | The tree shows the file. |
| 1.2 | In Finder, rename an open file. | The tree shows the new name. The tab keeps the old name, struck through, and the "deleted on disk" bar shows (TDD §8.3 step 6). |
| 1.3 | In Finder, move a file to a subfolder. | The tree shows the file in the subfolder. |
| 1.4 | In Finder, move an open file to the Trash. | The tab shows that the file is deleted. ⌘S writes the file again. |
| 1.5 | Open a file with no changes. Change and save it in another editor (TextEdit or VS Code). | The tab reloads. The cursor stays on its line. |
| 1.6 | Type in a file (do not save). Change and save it in another editor. | A bar shows above the editor. Reload (then Discard) takes the other text. Keep Mine keeps your text, and ⌘S writes it with no alert. |
| 1.7 | Open a file with no changes. Run `git checkout` of the other branch. | The tab reloads with the text of the other branch. |
| 1.8 | Type in a file (do not save). Run `git checkout` of the other branch. | The bar shows. Your text stays until you choose. |
| 1.9 | `touch` an open file. | Nothing changes. No bar shows. |

### Open files (F-1, F-2)

| # | Step | Expected |
| --- | --- | --- |
| 2.1 | In Finder, right-click a `.md` file, select Open With ▸ Sprigphora. | The file opens as a tab. |
| 2.2 | In Finder, drop a folder on the Sprigphora app icon. (Finder has no Open With for folders, TDD §12.5.) | The folder opens as a workspace in a window, with the sidebar. |
| 2.3 | Make Sprigphora the default app for `.md`. Double-click a `.md` file. | The file opens as a tab. |
| 2.4 | Drop a file on the Dock icon. Then drop a folder. | The file opens as a tab. The folder opens as a workspace. |
| 2.5 | Drop a file and a folder on an open window. | The file opens as a tab in that window. The folder opens as a workspace. |
| 2.6 | `open -a Sprigphora file.md`, then `open -a Sprigphora folder`. | As 2.1 and 2.2. |
| 2.7 | With the app closed, start the binary with a folder and a file in it as arguments. | One window with the folder; the file is a tab in it. |

### Session and recent items (F-9, F-7)

| # | Step | Expected |
| --- | --- | --- |
| 3.1 | Open a workspace and some tabs in different modes. Quit with ⌘Q. Start the app. | The same windows, tabs, modes and cursors. Note: the cursor stops blinking 5 s after the last key or click and stays visible (C-12, idle CPU); this is not a bug. |
| 3.2 | File ▸ Open Recent: open a file and a workspace. Then Clear Menu. | They open. The list is empty after Clear Menu. |
| 3.3 | Put a window in full screen (⌃⌘F). Quit. Start the app. | The window opens in full screen. |

### Unsaved changes (F-6)

| # | Step | Expected |
| --- | --- | --- |
| 4.1 | Type in two tabs. Quit from the Dock (right-click ▸ Quit). | The dialog shows. Cancel stops the quit. |
| 4.2 | Type in a tab. Log out of macOS. | The dialog shows. Cancel stops the logout (macOS tells you). |

### Keys on a real keyboard

| # | Step | Expected |
| --- | --- | --- |
| 5.1 | ⌘⇧] and ⌘⇧[, ⌃Tab and ⌃⇧Tab. | Next and previous tab. |
| 5.2 | ⌘+, ⌘-, ⌘0. | Zoom in, zoom out, actual size. |
| 5.3 | Format keys: ⌘⇧8 (bullet list), ⌘⇧7 (numbered list), ⌘⇧9 (task list), ⌘⇧. (quote), ⌥⌘1 (heading 1), ⌥⌘0 (remove heading). | Each changes the selected lines. |
| 5.4 | ⌘F, ⌘G, ⌘⇧G, ⌥⌘F, Esc. | The find bar finds, goes to next and previous, shows replace, closes. |

### Things to look at

| # | Step | Expected |
| --- | --- | --- |
| 6.1 | Put the pointer on a tab. | The close button and the tooltip with the path show. |
| 6.2 | View ▸ Scroll Sync. | The menu checkmark follows the state. |
| 6.3 | Open a file with a code block in Read mode. Put the pointer on the block. | The language label shows. The copy button shows on hover, and it puts the code on the clipboard. |
| 6.4 | Open a 10 MB file. | The file opens in Source mode with the large-file notice. The loading indicator shows only for a load over 150 ms (a 10 MB file loads in about 90 ms on Apple silicon, so it can be too fast to see; a gpui test covers the indicator). |
| 6.5 | Open a file with remote images (needs the internet). | Placeholders, then the images. |
| 6.6 | With a file open, click other files in the tree that are not open yet: small ones, and one over 1 MB. Do it in Read mode and in Split mode. | The status bar changes once for each file, with no empty or partial frame before. No "0 words" shows for the large file. |

## M2

### Search panel (S-1 to S-3)

| # | Step | Expected |
| --- | --- | --- |
| 8.1 | Open a large repo (for example this repo with `target/`). Press ⌘⇧F and type a common word. | The first results show at once; the list grows with no jump and does not scroll by itself. `target/` is not searched. |
| 8.2 | Select a word in the editor, press ⌘⇧F. | The word is in the field and the search runs. |
| 8.3 | Put the pointer on the option buttons and the "…" button. | The tooltips show. |
| 8.4 | Type in a file (do not save), then search a word that you typed. | The unsaved text is found. |
| 8.5 | Click a result with the trackpad: once for a tab in Read mode, once for a tab in Split mode, once for a file with no tab. | The tab keeps its mode. In Split, the find bar shows the query, all matches are marked, and the clicked match has the stronger mark and is selected; the focus is in the editor. In Read mode no bar shows. The preview shows the block of the match at the top. A file with no tab opens in a new tab. |
| 8.6 | After 8.5, press ⌘G. | The next match in the same file is selected. |
| 8.7 | With results in the list, change a file with matches in another editor and save it; then delete a file with matches in Finder. | Only the group of that file changes; the deleted file's group goes. The counts in the summary line follow. |
| 8.8 | Hide the sidebar (⌘B), change a file with matches in another editor, then show the sidebar. | The results update when the panel shows. |
| 8.9 | Open a real repo with a `.gitignore` that ignores `node_modules/`, after `npm install` (or another package install that fills `node_modules/`). Search a word that is also in `node_modules/`. | No result is in `node_modules/` or in another ignored folder. The first results show at once. |
| 8.10 | Start a search for a common word in a repo with two branches that change many files. While the results come in, run `git checkout` of the other branch in Terminal. | The search ends or starts again with no error. After it ends, the results agree with the files of the new branch (check two files by hand). |

### Keys on a real keyboard (M2)

| # | Step | Expected |
| --- | --- | --- |
| 8.11 | ⌘⇧F with the focus in the editor, in the file tree, and in the Search panel list. | The sidebar shows the Search panel and the query field has the focus with its text selected. |
| 8.12 | Put the focus in the Search field and press ⌘B two times. | The first ⌘B hides the sidebar, the second shows it again. |

### Accessibility (M2)

| # | Step | Expected |
| --- | --- | --- |
| 8.13 | With VoiceOver on, move to the Search panel: the query field, the Case, Whole word and Regex options, the "…" filter toggle, the include and exclude fields, and the result list. | VoiceOver reads a label for each. Write in the note whether it also reads the on or off state of the options (the code sets only the label). |

## M3

### Git status in the window (G-1 to G-3, #123)

| # | Step | Expected |
| --- | --- | --- |
| 9.1 | Open a repo with a modified file, a staged new file and an untracked file in a subfolder. | Each file has its letter (`M`, `A`, `U`) at the right of its row and its name in the same color. The subfolder has a dot. The status bar shows the branch. |
| 9.2 | In Terminal, run `git add` on the modified file, then `git commit`. | Within a moment the badge changes, then goes; the folder dot goes when no changed file is left below it. With an upstream, the status bar shows `↑1`. |
| 9.3 | In Terminal, `git checkout` another branch, then `git checkout --detach`. | The status bar shows the new branch, then a short commit id. |
| 9.4 | Edit a tracked file in Sprigphora and save it (⌘S). | The file gets `M`. |
| 9.5 | Change a file in another app while Sprigphora is in the back, then click the Sprigphora window. | The badge shows. |
| 9.6 | Open a file of another repo from Finder (outside the workspace). | The status bar shows that repo's branch while its tab is active. |
| 9.7 | Open a folder that is not in a repo. | No badges, no branch. |
| 9.8 | Open a folder that is not a repo but has a repo in a subfolder (for example the folder above this repo). Open a file in the repo. | The files in the repo have badges and the subfolder of the repo has a dot. The status bar shows the branch of the repo. |
| 9.9 | Open a large repo (for example this repo with `target/`), then run `cargo build` in Terminal. | Typing and scrolling stay smooth. |
| 9.27 | Start the app with `SPRIG_LOG=sprig_ui::git_store=debug` and open this repo. In Terminal, run `cargo clean -p sprigphora`, then `cargo build`. Then edit a tracked file in another app and save it. Look at `$HOME/Library/Logs/Sprigphora/sprigphora.log` (`tail -f`). | No `git status` line comes while the clean and the build run (they write only in the ignored `target/`). After the save, one `git status` line comes (#132). |

### Git panel (G-2, #124)

| # | Step | Expected |
| --- | --- | --- |
| 9.10 | In a repo with a conflict, a staged file that is changed again, a deleted file and an untracked file, press ⌃⇧G. | The sidebar shows the Git panel; the list has the focus. The section shows the repo name and branch. Groups Merge Conflicts, Staged Changes, Changes, Untracked, each with a count; the staged file is in Staged Changes and in Changes. Names have the badge color; the letters are at the right edge. |
| 9.11 | Press ↓ ↑, then ← two times, then →. | The selection moves; ← goes to the section title, then collapses it; → expands it. |
| 9.12 | Click a file row; then hover another row and click its file button. | The row opens a diff tab; the file button opens the file in a tab. The deleted file opens a diff with an empty right side. |
| 9.13 | Select a row, then run `git add` on another file in Terminal. | The list changes within a moment; the selected row stays selected. |
| 9.14 | Set `"git": {"path": "/nope"}` in the settings. | The panel shows "Git features are off." with the reason and an Open Settings button. Remove the setting: the list comes back. |
| 9.15 | Open a folder that is not in a repo and show the Git panel. | "No git repository." |
| 9.16 | Scroll the Git panel of a repo with many changes, quit, start again. | The Git panel shows, at the same scroll place. |
| 9.17 | With VoiceOver on, move to the Git panel list. | VoiceOver reads "Changed files". |

### Gutter marks (G-4, #125)

| # | Step | Expected |
| --- | --- | --- |
| 9.18 | Open a tracked file with changes in a split mode. | Added lines have a green bar, changed lines a blue bar, and removed lines a red mark between two lines, before the line numbers. The scrollbar has marks at the same places. |
| 9.19 | Type a new line, wait. | The marks move with the text at once; within a moment the new line gets its mark. |
| 9.20 | Save, then run `git add` on the file in Terminal. | The marks go; the text does not move left. |
| 9.21 | Open an untracked file, and a file of a folder that is not a repo, in a split mode. | No strip and no marks. |
| 9.22 | Open a tracked 5 MB file with many changes; type at the top. | Typing is as smooth as with no changes. |

### Diff view (G-7, G-8, G-10, #126)

Real git, real menus and a real display only: the rest of the diff view is in `sprigphora/src/diff_view_tests.rs` and the diff goldens.

| # | Step | Expected |
| --- | --- | --- |
| 9.23 | In a real repo, change a tracked file and stage a part of it (`git add -p`). In the Git panel, click the file in Staged Changes, then in Changes. Then run `git add` on the file in Terminal. | Two diff tabs, "staged" and "unstaged", with the real git versions. After `git add`, within a moment the "unstaged" tab shows "No changes." and the "staged" tab shows all changes. |
| 9.24 | With a diff tab active, use View ▸ Toggle Diff Layout; with a document tab active, use Git ▸ Compare with HEAD. | The menu item shows ⌘E and toggles the layout; Compare with HEAD opens a "HEAD" diff tab. In a document tab View ▸ Toggle Diff Layout is disabled. |
| 9.25 | Turn on View ▸ Show Frame Rate. Open the diff of a tracked 5 MB file with many changes. Scroll fast up and down, and left and right with a trackpad. Stop, and wait 2 s. | The scroll is smooth (no visible frame drops). While it scrolls, the counter in the status bar shows about the refresh rate of the display (for example "120 fps") and a slowest frame under its frame budget (8.3 ms at 120 Hz). After the stop it shows "0 fps" (P-4, P-8). |
| 9.26 | Add a long line of Chinese or Japanese text to a tracked file; open its diff and scroll to the right end. | While it scrolls, a horizontal scrollbar shows at the bottom. The scroll stops when the end of the line reaches the right edge. |
| 9.28 | In a folder that is not a git repo, type in a file (do not save). Change and save it in another editor. Click Compare in the bar. Change the file in the other editor again, then type more in the tab. Then click Reload (Discard). | A "disk" diff tab opens: Disk (left) and Editor (right). The bar stays in the document tab. The diff follows the second change and your typing. After Reload the diff tab shows "No changes." (F-5, #127). |
| 9.29 | Type in a file (do not save). In another editor, save the file with CRLF line endings. Click Compare in the bar. | A warning line under the diff header says that the line endings differ (On disk: CRLF; In the editor: LF) (#127). |

### M3 close-out (P-7, P-8, #128)

| # | Step | Expected |
| --- | --- | --- |
| 9.30 | Make the P-7 repo: `scripts/make-p7-repo.sh /tmp/p7-repo 100`. Start the app with a scratch `HOME` (see "How to run the checks"), turn on View ▸ Show Frame Rate, open `/tmp/p7-repo` and show the Git panel (⌃⇧G). In Terminal, run `touch /tmp/p7-repo/d1/f1.md` five times, a few seconds apart, and click the window after each one. Look at `$HOME/Library/Logs/Sprigphora/sprigphora.log`. | Badges and the Git panel show 100 changed files. Each refresh writes a `git status done ms=` line; `ms` is under 1,000 and `ui_us` under 2,000. While a refresh runs, scrolling the tree and typing stay smooth: the counter shows no slow frame over the frame budget (P-7). |
| 9.31 | After 9.30, stop all input and wait 10 s. | The counter shows "0 fps": no redraw when the status did not change (P-8). |
| 9.32 | Open a repo with a submodule that has a change (for example add a line to a file in the submodule). | The submodule folder has a dot and its own files have badges. The Git panel shows the submodule as its own section. |
| 9.33 | Set `"appearance": "dark"` in the settings (Default Dark). Look at the badges, the Git panel, the gutter marks and a diff tab (both layouts). | All letters, marks and diff colors are easy to read on the dark background. |

## M4

### Stage, unstage and discard (G-12, G-14, #148)

Real git, the real Trash, real alerts and VoiceOver only: the rest is in `sprigphora/src/git_write_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 10.1 | In a real repo, make an untracked file `scratch.md`. Open it in a tab, and click its row in the Git panel to open its diff tab. In the Git panel, move the pointer over its row and click Move to Trash (trash icon). Read the alert, then click Move to Trash. Open the Trash in Finder. | The alert reads "Move “scratch.md” to the Trash?" and "Git does not track this file.". macOS does not ask to let the app control Finder. The file is in the Finder Trash, and its row leaves the panel. The document tab and the diff tab of `scratch.md` close. |
| 10.2 | Change a tracked file and save it. Open it in the app and type some text (do not save). In the Git panel, click Discard Changes (undo icon) on its Changes row. Click Cancel, then do it again and click Discard Changes. | Cancel changes nothing. After Discard Changes the file on disk has its staged (index) text again (check with `git diff` in Terminal). The tab keeps the text that you typed and shows the disk bar (F-5). |
| 10.3 | Look at the menu bar, then open the Git menu. Then open the View menu and the File menu. | The Git menu is between View and Window. It has Git Panel (⌃⇧G), Compare with HEAD, a separator, Stage File, Unstage File and Discard Changes…. View and File have no Git Panel item and no Compare with HEAD item. |
| 10.4 | Change two tracked files. On the Changes group title, click Discard All. Click Cancel. | The alert lists the two paths and says that this cannot be undone. Cancel changes nothing. |
| 10.5 | In Terminal, run `touch .git/index.lock` in the repo. Stage a file in the Git panel. Then remove the lock file and stage it again. | An alert "Could not stage the changes." with the lock hint and git's text, which names the lock file. The second stage works. |
| 10.6 | With VoiceOver on, move to a selected row of each group and to each group title, and to the row buttons. | VoiceOver reads a label for each button: Stage, Unstage, Discard Changes, Move to Trash, Stage (Mark Resolved), Stage All, Unstage All, Discard All, Move All to Trash, Open File. |
| 10.7 | Change a tracked file `a.md` and save it. Press ⌃⇧G to show the Git panel; the list has focus. Press ↓ until the `a.md` row under Changes is selected, then press Space. Press ↓ or ↑ until the `a.md` row under Staged Changes is selected, then press Space. After each Space, run `git status` in Terminal. | The first Space moves `a.md` to Staged Changes, and the second moves it back to Changes. The row can be dim for a moment until the panel shows the new state. `git status` agrees each time. The file on disk does not change. |
| 10.8 | Open the changed `a.md` in a tab and click in its text. Open the Git menu. Use Git ▸ Stage File. Open the Git menu again, then use Git ▸ Unstage File. After each item, look at the Git panel and run `git status` in Terminal. | Before the stage, Stage File and Discard Changes… are enabled and Unstage File is disabled. Stage File moves `a.md` to Staged Changes; then only Unstage File is enabled. Unstage File moves it back to Changes. `git status` agrees each time. The tab keeps its text. |

### Commit and amend (G-15, #149)

Real git, hooks, signing, real keys and the real menu bar only: the rest is in `sprigphora/src/commit_flow_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 10.9 | In a real repo, add `.git/hooks/pre-commit` with the text `#!/bin/sh` and `echo "hook says no" >&2; sleep 3; exit 1`, and run `chmod +x` on it. Stage a file. Type a summary and press ⌘⏎. Then remove the hook and press ⌘⏎ again. | While the hook runs (3 s), the button says "Committing…" and the fields do not take typing. Then an alert "Could not commit." with the hook hint and "hook says no"; the fields keep the message. After the hook is gone, the commit works and the fields clear. `git log -1` shows the message. |
| 10.10 | In a repo where commits are signed (`commit.gpgsign = true` and a key), stage a file and commit from the box. Then set `user.signingkey` to a key that does not exist, and commit again. | The first commit works and `git log --show-signature -1` shows a good signature. The second shows an alert "Could not commit." with git's signing error; the fields keep the message. |
| 10.11 | Type a summary and a description in the box (do not commit). Quit the app (⌘Q) and start it again. Open the Git panel. | The fields show the same summary and description. "Amend last commit" is off. |
| 10.12 | Open the Git menu. Use Git ▸ Amend Last Commit, then open the Git menu again. Use Git ▸ Amend Last Commit again. | Commit and Amend Last Commit are after Discard Changes…, after a separator. The first use shows the Git panel, checks "Amend last commit", puts the last commit's message in the fields and the focus in Summary; the menu item has a checkmark. The second use takes the checkmark away and gives the draft back. |

### Branches (G-16, #150)

Real git, real keys, the real menu bar and remotes only: the rest is in `sprigphora/src/branch_flow_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 10.13 | Open the Git menu. Press Esc, then press ⌃⇧B. | Switch Branch… (⌃⇧B) is the last item, after a separator. ⌃⇧B shows the branch picker under the title bar with the focus in its field; the current branch is the first row with "current" and a checkmark. |
| 10.14 | In a real repo with a second branch `other` whose version of `a.md` is different, open `a.md` and `b.md` in tabs; type some text in `b.md` (do not save). Click the branch in the status bar and choose `other`. Look at the status bar, the Git panel and the two tabs. | The status bar and the Git panel show `other`. The `a.md` tab shows the text of `other`. The `b.md` tab keeps your text and shows the disk bar if `other` changed `b.md`. `git status` in Terminal shows no change that the app made. |
| 10.15 | Change and save `a.md` (do not commit). Switch to the other branch. | An alert "Could not switch the branch." with "Commit or discard them first." and git's text that names `a.md`. The status bar still shows the old branch. |
| 10.16 | In the picker, type `try-it` and press ⏎. Make a commit on `try-it`, then switch back to the first branch. In the picker, select `try-it` and click its trash button; click Delete. | ⏎ creates `try-it` and switches to it. The delete shows "Delete the branch “try-it”?", then a second alert "The branch “try-it” is not merged." with git's text; Delete Anyway deletes it, and the picker stays open without `try-it`. `git branch` in Terminal agrees. |
| 10.17 | In a clone with a remote branch that has no local branch (for example `origin/feature`), open the picker and choose it. Run `git branch -vv` in Terminal. | The remote row has a cloud icon and "remote". After the switch, a local `feature` branch tracks `origin/feature`, and its remote row is no longer in the picker. |

### Fetch, pull and push (G-17, G-18, #151)

Real remotes, real credentials and the real menu bar only: the rest is in `sprigphora/src/remote_flow_tests.rs`.

| # | Step | Expected |
| --- | --- | --- |
| 10.18 | In a clone with an SSH remote (key in the SSH agent), open the Git menu. Use Git ▸ Fetch. Then click the ↑↓ item after the branch in the status bar and choose Pull. Make a commit, then move the pointer over the section title in the Git panel and click Push (arrow up). | Fetch, Pull, Push and Abort Merge… are the last items of the Git menu, after a separator; Abort Merge… is disabled. The ↑↓ menu opens above the item with Fetch, Pull and Push. Each command shows a spinner and "Fetching…", "Pulling…" or "Pushing…" (with a percent when git sends one) in the status bar and a spinner in the section title, then the status bar shows the new ↑ ↓ counts. `git log origin/main -1` in Terminal shows the pushed commit. |
| 10.19 | Do 10.18 again in a clone with an HTTPS remote whose credentials are in the macOS Keychain (`credential.helper osxkeychain`). | The three commands work. No password prompt shows. |
| 10.20 | In Keychain Access, change the password of that HTTPS remote to a wrong one. Use Git ▸ Fetch. Then put the right password back. | An alert "Could not fetch." with the credentials hint and git's text. No password prompt shows. |
| 10.21 | In a clone with an SSH remote on a host that is not in `~/.ssh/known_hosts` (or remove its line), use Git ▸ Fetch. | An alert "Could not fetch." with the hint to connect once in Terminal and git's text. |
| 10.22 | In a test repo, add a large remote and make `git fetch` use it: `git remote add big https://github.com/torvalds/linux.git` and `git config branch.main.remote big`. Use Git ▸ Fetch. While "Fetching…" shows, click the status bar item. Look at Activity Monitor for `git` and `ssh` processes. Then run `git config branch.main.remote origin` and `git remote remove big`. | The text changes to "Stopping…", then the item shows ↑↓ again, with no alert. No `git` process of the app is left. Git ▸ Fetch works again. |
| 10.23 | Make a commit that changes line 1 of `a.md`; have a second clone push a commit that changes the same line. Set `git config pull.rebase false` and use Git ▸ Pull. Click OK, then click Abort in the bar; click Cancel; open the Git menu; click Abort again, then Abort Merge. Then do it again with `pull.rebase true`, and use Git ▸ Abort Merge… in place of the bar button. | An alert "Could not pull." with the conflicts hint. The Git panel shows a bar "Merge in progress" (then "Rebase in progress") with the repository name, "Resolve the conflicts, then finish in Terminal." and Abort; `a.md` is in Merge Conflicts. Cancel changes nothing. Git ▸ Abort Merge… is enabled. Abort Merge (Abort Rebase) ends it: the bar goes, `git status` in Terminal shows no merge (rebase), and `git log -1` shows your commit. |
| 10.24 | Turn on View ▸ Show Frame Rate. Push a commit from the app, then stop all input and wait 10 s. | The spinner goes when the push ends. The counter shows "0 fps", and Activity Monitor shows about 0 % CPU for the app (P-8). |

### Revert a hunk (G-14, #152)

| # | Step | Expected |
| --- | --- | --- |
| 10.25 | In a test repo, open a tracked file in a split mode. Change one line, add a line and remove a line. Wait for the marks. Click the mark of the changed line. Press Esc, then click the line number of the changed line. Then click the line number of a line with no mark. | Each click on the marked line opens a popover at the click with the old line (no colors) and Revert. The click on a line with no mark opens no popover. |
| 10.26 | Click Revert. Then press ⌘Z. | The line has its old text; the tab shows unsaved changes; the file on disk did not change (`git diff` in Terminal still shows the change). ⌘Z gives the changed line back. |
| 10.27 | Put the cursor on the added line and use Edit ▸ Revert Hunk at Cursor. Then put the cursor on the line below the removed line and do it again. Press ⌘S. | The added line goes; the removed line comes back. After ⌘S, `git diff` shows only the changed line. |
| 10.28 | Open the popover of a mark, then press Esc. Open it again and click in the text. Open it again and scroll. | Each time the popover closes and the text does not change. |
| 10.29 | In a file with CRLF line endings (`printf 'a\r\nb\r\n' > crlf.md`, commit it), change line 2, revert it from the popover and press ⌘S. | `git diff crlf.md` shows no change; `file crlf.md` says "with CRLF line terminators". |

## Before release

| # | Check |
| --- | --- |
| 7.1 | VoiceOver reads the labels of the buttons, tabs, tree rows and panes, and of the Search panel fields, options and result list. |
| 7.2 | Reduce motion and Increase contrast (System Settings ▸ Accessibility ▸ Display) apply. |
| 7.3 | Git push and pull with an SSH remote and an HTTPS remote (M4). |
| 7.4 | First start on a Mac without the Command Line Tools. |
| 7.5 | Typing latency (P-2) on an Apple silicon Mac and an Intel Mac. |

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
