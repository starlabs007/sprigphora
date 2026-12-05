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
