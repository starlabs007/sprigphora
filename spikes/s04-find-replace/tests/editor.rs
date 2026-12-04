//! Drive a real `EditorState` (code editor mode, Markdown) in the gpui test
//! context. Part 1 checks the built-in search API. Part 2 checks the plan
//! for our own find bar (own matcher + public editor API). Part 3 measures
//! a 1 MB file.
//!
//! Run with `cargo test --release -- --nocapture --test-threads 1` to see
//! the observations and numbers.

use std::{ops::Range, time::Instant};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div,
};
use gpui_base::input::{RangeDecoration, RangeDecorationStyle};
use gpui_component::input::{Editor, EditorState};
use s04_find_replace::find::{Matcher, Query, first_at_or_after, next_ix, prev_ix};

struct Harness(Entity<EditorState>, bool);

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // The `Editor` element pushes its `readonly` flag into the state on
        // every render, so read-only is set here, not on the state.
        div().size_full().child(Editor::new(&self.0).readonly(self.1).h_full())
    }
}

fn init(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
}

fn open<'a>(cx: &'a mut TestAppContext, text: &str) -> (Entity<EditorState>, &'a mut VisualTestContext) {
    open_with(cx, text, false)
}

fn open_with<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
    readonly: bool,
) -> (Entity<EditorState>, &'a mut VisualTestContext) {
    let text = text.to_string();
    let (harness, vcx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
                .default_value(text)
        });
        Harness(state, readonly)
    });
    let state = vcx.read(|cx| harness.read(cx).0.clone());
    vcx.update(|window, cx| state.update(cx, |s, cx| s.focus(window, cx)));
    vcx.run_until_parked();
    (state, vcx)
}

fn text(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.read(|cx| state.read(cx).text().to_string())
}

fn sel(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> Range<usize> {
    cx.read(|cx| state.read(cx).selected_range())
}

fn builtin_ranges(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> Vec<Range<usize>> {
    cx.read(|cx| state.read(cx).search_session().matcher.matched_ranges().to_vec())
}

fn builtin_label(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.read(|cx| state.read(cx).search_session().matcher.label())
}

fn set_query(state: &Entity<EditorState>, cx: &mut VisualTestContext, q: &str, case_insensitive: bool) {
    cx.update(|_, cx| state.update(cx, |s, cx| s.set_search_query(q, case_insensitive, cx)));
}

fn undo(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-z");
}

fn slices<'a>(t: &'a str, r: &[Range<usize>]) -> Vec<&'a str> {
    r.iter().map(|r| &t[r.clone()]).collect()
}

// ---------------------------------------------------------------------------
// Part 1: built-in search API (`set_search_query` and friends)
// ---------------------------------------------------------------------------

const DOC: &str = "Foo foo FOO food\nÄrger ärger\na.b axb\n";

#[gpui::test]
fn builtin_literal_and_ascii_case_only(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, DOC);

    set_query(&state, cx, "foo", true);
    let r = builtin_ranges(&state, cx);
    eprintln!("builtin 'foo' case-insensitive -> {:?}", slices(DOC, &r));
    assert_eq!(slices(DOC, &r), ["Foo", "foo", "FOO", "foo"]); // no whole word: "food" hits
    assert_eq!(builtin_label(&state, cx), "1/4");

    set_query(&state, cx, "foo", false);
    assert_eq!(slices(DOC, &builtin_ranges(&state, cx)), ["foo", "foo"]);

    // Case folding is ASCII only (`ascii_case_insensitive`).
    set_query(&state, cx, "ärger", true);
    let r = builtin_ranges(&state, cx);
    eprintln!("builtin 'ärger' case-insensitive -> {:?}", slices(DOC, &r));
    assert_eq!(slices(DOC, &r), ["ärger"]);

    // No regex: the query is literal text.
    set_query(&state, cx, "a.b", true);
    assert_eq!(slices(DOC, &builtin_ranges(&state, cx)), ["a.b"]);
    set_query(&state, cx, r"\w+", true);
    assert!(builtin_ranges(&state, cx).is_empty());

    // The panel is not open, but the session is active (matches highlight).
    let (open, active) = cx.read(|cx| {
        let s = state.read(cx).search_session();
        (s.open, s.is_active())
    });
    assert!(!open && active);
    cx.update(|_, cx| state.update(cx, |s, cx| s.close_search(cx)));
    assert!(!cx.read(|cx| state.read(cx).search_session().is_active()));
}

