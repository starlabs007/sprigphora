# Test fixtures

Test data. Nothing here is built into the app.

## `markdown/`

Input for `sprig-markdown` (issue #25). The files are our own text. Each
`*.md` file is a snapshot test in `crates/sprig-markdown/tests/snapshots.rs`;
together they hold every block kind and inline kind (a test checks this).
The benchmark (`crates/sprig-markdown/benches/parse.rs`) also uses them.

When you add a block or inline kind, add a fixture for it and review the new
snapshot.

The 11 GFM spec autolink examples are not here. They are in
`crates/sprig-markdown/tests/autolink_spec.rs`, with their attribution
(GFM spec, CC-BY-SA 4.0).

## `preview/`

The Read mode fixture (issue #26): `read-mode.md` has every block kind that
the preview renders, `other.md` is the target of its relative link, and
`images/sprig.png` is a small image that we made. The preview snapshot test
(`crates/sprig-ui/tests/preview_snapshot.rs`), the gpui flow tests and the
screenshot tests use them.

## `golden/`

Golden images of the screenshot tests (TDD §13.5). Run the tests with
`SPRIG_UPDATE_GOLDEN=1` to write new ones, and review them in the PR.

## `roundtrip/`

The F-11 round-trip corpus (issue #46, TDD §13.3). Each file must load and
save back to the same bytes: LF, CRLF, BOM, no final newline, trailing
spaces, tabs, unaligned tables, mixed list markers, NFD Unicode, very long
lines, an empty file. The files in `read-only/` (mixed line endings,
Latin-1) must open read-only and never save. Tests:
`crates/sprig-document/tests/f11.rs`.

The bytes matter: `.gitattributes` marks the folder `-text`, so git does not
change the line endings. Edit these files only with a tool that keeps the
bytes, and add a file for each new case.

## `highlight/`

Input for `sprig-highlight` (issue #49). `all-tokens.md` has every
Markdown source token (`MdToken`): a test checks this, and its token runs
are an `insta` snapshot in `crates/sprig-highlight/tests/tokens.rs`.

## `git/`

Saved output of `git status --porcelain=v2 --branch -z
--untracked-files=all` for the status parser snapshot tests (issue #121,
TDD §13.4): `<scenario>.<git version>.z`. The scenarios are `full` (a merge
with conflicts, an upstream ahead and behind, staged and unstaged changes,
a rename, a type change, a changed submodule, untracked files with spaces
and non-ASCII names) and `initial` (no commit yet).

Make them with `scripts/git-status-fixtures.sh <git>` for each git in
`FIXTURE_GITS` (`crates/sprig-git/tests/status_fixtures.rs`): git 2.30.0
(the oldest supported), Homebrew 2.43.0, Apple git 2.54.0 (Xcode) and git
2.56.1 (the latest on 2026-12-08). 2.30.0 and 2.56.1 were built from
source; on a Mac with MacPorts in `/opt/local`, add `NO_DARWIN_PORTS=1
NO_FINK=1` to `make`. The repositories have a fixed author, time and
content, so all gits give the same bytes.
