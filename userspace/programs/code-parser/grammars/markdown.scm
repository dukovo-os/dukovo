; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; Markdown's blocks. The words in them are read by a grammar of their own,
; markdown-inline.scm.

[(atx_heading) (setext_heading)] @heading
[
  (list_marker_dot) (list_marker_minus) (list_marker_parenthesis)
  (list_marker_plus) (list_marker_star) (block_quote_marker)
  (task_list_marker_checked) (task_list_marker_unchecked) (thematic_break)
  (pipe_table_delimiter_row)
] @punctuation
(pipe_table_header "|" @punctuation)
(pipe_table_row "|" @punctuation)
(block_continuation) @punctuation
(fenced_code_block_delimiter) @punctuation
(info_string) @directive
[(code_fence_content) (indented_code_block)] @code
(link_reference_definition (link_label) @name)
(link_destination) @link
(link_title) @string
[(entity_reference) (numeric_character_reference) (backslash_escape)] @escape

(inline) @in.words
(pipe_table_cell) @in.words
(html_block) @in.html
(minus_metadata) @in.yaml
(plus_metadata) @in.toml
(code_fence_content) @in.named
