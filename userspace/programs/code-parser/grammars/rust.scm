; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; Rust.

[(line_comment) (block_comment)] @comment
[(attribute_item) (inner_attribute_item) (shebang)] @directive
(function_item name: (identifier) @function)
(function_signature_item name: (identifier) @function)
(call_expression function: (identifier) @function)
(call_expression function: (field_expression field: (field_identifier) @function))
(call_expression function: (scoped_identifier name: (identifier) @function))
(generic_function function: (identifier) @function)
(generic_function function: (scoped_identifier name: (identifier) @function))
(generic_function function: (field_expression field: (field_identifier) @function))
(macro_invocation macro: (identifier) @function "!" @function)
(macro_invocation macro: (scoped_identifier name: (identifier) @function) "!" @function)
(macro_definition name: (identifier) @function)
[(type_identifier) (primitive_type)] @type
[(field_identifier) (shorthand_field_identifier)] @name
(enum_variant name: (identifier) @constant)
(const_item name: (identifier) @constant)
(static_item name: (identifier) @constant)
(lifetime) @name
(label) @name
(metavariable) @name
[(string_literal) (raw_string_literal) (char_literal)] @string
(escape_sequence) @escape
[(integer_literal) (float_literal)] @number
(boolean_literal) @constant
[(self) (super) (crate) (mutable_specifier)] @keyword
[
  "as" "async" "await" "break" "const" "continue" "default" "dyn" "else"
  "enum" "extern" "fn" "for" "gen" "if" "impl" "in" "let" "loop"
  "macro_rules!" "match" "mod" "move" "pub" "raw" "ref" "return" "static"
  "struct" "trait" "try" "type" "union" "unsafe" "use" "where" "while" "yield"
] @keyword
[
  "=" "+" "-" "*" "/" "%" "&" "|" "^" "!" "<<" ">>" "&&" "||" "->" "=>"
  "==" "!=" "<" ">" "<=" ">=" ".." "..=" "..." "?" "@"
  "+=" "-=" "*=" "/=" "%=" "&=" "|=" "^=" "<<=" ">>="
] @operator
["(" ")" "[" "]" "{" "}" "," ";" ":" "::" "." "#"] @punctuation
