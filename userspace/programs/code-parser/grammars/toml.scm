; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; TOML.

[(table ["[" "]"] @punctuation) (table_array_element ["[[" "]]"] @punctuation)]
(table [(bare_key) (quoted_key) (dotted_key)] @heading)
(table_array_element [(bare_key) (quoted_key) (dotted_key)] @heading)
(pair [(bare_key) (quoted_key) (dotted_key)] @key)
(string) @string
(escape_sequence) @escape
[(integer) (float)] @number
[(local_date) (local_time) (local_date_time) (offset_date_time)] @number
(boolean) @constant
(comment) @comment
["=" "," "[" "]" "{" "}"] @punctuation
