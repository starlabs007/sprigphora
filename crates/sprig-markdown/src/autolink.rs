//! GFM extended autolinks (M-2, TDD §6.1, decision C-10).
//!
//! pulldown-cmark 0.13.6 has no extended autolinks (only CommonMark `<...>`).
//! This module finds them in the *source text* under each run of `Text`
//! events, so every link keeps its exact source byte range.
//!
//! The rules follow the GFM spec (0.29-gfm, "Autolinks (extension)") and the
//! reference code in cmark-gfm `extensions/autolink.c` (what GitHub runs,
//! BSD-2-Clause; credited in `THIRD_PARTY_NOTICES.md`). The code here is our
//! own; it ports the rules, not the C code. Ported from spike S-06
//! (`spikes/s06-autolinks/`).

use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};
use std::ops::Range;

/// URL schemes that start a `scheme://` autolink (GFM spec, cmark-gfm).
const URL_SCHEMES: [&[u8]; 3] = [b"http", b"https", b"ftp"];
/// Written-out e-mail prefixes that cmark-gfm also links.
const MAILTO: &[u8] = b"mailto:";
/// Prefix of a `www.` autolink, and the scheme GFM adds to its href.
const WWW: &[u8] = b"www.";
const WWW_HREF_SCHEME: &str = "http://";
/// Scheme added to the href of a bare e-mail address.
const MAILTO_SCHEME: &str = "mailto:";
/// `://` after a URL scheme.
const SCHEME_SEP: &[u8] = b"://";
const XMPP: &[u8] = b"xmpp:";
/// cmark-gfm skips the underscore check for domains with more segments than
/// this, so the check cannot become quadratic (GHSA-29g3-96g3-jg6c).
const MAX_SEGMENTS_FOR_UNDERSCORE_CHECK: usize = 10;
/// Longest UTF-8 sequence, to decode one char from bytes.
const MAX_UTF8_LEN: usize = 4;

/// What made the autolink.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// `www.example.com` (href gets `http://`).
    Www,
    /// `http://`, `https://`, `ftp://`.
    Url,
    /// `a@b.c` (href gets `mailto:`), or `mailto:` / `xmpp:` written out.
    Email,
}

/// One extended autolink found in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoLink {
    /// Source bytes of the link text. `src[range]` is what the user typed.
    pub range: Range<usize>,
    /// Link target (`http://` or `mailto:` added where GFM adds it).
    pub href: String,
    /// What made the link.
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
/// `events` come from `Parser::into_offset_iter` with [`crate::options`].
pub fn find_autolinks(src: &str, events: &[(Event<'_>, Range<usize>)]) -> Vec<AutoLink> {
    let mut out = Vec::new();
    for run in runs(src, events) {
        scan_run(src, run.range, run.line_start, &mut out);
    }
    out
}

/// Events from pulldown-cmark plus the autolinks put in.
pub(crate) type Events<'a> = Vec<(Event<'a>, Range<usize>)>;

/// Add the autolinks to `events` as `Start(Link)` / `Text` / `End(Link)`
/// events. All ranges stay source ranges. The list gives the [`Kind`] of each
/// added `Start(Link)`, by its index in the result, in index order.
pub(crate) fn with_autolinks<'a>(
    src: &'a str,
    events: Events<'a>,
) -> (Events<'a>, Vec<(usize, Kind)>) {
    let runs = runs(src, &events);
    let mut links_per_run: Vec<Vec<AutoLink>> = Vec::with_capacity(runs.len());
    let mut any = false;
    for run in &runs {
        let mut v = Vec::new();
        scan_run(src, run.range.clone(), run.line_start, &mut v);
        any |= !v.is_empty();
        links_per_run.push(v);
    }
    let mut kinds = Vec::new();
    if !any {
        return (events, kinds);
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
            split_run(src, run_events, &links, &mut out, &mut kinds);
        }
    }
    out.extend(events.map(|(_, e)| e));
    (out, kinds)
}

