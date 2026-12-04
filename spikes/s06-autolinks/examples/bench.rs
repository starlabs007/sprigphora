//! Cost on 1 MB files. Usage: cargo run --release --example bench

use pulldown_cmark::Parser;
use s06_autolinks::{find_autolinks, options, with_autolinks};
use std::time::{Duration, Instant};

const BLOCK: &str = "## Section with www.example.com\n\n\
Some prose that talks about things, with a link to https://docs.rs/pulldown-cmark/0.13.6/pulldown_cmark/ \
and to www.commonmark.org/help, plus *emphasis*, `code` and **strong** text. Mail me at \
someone.name+tag@example.org (or not). Here is a [real link](https://a.b/c) and <https://auto.link>.\n\
A second line with no links at all, only words and words and more words to fill the line.\n\n\
- item one http://x.y/z?q=(a)\n- item two &amp; entity\n- [ ] task www.task.io\n\n\
| a | b |\n|---|---|\n| www.cell.com | foo@bar.baz |\n\n\
```rust\nlet url = \"http://in.code.block/not/linked\";\n```\n\n\
> Quote with ftp://files.example.net/pub. End.\n\n";

fn make(unit: &str) -> String {
    let mut s = String::with_capacity(1 << 20);
    while s.len() < 1 << 20 {
        s.push_str(unit);
    }
    s
}

fn best(mut f: impl FnMut()) -> Duration {
    (0..7).map(|_| { let t = Instant::now(); f(); t.elapsed() }).min().unwrap()
}

fn run(name: &str, src: &str) {
    let parse = best(|| { let v: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect(); std::hint::black_box(v); });
    let events: Vec<_> = Parser::new_ext(src, options()).into_offset_iter().collect();
    let find = best(|| { std::hint::black_box(find_autolinks(src, &events)); });
    let n = find_autolinks(src, &events).len();
    let split = best(|| { std::hint::black_box(with_autolinks(src, events.clone())); });
    let clone = best(|| { std::hint::black_box(events.clone()); });
    println!(
        "{name:<22} {:>5} KB  parse {:>7.2?}  find {:>7.2?} ({n} links)  find+split {:>7.2?} (incl. clone {:>6.2?})",
        src.len() / 1024, parse, find, split, clone
    );
}

fn main() {
    run("mixed markdown", &make(BLOCK));
    run("prose, no links", &make("Plain words in a long paragraph without any links in it at all.\n"));
    run("many '@'", &make("a@ "));
    run("'@@@@' no space", &make("@"));
    run("many 'www.'", &make("www."));
    run("'www.a' no space", &make("www.a"));
    run("many 'http://'", &make("http://"));
    run("long url '(' ')'", &format!("http://a.b/{}", make("()")));
    run("underscored domain", &format!("www.{}", make("a_b.")));
    run("email chains", &make("a.b.c@d.e@f.g@"));
    run("_www. with _ (CVE)", &make("_www.a_b_"));
    run("www. short fails", &make(" www.x_y"));
}
