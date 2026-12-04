//! Drive a real `EditorState` (code editor mode, Markdown) in the gpui test
//! context and record what it does with "\r\n". Run with
//! `cargo test -- --nocapture --test-threads 1` to see the observations.

use gpui::{
    AppContext as _, ClipboardItem, Context, InteractiveElement as _, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div,
};
use gpui_base::input::RopeExt as _;
use gpui_component::input::{Editor, EditorState, Paste};
use s02_crlf::codec::{ByteFormat, LineEnding, decode, encode, normalize_insert};

struct Harness(Entity<EditorState>);

impl Render for Harness {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            // Path B guard: catch Paste before `Input` sees it. If the
            // clipboard text has "\r", insert the normalized text ourselves.
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                    return;
                };
                if !text.contains('\r') {
                    return; // let `Input` paste as usual
                }
                let clean = normalize_insert(&text).into_owned();
                this.0.update(cx, |s, cx| s.replace(clean, window, cx));
                cx.stop_propagation();
            }))
            .child(Editor::new(&self.0).h_full())
    }
}

fn init(cx: &mut TestAppContext) {
    cx.update(gpui_component::init);
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    text: &str,
) -> (Entity<EditorState>, &'a mut VisualTestContext) {
    let text = text.to_string();
    let (harness, vcx) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("markdown")
                .line_number(true)
                .default_value(text)
        });
        Harness(state)
    });
    let state = vcx.read(|cx| harness.read(cx).0.clone());
    vcx.update(|window, cx| state.update(cx, |s, cx| s.focus(window, cx)));
    vcx.run_until_parked();
    (state, vcx)
}

fn text(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.read(|cx| state.read(cx).text().to_string())
}

fn cursor(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> usize {
    cx.read(|cx| state.read(cx).cursor())
}

fn put(state: &Entity<EditorState>, cx: &mut VisualTestContext, range: std::ops::Range<usize>) {
    cx.update(|_, cx| state.update(cx, |s, cx| s.set_selected_range(range, cx)));
}

fn sel(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    cx.read(|cx| state.read(cx).selected_text().to_string())
}

const CRLF: &str = "# T\r\n\r\nline two\r\n";
const CRLF_NO_EOL: &str = "a\r\nb";
const LF: &str = "# T\n\nline two\n";
const LF_NO_EOL: &str = "a\nb";

#[gpui::test]
fn load_keeps_bytes(cx: &mut TestAppContext) {
    init(cx);
    for fixture in [CRLF, CRLF_NO_EOL, LF, LF_NO_EOL] {
        let (state, vcx) = open(cx, fixture);
        let got = text(&state, vcx);
        let value = vcx.read(|cx| state.read(cx).value().to_string());
        eprintln!("load {fixture:?} -> rope {got:?}");
        assert_eq!(got, fixture);
        assert_eq!(value, fixture);
    }
}

#[gpui::test]
fn simple_edit_keeps_other_crlf(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, CRLF);
    put(&state, cx, 3..3); // end of "# T"
    cx.simulate_input("x");
    let got = text(&state, cx);
    eprintln!("type 'x' at 3 -> {got:?}");
    assert_eq!(got, "# Tx\r\n\r\nline two\r\n");
}

#[gpui::test]
fn enter_in_crlf(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, CRLF);
    put(&state, cx, 3..3);
    cx.simulate_keystrokes("enter");
    let got = text(&state, cx);
    eprintln!("enter at 3 in CRLF -> {got:?}");
}

#[gpui::test]
fn paste_crlf_into_lf(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, LF);
    put(&state, cx, 3..3);
    cx.write_to_clipboard(ClipboardItem::new_string("p\r\nq".into()));
    cx.simulate_keystrokes("cmd-v");
    let got = text(&state, cx);
    eprintln!("paste \"p\\r\\nq\" into LF -> {got:?}");
}

#[gpui::test]
fn copy_from_crlf(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, CRLF_NO_EOL);
    cx.simulate_keystrokes("cmd-a cmd-c");
    let clip = cx.read_from_clipboard().and_then(|c| c.text());
    eprintln!("select all + copy in {CRLF_NO_EOL:?} -> clipboard {clip:?}");
    let _ = state;
}

