//! Drive a real `EditorState` (code editor, line numbers, soft wrap) in the
//! gpui test context with git gutter marks. Run with
//! `cargo test --release -- --nocapture --test-threads 1` to see the timings.

use std::{ops::Range, time::Instant};

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use gpui_base::input::{GutterDecorationCollection, OverviewRulerDecorationCollection};
use gpui_component::input::{Editor, EditorState};
use s03_gutter::{MarkColors, diff_marks, line_starts, to_gutter, to_overview, to_overview_bucketed};

struct Harness(Entity<EditorState>);

impl Render for Harness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(Editor::new(&self.0).h_full())
    }
}

struct Open<'a> {
    state: Entity<EditorState>,
    gutter: GutterDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    cx: &'a mut VisualTestContext,
}

fn open<'a>(cx: &'a mut TestAppContext, text: &str) -> Open<'a> {
    cx.update(gpui_component::init);
    let text = text.to_string();
    let (harness, vcx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
                .soft_wrap(true)
                .default_value(text)
        });
        Harness(state)
    });
    vcx.simulate_resize(size(px(600.), px(800.)));
    let state = vcx.read(|cx| harness.read(cx).0.clone());
    let (gutter, ruler) = vcx.update(|window, cx| {
        state.update(cx, |s, cx| {
            s.focus(window, cx);
            (
                s.create_gutter_decorations_collection(Vec::new(), cx),
                s.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        })
    });
    vcx.run_until_parked();
    Open {
        state,
        gutter,
        ruler,
        cx: vcx,
    }
}

impl Open<'_> {
    fn text(&mut self) -> String {
        self.cx.read(|cx| self.state.read(cx).text().to_string())
    }

    /// What the background job does after the debounce: diff, then one
    /// `set` per collection.
    fn rediff(&mut self, base: &str) {
        let buf = self.text();
        let marks = diff_marks(base, &buf);
        let colors = MarkColors::default();
        let r = ruler_marks(&buf, &marks, &colors);
        let g = to_gutter(&buf, &marks, &colors);
        self.cx.update(|_, cx| {
            self.gutter.set(g, cx);
            self.ruler.set(r, cx);
        });
    }

    fn ranges(&mut self) -> Vec<Range<usize>> {
        self.cx.read(|cx| self.gutter.get_ranges(cx))
    }

    /// The marks as line ranges of the current text, as the editor paints
    /// them: a non-empty range marks every line it touches, an empty range
    /// is a boundary above the line at its offset.
    fn mark_lines(&mut self) -> Vec<Range<usize>> {
        let text = self.text();
        let starts = line_starts(&text);
        let line_of = |off: usize| starts.partition_point(|&s| s <= off).saturating_sub(1);
        self.ranges()
            .into_iter()
            .map(|r| {
                if r.is_empty() {
                    let l = starts.partition_point(|&s| s < r.start);
                    l..l
                } else {
                    line_of(r.start)..line_of(r.end - 1) + 1
                }
            })
            .collect()
    }

    fn put(&mut self, range: Range<usize>) {
        self.cx
            .update(|_, cx| self.state.update(cx, |s, cx| s.set_selected_range(range, cx)));
    }

    fn draw(&mut self) {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
}

/// Ruler marks: bucketed (default), or one per mark with `UNBUCKETED=1`.
fn ruler_marks(
    buf: &str,
    marks: &[s03_gutter::Mark],
    colors: &MarkColors,
) -> Vec<gpui_base::input::OverviewRulerDecoration> {
    if std::env::var("UNBUCKETED").is_ok() {
        to_overview(buf, marks, colors)
    } else {
        to_overview_bucketed(buf, marks, colors, 400)
    }
}

const BASE: &str = "# Title\nb\nc\nd\ne\n";
// b -> X (modified), new1+new2 added after c, e deleted at the end.
const BUF: &str = "# Title\nX\nc\nnew1\nnew2\nd\n";

#[gpui::test]
fn marks_land_on_lines(cx: &mut TestAppContext) {
    let mut o = open(cx, BUF);
    o.rediff(BASE);
    o.draw();
    assert_eq!(o.ranges(), vec![8..10, 12..22, 24..24]);
    assert_eq!(o.mark_lines(), vec![1..2, 3..5, 6..6]);
}

