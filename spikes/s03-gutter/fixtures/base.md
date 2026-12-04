# Gutter marks demo

This file is the "index" version. The window shows an edited buffer and
diffs it against this text 300 ms after each change.

## Section one

- first item
- second item
- third item

A long paragraph that soft-wraps in a narrow window, so we can see that a mark covers every wrapped row of its line and not only the first one. It goes on for a while with more words to make sure it wraps at least two or three times in the demo window.

## Section two

Line that will be deleted in the buffer.
Another line that will be deleted.

Plain line kept as is.

```rust
fn main() {
    println!("hello");
}
```

Last line.