#[gpui::test]
fn builtin_next_previous_wrap(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, DOC);
    set_query(&state, cx, "foo", false);
    let next = |cx: &mut VisualTestContext| cx.update(|_, cx| state.update(cx, |s, cx| s.next_search_match(cx)));
    assert_eq!(next(cx), Some(12..15)); // current was 0 ("foo" at 4), next is "food"
    assert_eq!(next(cx), Some(4..7)); // wraps
    let prev = cx.update(|_, cx| state.update(cx, |s, cx| s.previous_search_match(cx)));
    assert_eq!(prev, Some(12..15));
    // Navigation does NOT move the selection; the caller must do it.
    eprintln!("selection after next/prev: {:?}", sel(&state, cx));
    assert_eq!(sel(&state, cx), 0..0);
}

#[gpui::test]
fn builtin_replace_one_and_all_are_one_undo_step(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, DOC);
    set_query(&state, cx, "foo", false);

    let ok = cx.update(|window, cx| state.update(cx, |s, cx| s.replace_current_search_match("BAR", window, cx)));
    assert!(ok);
    assert_eq!(text(&state, cx), DOC.replacen("foo", "BAR", 1));
    undo(cx);
    assert_eq!(text(&state, cx), DOC);

    set_query(&state, cx, "foo", true);
    let n = cx.update(|window, cx| state.update(cx, |s, cx| s.replace_all_search_matches("x", window, cx)));
    assert_eq!(n, 4);
    assert_eq!(text(&state, cx), "x x x xd\nÄrger ärger\na.b axb\n");
    eprintln!("builtin replace_all: selection after = {:?}", sel(&state, cx));
    undo(cx);
    assert_eq!(text(&state, cx), DOC, "one undo step restores all");
}

// ---------------------------------------------------------------------------
// Part 2: own find bar = own matcher + public editor API
// ---------------------------------------------------------------------------

fn snapshot(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    // The real app reads the `Document` rope snapshot (C-1). Same text.
    text(state, cx)
}

#[gpui::test]
fn own_bar_highlights_and_navigates(tcx: &mut TestAppContext) {
    init(tcx);
    let doc = "# Cat\ncat concat cat.\nCAT catty\n";
    let (state, cx) = open(tcx, doc);
    let m = Matcher::new(&Query::new("cat").word()).unwrap().unwrap();
    let t = snapshot(&state, cx);
    let ranges = m.find_all(&t);
    assert_eq!(slices(&t, &ranges), ["Cat", "cat", "cat", "CAT"]);

    // Highlight all matches: one range decoration collection (fill), and a
    // second one (frame) for the current match.
    let all: Vec<_> = ranges.iter().map(|r| RangeDecoration::new(r.clone()).with_style(RangeDecorationStyle::Fill)).collect();
    let (hl, cur) = cx.update(|_, cx| {
        state.update(cx, |s, cx| {
            let hl = s.create_range_decorations_collection(all, cx);
            let cur = s.create_range_decorations_collection(vec![], cx);
            (hl, cur)
        })
    });
    assert_eq!(cx.update(|_, cx| hl.get_ranges(cx)), ranges);

    // Next / previous: pick an index, select it (the editor scrolls to it),
    // move the frame.
    let mut ix = first_at_or_after(&ranges, 3).unwrap();
    for _ in 0..5 {
        ix = next_ix(ranges.len(), ix);
        let r = ranges[ix].clone();
        cx.update(|_, cx| {
            state.update(cx, |s, cx| s.set_selected_range(r.clone(), cx));
            cur.set(vec![RangeDecoration::new(r.clone())], cx);
        });
        assert_eq!(sel(&state, cx), r);
    }
    ix = prev_ix(ranges.len(), ix);
    assert_eq!(ranges[ix], 6..9);

    // Decorations follow edits without a re-scan: type at the start.
    cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(0..0, cx)));
    cx.simulate_input("xx");
    let moved: Vec<_> = ranges.iter().map(|r| r.start + 2..r.end + 2).collect();
    assert_eq!(cx.update(|_, cx| hl.get_ranges(cx)), moved);

    // Close: clear both.
    cx.update(|_, cx| {
        hl.clear(cx);
        cur.clear(cx);
    });
    assert!(cx.update(|_, cx| hl.get_ranges(cx)).is_empty());
}

