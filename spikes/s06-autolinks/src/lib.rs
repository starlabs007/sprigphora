//! S-06 spike: GFM extended autolinks as a post-pass on pulldown-cmark events.
//!
//! pulldown-cmark 0.13.6 has no extended autolinks (only CommonMark `<...>`).
//! This crate finds them in the *source text* under each run of `Text`
//! events, so every link keeps its exact source byte range.
//!
//! The rules follow the GFM spec (0.29-gfm, "Autolinks (extension)") and the
//! reference code in cmark-gfm `extensions/autolink.c` (what GitHub runs).
//! The code here is our own; it ports the rules, not the C code.

use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};
use std::ops::Range;

/// The parser options from TDD §6.1.
pub fn options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_GFM
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `www.example.com` (href gets `http://`).
    Www,
    /// `http://`, `https://`, `ftp://`.
    Url,
    /// `a@b.c` (href gets `mailto:`), or `mailto:` / `xmpp:` written out.
    Email,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoLink {
    /// Source bytes of the link text. `src[range]` is what the user typed.
    pub range: Range<usize>,
    pub href: String,
    pub kind: Kind,
}

// ---------------------------------------------------------------------------
// Event pass
// ---------------------------------------------------------------------------

/// A run of `Text` events with back-to-back source ranges.
struct Run {
    range: Range<usize>,
    /// The run starts the inline content of its block or line (cmark-gfm:
    /// nothing before it in the subject, or a line break before it).
    line_start: bool,
    /// Indices into the event list.
    events: Range<usize>,
}

