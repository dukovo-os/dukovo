; SPDX-FileCopyrightText: 2026 The Dukovo contributors
; SPDX-License-Identifier: Apache-2.0 OR MIT

; Settings in sections: INI, and what Unix programs read.

(section_name ["[" "]"] @punctuation)
(section_name (text) @heading)
(setting_name) @key
(setting_value) @string
(comment) @comment
"=" @punctuation
