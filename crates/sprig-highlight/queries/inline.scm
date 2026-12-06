; Markdown inline highlights (TDD §7.2, C-2), tree-sitter-md inline grammar.
;
; Runs on one `inline` or `pipe_table_cell` node of the block tree at a
; time. Capture names and priority: as in block.scm. Inline captures win
; over block captures.

; Spans.
(emphasis) @md.emphasis
(strong_emphasis) @md.strong
(strikethrough) @md.strikethrough
(code_span) @md.code.inline

; Links.
(inline_link (link_text) @md.link.text)
(inline_link (link_destination) @md.link.url)
(inline_link (link_title) @md.link.title)
(full_reference_link (link_text) @md.link.text)
(full_reference_link (link_label) @md.link.url)
(collapsed_reference_link (link_text) @md.link.text)
(shortcut_link (link_text) @md.link.text)
[(uri_autolink) (email_autolink)] @md.link.url

; Footnote references `[^1]` parse as shortcut links (tree-sitter-md has no
; footnote node).
((shortcut_link (link_text) @md.footnote)
  (#match? @md.footnote "^\\^"))

; GFM alert labels `[!NOTE]` (M-3) parse as shortcut links too. GitHub
; accepts any letter case. The query cannot check that the label is on the
; first line of a quote, so `[!NOTE]` elsewhere gets the style too.
((shortcut_link (link_text) @md.alert.label)
  (#match? @md.alert.label "^!(?i:note|tip|important|warning|caution)$"))

; Images.
(image) @md.image
(image (image_description) @md.image.alt)
(image (link_destination) @md.link.url)
(image (link_title) @md.link.title)

; HTML, escapes, entities.
(html_tag) @md.html
(backslash_escape) @md.escape
[(entity_reference) (numeric_character_reference)] @md.escape

; Syntax markers (dim). Last, so they win over the span styles.
(emphasis_delimiter) @md.syntax.marker
(code_span_delimiter) @md.syntax.marker
(inline_link ["[" "]" "(" ")"] @md.syntax.marker)
(full_reference_link ["[" "]"] @md.syntax.marker)
(collapsed_reference_link ["[" "]"] @md.syntax.marker)
(shortcut_link ["[" "]"] @md.syntax.marker)
(image ["!" "[" "]" "(" ")"] @md.syntax.marker)
(hard_line_break) @md.syntax.marker