#[gpui::test]
fn own_bar_replace_one_is_one_undo_step(tcx: &mut TestAppContext) {
    init(tcx);
    let doc = "see [a](x.md) and [b](y.md)\n";
    let (state, cx) = open(tcx, doc);
    let m = Matcher::new(&Query::new(r"\[(\w)\]\(([\w.]+)\)").regex()).unwrap().unwrap();
    let t = snapshot(&state, cx);
    let ranges = m.find_all(&t);
    let r = ranges[1].clone();
    let new = m.replacement_for(&t, &r, "<$2>");
    cx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_selected_range(r.clone(), cx);
            s.replace(new, window, cx);
        })
    });
    assert_eq!(text(&state, cx), "see [a](x.md) and <y.md>\n");
    undo(cx);
    assert_eq!(text(&state, cx), doc);
}

#[gpui::test]
fn own_bar_replace_all_is_one_undo_step(tcx: &mut TestAppContext) {
    init(tcx);
    let doc = "intro\nfoo 1\nbar\nfoo 2\nfoo 3\noutro\n";
    let (state, cx) = open(tcx, doc);
    let m = Matcher::new(&Query::new(r"foo (\d)").regex()).unwrap().unwrap();
    let t = snapshot(&state, cx);
    let ranges = m.find_all(&t);
    let (range, new) = m.replace_all_edit(&t, &ranges, "item-$1").unwrap();
    cx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_selected_range(range.clone(), cx);
            s.replace(new, window, cx);
        })
    });
    let want = "intro\nitem-1\nbar\nitem-2\nitem-3\noutro\n";
    assert_eq!(text(&state, cx), want);
    // Text before and after the covering range did not change.
    eprintln!("own replace_all: one edit over {range:?}, selection after = {:?}", sel(&state, cx));
    undo(cx);
    assert_eq!(text(&state, cx), doc, "one undo step restores all");
    cx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(text(&state, cx), want, "redo is one step too");
}

#[gpui::test]
fn own_bar_replace_all_with_multi_cursor(tcx: &mut TestAppContext) {
    // Alternative for literal replace-all: one selection per match, then one
    // `replace`. Works, but gives the same text to each match, so no `$1`.
    init(tcx);
    let doc = "a foo b foo c foo\n";
    let (state, cx) = open(tcx, doc);
    let m = Matcher::new(&Query::new("foo")).unwrap().unwrap();
    let ranges = m.find_all(doc);
    cx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_selected_range(ranges[0].clone(), cx);
            for r in &ranges[1..] {
                s.add_selection(r.clone(), cx);
            }
            s.replace("X", window, cx);
        })
    });
    assert_eq!(text(&state, cx), "a X b X c X\n");
    undo(cx);
    assert_eq!(text(&state, cx), doc, "one undo step restores all");
}

#[gpui::test]
fn readonly_editor_refuses_builtin_replace(tcx: &mut TestAppContext) {
    // Read-only documents (C-5, F-10): replace must do nothing.
    init(tcx);
    let (state, cx) = open_with(tcx, DOC, true);
    // `set_readonly` on the state alone is undone by the next render of
    // `Editor` (its own `readonly` defaults to false).
    let (editable, replaceable) = cx.read(|cx| (state.read(cx).is_editable(), state.read(cx).is_replaceable()));
    assert!(!editable && !replaceable);
    set_query(&state, cx, "foo", true);
    assert_eq!(builtin_ranges(&state, cx).len(), 4, "find still works");
    let n = cx.update(|window, cx| state.update(cx, |s, cx| s.replace_all_search_matches("x", window, cx)));
    assert_eq!(n, 0);
    assert_eq!(text(&state, cx), DOC);
    // Our own path uses `replace`, a programmatic API that lifts read-only
    // (`with_edits_allowed`). So our find bar must check read-only itself.
    cx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_selected_range(0..3, cx);
            s.replace("Z", window, cx);
        })
    });
    assert!(text(&state, cx).starts_with("Z foo"), "replace() ignores read-only");
}

// ---------------------------------------------------------------------------
// Part 3: speed on a 1 MB Markdown file
// ---------------------------------------------------------------------------

