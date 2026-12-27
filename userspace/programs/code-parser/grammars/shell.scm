; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; Shell.

(function_definition name: (word) @function)
(command_name) @function
(command argument: (word) @directive (#match? @directive "^-"))
[(string) (raw_string) (ansi_c_string) (translated_string) (heredoc_body)] @string
[(heredoc_start) (heredoc_end)] @directive
[(variable_name) (special_variable_name)] @name
[(number) (file_descriptor)] @number
(regex) @string
(comment) @comment
(test_operator) @operator
[
  "case" "declare" "do" "done" "elif" "else" "esac" "export" "fi" "for"
  "function" "if" "in" "local" "readonly" "select" "then" "typeset" "unset"
  "unsetenv" "until" "while"
] @keyword
["&&" "||" "|" "|&" "&" "!" "=" "==" "!=" "=~" "+=" ">" ">>" "<" "<<" "<<-" "<<<" "&>" ">&" "<&"] @operator
["(" ")" "((" "))" "{" "}" "[" "]" "[[" "]]" ";" ";;" "$(" "${" "$((" "`" "<(" ">("] @punctuation
"$" @name
