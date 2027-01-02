; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; Python.

(function_definition name: (identifier) @function)
(class_definition name: (identifier) @type)
(decorator) @directive
(call function: (identifier) @function)
(call function: (attribute attribute: (identifier) @function))
(keyword_argument name: (identifier) @key)
(type) @type
[(string) (concatenated_string)] @string
[(escape_sequence) (escape_interpolation)] @escape
(interpolation) @name
[(integer) (float)] @number
[(true) (false) (none) (ellipsis)] @constant
(comment) @comment
[
  "and" "as" "assert" "async" "await" "break" "case" "class" "continue" "def"
  "del" "elif" "else" "except" "exec" "finally" "for" "from" "global" "if"
  "import" "in" "is" "is not" "lambda" "match" "nonlocal" "not" "not in" "or"
  "pass" "print" "raise" "return" "try" "type" "while" "with" "yield"
] @keyword
[
  "=" ":=" "+" "-" "*" "/" "//" "%" "**" "@" "&" "|" "^" "~" "<<" ">>" "->"
  "<" ">" "<=" ">=" "==" "!=" "<>"
  "+=" "-=" "*=" "/=" "//=" "%=" "**=" "@=" "&=" "|=" "^=" "<<=" ">>="
] @operator
["(" ")" "[" "]" "{" "}" "," ":" "." ";"] @punctuation
