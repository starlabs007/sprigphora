//! Markdown commands and list continuation (E-10, TDD §7.1).
//!
//! Each function reads the text and the selection (UTF-8 byte offsets) and
//! gives one [`TextEdit`], or `None` when nothing changes. The editor applies
//! the edit as one replace, so each command is one undo step (TDD §5.5).
//! Nothing here runs by itself: the editor calls these only for a command or
//! a key (F-11).
//!
//! The text has `"\n"` line endings only (C-7): the editor buffer never holds
//! `"\r"`.

use std::ops::Range;

/// Bold marker. `**`, not `__` (#52 Q2, GitHub default).
pub const BOLD_MARKER: &str = "**";
/// Italic marker. `*`, not `_` (#52 Q2).
pub const ITALIC_MARKER: &str = "*";
/// Inline code marker.
pub const CODE_MARKER: &str = "`";
/// Marker of a new bullet item.
pub const BULLET_MARKER: &str = "- ";
/// Box of a new task item, after the list marker.
pub const TASK_BOX: &str = "[ ] ";
/// Marker of a new quote line.
pub const QUOTE_MARKER: &str = "> ";
/// Quote marker of a blank line inside a quoted selection (no trailing
/// space).
const QUOTE_MARKER_BLANK: &str = ">";
/// The highest heading level.
pub const MAX_HEADING_LEVEL: u8 = 6;
/// The heading "level" of a paragraph, for [`LineCommand::Heading`].
pub const PARAGRAPH_LEVEL: u8 = 0;
/// The character of a heading marker (`##`).
const HEADING_CHAR: u8 = b'#';
/// The character of a quote marker.
const QUOTE_CHAR: u8 = b'>';
/// Characters of a bullet list marker.
const BULLET_CHARS: [u8; 3] = *b"-*+";
/// Delimiters after the number of an ordered list item.
const ORDERED_DELIMITERS: [u8; 2] = *b".)";
/// Delimiter of a new numbered item.
const ORDERED_DELIMITER: char = '.';
/// Number of the first item of a new numbered list.
const FIRST_NUMBER: u64 = 1;
/// CommonMark: the highest number of an ordered item (9 digits).
const MAX_ORDERED_NUMBER: u64 = 999_999_999;
/// Task boxes that start a task item: open, done, done.
const TASK_BOXES: [&str; 3] = ["[ ]", "[x]", "[X]"];
/// Length of a task box without its space.
const TASK_BOX_LEN: usize = 3;
/// Characters of a code fence.
const FENCE_CHARS: [u8; 2] = *b"`~";
/// The fence character that cannot be in the info string of its fence.
const BACKTICK: u8 = b'`';
/// Characters of a thematic break.
const THEMATIC_BREAK_CHARS: [u8; 3] = *b"-*_";
/// Parts of a link: `[text](target)`.
const LINK_TEXT_OPEN: &str = "[";
const LINK_TARGET_OPEN: &str = "](";
const LINK_CLOSE: &str = ")";
/// CommonMark: a list marker or heading can have up to 3 spaces before it.
const MAX_MARKER_INDENT: usize = 3;
/// CommonMark: an ordered list number has at most 9 digits.
const MAX_ORDERED_DIGITS: usize = 9;
/// CommonMark: up to 4 columns of space after a list marker belong to the
/// marker. With more, only 1 does (the text is indented code).
const MAX_MARKER_SPACING: usize = 4;
/// CommonMark: 4 columns of indent make indented code.
const CODE_INDENT: usize = 4;
/// CommonMark: a tab moves to the next multiple of 4 columns.
const TAB_STOP: usize = 4;
/// A code fence has at least 3 backticks or tildes.
const MIN_FENCE_LEN: usize = 3;
/// A thematic break has at least 3 of the same `-`, `*` or `_`.
const MIN_THEMATIC_BREAK_LEN: usize = 3;
/// Starts of a selection that is a link target, for [`insert_link`].
const URL_STARTS: [&str; 3] = ["https://", "http://", "www."];

/// One edit of the text: put `text` in the place of `range`, then select
/// `selection` (offsets in the text after the edit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
    /// The range of the old text to replace.
    pub range: Range<usize>,
    /// The new text for `range`.
    pub text: String,
    /// The selection after the edit.
    pub selection: Range<usize>,
}

/// An inline style that a command wraps around the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineStyle {
    /// `**text**`.
    Bold,
    /// `*text*`.
    Italic,
    /// `` `text` ``.
    Code,
}

impl InlineStyle {
    fn marker(self) -> &'static str {
        match self {
            Self::Bold => BOLD_MARKER,
            Self::Italic => ITALIC_MARKER,
            Self::Code => CODE_MARKER,
        }
    }

    /// Whether a run of `n` marker characters on both sides holds this
    /// style. `***` is bold and italic.
    fn is_on(self, n: usize) -> bool {
        match self {
            Self::Bold => n >= BOLD_MARKER.len(),
            Self::Italic => n % 2 == 1,
            Self::Code => n >= CODE_MARKER.len(),
        }
    }
}

/// A command that changes whole lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCommand {
    /// Heading level 1–6; 0 makes the lines paragraphs.
    Heading(u8),
    /// `- ` items.
    BulletList,
    /// `1. ` items.
    NumberedList,
    /// `- [ ] ` items.
    TaskList,
    /// `> ` lines.
    Quote,
}

/// Toggle an inline style on the selection.
///
/// - The selection has the markers just outside or just inside it: remove
///   them.
/// - Else wrap the selection (leading and trailing spaces stay outside) and
///   select the text in the markers.
/// - No selection: insert the two markers and put the cursor between them.
///   Between two empty markers, remove them.
pub fn toggle_inline(text: &str, selection: Range<usize>, style: InlineStyle) -> TextEdit {
    let marker = style.marker();
    let m = marker.len();
    let c = marker.as_bytes()[0];
    let Range { start: s, end: e } = selection;

    // The two markers must belong together: no marker run of this style in
    // the text between them (`**a** and **b**` is two spans).
    let paired = |content: &str| !runs(content, c).any(|n| style.is_on(n));
    // Markers just outside the selection. The one before must open a span:
    // an even number of marker runs of this style before it on the line
    // (in `*foo* bar *baz*`, the `*` before ` bar ` closes `*foo*`).
    let before = run_before(text, s, c);
    let line_start = text[..s - before].rfind('\n').map_or(0, |i| i + 1);
    let opens = runs(&text[line_start..s - before], c)
        .filter(|n| style.is_on(*n))
        .count()
        % 2
        == 0;
    let outside = before.min(run_after(text, e, c));
    if style.is_on(outside) && opens && paired(&text[s..e]) {
        return TextEdit {
            range: s - m..e + m,
            text: text[s..e].to_owned(),
            selection: s - m..e - m,
        };
    }
    // Markers just inside the selection.
    let inner = &text[s..e];
    let at_start = run_after(inner, 0, c);
    let at_end = run_before(inner, inner.len(), c);
    if at_start + at_end <= inner.len()
        && style.is_on(at_start.min(at_end))
        && inner.len() > m
        && paired(&inner[m..inner.len() - m])
    {
        return TextEdit {
            range: s..e,
            text: inner[m..inner.len() - m].to_owned(),
            selection: s..e - 2 * m,
        };
    }
    // Wrap. Spaces at the ends stay outside: `** a**` is not bold.
    let lead = inner.len() - inner.trim_start().len();
    let trail = inner.len() - inner.trim_end().len();
    let (ws, we) = if lead == inner.len() {
        (e, e)
    } else {
        (s + lead, e - trail)
    };
    TextEdit {
        range: ws..we,
        text: format!("{marker}{}{marker}", &text[ws..we]),
        selection: ws + m..we + m,
    }
}

