; Markdown block highlights (TDD §7.2, C-2), tree-sitter-md block grammar.
;
; Capture names are `md.` + an `MdToken` key (sprig-theme). A test checks
; that every name maps to a token.
;
; Priority: where captures overlap, a later pattern wins over an earlier one
; for each style field (font, color, ...). Inline captures win over block
; captures. So: general patterns first, syntax markers last.

; Front matter (M-10). The UI colors the YAML or TOML content on top.
(minus_metadata) @md.front_matter
(plus_metadata) @md.front_matter

; Quotes. The text first, the markers later.
(block_quote) @md.quote

; Code blocks. The UI colors fence content by its language on top (M-8).
(indented_code_block) @md.code.block
(fenced_code_block) @md.code.block
(info_string) @md.code.info

; ATX headings: marker and text per level.
(atx_heading (atx_h1_marker) heading_content: (_) @md.heading.1.text)
(atx_heading (atx_h2_marker) heading_content: (_) @md.heading.2.text)
(atx_heading (atx_h3_marker) heading_content: (_) @md.heading.3.text)
(atx_heading (atx_h4_marker) heading_content: (_) @md.heading.4.text)
(atx_heading (atx_h5_marker) heading_content: (_) @md.heading.5.text)
(atx_heading (atx_h6_marker) heading_content: (_) @md.heading.6.text)
(atx_h1_marker) @md.heading.1.marker
(atx_h2_marker) @md.heading.2.marker
(atx_h3_marker) @md.heading.3.marker
(atx_h4_marker) @md.heading.4.marker
(atx_h5_marker) @md.heading.5.marker
(atx_h6_marker) @md.heading.6.marker

; Setext headings: the underline is the marker.
(setext_heading heading_content: (_) @md.heading.1.text (setext_h1_underline))
(setext_heading heading_content: (_) @md.heading.2.text (setext_h2_underline))
(setext_h1_underline) @md.heading.1.marker
(setext_h2_underline) @md.heading.2.marker

; Lists and tasks.
[
  (list_marker_minus)
  (list_marker_plus)
  (list_marker_star)
  (list_marker_dot)
  (list_marker_parenthesis)
] @md.list.marker
(task_list_marker_unchecked) @md.task.open
(task_list_marker_checked) @md.task.done

; Tables.
(pipe_table_header) @md.table.header
(pipe_table_delimiter_row) @md.table.delimiter
(pipe_table_header "|" @md.table.pipe)
(pipe_table_row "|" @md.table.pipe)
(pipe_table_delimiter_row "|" @md.table.pipe)

; Link reference definitions. tree-sitter-md parses most footnote
; definitions `[^1]: text` as paragraphs (the inline query styles them),
; but `[^1]: https://x` as a definition: its label gets the footnote style.
(link_reference_definition (link_label) @md.link.text)
(link_reference_definition (link_destination) @md.link.url)
(link_reference_definition (link_title) @md.link.title)
((link_reference_definition (link_label) @md.footnote)
  (#match? @md.footnote "^\\[\\^"))

; Raw HTML, escapes.
(html_block) @md.html
(backslash_escape) @md.escape
[(entity_reference) (numeric_character_reference)] @md.escape

; Syntax markers (dim). Last, so they win.
(block_quote_marker) @md.quote.marker
; On the lines after the first, the `>` of a quote is in a
; block_continuation (inside the inline node). A continuation of a list
; item has spaces only.
((block_continuation) @md.quote.marker
  (#match? @md.quote.marker ">"))
(fenced_code_block_delimiter) @md.syntax.marker
(thematic_break) @md.syntax.marker
