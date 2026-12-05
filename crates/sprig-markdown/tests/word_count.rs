//! Word count of the rendered text (status bar, PRD §6).

fn words(src: &str) -> usize {
    sprig_markdown::parse(src, 0).word_count()
}

#[test]
fn counts_rendered_words_only() {
    assert_eq!(words(""), 0);
    assert_eq!(words("# Title\n\nOne two three.\n"), 4);
    // Markup is not a word; inlines next to each other are one word.
    assert_eq!(words("Hello, *world*! **a**b `code span`\n"), 5);
    // Link text counts, the target does not.
    assert_eq!(words("[two words](https://example.com/a-b)\n"), 2);
    // Image alt text does not count.
    assert_eq!(words("![alt text](img.png) after\n"), 1);
    // Lists, quotes and tables.
    assert_eq!(words("- one\n- two three\n\n> four\n"), 4);
    assert_eq!(words("| a | b c |\n| - | - |\n| d | e |\n"), 5);
}

#[test]
fn skips_front_matter_code_blocks_and_html() {
    let src = "---\ntitle: Not counted\n---\n\nWord\n\n```rust\nfn main() {}\n```\n\n    indented code\n\n<div>html block</div>\n";
    assert_eq!(words(src), 1);
}
