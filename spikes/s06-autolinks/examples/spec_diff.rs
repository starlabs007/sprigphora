//! Run every example of the GFM spec with and without the pass.
//! Usage: cargo run --example spec_diff -- path/to/cmark-gfm/test/spec.txt
//! Prints the examples whose output the pass changes, and pass counts.

use s06_autolinks::to_html;

fn main() {
    let path = std::env::args().nth(1).expect("path to spec.txt");
    let spec = std::fs::read_to_string(path).unwrap();
    let fence = "````````````````````````````````";
    let (mut n, mut pass_before, mut pass_after, mut changed) = (0, 0, 0, 0);
    let mut lines = spec.lines();
    while let Some(line) = lines.next() {
        let Some(rest) = line.strip_prefix(&format!("{fence} example")) else { continue };
        let ext = rest.trim().to_string();
        let mut md = String::new();
        let mut html = String::new();
        let mut in_html = false;
        for l in lines.by_ref() {
            if l == fence {
                break;
            }
            if l == "." && !in_html {
                in_html = true;
                continue;
            }
            let l = l.replace('→', "\t");
            if in_html { html += &l; html.push('\n') } else { md += &l; md.push('\n') }
        }
        n += 1;
        let before = to_html(&md, false);
        let after = to_html(&md, true);
        pass_before += (before == html) as u32;
        pass_after += (after == html) as u32;
        if before != after {
            changed += 1;
            let tag = if after == html { "now passes" } else if before == html { "NOW FAILS" } else { "still fails" };
            println!("example {n} [{ext}] changed, {tag}");
            if after != html {
                println!("  md:    {md:?}\n  got:   {after:?}\n  want:  {html:?}");
            }
        }
    }
    println!("{n} examples; exact pass without pass: {pass_before}, with pass: {pass_after}; changed: {changed}");
}
