---
title: All tokens
tags: [spike, markdown]
draft: true
---

# Heading 1 with *emphasis*
## Heading 2 with `code`
### Heading 3
#### Heading 4
##### Heading 5
###### Heading 6

Setext heading 1
================

Setext heading 2
----------------

Plain text with *emphasis*, _emphasis_, **strong**, __strong__,
***strong emphasis***, ~~strikethrough~~ and `inline code`.

A [link](https://example.com "Link title"), a [reference link][ref],
a [collapsed][] link, a [shortcut] link, an autolink <https://example.com>
and an email <me@example.com>. Escape: \*not emphasis\*. Entity: &amp; &#169;

![Image alt text](images/picture.png "Image title")

Footnote reference[^1] in text.

[^1]: The footnote text.

[ref]: https://example.com/ref "Reference title"
[collapsed]: https://example.com/collapsed

- List item one
- List item two
  1. Ordered nested
  2) Paren nested
* Star item
+ Plus item

- [ ] Open task
- [x] Done task

> A quote with **strong** text
> continues here.
>
> > Nested quote.

> [!NOTE]
> A GFM alert.

| Left | Center | Right |
| :--- | :----: | ----: |
| a    | `b`    | **c** |
| d    | e      | f     |

```rust
fn main() {
    let x = 42; // comment
    println!("hello {x}");
}
```

```python
def hello(name: str) -> None:
    print(f"hi {name}")
```

    indented code block

<div align="center">
  <b>HTML block</b>
</div>

Inline <kbd>HTML</kbd> tag.

***

Line with a hard break  
next line.
