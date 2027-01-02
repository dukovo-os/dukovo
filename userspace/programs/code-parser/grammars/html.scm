; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; HTML, and XML as far as it looks the same.

(tag_name) @keyword
(erroneous_end_tag_name) @error
(attribute_name) @key
(quoted_attribute_value) @string
(attribute (attribute_value) @string)
(entity) @escape
(doctype) @directive
(comment) @comment
["<" ">" "</" "/>" "<!"] @punctuation
"=" @operator

(style_element (raw_text) @in.css)
