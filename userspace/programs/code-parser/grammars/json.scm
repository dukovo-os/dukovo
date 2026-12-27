; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; JSON, JSON with comments and JSON Lines. A key is a string too: of two
; that hold the same bytes, the pattern that comes first is told.

(pair key: (string) @key)
(string) @string
(escape_sequence) @escape
(number) @number
[(true) (false) (null)] @constant
(comment) @comment
["{" "}" "[" "]" "," ":"] @punctuation