/// Re-emit the `Text` events of one run with the links put in.
fn split_run<'a>(
    src: &'a str,
    run_events: Vec<(Event<'a>, Range<usize>)>,
    links: &[AutoLink],
    out: &mut Events<'a>,
    kinds: &mut Vec<(usize, Kind)>,
) {
    // A Text event is "literal" when its text is the source slice. Entities
    // (`&amp;`) and escapes (`\_`) are not. A link edge that falls inside a
    // non-literal event moves to the start of that event.
    let snap = |pos: usize| -> usize {
        for (ev, r) in &run_events {
            if r.start < pos
                && pos < r.end
                && let Event::Text(t) = ev
                && t.as_ref() != &src[r.clone()]
            {
                return r.start;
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
        let Event::Text(text) = ev else {
            unreachable!()
        };
        let literal = text.as_ref() == &src[r.clone()];
        let mut pos = r.start;
        loop {
            // Next edge inside or at the start of this event. An edge in the
            // gap before this event (the `\` of an escape, which has no
            // event) acts at the start of this event. (Bug in the spike:
            // the link stayed open over the escaped char. Found by the
            // proptest in tests/ranges.rs.)
            let edge = match open {
                Some(l) => Some(l.range.end),
                None => links.get(li).map(|l| l.range.start),
            }
            .map(|e| e.max(r.start));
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
                            kinds.push((out.len(), l.kind));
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
    let s = std::str::from_utf8(&b[i..hi.min(i + MAX_UTF8_LEN)])
        .unwrap_or_else(|e| std::str::from_utf8(&b[i..i + e.valid_up_to()]).unwrap_or(""));
    let ch = s.chars().next()?;
    ch.is_alphanumeric().then_some(ch.len_utf8())
}

/// Scan `src[run]` and push the links found. `line_start`: the run starts
/// the inline content of its block or line.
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
                    href: format!("{WWW_HREF_SCHEME}{}", &src[i..end]),
                    kind: Kind::Www,
                });
                i = end;
                consumed = end;
                continue;
            }
        } else if c == b':'
            && let Some((s, end)) = match_url(b, i, consumed, hi)
        {
            out.push(AutoLink {
                range: s..end,
                href: src[s..end].to_string(),
                kind: Kind::Url,
            });
            i = end;
            consumed = end;
            continue;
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
    if !b[i..hi].starts_with(WWW) {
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
    // `://` plus at least one host character.
    if hi - colon <= SCHEME_SEP.len() || !b[colon..hi].starts_with(SCHEME_SEP) {
        return None;
    }
    let mut s = colon;
    while s > consumed && b[s - 1].is_ascii_alphabetic() {
        s -= 1;
    }
    let scheme = &b[s..colon];
    let ok = URL_SCHEMES.iter().any(|k| scheme.eq_ignore_ascii_case(k));
    let after = colon + SCHEME_SEP.len();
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
    if (us1 > 0 || us2 > 0) && np <= MAX_SEGMENTS_FOR_UNDERSCORE_CHECK {
        return 0;
    }
    if allow_short || np > 0 {
        i.min(size)
    } else {
        0
    }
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
                    if !c.is_ascii_alphanumeric()
                        && rewind < max_rewind
                        && d[at - rewind - 1] == b'\\'
                    {
                        rewind += 1;
                    }
                    continue;
                }
                if c == b':' {
                    if validate_protocol(MAILTO, d, at, rewind, max_rewind) {
                        auto_mailto = false;
                        rewind += 1;
                        continue;
                    }
                    if validate_protocol(XMPP, d, at, rewind, max_rewind) {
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
                } else if c == b'.'
                    && link_end < lim - 1
                    && d[at + link_end + 1].is_ascii_alphanumeric()
                {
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
                    if auto_mailto {
                        format!("{MAILTO_SCHEME}{t}")
                    } else {
                        t
                    }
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