/// Insert a link. The selection becomes the link text (`[text]()`, cursor
/// in the parentheses), or the target if it looks like a URL (`[](url)`,
/// cursor in the brackets). No selection: `[]()`, cursor in the brackets.
pub fn insert_link(text: &str, selection: Range<usize>) -> TextEdit {
    let selected = &text[selection.clone()];
    let start = selection.start;
    let is_url = !selected.contains(char::is_whitespace)
        && URL_STARTS.iter().any(|u| selected.starts_with(u));
    if selected.is_empty() || is_url {
        let cursor = start + LINK_TEXT_OPEN.len();
        TextEdit {
            range: selection,
            text: format!("{LINK_TEXT_OPEN}{LINK_TARGET_OPEN}{selected}{LINK_CLOSE}"),
            selection: cursor..cursor,
        }
    } else {
        let cursor = start + LINK_TEXT_OPEN.len() + selected.len() + LINK_TARGET_OPEN.len();
        TextEdit {
            range: selection,
            text: format!("{LINK_TEXT_OPEN}{selected}{LINK_TARGET_OPEN}{LINK_CLOSE}"),
            selection: cursor..cursor,
        }
    }
}

/// Apply a line command to each line that the selection touches.
///
/// List and quote commands toggle: if all lines have the format already,
/// they lose it; else all lines get it. Blank lines are skipped, unless all
/// lines are blank. A heading command sets the level (0: paragraph).
pub fn apply_line_command(
    text: &str,
    selection: Range<usize>,
    command: LineCommand,
) -> Option<TextEdit> {
    let all_lines = selected_lines(text, &selection);
    // Lines of fenced code are code: no heading or list marker goes in
    // them. Quote takes them too: a quote can hold a code block.
    let mut fences = Fences::at(text, all_lines.first()?.start);
    let code: Vec<bool> = all_lines.iter().map(|l| fences.line(l.text)).collect();
    let lines: Vec<&Line> = if command == LineCommand::Quote {
        all_lines.iter().collect()
    } else {
        all_lines
            .iter()
            .zip(&code)
            .filter_map(|(l, code)| (!code).then_some(l))
            .collect()
    };
    let all_blank = lines.iter().all(|l| l.is_blank());
    let targets: Vec<&Line> = lines
        .iter()
        .copied()
        .filter(|l| all_blank || !l.is_blank())
        .collect();
    let mut edits = Vec::new();
    match command {
        LineCommand::Heading(level) => {
            let level = level.min(MAX_HEADING_LEVEL);
            for line in &targets {
                if line.is_indented_code() {
                    continue;
                }
                let (range, old) = line.heading_marker();
                let new = if level == PARAGRAPH_LEVEL {
                    String::new()
                } else {
                    let hashes = char::from(HEADING_CHAR)
                        .to_string()
                        .repeat(usize::from(level));
                    format!("{hashes} ")
                };
                if old != new {
                    edits.push((range, new));
                }
            }
        }
        LineCommand::BulletList => {
            let all_on = targets.iter().all(|l| {
                l.list
                    .as_ref()
                    .is_some_and(|m| matches!(m.kind, ListKind::Bullet(_)) && !m.task)
            });
            for line in &targets {
                let new = if all_on { "" } else { BULLET_MARKER };
                edits.push((line.list_marker_range(), new.to_owned()));
            }
        }
        LineCommand::NumberedList => {
            let all_on = targets.iter().all(|l| {
                l.list
                    .as_ref()
                    .is_some_and(|m| matches!(m.kind, ListKind::Ordered { .. }) && !m.task)
            });
            // One counter per level: (quote depth, indent, next number).
            // A line at a lower level ends the counters of deeper levels.
            let mut counters: Vec<(usize, usize, u64)> = Vec::new();
            for line in &targets {
                let new = if all_on {
                    String::new()
                } else {
                    let (depth, indent) = (line.quote_depth, line.indent_width());
                    counters.retain(|(d, i, _)| *d == depth && *i <= indent);
                    if counters.last().is_none_or(|(_, i, _)| *i < indent) {
                        let start = previous_number(text, line).unwrap_or(FIRST_NUMBER);
                        counters.push((depth, indent, start));
                    }
                    let counter = counters.last_mut().expect("a counter was pushed");
                    let number = counter.2.min(MAX_ORDERED_NUMBER);
                    counter.2 += 1;
                    format!("{number}{ORDERED_DELIMITER} ")
                };
                edits.push((line.list_marker_range(), new));
            }
        }
        LineCommand::TaskList => {
            let all_on = targets
                .iter()
                .all(|l| l.list.as_ref().is_some_and(|m| m.task));
            for line in &targets {
                let new = match &line.list {
                    _ if all_on => String::new(),
                    // A task keeps its box: `[x]` stays done.
                    Some(m) if m.task => continue,
                    Some(m) => format!("{}{}{TASK_BOX}", m.marker_text(line), m.spacing),
                    None => format!("{BULLET_MARKER}{TASK_BOX}"),
                };
                edits.push((line.list_marker_range(), new));
            }
        }
        LineCommand::Quote => {
            // Blank lines in the selection get `>` too: the quote stays one.
            let all_on = targets.iter().all(|l| l.quote_depth > 0);
            let single = lines.len() == 1;
            for line in &lines {
                if all_on {
                    edits.push((line.first_quote_marker(), String::new()));
                } else if line.quote_depth == 0 {
                    // Lines in a quote already stay at their level.
                    let marker = if line.is_blank() && !single {
                        QUOTE_MARKER_BLANK
                    } else {
                        QUOTE_MARKER
                    };
                    edits.push((line.start..line.start, marker.to_owned()));
                }
            }
        }
    }
    let first = all_lines.first()?;
    let last = all_lines.last()?;
    block_edit(text, first.start..last.end, edits, &selection)
}