fn runs(src: &str, events: &[(Event<'_>, Range<usize>)]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut cur: Option<Run> = None;
    let mut skip_depth = 0usize; // inside a link, image or code block
    let mut in_meta = false;
    let mut prev_starts_line = true;

    for (ix, (ev, range)) in events.iter().enumerate() {
        match ev {
            Event::Text(_) if skip_depth == 0 && !in_meta => {
                // Back to back, or with only the `\\` of an escape between.
                let joins = |r: &Run| {
                    r.range.end == range.start
                        || (r.range.end + 1 == range.start && src.as_bytes()[r.range.end] == b'\\')
                };
                if let Some(run) = cur.as_mut().filter(|r| joins(r)) {
                    run.range.end = range.end;
                    run.events.end = ix + 1;
                } else {
                    out.extend(cur.take());
                    cur = Some(Run {
                        range: range.clone(),
                        line_start: prev_starts_line,
                        events: ix..ix + 1,
                    });
                }
                prev_starts_line = false;
                continue;
            }
            Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => {
                skip_depth += 1
            }
            Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => skip_depth -= 1,
            Event::Start(Tag::MetadataBlock(_)) => in_meta = true,
            Event::End(TagEnd::MetadataBlock(_)) => in_meta = false,
            _ => {}
        }
        out.extend(cur.take());
        prev_starts_line = match ev {
            Event::SoftBreak | Event::HardBreak => true,
            Event::Start(t) => is_block(t),
            Event::End(_) => false,
            _ => false,
        };
    }
    out.extend(cur.take());
    out
}

fn is_block(t: &Tag<'_>) -> bool {
    !matches!(
        t,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

/// All extended autolinks in a parsed document, in source order.
pub fn find_autolinks(src: &str, events: &[(Event<'_>, Range<usize>)]) -> Vec<AutoLink> {
    let mut out = Vec::new();
    for run in runs(src, events) {
        scan_run(src, run.range, run.line_start, &mut out);
    }
    out
}

/// Parse `src` with the §6.1 options, then add the autolinks as
/// `Start(Link)` / `Text` / `End(Link)` events. All ranges stay source ranges.
pub fn parse_with_autolinks(src: &str) -> Vec<(Event<'_>, Range<usize>)> {
    let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
    with_autolinks(src, events)
}

pub fn with_autolinks<'a>(
    src: &'a str,
    events: Vec<(Event<'a>, Range<usize>)>,
) -> Vec<(Event<'a>, Range<usize>)> {
    let runs = runs(src, &events);
    let mut links_per_run: Vec<Vec<AutoLink>> = Vec::with_capacity(runs.len());
    let mut any = false;
    for run in &runs {
        let mut v = Vec::new();
        scan_run(src, run.range.clone(), run.line_start, &mut v);
        any |= !v.is_empty();
        links_per_run.push(v);
    }
    if !any {
        return events;
    }

    let mut out = Vec::with_capacity(events.len() + 8);
    let mut events = events.into_iter().enumerate().peekable();
    for (run, links) in runs.iter().zip(links_per_run) {
        // Copy the events before this run.
        while let Some((ix, _)) = events.peek() {
            if *ix >= run.events.start {
                break;
            }
            out.push(events.next().unwrap().1);
        }
        let run_events: Vec<_> = (0..run.events.len())
            .map(|_| events.next().unwrap().1)
            .collect();
        if links.is_empty() {
            out.extend(run_events);
        } else {
            split_run(src, run_events, &links, &mut out);
        }
    }
    out.extend(events.map(|(_, e)| e));
    out
}

/// Re-emit the `Text` events of one run with the links put in.
fn split_run<'a>(
    src: &'a str,
    run_events: Vec<(Event<'a>, Range<usize>)>,
    links: &[AutoLink],
    out: &mut Vec<(Event<'a>, Range<usize>)>,
) {
    // A Text event is "literal" when its text is the source slice. Entities
    // (`&amp;`) and escapes (`\_`) are not. A link edge that falls inside a
    // non-literal event moves to the start of that event.
    let snap = |pos: usize| -> usize {
        for (ev, r) in &run_events {
            if r.start < pos && pos < r.end {
                if let Event::Text(t) = ev {
                    if t.as_ref() != &src[r.clone()] {
                        return r.start;
                    }
                }
            }
        }
        pos
    };
    let links: Vec<AutoLink> = links
        .iter()
        .map(|l| AutoLink {
            range: snap(l.range.start)..snap(l.range.end),
            ..l.clone()
        })
        .filter(|l| !l.range.is_empty())
        .collect();

    let mut li = 0;
    let mut open: Option<&AutoLink> = None;
    for (ev, r) in run_events {
        let Event::Text(text) = ev else { unreachable!() };
        let literal = text.as_ref() == &src[r.clone()];
        let mut pos = r.start;
        loop {
            // Next edge inside or at the start of this event.
            let edge = match open {
                Some(l) => Some(l.range.end),
                None => links.get(li).map(|l| l.range.start),
            };
            match edge {
                Some(e) if e >= pos && e < r.end && (literal || e == r.start) => {
                    if e > pos {
                        out.push((Event::Text(CowStr::Borrowed(&src[pos..e])), pos..e));
                    }
                    pos = e;
                    match open.take() {
                        Some(l) => {
                            out.push((Event::End(TagEnd::Link), l.range.clone()));
                            li += 1;
                        }
                        None => {
                            let l = &links[li];
                            out.push((
                                Event::Start(Tag::Link {
                                    link_type: LinkType::Inline,
                                    dest_url: CowStr::from(l.href.clone()),
                                    title: CowStr::Borrowed(""),
                                    id: CowStr::Borrowed(""),
                                }),
                                l.range.clone(),
                            ));
                            open = Some(l);
                        }
                    }
                }
                _ => break,
            }
        }
        if pos == r.start {
            out.push((Event::Text(text), r));
        } else if pos < r.end {
            out.push((Event::Text(CowStr::Borrowed(&src[pos..r.end])), pos..r.end));
        }
    }
    if let Some(l) = open {
        // Link ends at the end of the run.
        out.push((Event::End(TagEnd::Link), l.range.clone()));
    }
}

// ---------------------------------------------------------------------------
// Scanner (on source bytes)
// ---------------------------------------------------------------------------

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// cmark-gfm `is_valid_hostchar`: not space, not punctuation.
/// Non-ASCII: we accept letters and digits (cmark-gfm uses the Unicode
/// punctuation table; the difference is small).
fn hostchar_at(b: &[u8], i: usize, hi: usize) -> Option<usize> {
    let c = b[i];
    if c < 0x80 {
        return (c.is_ascii_alphanumeric()).then_some(1);
    }
    let s = std::str::from_utf8(&b[i..hi.min(i + 4)]).unwrap_or_else(|e| {
        std::str::from_utf8(&b[i..i + e.valid_up_to()]).unwrap_or("")
    });
    let ch = s.chars().next()?;
    ch.is_alphanumeric().then_some(ch.len_utf8())
}

/// Scan `src[run]` and push the links found.
pub fn scan_run(src: &str, run: Range<usize>, line_start: bool, out: &mut Vec<AutoLink>) {
    let b = src.as_bytes();
    let (lo, hi) = (run.start, run.end);
    // Pass 1: www and url links (cmark-gfm does these while it parses inlines).
    let first = out.len();
    let mut consumed = lo;
    let mut i = lo;
    while i < hi {
        let c = b[i];
        if c == b'w' && www_left_ok(b, i, lo, line_start) {
            if let Some(end) = match_www(b, i, hi) {
                out.push(AutoLink {
                    range: i..end,
                    href: format!("http://{}", &src[i..end]),
                    kind: Kind::Www,
                });
                i = end;
                consumed = end;
                continue;
            }
        } else if c == b':' {
            if let Some((s, end)) = match_url(b, i, consumed, hi) {
                out.push(AutoLink {
                    range: s..end,
                    href: src[s..end].to_string(),
                    kind: Kind::Url,
                });
                i = end;
                consumed = end;
                continue;
            }
        }
        i += 1;
    }
    // Pass 2: e-mail in the text between those links (cmark-gfm postprocess).
    let found: Vec<Range<usize>> = out[first..].iter().map(|l| l.range.clone()).collect();
    let mut seg_start = lo;
    for r in found.iter().chain(std::iter::once(&(hi..hi))) {
        scan_email(src, seg_start, r.start, out);
        seg_start = r.end;
    }
    out[first..].sort_by_key(|l| l.range.start);
}

fn www_left_ok(b: &[u8], i: usize, lo: usize, line_start: bool) -> bool {
    if i == lo && line_start || i == 0 {
        return true;
    }
    let p = b[i - 1];
    is_space(p) || matches!(p, b'*' | b'_' | b'~' | b'(')
}

fn match_www(b: &[u8], i: usize, hi: usize) -> Option<usize> {
    if hi - i < 4 || &b[i..i + 4] != b"www." {
        return None;
    }
    let d = check_domain(b, i, hi, false);
    if d == 0 {
        return None;
    }
    let mut end = i + d;
    while end < hi && !is_space(b[end]) && b[end] != b'<' {
        end += 1;
    }
    let n = autolink_delim(&b[i..end]);
    (n > 0).then_some(i + n)
}

fn match_url(b: &[u8], colon: usize, consumed: usize, hi: usize) -> Option<(usize, usize)> {
    if hi - colon < 4 || b[colon + 1] != b'/' || b[colon + 2] != b'/' {
        return None;
    }
    let mut s = colon;
    while s > consumed && b[s - 1].is_ascii_alphabetic() {
        s -= 1;
    }
    let scheme = &b[s..colon];
    let ok = [&b"http"[..], b"https", b"ftp"]
        .iter()
        .any(|k| scheme.eq_ignore_ascii_case(k));
    let after = colon + 3;
    if !ok || after >= hi || hostchar_at(b, after, hi).is_none() {
        return None;
    }
    let d = check_domain(b, after, hi, true);
    if d == 0 {
        return None;
    }
    let mut end = after + d;
    while end < hi && !is_space(b[end]) && b[end] != b'<' {
        end += 1;
    }
    let n = autolink_delim(&b[colon..end]);
    (n > 0).then_some((s, colon + n))
}

/// cmark-gfm `check_domain`. Returns the domain length, or 0.
fn check_domain(b: &[u8], start: usize, hi: usize, allow_short: bool) -> usize {
    let size = hi - start;
    let (mut np, mut us1, mut us2) = (0usize, 0usize, 0usize);
    let mut i = 1;
    while i + 1 < size {
        if b[start + i] == b'\\' && i + 2 < size {
            i += 1;
        }
        let c = b[start + i];
        if c == b'_' {
            us2 += 1;
        } else if c == b'.' {
            us1 = us2;
            us2 = 0;
            np += 1;
        } else if c == b'-' {
        } else if let Some(n) = hostchar_at(b, start + i, hi) {
            i += n;
            continue;
        } else {
            break;
        }
        i += 1;
    }
    // Underscore in the last two segments: not a host name. (cmark-gfm skips
    // this check above 10 segments, against quadratic cost.)
    if (us1 > 0 || us2 > 0) && np <= 10 {
        return 0;
    }
    if allow_short || np > 0 { i.min(size) } else { 0 }
}

/// cmark-gfm `autolink_delim`: cut at `<`, then drop trailing punctuation,
/// unmatched `)` and a trailing entity-like `&name;`.
fn autolink_delim(d: &[u8]) -> usize {
    let mut end = d.len();
    let (mut opening, mut closing) = (0usize, 0usize);
    for (i, &c) in d.iter().enumerate() {
        match c {
            b'<' => {
                end = i;
                break;
            }
            b'(' => opening += 1,
            b')' => closing += 1,
            _ => {}
        }
    }
    while end > 0 {
        match d[end - 1] {
            b')' => {
                if closing <= opening {
                    return end;
                }
                closing -= 1;
                end -= 1;
            }
            b'?' | b'!' | b'.' | b',' | b':' | b'*' | b'_' | b'~' | b'\'' | b'"' => end -= 1,
            b';' => {
                if end < 2 {
                    end -= 1;
                    continue;
                }
                let mut n = end - 2;
                while n > 0 && d[n].is_ascii_alphabetic() {
                    n -= 1;
                }
                if n < end - 2 && d[n] == b'&' {
                    end = n;
                } else {
                    end -= 1;
                }
            }
            _ => return end,
        }
    }
    end
}

fn validate_protocol(proto: &[u8], d: &[u8], at: usize, rewind: usize, max_rewind: usize) -> bool {
    let len = proto.len();
    if len > max_rewind - rewind {
        return false;
    }
    let p = at - rewind - len;
    if &d[p..at - rewind] != proto {
        return false;
    }
    if len == max_rewind - rewind {
        return true;
    }
    !d[p - 1].is_ascii_alphanumeric()
}

/// cmark-gfm `postprocess_text`, on `src[lo..hi]`.
fn scan_email(src: &str, lo: usize, hi: usize, out: &mut Vec<AutoLink>) {
    let d = &src.as_bytes()[lo..hi];
    let (mut start, mut offset, mut remaining) = (0usize, 0usize, d.len());
    'outer: loop {
        if offset >= remaining {
            break;
        }
        let window = &d[start + offset..start + remaining];
        let Some(p) = window.iter().position(|&c| c == b'@') else {
            break;
        };
        let mut max_rewind = p;
        'found_at: loop {
            let at = start + offset + max_rewind;
            let (mut auto_mailto, mut is_xmpp) = (true, false);
            let mut rewind = 0;
            while rewind < max_rewind {
                let c = d[at - rewind - 1];
                if c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-' | b'_') {
                    rewind += 1;
                    // cmark-gfm scans the unescaped text: step over the `\\`
                    // of an escaped `.+-_`.
                    if !c.is_ascii_alphanumeric() && rewind < max_rewind && d[at - rewind - 1] == b'\\' {
                        rewind += 1;
                    }
                    continue;
                }
                if c == b':' {
                    if validate_protocol(b"mailto:", d, at, rewind, max_rewind) {
                        auto_mailto = false;
                        rewind += 1;
                        continue;
                    }
                    if validate_protocol(b"xmpp:", d, at, rewind, max_rewind) {
                        auto_mailto = false;
                        is_xmpp = true;
                        rewind += 1;
                        continue;
                    }
                }
                break;
            }
            if rewind == 0 {
                offset += max_rewind + 1;
                continue 'outer;
            }
            let lim = remaining - offset - max_rewind;
            let mut link_end = 1;
            let mut np = 0;
            while link_end < lim {
                let c = d[at + link_end];
                if c.is_ascii_alphanumeric() {
                } else if c == b'@' {
                    offset += max_rewind + 1;
                    max_rewind = link_end - 1;
                    continue 'found_at;
                } else if c == b'.' && link_end < lim - 1 && d[at + link_end + 1].is_ascii_alphanumeric() {
                    np += 1;
                } else if c == b'/' && is_xmpp {
                } else if c != b'-' && c != b'_' {
                    break;
                }
                link_end += 1;
            }
            let last = d[at + link_end - 1];
            if link_end < 2 || np == 0 || (!last.is_ascii_alphabetic() && last != b'.') {
                offset += max_rewind + link_end;
                continue 'outer;
            }
            let link_end = autolink_delim(&d[at..at + link_end]);
            if link_end == 0 {
                offset += max_rewind + 1;
                continue 'outer;
            }
            let s = lo + at - rewind;
            let e = lo + at + link_end;
            let text = &src[s..e];
            out.push(AutoLink {
                range: s..e,
                href: {
                    let t = unescape(text);
                    if auto_mailto { format!("mailto:{t}") } else { t }
                },
                kind: Kind::Email,
            });
            start += offset + max_rewind + link_end;
            remaining -= offset + max_rewind + link_end;
            offset = 0;
            continue 'outer;
        }
    }
}

/// Drop the `\\` of backslash escapes (for e-mail hrefs).
fn unescape(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut it = t.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' && it.peek().is_some_and(|n| n.is_ascii_punctuation()) {
            continue;
        }
        out.push(c);
    }
    out
}

/// Render to HTML (for the spec tests).
pub fn to_html(src: &str, autolinks: bool) -> String {
    let mut html = String::new();
    if autolinks {
        let events = parse_with_autolinks(src);
        pulldown_cmark::html::push_html(&mut html, events.into_iter().map(|(e, _)| e));
    } else {
        pulldown_cmark::html::push_html(&mut html, Parser::new_ext(src, options()));
    }
    html
}