#[gpui::test]
fn marks_follow_edits_until_next_diff(cx: &mut TestAppContext) {
    let mut o = open(cx, BUF);
    o.rediff(BASE);

    // Enter at the top: every mark moves down one line.
    o.put(0..0);
    o.cx.simulate_keystrokes("enter");
    o.draw();
    eprintln!("after enter at top: {:?}", o.mark_lines());
    assert_eq!(o.mark_lines(), vec![2..3, 4..6, 7..7]);

    // Type at the start of the modified line "X": insert at a range edge
    // does not grow the range, but the line is still marked.
    let x = o.text().find("X\n").unwrap();
    o.put(x..x);
    o.cx.simulate_input("zz");
    o.draw();
    eprintln!("after typing at line start: ranges {:?} lines {:?}", o.ranges(), o.mark_lines());
    assert_eq!(o.mark_lines(), vec![2..3, 4..6, 7..7]);

    // Delete both added lines: the range becomes a boundary (deleted mark).
    let t = o.text();
    let a = t.find("new1").unwrap();
    let b = t.find("d\n").unwrap();
    o.put(a..b);
    o.cx.simulate_keystrokes("backspace");
    o.draw();
    eprintln!("after deleting added lines: ranges {:?} lines {:?}", o.ranges(), o.mark_lines());
    assert_eq!(o.mark_lines(), vec![2..3, 4..4, 5..5]);

    // Undo: the text comes back, the mark stays a boundary until the next
    // diff (rows are not restored by undo).
    o.cx.simulate_keystrokes("cmd-z");
    o.draw();
    eprintln!("after undo: ranges {:?} lines {:?}", o.ranges(), o.mark_lines());

    // The next diff makes all marks exact again.
    o.rediff(BASE);
    o.draw();
    eprintln!("after rediff: {:?}", o.mark_lines());
    let fresh = diff_marks(BASE, &o.text());
    assert_eq!(
        o.mark_lines(),
        fresh.iter().map(|m| m.lines.clone()).collect::<Vec<_>>()
    );
}

#[gpui::test]
fn soft_wrap_and_scroll_paint_without_error(cx: &mut TestAppContext) {
    // Long lines wrap at 600 px. The editor maps buffer lines to display
    // rows (`buffer_line_to_display_row_range`), so a bar covers every
    // wrapped row of its lines (upstream test
    // `gutter_decorations_reserve_a_strip_and_mark_lines_and_boundaries`
    // checks the geometry; the screenshot shows it with wrap).
    let long = "word ".repeat(60);
    let base: String = (0..200).map(|i| format!("{i} {long}\n")).collect();
    let mut buf = base.clone();
    buf.insert_str(buf.find("\n10 ").unwrap() + 1, "added line\n");
    let buf = buf.replacen("50 word", "50 WORD", 1);
    let mut o = open(cx, &buf);
    o.rediff(&base);
    o.draw();
    assert_eq!(o.mark_lines(), vec![10..11, 51..52]);
    for _ in 0..5 {
        o.cx.simulate_keystrokes("pagedown");
        o.draw();
    }
    o.put(0..0);
    o.cx.simulate_input("typed ");
    o.draw();
    assert_eq!(o.mark_lines(), vec![10..11, 51..52]);
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.
}