/// List continuation on Enter (E-10). With the cursor in the text of a list
/// item, insert a new line with the next marker: the same bullet, the next
/// number, `[ ] ` after a task. On an empty item, remove its marker (this
/// ends the list). `None`: not in a list item; Enter does what it does
/// always.
pub fn continue_list(text: &str, cursor: usize) -> Option<TextEdit> {
    let line = Line::at(text, cursor);
    let marker = line.list.as_ref()?;
    if cursor < line.content_start() || in_fenced_code(text, line.start) {
        return None;
    }
    let content = &text[line.content_start()..line.end];
    if content.trim().is_empty() {
        // An empty item: remove its marker and indent, keep the quote.
        let start = line.start + line.quote_end;
        return Some(TextEdit {
            range: start..line.end,
            text: String::new(),
            selection: start..start,
        });
    }
    let rest = &text[cursor..line.end];
    let moved_space = rest.len() - rest.trim_start().len();
    let next = match marker.kind {
        ListKind::Bullet(c) => c.to_string(),
        // The next number would have 10 digits: no list item, plain Enter.
        ListKind::Ordered { number, .. } if number >= MAX_ORDERED_NUMBER => return None,
        ListKind::Ordered { number, delimiter } => format!("{}{delimiter}", number + 1),
    };
    let task = if marker.task { TASK_BOX } else { "" };
    let insert = format!(
        "\n{}{next}{}{task}",
        &text[line.start..line.start + line.indent_end],
        marker.spacing,
    );
    let after = cursor + insert.len();
    Some(TextEdit {
        range: cursor..cursor + moved_space,
        text: insert,
        selection: after..after,
    })
}

/// Indent (Tab) or outdent (⇧Tab) the list item at the selection, with its
/// child lines. Indent goes to the text column of the item above at the
/// same level (this makes the item its child); outdent goes to the column
/// of the parent item. Call it only when [`is_list_item_at`] is true.
/// `None`: the item cannot move (a first item has no item above to nest
/// under; an item at the left edge cannot outdent).
pub fn indent_list_item(text: &str, selection: Range<usize>, outdent: bool) -> Option<TextEdit> {
    let line = Line::at(text, selection.start);
    line.list.as_ref()?;
    let width = line.indent_width();
    let above = lines_before(text, line.start);
    let target = if outdent {
        if width == 0 {
            return None;
        }
        above
            .filter(|l| !l.is_blank())
            .take_while(|l| l.quote_depth == line.quote_depth)
            .filter(|l| l.list.is_some())
            .map(|l| l.indent_width())
            .find(|w| *w < width)
            .unwrap_or(0)
    } else {
        let mut sibling = None;
        for l in above {
            if l.is_blank() {
                continue;
            }
            let w = l.indent_width();
            if l.quote_depth != line.quote_depth || w < width || (l.list.is_none() && w == width) {
                break;
            }
            if l.list.is_some() && w == width {
                sibling = Some(l.text_column());
                break;
            }
        }
        // No item above at this level: nesting is not possible, and an
        // indent of its own marker width could make a code block (`10. a`).
        sibling?
    };
    let delta = target as isize - width as isize;
    let mut edits = vec![line.reindent(delta)];
    let mut last_end = line.end;
    for child in lines_after(text, line.end) {
        if child.is_blank() {
            continue;
        }
        if child.quote_depth != line.quote_depth || child.indent_width() <= width {
            break;
        }
        last_end = child.end;
        edits.push(child.reindent(delta));
    }
    block_edit(text, line.start..last_end, edits, &selection)
}

/// Whether the line that starts at `line_start` is in a fenced code block.
/// Scans the fences from the start of the text.
pub fn in_fenced_code(text: &str, line_start: usize) -> bool {
    let mut fences = Fences::default();
    for line in text[..line_start].split('\n') {
        fences.line(line);
    }
    fences.is_open()
}

/// The fenced code blocks of a text, line by line.
#[derive(Clone, Copy, Debug, Default)]
struct Fences {
    /// The open fence: its character and length.
    open: Option<(u8, usize)>,
}

impl Fences {
    /// The state at the start of the line that starts at `line_start`.
    fn at(text: &str, line_start: usize) -> Self {
        let mut fences = Self::default();
        for line in text[..line_start].split('\n') {
            fences.line(line);
        }
        fences
    }

    fn is_open(self) -> bool {
        self.open.is_some()
    }

    /// Read the next line (no `"\n"`). True if the line is fenced code: a
    /// fence line, or a line between two fences.
    fn line(&mut self, line: &str) -> bool {
        let was_open = self.is_open();
        let (_, quote_end) = parse_quote(line);
        let rest = line[quote_end..].trim_start_matches(' ');
        if let Some(&c) = rest.as_bytes().first()
            && FENCE_CHARS.contains(&c)
        {
            let len = run_after(rest, 0, c);
            let after = &rest[len..];
            if len >= MIN_FENCE_LEN {
                match self.open {
                    // A backtick fence has no backtick in its info string
                    // (```` ```x``` ```` is inline code).
                    None if c != BACKTICK || !after.contains(char::from(BACKTICK)) => {
                        self.open = Some((c, len));
                    }
                    Some((oc, olen)) if oc == c && len >= olen && after.trim().is_empty() => {
                        self.open = None;
                    }
                    _ => {}
                }
            }
        }
        was_open || self.is_open()
    }
}

/// Whether the selection is in one line that is a list item outside fenced
/// code: Tab and ⇧Tab are then list keys ([`indent_list_item`]).
pub fn is_list_item_at(text: &str, selection: Range<usize>) -> bool {
    let line = Line::at(text, selection.start);
    selection.end <= line.end && line.list.is_some() && !in_fenced_code(text, line.start)
}

/// Whether one of the lines in `lines` is a heading that
/// [`LineCommand::Heading`] with [`PARAGRAPH_LEVEL`] would remove. Give it
/// the lines that the selection touches; the menu item Remove Heading is
/// enabled only then.
///
/// Lines in a fence of `lines` are skipped. A fence that opens above
/// `lines` is not seen (that needs a scan from the text start): then this
/// can be true, and the command changes nothing.
pub fn has_heading_line(lines: &str) -> bool {
    let mut fences = Fences::default();
    lines_after(lines, 0).any(|line| {
        !fences.line(line.text) && !line.is_indented_code() && !line.heading_marker().1.is_empty()
    })
}