#[gpui::test]
fn cursor_and_selection_on_crlf(tcx: &mut TestAppContext) {
    init(tcx);
    // "a\r\nb": a=0, \r=1, \n=2, b=3
    let (state, cx) = open(tcx, CRLF_NO_EOL);
    put(&state, cx, 1..1);
    cx.simulate_keystrokes("right");
    let after_right = cursor(&state, cx);
    cx.simulate_keystrokes("left");
    let after_left = cursor(&state, cx);
    put(&state, cx, 1..1);
    cx.simulate_keystrokes("shift-right");
    let selected = sel(&state, cx);
    put(&state, cx, 0..0);
    cx.simulate_keystrokes("end");
    let end = cursor(&state, cx);
    put(&state, cx, 0..0);
    cx.simulate_keystrokes("down");
    let down = cursor(&state, cx);
    put(&state, cx, 3..3);
    cx.simulate_keystrokes("up");
    let up = cursor(&state, cx);
    put(&state, cx, 2..2); // between \r and \n
    let mid = cursor(&state, cx);
    eprintln!(
        "right from 1 -> {after_right}; left -> {after_left}; shift-right from 1 selects {selected:?}; \
         end from 0 -> {end}; down from 0 -> {down}; up from 3 -> {up}; set 2 (mid CRLF) -> {mid}"
    );

    put(&state, cx, 3..3);
    cx.simulate_keystrokes("backspace");
    let bs = text(&state, cx);
    let (state, cx) = open(tcx, CRLF_NO_EOL);
    put(&state, cx, 1..1);
    cx.simulate_keystrokes("delete");
    let del = text(&state, cx);
    eprintln!("backspace at 3 -> {bs:?}; delete at 1 -> {del:?}");
}

#[gpui::test]
fn lines_and_positions(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, CRLF);
    cx.read(|cx| {
        let s = state.read(cx);
        let rope = s.text();
        eprintln!(
            "CRLF lines_len={} line_len(0)={} line(0)={:?} line_end_offset(0)={}",
            rope.lines_len(),
            rope.line_len(0),
            rope.slice_line(0).to_string(),
            rope.line_end_offset(0)
        );
    });
    put(&state, cx, 3..3);
    let pos = cx.read(|cx| state.read(cx).cursor_position());
    eprintln!("cursor 3 -> position {pos:?}");
    let (lf, cx2) = open(tcx, LF);
    cx2.read(|cx| eprintln!("LF lines_len={}", lf.read(cx).text().lines_len()));
}

#[gpui::test]
fn undo_after_enter(tcx: &mut TestAppContext) {
    init(tcx);
    let (state, cx) = open(tcx, CRLF);
    put(&state, cx, 3..3);
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("cmd-z");
    let got = text(&state, cx);
    eprintln!("enter then undo -> {got:?}");
    assert_eq!(got, CRLF);
}

/// Path B end to end: decode CRLF bytes to "\n", edit with Enter and a
/// CRLF paste (through the guard), encode back. Result must be pure CRLF.
#[gpui::test]
fn path_b_end_to_end(tcx: &mut TestAppContext) {
    init(tcx);
    let disk = b"# T\r\n\r\nline two\r\n";
    let (text, fmt) = decode(disk).unwrap();
    assert_eq!(fmt, ByteFormat { bom: false, line_ending: LineEnding::CrLf });
    let (state, cx) = open(tcx, &text);
    // no edit: round trip
    assert_eq!(encode(&text_of(&state, cx), fmt), disk);
    put(&state, cx, 3..3);
    cx.simulate_keystrokes("enter");
    cx.write_to_clipboard(ClipboardItem::new_string("p\r\nq\rr".into()));
    cx.simulate_keystrokes("cmd-v");
    let rope = text_of(&state, cx);
    eprintln!("path B rope after enter + guarded paste -> {rope:?}");
    assert!(!rope.contains('\r'));
    let out = encode(&rope, fmt);
    assert_eq!(out, b"# T\r\np\r\nq\r\nr\r\n\r\nline two\r\n");
    // the paste is one undo step
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text_of(&state, cx), "# T\n\n\nline two\n");
    // multi-cursor paste through the guard
    put(&state, cx, 0..0);
    cx.update(|_, cx| state.update(cx, |s, cx| s.add_selection(4..4, cx)));
    cx.simulate_keystrokes("cmd-v");
    eprintln!("guarded paste with 2 cursors -> {:?}", text_of(&state, cx));
}

fn text_of(state: &Entity<EditorState>, cx: &mut VisualTestContext) -> String {
    text(state, cx)
}