/// Cost on a large file: 100k lines (about 4.5 MB), one change every 20
/// lines (5000 marks, all three kinds).
#[gpui::test]
fn large_file_cost(cx: &mut TestAppContext) {
    let n = 100_000;
    let base: String = (0..n)
        .map(|i| format!("line {i:06} some markdown text with *emphasis* here\n"))
        .collect();
    let buf: String = base
        .lines()
        .enumerate()
        .filter_map(|(i, l)| match i % 60 {
            0 => Some(format!("{l} changed\n")), // modified
            20 => Some(format!("{l}\nnew line\n")), // added
            40 => None,                           // deleted
            _ => Some(format!("{l}\n")),
        })
        .collect();
    eprintln!("size {:.1} MB", buf.len() as f64 / 1e6);

    let t = Instant::now();
    let marks = diff_marks(&base, &buf);
    eprintln!("diff_marks: {:.1} ms, {} marks", ms(t), marks.len());
    let colors = MarkColors::default();
    let t = Instant::now();
    let g = to_gutter(&buf, &marks, &colors);
    let r = ruler_marks(&buf, &marks, &colors);
    eprintln!("to_gutter + to_overview: {:.1} ms", ms(t));

    let mut o = open(cx, &buf);
    o.draw();
    let t = Instant::now();
    o.cx.update(|_, cx| {
        o.gutter.set(g, cx);
        o.ruler.set(r, cx);
    });
    eprintln!("set (both collections): {:.2} ms", ms(t));

    let frame = |o: &mut Open, label: &str| {
        let mut v = Vec::new();
        for _ in 0..20 {
            let t = Instant::now();
            o.cx.update(|window, cx| {
                o.state.update(cx, |s, cx| s.insert("x", window, cx));
                window.draw(cx).clear(cx);
            });
            v.push(ms(t));
        }
        v.sort_by(f64::total_cmp);
        eprintln!("{label}: keystroke + frame p50 {:.2} ms, max {:.2} ms", v[10], v[19]);
    };

    // Baseline: same keystrokes, no marks.
    o.cx.update(|_, cx| {
        o.gutter.clear(cx);
        o.ruler.clear(cx);
    });
    o.put(0..0);
    frame(&mut o, "top, no marks");
    // Split the cost: gutter only, ruler only, edit only, frame only.
    let buf_now = o.text();
    let marks = diff_marks(&base, &buf_now);
    let g = to_gutter(&buf_now, &marks, &colors);
    let r = ruler_marks(&buf_now, &marks, &colors);
    o.cx.update(|_, cx| o.gutter.set(g, cx));
    o.put(0..0);
    frame(&mut o, "top, 5000 gutter marks only");
    let t = Instant::now();
    for _ in 0..20 {
        o.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    eprintln!("gutter only, frame without edit: {:.2} ms", ms(t) / 20.);
    o.cx.update(|_, cx| {
        o.gutter.clear(cx);
        o.ruler.set(r, cx);
    });
    o.put(0..0);
    frame(&mut o, "top, 5000 ruler marks only");
    let t = Instant::now();
    for _ in 0..20 {
        o.cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    eprintln!("ruler only, frame without edit: {:.2} ms", ms(t) / 20.);
    o.rediff(&base);
    o.put(0..0);
    frame(&mut o, "top, 5000 marks (all shift)");
    let end = o.text().len();
    o.put(end..end);
    o.cx.simulate_keystrokes("cmd-down");
    frame(&mut o, "end, 5000 marks (none shift)");
    assert!(!o.ranges().is_empty());
}

/// Why is the ruler slow? Frame times over many frames, with and without
/// soft wrap, and after the wrap work is parked.
#[gpui::test]
fn ruler_frames(cx: &mut TestAppContext) {
    let n = 100_000;
    let base: String = (0..n)
        .map(|i| format!("line {i:06} some markdown text with *emphasis* here\n"))
        .collect();
    let kinds = std::env::var("KINDS").is_ok();
    let buf: String = base
        .lines()
        .enumerate()
        .filter_map(|(i, l)| match (kinds, i % 60) {
            (_, 0) | (false, 20) | (false, 40) => Some(format!("{l} changed\n")),
            (true, 20) => Some(format!("{l}\nnew line\n")),
            (true, 40) => None,
            _ => Some(format!("{l}\n")),
        })
        .collect();
    eprintln!("KINDS={kinds}");
    let mut o = open(cx, &buf);
    o.rediff(&base);
    let series = |o: &mut Open, label: &str| {
        let mut v = Vec::new();
        for _ in 0..60 {
            let t = Instant::now();
            o.draw();
            v.push(ms(t));
        }
        eprintln!(
            "{label}: frames 1-3 {:.1?}, frames 58-60 {:.1?}",
            &v[..3],
            &v[57..]
        );
    };
    series(&mut o, "wrap on, before any edit");
    o.put(0..0);
    o.cx.simulate_input("x");
    series(&mut o, "wrap on, after one edit");
    o.cx.run_until_parked();
    series(&mut o, "wrap on, after run_until_parked");
    o.cx.update(|window, cx| o.state.update(cx, |s, cx| s.set_soft_wrap(false, window, cx)));
    o.cx.run_until_parked();
    series(&mut o, "wrap off");
    o.put(0..0);
    let mut v = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        o.cx.update(|window, cx| {
            o.state.update(cx, |s, cx| s.insert("x", window, cx));
            window.draw(cx).clear(cx);
        });
        v.push(ms(t));
    }
    v.sort_by(f64::total_cmp);
    eprintln!("wrap off, keystroke + frame p50 {:.2} ms max {:.2} ms", v[10], v[19]);
}