/// Whether `line` (one line, no `"\n"`) is a list item. A quick check
/// before a command reads the whole text.
pub fn is_list_item_line(line: &str) -> bool {
    Line::at(line, 0).list.is_some()
}

/// The number of `c` bytes just before `offset`.
fn run_before(text: &str, offset: usize, c: u8) -> usize {
    text.as_bytes()[..offset]
        .iter()
        .rev()
        .take_while(|b| **b == c)
        .count()
}

/// The lengths of the runs of `c` bytes in `text`.
fn runs(text: &str, c: u8) -> impl Iterator<Item = usize> + '_ {
    text.as_bytes()
        .split(move |b| *b != c)
        .map(<[u8]>::len)
        .filter(|n| *n > 0)
}

/// The number of `c` bytes just after `offset`.
fn run_after(text: &str, offset: usize, c: u8) -> usize {
    text.as_bytes()[offset..]
        .iter()
        .take_while(|b| **b == c)
        .count()
}

/// The number after the ordered item on the line before `line`, at the
/// same quote depth and indent.
fn previous_number(text: &str, line: &Line) -> Option<u64> {
    let before = lines_before(text, line.start).next()?;
    let marker = before.list.as_ref()?;
    match marker.kind {
        ListKind::Ordered { number, .. }
            if before.quote_depth == line.quote_depth
                && before.indent_width() == line.indent_width() =>
        {
            Some(number + 1)
        }
        _ => None,
    }
}

/// Make one edit of the lines `block` from edits in it (sorted, not
/// overlapping), and move the selection with the text.
fn block_edit(
    text: &str,
    block: Range<usize>,
    mut edits: Vec<(Range<usize>, String)>,
    selection: &Range<usize>,
) -> Option<TextEdit> {
    edits.retain(|(range, new)| text[range.clone()] != **new);
    if edits.is_empty() {
        return None;
    }
    edits.sort_by_key(|(range, _)| range.start);
    let mut new = String::with_capacity(block.len());
    let mut at = block.start;
    for (range, replacement) in &edits {
        new.push_str(&text[at..range.start]);
        new.push_str(replacement);
        at = range.end;
    }
    new.push_str(&text[at..block.end]);
    // `stick_left`: an insertion at the offset goes after it (the start of
    // a selection keeps a new marker at a line start inside the selection).
    let map = |offset: usize, stick_left: bool| -> usize {
        let mut shift: isize = 0;
        for (range, replacement) in &edits {
            let grow = replacement.len() as isize - range.len() as isize;
            if range.is_empty() {
                if offset > range.start || (offset == range.start && !stick_left) {
                    shift += grow;
                }
            } else if offset >= range.end {
                shift += grow;
            } else if offset > range.start {
                // In the replaced text: go to the end of the new text.
                return (range.start as isize + shift) as usize + replacement.len();
            }
        }
        (offset as isize + shift) as usize
    };
    Some(TextEdit {
        range: block,
        text: new,
        selection: map(selection.start, !selection.is_empty())..map(selection.end, false),
    })
}

/// The lines that the selection touches. A selection that ends at the start
/// of a line does not take that line.
fn selected_lines<'a>(text: &'a str, selection: &Range<usize>) -> Vec<Line<'a>> {
    let first = Line::at(text, selection.start);
    let mut end = selection.end;
    if selection.end > selection.start && end > first.start && text[..end].ends_with('\n') {
        end -= 1;
    }
    let mut lines = vec![];
    let mut line = first;
    loop {
        let next = line.end + 1;
        let done = line.end >= end || next > text.len();
        lines.push(line);
        if done {
            break;
        }
        line = Line::at(text, next);
    }
    lines
}

/// The lines before the one that starts at `line_start`, nearest first.
fn lines_before(text: &str, line_start: usize) -> impl Iterator<Item = Line<'_>> + '_ {
    let mut next = line_start;
    std::iter::from_fn(move || {
        if next == 0 {
            return None;
        }
        let line = Line::at(text, next - 1);
        next = line.start;
        Some(line)
    })
}

/// The lines from `offset` on (the first is the line that holds `offset`,
/// or the next one if `offset` is a line end).
fn lines_after(text: &str, offset: usize) -> impl Iterator<Item = Line<'_>> + '_ {
    let mut next = if offset > 0 && offset <= text.len() && text[..offset].ends_with('\n') {
        offset
    } else if offset == 0 {
        0
    } else {
        offset + 1
    };
    std::iter::from_fn(move || {
        if next > text.len() {
            return None;
        }
        let line = Line::at(text, next);
        next = line.end + 1;
        Some(line)
    })
}

/// The kind of a list marker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListKind {
    /// `-`, `*` or `+`.
    Bullet(char),
    /// `1.` or `1)`.
    Ordered { number: u64, delimiter: char },
}

/// A list marker on a line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ListMarker {
    kind: ListKind,
    /// Length of the marker (`-`, `12.`) without its spacing.
    len: usize,
    /// Space after the marker, before the text (or the task box); at
    /// least one space.
    spacing: String,
    /// The item starts with a task box.
    task: bool,
    /// End of the marker and its spacing, relative to the line start.
    end: usize,
    /// End of the task box and its spacing (= `end` if no box).
    box_end: usize,
}

impl ListMarker {
    /// The marker text (`-`, `12.`), without spacing and task box.
    fn marker_text<'a>(&self, line: &Line<'a>) -> &'a str {
        &line.text[line.indent_end..line.indent_end + self.len]
    }
}

/// One line of the text, parsed for the commands.
#[derive(Clone, Debug)]
struct Line<'a> {
    /// The line text, without `"\n"`.
    text: &'a str,
    /// Offset of the line start in the text.
    start: usize,
    /// Offset of the line end (the `"\n"`, or the text end).
    end: usize,
    /// Number of quote markers (`>`) at the start.
    quote_depth: usize,
    /// End of the quote markers and their space (relative).
    quote_end: usize,
    /// End of the indent after the quote markers (relative).
    indent_end: usize,
    /// The list marker after the indent.
    list: Option<ListMarker>,
}

impl<'a> Line<'a> {
    /// The line that holds `offset`.
    fn at(text: &'a str, offset: usize) -> Self {
        let start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        let end = text[offset..].find('\n').map_or(text.len(), |i| offset + i);
        let line = &text[start..end];
        let (quote_depth, quote_end) = parse_quote(line);
        let indent_end = quote_end
            + line[quote_end..]
                .bytes()
                .take_while(|b| *b == b' ' || *b == b'\t')
                .count();
        let list = parse_list_marker(line, quote_end, indent_end);
        Self {
            text: line,
            start,
            end,
            quote_depth,
            quote_end,
            indent_end,
            list,
        }
    }