fn big_doc() -> String {
    let para = "## Section heading\n\nSome *emphasis* and **strong** text with a [link](http://example.com/foo) \
                and `code`. The quick brown fox jumps over the lazy dog. Ärger über Größe.\n\n- item foo\n- item bar\n\n";
    let mut s = String::with_capacity(1 << 20);
    while s.len() < 1 << 20 {
        s.push_str(para);
    }
    s
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

#[gpui::test]
fn speed_1mb(tcx: &mut TestAppContext) {
    init(tcx);
    let doc = big_doc();
    eprintln!("doc: {} bytes, {} lines", doc.len(), doc.lines().count());
    let (state, cx) = open(tcx, &doc);
    let rope = cx.read(|cx| state.read(cx).text().clone());

    // Own matcher on the rope snapshot (includes the rope -> String copy).
    for q in [
        Query::new("foo"),
        Query::new("foo").case(),
        Query::new("foo").word(),
        Query::new("größe"),
        Query::new(r"\[[^\]]*\]\([^)]*\)").regex(),
        Query::new(r"^#+ .*$").regex(),
        Query::new(r"\b\w+\b").regex(),
    ] {
        let m = Matcher::new(&q).unwrap().unwrap();
        let mut best = f64::MAX;
        let mut n = 0;
        for _ in 0..5 {
            let t = Instant::now();
            n = m.find_all_rope(&rope).len();
            best = best.min(ms(t));
        }
        eprintln!("own find {:<28} {:>7} matches {:>8.2} ms", format!("{q:?}").chars().take(28).collect::<String>(), n, best);
    }
    let t = Instant::now();
    let _ = rope.to_string();
    eprintln!("rope -> String copy alone: {:.2} ms", ms(t));

    // Built-in search: set query (scan) once.
    let t = Instant::now();
    set_query(&state, cx, "foo", true);
    let n = builtin_ranges(&state, cx).len();
    eprintln!("builtin set_search_query 'foo': {n} matches {:.2} ms", ms(t));

    // Typing while the built-in search is active re-scans the whole doc on
    // every edit. Compare one keystroke with search active vs closed.
    cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(10..10, cx)));
    let t = Instant::now();
    for _ in 0..20 {
        cx.simulate_input("z");
    }
    eprintln!("20 keystrokes, builtin search active: {:.2} ms/key", ms(t) / 20.0);
    cx.update(|_, cx| state.update(cx, |s, cx| s.close_search(cx)));
    let t = Instant::now();
    for _ in 0..20 {
        cx.simulate_input("z");
    }
    eprintln!("20 keystrokes, search closed:         {:.2} ms/key", ms(t) / 20.0);
    for _ in 0..40 {
        undo(cx);
    }
    assert_eq!(text(&state, cx), doc);

    // Own highlight of all matches: create the decoration collection.
    let m = Matcher::new(&Query::new("foo")).unwrap().unwrap();
    let ranges = m.find_all_rope(&rope);
    let t = Instant::now();
    let hl = cx.update(|_, cx| {
        state.update(cx, |s, cx| {
            s.create_range_decorations_collection(
                ranges.iter().map(|r| RangeDecoration::new(r.clone()).with_style(RangeDecorationStyle::Fill)).collect(),
                cx,
            )
        })
    });
    cx.run_until_parked();
    eprintln!("own highlight {} ranges (set + one frame): {:.2} ms", ranges.len(), ms(t));
    // One keystroke with that many decorations (they shift on every edit).
    cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(10..10, cx)));
    let t = Instant::now();
    for _ in 0..20 {
        cx.simulate_input("z");
    }
    eprintln!("20 keystrokes, {} decorations:       {:.2} ms/key", ranges.len(), ms(t) / 20.0);
    for _ in 0..20 {
        undo(cx);
    }
    cx.update(|_, cx| hl.clear(cx));
    assert_eq!(text(&state, cx), doc);

    // Own replace-all: one covering edit.
    let t = Instant::now();
    let tx = rope.to_string();
    let (range, new) = m.replace_all_edit(&tx, &ranges, "bazz").unwrap();
    let plan = ms(t);
    let t = Instant::now();
    cx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.set_selected_range(range.clone(), cx);
            s.replace(new, window, cx);
        })
    });
    cx.run_until_parked();
    eprintln!("own replace-all {} matches: build {:.2} ms, apply {:.2} ms", ranges.len(), plan, ms(t));
    let t = Instant::now();
    undo(cx);
    cx.run_until_parked();
    eprintln!("undo of replace-all: {:.2} ms", ms(t));
    assert_eq!(text(&state, cx), doc);

    // Built-in replace-all (whole-document replace) for comparison.
    set_query(&state, cx, "foo", false);
    let t = Instant::now();
    let n = cx.update(|window, cx| state.update(cx, |s, cx| s.replace_all_search_matches("bazz", window, cx)));
    cx.run_until_parked();
    eprintln!("builtin replace-all {n} matches: {:.2} ms", ms(t));
    let t = Instant::now();
    undo(cx);
    cx.run_until_parked();
    eprintln!("undo of builtin replace-all: {:.2} ms", ms(t));
    assert_eq!(text(&state, cx), doc);
}
