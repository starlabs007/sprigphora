# S-06 (Spike): GFM extended autolinks in pulldown-cmark (M-2)

Issue: #7. Throwaway code. Not part of the app workspace.

## Result

**pulldown-cmark 0.13.6 (the current release) does not do GFM extended
autolinks.** It does CommonMark `<https://...>` autolinks only.
`ENABLE_GFM` turns on alert kinds only. There is no option for bare `www.`,
`http(s)://`, `ftp://` or e-mail text.

**Decision (C-10): our own post-pass on `Text` events in `sprig-markdown`.**
It scans the *source bytes* under each run of `Text` events with the GFM
rules (a port of cmark-gfm `extensions/autolink.c`, what GitHub runs), so
every link has its exact source byte range. `linkify` is not used.

- GFM spec "Autolinks (extension)" examples: **11/11 pass** with the pass;
  pulldown-cmark alone fails **11/11**.
- Whole GFM spec (672 examples): only the 16 autolink-related outputs
  change, no other output changes (details below).
- Cost on 1 MB: **about 3 ms** to find the links in a realistic file
  (parse alone: 4 ms), linear on all bad inputs we tried (max 4.4 ms).
- About 600 lines of Rust with comments, no new dependency.

## What we tried

### 1. pulldown-cmark alone

- Code search in 0.13.6: the only autolink code is `scan_autolink` for
  `<...>` (`LinkType::Autolink` / `LinkType::Email`). No extended
  autolinks behind any `Options` flag.
- `tests/spec.rs` `baseline_pulldown_fails_all`: with the TDD §6.1 options,
  all 11 spec examples render as plain text.

### 2. Our own post-pass (`src/lib.rs`) — chosen

How it works:

1. Parse with `into_offset_iter()` (TDD §6.1 options).
2. Group `Text` events into **runs**: back-to-back source ranges. A gap of
   one `\` (backslash escape) also joins a run. Skip text inside links,
   images, code blocks and front matter. Code spans, inline HTML and HTML
   blocks are not `Text`, so they are skipped by design.
3. Scan the source of each run (not the event text, so entities like
   `&amp;` keep their source bytes):
   - `www.` at the run start, after whitespace or after `*` `_` `~` `(`,
     then a valid domain (segments of letters, digits, `_`, `-`; at least
     one `.`; no `_` in the last two segments).
   - `http://`, `https://`, `ftp://` (any case; the scheme must be the
     whole run of letters before `:`), then a host character.
   - E-mail: `local@domain` with the GFM character rules; also written-out
     `mailto:` and `xmpp:` (as cmark-gfm does).
   - Then the end rules: cut at `<`; drop trailing `? ! . , : * _ ~ ' "`;
     drop unmatched trailing `)`; drop a trailing `&name;`.
4. Output: `AutoLink { range, href, kind }` (`find_autolinks`), or the
   event stream with `Start(Link)` / `Text` / `End(Link)` put in
   (`with_autolinks`). All ranges stay source ranges (tested).

"Run start" means: first text of a block (paragraph, heading, table cell,
item) or first text after a line break. So `>www.a.com` and table cells link
as in cmark-gfm.

### 3. `linkify` 0.12 (MIT OR Apache-2.0) — rejected

`tests/linkify.rs`, 24 cases from the spec plus 3 "not a link" cases, with
`url_must_have_scheme(false)`: **wrong on 8/24**. It links `example.com`,
`foo://bar.baz` and `xwww.a.com`; it does not link `a.b-c_d@a.b`; it cuts
`(business))+ok` and keeps `&hl` of `&hl;`; it finds `xyz.example` in
`hello@mail+xyz.example`. Its rules are its own, not GFM, and it has no
switch to make them GFM. We would need a filter around it that is about as
big as the scanner.

### 4. Other parser (for example `comrak`) — not tried

It has GFM autolinks, but the block model, the editor highlighter (C-2) and
all of §6 are on pulldown-cmark. Not worth the change for one feature.

## Whole spec (`examples/spec_diff.rs`)

Every example of cmark-gfm `test/spec.txt`, rendered without and with the
pass (exact HTML compare):

| | Exact pass |
| --- | --- |
| pulldown-cmark alone | 619 / 672 |
| with the pass | 625 / 672 |

16 outputs change:

- 11 autolink extension examples: now pass.
- 5 core CommonMark examples (610, 614, 616, 619, 620) now "fail". They are
  the core spec cases that say bare `http://example.com`, `foo@bar.example.com`
  and broken `<...>` are **not** links, which is true only with the
  extension off. cmark-gfm with the extension on links them the same way
  we do (we checked against its code; for 614 `<foo\+@bar.example.com>` this
  needed the fix in "Escapes" below).

No other output changes. The 47 examples that fail in both cases are
pulldown-cmark's own differences from cmark-gfm (not part of this spike).

## Edge cases (`tests/edge.rs`, all pass)

- Source ranges with non-ASCII text (`www.exämple.com/ä`), CRLF lines.
- No link in code spans, indented and fenced code, link text, link
  destinations, image alt, `<...>` autolinks, HTML blocks, inline HTML,
  front matter.
- Left edge: `xwww.a.com` no; `*www.a.com*`, `~~...~~`, `(...)`, `> `,
  `>`, list item, heading, table cell, second line: yes.
- Domains: `_` in the last two segments: no; `http://localhost:8080/x`: yes
  (url links need no `.`), `http://ä.de`: yes.
- Entities: `&amp;` inside a link keeps its source bytes; the link text
  event is split correctly. Trailing `&amp;` is dropped.
- Escapes: `www.a.com/a\_b` is one link. `foo\+@bar.example.com` links as
  `foo+@...` (cmark-gfm scans e-mail in the unescaped text, so the e-mail
  rewind steps over `\` and the href drops it).
- Event stream: balanced `Start(Link)` / `End(Link)`, every split `Text` is
  its source slice, `dest_url` ends with the link's source text.

## Known differences from cmark-gfm

From cmark-gfm's code: it finds `www.` and `http://` links *while* it parses inlines, so a
link can take characters that pulldown-cmark has already made into other
inlines. We stop at the run edge:

- `www.a.com/*b*`: cmark-gfm links `www.a.com/*b`; we link `www.a.com/` and
  `b` is emphasis.
- `` www.a.com/`x` ``: cmark-gfm links over the backticks; we stop at the
  code span.
- `[see www.a.com` (no closing `]`): cmark-gfm does not link inside an open
  bracket; we do.
- Non-ASCII host characters: we accept Unicode letters and digits;
  cmark-gfm uses its Unicode punctuation table (same result for normal
  IDN domains).

All are rare in real notes. Test `known_differences` records the first and
third.

## Cost (`examples/bench.rs`, release, Apple Silicon, best of 7)

1 MB inputs. "find" = runs + scan (what the block model needs). "split" =
also rebuild the event list (only needed for the HTML test path).

| Input | Parse | Find | Find + split |
| --- | --- | --- | --- |
| Mixed Markdown (14 436 links) | 3.9 ms | 3.0 ms | 8.6 ms |
| Prose, no links | 1.3 ms | 1.1 ms | 1.2 ms |
| `a@ ` × N | 0.3 ms | 2.9 ms | 2.9 ms |
| `www.` × N | 0.3 ms | 3.1 ms | 3.1 ms |
| `a.b.c@d.e@f.g@` × N | 0.3 ms | 4.0 ms | 4.0 ms |
| `_www.a_b_` × N (cmark-gfm CVE GHSA-29g3-96g3-jg6c shape) | 2.6 ms | 2.8 ms | 2.9 ms |
| ` www.x_y` × N (failing domains) | 1.6 ms | 4.4 ms | 4.4 ms |

All linear. We keep cmark-gfm's guard: domains with more than 10 segments
skip the underscore check (it stops the quadratic case). The parse runs on
the background executor after a 100 ms debounce (TDD §6.3), so 3–4 ms more
at 1 MB is fine. In the app, the block model makes `Inline::Link` from
`AutoLink` directly; it does not need the event rebuild.

## For the app (`sprig-markdown`)

- Move `scan_run` and the run grouping into `sprig-markdown`; call it while
  building `Block::inlines` (TDD §6.2), with `kind = Autolink(Www|Url|Email)`.
- Port the tests in `tests/spec.rs` and `tests/edge.rs`.
- Credit cmark-gfm (BSD-2-Clause) in the third-party notices: the rules
  are a close port of its `autolink.c`.

## Run

```sh
cargo test
cargo run --release --example bench
cargo run --example spec_diff -- path/to/cmark-gfm/test/spec.txt
```

The spec examples in `tests/spec.rs` come from the GFM spec (github/cmark-gfm
`test/spec.txt`, CC-BY-SA 4.0).
