; Sprigphora Markdown inline highlights (spike S-01).
;
; This grammar is an injected layer. In injected layers gpui-component
; drops a capture that starts inside an earlier capture, unless the pattern
; sets `highlight.allow-overlap`. Nested Markdown (strong in emphasis,
; markers inside spans) needs overlap, so every pattern sets it.
; Overlapping styles merge field by field; later patterns win.

; Spans.
((emphasis) @md.emphasis (#set! highlight.allow-overlap))
((strong_emphasis) @md.strong (#set! highlight.allow-overlap))
((strikethrough) @md.strike (#set! highlight.allow-overlap))
((code_span) @md.code (#set! highlight.allow-overlap))

; Links.
((inline_link (link_text) @md.link.text) (#set! highlight.allow-overlap))
((inline_link (link_destination) @md.link.url) (#set! highlight.allow-overlap))
((inline_link (link_title) @md.link.title) (#set! highlight.allow-overlap))
((full_reference_link (link_text) @md.link.text) (#set! highlight.allow-overlap))
((full_reference_link (link_label) @md.link.url) (#set! highlight.allow-overlap))
((collapsed_reference_link (link_text) @md.link.text) (#set! highlight.allow-overlap))
((shortcut_link (link_text) @md.link.text) (#set! highlight.allow-overlap))
([(uri_autolink) (email_autolink)] @md.link.url (#set! highlight.allow-overlap))

; Footnote references and definitions `[^1]` parse as shortcut links.
((shortcut_link (link_text) @md.footnote)
  (#match? @md.footnote "^\\^")
  (#set! highlight.allow-overlap))

; GFM alert labels `[!NOTE]` (M-3) parse as shortcut links too.
((shortcut_link (link_text) @md.alert)
  (#match? @md.alert "^!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)$")
  (#set! highlight.allow-overlap))

; Images.
((image) @md.image (#set! highlight.allow-overlap))
((image (image_description) @md.image.alt) (#set! highlight.allow-overlap))
((image (link_destination) @md.link.url) (#set! highlight.allow-overlap))
((image (link_title) @md.link.title) (#set! highlight.allow-overlap))

; HTML, escapes, entities.
((html_tag) @md.html (#set! highlight.allow-overlap))
((backslash_escape) @md.escape (#set! highlight.allow-overlap))
([(entity_reference) (numeric_character_reference)] @md.escape (#set! highlight.allow-overlap))

; Syntax markers (dim). Last, so they win over the span styles.
((emphasis_delimiter) @md.syntax (#set! highlight.allow-overlap))
((code_span_delimiter) @md.syntax (#set! highlight.allow-overlap))
((inline_link ["[" "]" "(" ")"] @md.syntax) (#set! highlight.allow-overlap))
((full_reference_link ["[" "]"] @md.syntax) (#set! highlight.allow-overlap))
((collapsed_reference_link ["[" "]"] @md.syntax) (#set! highlight.allow-overlap))
((shortcut_link ["[" "]"] @md.syntax) (#set! highlight.allow-overlap))
((image ["!" "[" "]" "(" ")"] @md.syntax) (#set! highlight.allow-overlap))
((hard_line_break) @md.syntax (#set! highlight.allow-overlap))
