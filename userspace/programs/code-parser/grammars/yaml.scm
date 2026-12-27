; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; YAML.

(block_mapping_pair key: (_) @key)
(flow_pair key: (_) @key)
[(double_quote_scalar) (single_quote_scalar) (block_scalar)] @string
(escape_sequence) @escape
[(integer_scalar) (float_scalar) (timestamp_scalar)] @number
[(boolean_scalar) (null_scalar)] @constant
[(anchor) (alias)] @name
(tag) @type
[(yaml_directive) (tag_directive) (reserved_directive)] @directive
(comment) @comment
["-" "?" ":" "," "[" "]" "{" "}" "---" "..."] @punctuation
