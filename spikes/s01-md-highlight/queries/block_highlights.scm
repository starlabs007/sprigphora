; Sprigphora Markdown block highlights (spike S-01).
; Capture names are `md.*` tokens (TDD §7.2, PRD A-3a).
; Later patterns win over earlier ones for the same bytes.

; Front matter (M-10). The YAML/TOML injection colors the content on top.
(minus_metadata) @md.front_matter
(plus_metadata) @md.front_matter

; ATX headings: marker and text per level.
(atx_heading (atx_h1_marker) heading_content: (_) @md.heading.text.1)
(atx_heading (atx_h2_marker) heading_content: (_) @md.heading.text.2)
(atx_heading (atx_h3_marker) heading_content: (_) @md.heading.text.3)
(atx_heading (atx_h4_marker) heading_content: (_) @md.heading.text.4)
(atx_heading (atx_h5_marker) heading_content: (_) @md.heading.text.5)
(atx_heading (atx_h6_marker) heading_content: (_) @md.heading.text.6)
(atx_h1_marker) @md.heading.marker.1
(atx_h2_marker) @md.heading.marker.2
(atx_h3_marker) @md.heading.marker.3
(atx_h4_marker) @md.heading.marker.4
(atx_h5_marker) @md.heading.marker.5
(atx_h6_marker) @md.heading.marker.6

; Setext headings.
(setext_heading heading_content: (_) @md.heading.text.1 (setext_h1_underline))
(setext_heading heading_content: (_) @md.heading.text.2 (setext_h2_underline))
(setext_h1_underline) @md.heading.marker.1
(setext_h2_underline) @md.heading.marker.2

; Quotes.
(block_quote) @md.quote
(block_quote_marker) @md.quote.marker
(block_quote (block_continuation) @md.quote.marker)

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

; Code blocks. Fence content gets the injected language on top.
(indented_code_block) @md.code.block
(fenced_code_block) @md.code.block
(fenced_code_block_delimiter) @md.syntax
(info_string) @md.code.info

; Tables.
(pipe_table_header) @md.table.header
(pipe_table_delimiter_row) @md.table.delimiter
(pipe_table_header "|" @md.table.pipe)
(pipe_table_row "|" @md.table.pipe)
(pipe_table_delimiter_row "|" @md.table.pipe)

; Link reference definitions.
(link_reference_definition (link_label) @md.link.text)
(link_reference_definition (link_destination) @md.link.url)
(link_reference_definition (link_title) @md.link.title)

; Raw HTML, rules, escapes.
(html_block) @md.html
(thematic_break) @md.syntax
(backslash_escape) @md.escape
