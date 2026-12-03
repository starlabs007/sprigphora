; Inline grammar for paragraph, heading and cell text.
((inline) @injection.content
  (#set! injection.language "sprig-md-inline")
  (#set! injection.combined))

; Table cells are not wrapped in (inline); inject the inline grammar there too.
((pipe_table_cell) @injection.content
  (#set! injection.language "sprig-md-inline")
  (#set! injection.combined))

; Fenced code by info string.
(fenced_code_block
  (info_string
    (language) @injection.language)
  (code_fence_content) @injection.content)

; Front matter (M-10).
((minus_metadata) @injection.content (#set! injection.language "yaml"))
((plus_metadata) @injection.content (#set! injection.language "toml"))
