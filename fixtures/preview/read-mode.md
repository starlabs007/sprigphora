---
title: Read mode fixture
tags: [preview, golden]
---

# Read mode

A paragraph with *emphasis*, **strong**, ~~strikethrough~~, `inline code`,
a [link to a heading](#tables), a [relative file](other.md), an autolink
www.example.com and a footnote[^1].\
This line comes after a hard line break.

## Lists

- First bullet
- Second bullet
  - Nested bullet
    - Deeper bullet
- [ ] Open task
- [x] Done task

3. Third
4. Fourth

## Quotes and alerts

> A plain quote with *style*.

> [!NOTE]
> Useful information.

> [!TIP]
> A helpful hint.

> [!IMPORTANT]
> Key information.

> [!WARNING]
> Urgent information.

> [!CAUTION]
> Risks of an action.

## Code

```rust
fn main() {
    println!("Hello, Sprigphora!");
}
```

## Tables

| Left | Center | Right |
| :--- | :----: | ----: |
| a    | `b`    | 1     |
| *c*  | d      | 22    |

## Images

![A sprig](images/sprig.png)

![Remote badge](https://example.com/badge.svg)

## Other blocks

<div class="note">raw <b>HTML</b> block</div>

---

[^1]: The footnote text.
