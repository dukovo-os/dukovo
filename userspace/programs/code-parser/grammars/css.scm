; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; CSS.

(comment) @comment
(js_comment) @comment
(property_name) @key
(feature_name) @key
(attribute_name) @key
(tag_name) @type
(nesting_selector) @type
(universal_selector) @type
(class_name) @name
(id_name) @name
(namespace_name) @name
(keyframes_name) @name
[(pseudo_class_selector) (pseudo_element_selector)] @function
(function_name) @function
[(string_value) (color_value)] @string
(escape_sequence) @escape
[(integer_value) (float_value)] @number
(unit) @type
(important) @keyword
[
  "@charset" "@import" "@keyframes" "@media" "@namespace" "@scope" "@supports"
  (at_keyword) (from) (to)
] @keyword
["and" "not" "of" "only" "or" "selector"] @keyword
["{" "}" "(" ")" "[" "]" ";" ":" "," "."] @punctuation
[">" "~" "+" "-" "*" "/" "=" "^=" "|=" "~=" "$=" "*="] @operator