    fn is_blank(&self) -> bool {
        self.text[self.quote_end..].trim().is_empty()
    }

    /// A line of indented code, not in a list item: commands leave it.
    fn is_indented_code(&self) -> bool {
        self.list.is_none() && self.indent_width() >= CODE_INDENT
    }

    /// Indent width in columns (tabs to the next multiple of 4).
    fn indent_width(&self) -> usize {
        columns(&self.text[self.quote_end..self.indent_end])
    }

    /// The column where the text of the list item starts (after the marker
    /// and its spacing, before a task box), relative to the quote.
    fn text_column(&self) -> usize {
        let end = self.list.as_ref().map_or(self.indent_end, |m| m.end);
        self.indent_width() + (end - self.indent_end)
    }

    /// Offset where the item text starts (after a task box).
    fn content_start(&self) -> usize {
        self.start + self.list.as_ref().map_or(self.indent_end, |m| m.box_end)
    }

    /// The range of the list marker with its task box (empty at the indent
    /// end if the line has none).
    fn list_marker_range(&self) -> Range<usize> {
        let end = self.list.as_ref().map_or(self.indent_end, |m| m.box_end);
        self.start + self.indent_end..self.start + end
    }

    /// The heading marker (`## `) and where it is, after a list marker; an
    /// empty range there if the line is no heading.
    fn heading_marker(&self) -> (Range<usize>, String) {
        let at = self.list.as_ref().map_or(self.indent_end, |m| m.box_end);
        let rest = &self.text[at..];
        let hashes = run_after(rest, 0, HEADING_CHAR);
        let after = &rest[hashes..];
        let is_heading = (1..=usize::from(MAX_HEADING_LEVEL)).contains(&hashes)
            && (after.is_empty() || after.starts_with([' ', '\t']))
            && (self.list.is_some() || self.indent_width() <= MAX_MARKER_INDENT);
        if !is_heading {
            return (self.start + at..self.start + at, String::new());
        }
        let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
        let end = at + hashes + spaces;
        (
            self.start + at..self.start + end,
            self.text[at..end].to_owned(),
        )
    }

    /// The first quote marker with its space and the spaces before it.
    fn first_quote_marker(&self) -> Range<usize> {
        let (_, end) = parse_quote_once(self.text, 0).unwrap_or((0, 0));
        self.start..self.start + end
    }

    /// Change the indent width by `delta` columns (spaces only).
    fn reindent(&self, delta: isize) -> (Range<usize>, String) {
        let width = (self.indent_width() as isize + delta).max(0) as usize;
        (
            self.start + self.quote_end..self.start + self.indent_end,
            " ".repeat(width),
        )
    }
}

/// Width in columns of an indent of spaces and tabs.
fn columns(indent: &str) -> usize {
    indent.bytes().fold(0, |col, b| {
        if b == b'\t' {
            (col / TAB_STOP + 1) * TAB_STOP
        } else {
            col + 1
        }
    })
}

/// One quote marker at `at`: up to 3 spaces, `>`, one optional space.
/// Gives the end.
fn parse_quote_once(line: &str, at: usize) -> Option<(usize, usize)> {
    let rest = &line[at..];
    let spaces = rest.bytes().take_while(|b| *b == b' ').count();
    if spaces > MAX_MARKER_INDENT || rest.as_bytes().get(spaces) != Some(&QUOTE_CHAR) {
        return None;
    }
    let mut end = at + spaces + 1;
    if line.as_bytes().get(end) == Some(&b' ') {
        end += 1;
    }
    Some((at, end))
}

/// The quote depth and the end of all quote markers.
fn parse_quote(line: &str) -> (usize, usize) {
    let mut depth = 0;
    let mut end = 0;
    while let Some((_, next)) = parse_quote_once(line, end) {
        depth += 1;
        end = next;
    }
    (depth, end)
}

/// The list marker at `at` (after the indent), if the line has one.
fn parse_list_marker(line: &str, quote_end: usize, at: usize) -> Option<ListMarker> {
    let rest = &line[at..];
    let first = *rest.as_bytes().first()?;
    let (kind, len) = if BULLET_CHARS.contains(&first) {
        if is_thematic_break(&line[quote_end..]) {
            return None;
        }
        (ListKind::Bullet(char::from(first)), 1)
    } else if first.is_ascii_digit() {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let delimiter = *rest.as_bytes().get(digits)?;
        if digits > MAX_ORDERED_DIGITS || !ORDERED_DELIMITERS.contains(&delimiter) {
            return None;
        }
        let number = rest[..digits].parse().ok()?;
        let delimiter = char::from(delimiter);
        (ListKind::Ordered { number, delimiter }, digits + 1)
    } else {
        return None;
    };
    let after = &rest[len..];
    let space = after
        .bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count();
    if space == 0 && !after.is_empty() {
        return None;
    }
    // A tab, or more than 4 columns: only the first space or tab belongs to
    // the marker.
    let whitespace = &after[..space];
    let space = if whitespace.contains('\t') || space > MAX_MARKER_SPACING {
        space.min(1)
    } else {
        space
    };
    let end = at + len + space;
    let spacing = if space == 0 {
        " ".to_owned()
    } else {
        after[..space].to_owned()
    };
    let item = &line[end..];
    let task = TASK_BOXES
        .iter()
        .any(|b| item.starts_with(b) && matches!(item.as_bytes().get(b.len()), None | Some(b' ')));
    let box_end = if task {
        end + TASK_BOX_LEN + run_after(item, TASK_BOX_LEN, b' ')
    } else {
        end
    };
    Some(ListMarker {
        kind,
        len,
        spacing,
        task,
        end,
        box_end,
    })
}

