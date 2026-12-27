; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; The words of a Markdown block.

(strong_emphasis) @strong
(emphasis) @emphasis
(strikethrough) @struck
(code_span) @code
(latex_block) @code
[(emphasis_delimiter) (code_span_delimiter) (latex_span_delimiter)] @punctuation
[(link_destination) (uri_autolink) (email_autolink)] @link
[(link_text) (image_description)] @name
(link_label) @name
(link_title) @string
(html_tag) @directive
[(backslash_escape) (entity_reference) (numeric_character_reference) (hard_line_break)] @escape