/// Whether the line is a thematic break (`---`, `* * *`), not a list item.
fn is_thematic_break(line: &str) -> bool {
    let chars: Vec<u8> = line.bytes().filter(|b| *b != b' ' && *b != b'\t').collect();
    chars.len() >= MIN_THEMATIC_BREAK_LEN
        && THEMATIC_BREAK_CHARS.contains(&chars[0])
        && chars.iter().all(|b| *b == chars[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply an edit and return the text with the selection marked: `|` for
    /// a cursor, `«` `»` for a selection.
    fn show(text: &str, edit: &TextEdit) -> String {
        let mut new = text.to_owned();
        new.replace_range(edit.range.clone(), &edit.text);
        mark(&new, edit.selection.clone())
    }

    fn mark(text: &str, selection: Range<usize>) -> String {
        if selection.is_empty() {
            format!("{}|{}", &text[..selection.start], &text[selection.start..])
        } else {
            format!(
                "{}«{}»{}",
                &text[..selection.start],
                &text[selection.clone()],
                &text[selection.end..]
            )
        }
    }

    /// Parse a marked text (`|` or `«…»`) into the text and the selection.
    fn parse(marked: &str) -> (String, Range<usize>) {
        if let Some(at) = marked.find('|') {
            let text = marked.replacen('|', "", 1);
            return (text, at..at);
        }
        let start = marked.find('«').expect("a selection mark");
        let text = marked.replacen('«', "", 1);
        let end = text.find('»').expect("a selection end");
        (text.replacen('»', "", 1), start..end)
    }

    fn inline(marked: &str, style: InlineStyle) -> String {
        let (text, sel) = parse(marked);
        show(&text, &toggle_inline(&text, sel, style))
    }

    fn line(marked: &str, command: LineCommand) -> String {
        let (text, sel) = parse(marked);
        apply_line_command(&text, sel.clone(), command)
            .map_or_else(|| mark(&text, sel), |edit| show(&text, &edit))
    }

    fn enter(marked: &str) -> Option<String> {
        let (text, sel) = parse(marked);
        continue_list(&text, sel.start).map(|edit| show(&text, &edit))
    }

    fn tab(marked: &str, outdent: bool) -> Option<String> {
        let (text, sel) = parse(marked);
        indent_list_item(&text, sel, outdent).map(|edit| show(&text, &edit))
    }

    #[test]
    fn bold_wraps_and_unwraps_a_selection() {
        assert_eq!(inline("a «word» b", InlineStyle::Bold), "a **«word»** b");
        assert_eq!(inline("a **«word»** b", InlineStyle::Bold), "a «word» b");
        assert_eq!(inline("a «**word**» b", InlineStyle::Bold), "a «word» b");
    }

    #[test]
    fn bold_keeps_spaces_outside_the_markers() {
        assert_eq!(inline("a« word »b", InlineStyle::Bold), "a **«word»** b");
    }

    #[test]
    fn no_selection_inserts_markers_with_the_cursor_between() {
        assert_eq!(inline("a |b", InlineStyle::Bold), "a **|**b");
        assert_eq!(inline("a **|**b", InlineStyle::Bold), "a |b");
        assert_eq!(inline("|", InlineStyle::Italic), "*|*");
        assert_eq!(inline("x|", InlineStyle::Code), "x`|`");
    }

    #[test]
    fn italic_and_bold_do_not_mix_up_their_markers() {
        // Italic inside bold: wraps, does not take a star of the bold.
        assert_eq!(inline("**«a»**", InlineStyle::Italic), "***«a»***");
        assert_eq!(inline("***«a»***", InlineStyle::Italic), "**«a»**");
        assert_eq!(inline("***«a»***", InlineStyle::Bold), "*«a»*");
        assert_eq!(inline("*«a»*", InlineStyle::Italic), "«a»");
        assert_eq!(inline("*«a»*", InlineStyle::Bold), "***«a»***");
    }

    #[test]
    fn code_toggles() {
        assert_eq!(inline("«x»", InlineStyle::Code), "`«x»`");
        assert_eq!(inline("`«x»`", InlineStyle::Code), "«x»");
    }

    #[test]
    fn inline_commands_work_at_the_start_and_end_of_the_text() {
        assert_eq!(inline("«ab»", InlineStyle::Bold), "**«ab»**");
        assert_eq!(inline("|", InlineStyle::Bold), "**|**");
        assert_eq!(inline("**«ab»**", InlineStyle::Bold), "«ab»");
    }

    #[test]
    fn link_uses_the_selection_as_text_or_target() {
        let link = |m: &str| {
            let (text, sel) = parse(m);
            show(&text, &insert_link(&text, sel))
        };
        assert_eq!(link("see |"), "see [|]()");
        assert_eq!(link("see «docs»"), "see [docs](|)");
        assert_eq!(link("«https://x.org»"), "[|](https://x.org)");
    }

    #[test]
    fn heading_sets_the_level_and_paragraph_removes_it() {
        assert_eq!(line("ti|tle", LineCommand::Heading(2)), "## ti|tle");
        assert_eq!(line("## ti|tle", LineCommand::Heading(1)), "# ti|tle");
        assert_eq!(line("### ti|tle", LineCommand::Heading(0)), "ti|tle");
        assert_eq!(line("|", LineCommand::Heading(3)), "### |");
        assert_eq!(line("# ti|tle", LineCommand::Heading(1)), "# ti|tle");
        // `#tag` is no heading.
        assert_eq!(line("#ta|g", LineCommand::Heading(1)), "# #ta|g");
        assert_eq!(line("- it|em", LineCommand::Heading(2)), "- ## it|em");
    }

    #[test]
    fn bullet_list_toggles_on_all_selected_lines() {
        assert_eq!(line("«a\nb»\nc", LineCommand::BulletList), "«- a\n- b»\nc");
        assert_eq!(line("«- a\n- b»", LineCommand::BulletList), "«a\nb»");
        // Mixed lines: all get the marker; blank lines are skipped.
        assert_eq!(
            line("«- a\n\n1. b»", LineCommand::BulletList),
            "«- a\n\n- b»"
        );
        assert_eq!(line("|", LineCommand::BulletList), "- |");
        // A selection that ends at a line start does not take that line.
        assert_eq!(line("«a\n»b", LineCommand::BulletList), "«- a\n»b");
    }

    #[test]
    fn numbered_list_counts_and_continues_the_list_above() {
        assert_eq!(
            line("«a\nb\nc»", LineCommand::NumberedList),
            "«1. a\n2. b\n3. c»"
        );
        assert_eq!(
            line("1. a\n«b\nc»", LineCommand::NumberedList),
            "1. a\n«2. b\n3. c»"
        );
        assert_eq!(line("«1. a\n2) b»", LineCommand::NumberedList), "«a\nb»");
    }

    #[test]
    fn task_list_adds_a_box_and_keeps_an_existing_marker() {
        assert_eq!(line("a|", LineCommand::TaskList), "- [ ] a|");
        assert_eq!(line("* a|", LineCommand::TaskList), "* [ ] a|");
        assert_eq!(line("3. a|", LineCommand::TaskList), "3. [ ] a|");
        assert_eq!(line("- [x] a|", LineCommand::TaskList), "a|");
    }

    #[test]
    fn quote_toggles_one_level() {
        assert_eq!(line("«a\n\nb»", LineCommand::Quote), "«> a\n>\n> b»");
        assert_eq!(line("«> a\n>\n> b»", LineCommand::Quote), "«a\n\nb»");
        assert_eq!(line("> > a|", LineCommand::Quote), "> a|");
        assert_eq!(line("|", LineCommand::Quote), "> |");
    }

    #[test]
    fn line_commands_keep_indent_and_quote() {
        assert_eq!(line("  a|", LineCommand::BulletList), "  - a|");
        assert_eq!(line("> a|", LineCommand::BulletList), "> - a|");
    }

    #[test]
    fn line_commands_work_on_the_last_line_without_a_newline() {
        assert_eq!(line("a\nb|", LineCommand::BulletList), "a\n- b|");
        assert_eq!(line("a\n|", LineCommand::Heading(1)), "a\n# |");
    }

    #[test]
    fn enter_continues_each_list_kind() {
        assert_eq!(enter("- a|").as_deref(), Some("- a\n- |"));
        assert_eq!(enter("* a|").as_deref(), Some("* a\n* |"));
        assert_eq!(enter("+ a|").as_deref(), Some("+ a\n+ |"));
        assert_eq!(enter("1. a|").as_deref(), Some("1. a\n2. |"));
        assert_eq!(enter("9) a|").as_deref(), Some("9) a\n10) |"));
        assert_eq!(enter("- [x] a|").as_deref(), Some("- [x] a\n- [ ] |"));
        assert_eq!(enter("1. [ ] a|").as_deref(), Some("1. [ ] a\n2. [ ] |"));
    }

    #[test]
    fn enter_keeps_nesting_and_quotes() {
        assert_eq!(enter("- a\n  - b|").as_deref(), Some("- a\n  - b\n  - |"));
        assert_eq!(enter("> - a|").as_deref(), Some("> - a\n> - |"));
        assert_eq!(enter("> > 1. a|").as_deref(), Some("> > 1. a\n> > 2. |"));
        assert_eq!(enter("-   a|").as_deref(), Some("-   a\n-   |"));
    }

    #[test]
    fn enter_in_the_middle_moves_the_rest_to_a_new_item() {
        assert_eq!(enter("- ab| cd").as_deref(), Some("- ab\n- |cd"));
    }

    #[test]
    fn enter_on_an_empty_item_ends_the_list() {
        assert_eq!(enter("- a\n- |").as_deref(), Some("- a\n|"));
        assert_eq!(enter("- a\n  - |").as_deref(), Some("- a\n|"));
        assert_eq!(enter("- [ ] |").as_deref(), Some("|"));
        assert_eq!(enter("> - |").as_deref(), Some("> |"));
    }

    #[test]
    fn enter_does_nothing_special_outside_list_items() {
        assert_eq!(enter("text|"), None);
        assert_eq!(enter("|- a"), None);
        assert_eq!(enter("---|"), None);
        assert_eq!(enter("* * *|"), None);
        assert_eq!(enter("-a|"), None);
        assert_eq!(enter("```\n- a|"), None);
        assert_eq!(
            enter("```\n- a\n```\n- b|").as_deref(),
            Some("```\n- a\n```\n- b\n- |")
        );
    }

    #[test]
    fn tab_nests_an_item_under_the_item_above() {
        assert_eq!(tab("- a\n- b|", false).as_deref(), Some("- a\n  - b|"));
        assert_eq!(tab("1. a\n2. b|", false).as_deref(), Some("1. a\n   2. b|"));
        assert_eq!(
            tab("- a\n  - b\n- c|", false).as_deref(),
            Some("- a\n  - b\n  - c|")
        );
        // A first item has no item above to nest under: it stays (an
        // indent of `10. ` would make a code block).
        assert_eq!(tab("- a|", false), None);
        assert_eq!(tab("text\n10. a|", false), None);
    }

    #[test]
    fn tab_moves_the_children_with_the_item() {
        assert_eq!(
            tab("- a\n- |b\n  - c\n- d", false).as_deref(),
            Some("- a\n  - |b\n    - c\n- d")
        );
    }

    #[test]
    fn shift_tab_moves_an_item_to_its_parent_level() {
        assert_eq!(tab("- a\n  - b|", true).as_deref(), Some("- a\n- b|"));
        assert_eq!(
            tab("- a\n  - b\n    - c|", true).as_deref(),
            Some("- a\n  - b\n  - c|")
        );
        assert_eq!(tab("- a|", true), None);
    }

    #[test]
    fn tab_in_a_quote_keeps_the_quote() {
        assert_eq!(
            tab("> - a\n> - b|", false).as_deref(),
            Some("> - a\n>   - b|")
        );
    }

    #[test]
    fn tab_is_a_list_key_only_in_one_list_item_line() {
        let at = |m: &str| {
            let (text, sel) = parse(m);
            is_list_item_at(&text, sel)
        };
        assert!(at("- a|"));
        assert!(at("> 1. «a»"));
        assert!(!at("text|"));
        assert!(!at("«- a\n- b»"));
        assert!(!at("```\n- a|"));
    }

    #[test]
    fn tab_skips_blank_lines_and_works_in_nested_ordered_lists() {
        assert_eq!(tab("- a\n\n- b|", false).as_deref(), Some("- a\n\n  - b|"));
        assert_eq!(
            tab("1. a\n   1. b\n   2. c|", false).as_deref(),
            Some("1. a\n   1. b\n      2. c|")
        );
        assert_eq!(
            tab("> - a\n>   - b|", true).as_deref(),
            Some("> - a\n> - b|")
        );
    }

    #[test]
    fn list_item_line_check() {
        assert!(is_list_item_line("  - a"));
        assert!(is_list_item_line("> 2) b"));
        assert!(!is_list_item_line("---"));
        assert!(!is_list_item_line("text"));
    }

    #[test]
    fn fenced_code_needs_a_matching_close() {
        assert!(in_fenced_code("```\nx\n", 4));
        assert!(!in_fenced_code("```\nx\n```\n", 10));
        // A shorter or other fence does not close it.
        assert!(in_fenced_code("````\n```\n~~~~\n", 14));
        // A backtick in the info string: inline code, no fence.
        assert!(!in_fenced_code("```x``` is code\n", 16));
        assert!(in_fenced_code("~~~x`y\n", 7));
        assert_eq!(
            enter("```x``` is code\n- a|").as_deref(),
            Some("```x``` is code\n- a\n- |")
        );
    }

    #[test]
    fn unwrap_needs_markers_that_belong_together() {
        assert_eq!(
            inline("«**a** and **b**»", InlineStyle::Bold),
            "**«**a** and **b**»**"
        );
        assert_eq!(inline("«*a* b *c*»", InlineStyle::Italic), "*«*a* b *c*»*");
        assert_eq!(inline("«*a **b** c*»", InlineStyle::Italic), "«a **b** c»");
    }

    #[test]
    fn markers_of_two_spans_around_a_selection_are_not_removed() {
        assert_eq!(
            inline("*foo*« bar »*baz*", InlineStyle::Italic),
            "*foo* *«bar»* *baz*"
        );
        assert_eq!(
            inline("**a**« b »**c**", InlineStyle::Bold),
            "**a** **«b»** **c**"
        );
        // One span around the selection: still removed.
        assert_eq!(inline("*a* and *«b»*", InlineStyle::Italic), "*a* and «b»");
        assert_eq!(inline("**x *«a»* y**", InlineStyle::Italic), "**x «a» y**");
    }

    #[test]
    fn line_commands_leave_fenced_code() {
        let code = "```bash\n# install\n- x\n```";
        let all = format!("«{code}»");
        assert_eq!(line(&all, LineCommand::Heading(PARAGRAPH_LEVEL)), all);
        assert_eq!(line(&all, LineCommand::Heading(2)), all);
        assert_eq!(line(&all, LineCommand::BulletList), all);
        // A fence that opens above the selection.
        assert_eq!(
            line(
                "```\n# in|stall\n```",
                LineCommand::Heading(PARAGRAPH_LEVEL)
            ),
            "```\n# in|stall\n```"
        );
        // Lines around the fence change; the fence does not.
        assert_eq!(
            line("«a\n```\nb\n```\nc»", LineCommand::BulletList),
            "«- a\n```\nb\n```\n- c»"
        );
        // A quote can hold a code block: Quote takes the fence too.
        assert_eq!(
            line("«```\nb\n```»", LineCommand::Quote),
            "«> ```\n> b\n> ```»"
        );
    }

    #[test]
    fn heading_line_check_skips_fences_in_the_lines() {
        assert!(!has_heading_line("```bash\n# install\n```"));
        assert!(has_heading_line("```\nx\n```\n# Title"));
        // A fence that opens above the lines is not seen.
        assert!(has_heading_line("# install"));
    }

    #[test]
    fn quote_on_a_mixed_selection_adds_no_second_level() {
        assert_eq!(line("«> a\n>\nb»", LineCommand::Quote), "«> a\n>\n> b»");
    }

    #[test]
    fn numbered_list_counts_each_level_on_its_own() {
        assert_eq!(
            line("«- a\n  - b\n  - c\n- d»", LineCommand::NumberedList),
            "«1. a\n  1. b\n  2. c\n2. d»"
        );
    }

    #[test]
    fn task_list_keeps_done_boxes_and_adds_a_space_to_a_bare_marker() {
        assert_eq!(
            line("«- [x] a\n- b»", LineCommand::TaskList),
            "«- [x] a\n- [ ] b»"
        );
        assert_eq!(line("-|", LineCommand::TaskList), "- [ ] |");
        assert_eq!(line("1.|", LineCommand::TaskList), "1. [ ] |");
    }

    #[test]
    fn heading_line_check_matches_remove_heading() {
        assert!(has_heading_line("## a"));
        assert!(has_heading_line("text\n> - # a\n"));
        assert!(!has_heading_line("text\n#tag\n"));
        assert!(!has_heading_line("    # code"));
        assert!(!has_heading_line(""));
        for marked in ["## a|", "«x\n# b»", "#ta|g", "    # co|de", "|"] {
            let (text, sel) = parse(marked);
            let removes = apply_line_command(&text, sel, LineCommand::Heading(PARAGRAPH_LEVEL));
            assert_eq!(has_heading_line(&text), removes.is_some(), "{marked:?}");
        }
    }

    #[test]
    fn heading_leaves_indented_code() {
        assert_eq!(line("    co|de", LineCommand::Heading(1)), "    co|de");
    }

    #[test]
    fn enter_after_the_highest_number_is_a_plain_enter() {
        assert_eq!(enter("999999999. a|"), None);
        assert_eq!(
            enter("999999998. a|").as_deref(),
            Some("999999998. a\n999999999. |")
        );
    }

    #[test]
    fn marker_spacing_follows_commonmark() {
        // A tab after the marker: a list item; the new item gets the tab.
        assert_eq!(enter("-\ta|").as_deref(), Some("-\ta\n-\t|"));
        // Five spaces: only one belongs to the marker.
        assert_eq!(enter("-     a|").as_deref(), Some("-     a\n- |"));
    }

    #[test]
    fn link_target_has_no_spaces() {
        let link = |m: &str| {
            let (text, sel) = parse(m);
            show(&text, &insert_link(&text, sel))
        };
        assert_eq!(link("«https://a b»"), "[https://a b](|)");
        assert_eq!(link("|x"), "[|]()x");
    }

    #[test]
    fn commands_work_with_multi_byte_text() {
        assert_eq!(inline("é«ü»é", InlineStyle::Bold), "é**«ü»**é");
        assert_eq!(inline("«🙂»", InlineStyle::Code), "`«🙂»`");
        assert_eq!(inline("**«ü»**", InlineStyle::Bold), "«ü»");
        assert_eq!(line("é|🙂", LineCommand::BulletList), "- é|🙂");
        assert_eq!(line("«é\n🙂»", LineCommand::Quote), "«> é\n> 🙂»");
        assert_eq!(enter("- é|🙂").as_deref(), Some("- é\n- |🙂"));
        assert_eq!(tab("- é\n- 🙂|", false).as_deref(), Some("- é\n  - 🙂|"));
    }

    #[test]
    fn commands_work_at_the_ends_of_the_text() {
        assert_eq!(inline("a «b»", InlineStyle::Italic), "a *«b»*");
        assert_eq!(inline("a «b»", InlineStyle::Code), "a `«b»`");
        assert_eq!(line("|", LineCommand::NumberedList), "1. |");
        assert_eq!(line("a|", LineCommand::Quote), "> a|");
        assert_eq!(
            line("x\n«a\nb»", LineCommand::Heading(2)),
            "x\n«## a\n## b»"
        );
    }

    #[test]
    fn commands_put_no_carriage_return_in_the_text() {
        for marked in ["- a|", "«a\nb»", "a|"] {
            let (text, sel) = parse(marked);
            let edits = [
                Some(toggle_inline(&text, sel.clone(), InlineStyle::Bold)),
                apply_line_command(&text, sel.clone(), LineCommand::Quote),
                continue_list(&text, sel.start),
            ];
            for edit in edits.into_iter().flatten() {
                assert!(!edit.text.contains('\r'));
            }
        }
    }
}
