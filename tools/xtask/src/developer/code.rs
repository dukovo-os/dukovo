// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The colors of code on the developer site, given when a page is made, so
//! that a page needs no script for them: keywords, strings and comments,
//! in the few languages its pages show.

use crate::site::layout::escape;

/// How a language writes what is colored.
struct Language {
    names: &'static [&'static str],
    keywords: &'static [&'static str],
    /// What starts a comment that ends with its line.
    line_comment: Option<&'static str>,
    /// Whether `/* */` is a comment.
    block_comments: bool,
    /// What opens and closes a string.
    quotes: &'static [char],
}

const LANGUAGES: &[Language] = &[
    Language {
        names: &["rust"],
        keywords: &[
            "as",
            "async",
            "await",
            "break",
            "const",
            "continue",
            "crate",
            "dyn",
            "else",
            "enum",
            "extern",
            "false",
            "fn",
            "for",
            "if",
            "impl",
            "in",
            "let",
            "loop",
            "macro_rules",
            "match",
            "mod",
            "move",
            "mut",
            "pub",
            "ref",
            "return",
            "self",
            "Self",
            "static",
            "struct",
            "super",
            "trait",
            "true",
            "type",
            "unsafe",
            "use",
            "where",
            "while",
        ],
        line_comment: Some("//"),
        block_comments: true,
        quotes: &['"'],
    },
    Language {
        names: &["toml", "yaml", "ini"],
        keywords: &["true", "false"],
        line_comment: Some("#"),
        block_comments: false,
        quotes: &['"', '\''],
    },
    Language {
        names: &["console", "sh", "bash"],
        keywords: &[],
        line_comment: Some("#"),
        block_comments: false,
        quotes: &['"', '\''],
    },
    Language {
        names: &["swift"],
        keywords: &[
            "import", "struct", "class", "var", "let", "some", "body", "func", "if", "else",
            "true", "false", "self", "private", "enum", "case", "in", "return", "for", "switch",
        ],
        line_comment: Some("//"),
        block_comments: true,
        quotes: &['"'],
    },
    Language {
        names: &["cpp", "c", "csharp", "qml"],
        keywords: &[
            "import",
            "using",
            "namespace",
            "public",
            "private",
            "partial",
            "class",
            "void",
            "int",
            "new",
            "return",
            "if",
            "else",
            "this",
            "true",
            "false",
            "property",
            "function",
            "signal",
            "static",
            "const",
            "auto",
            "enum",
            "struct",
            "include",
            "char",
            "double",
            "switch",
            "case",
            "bool",
            "sealed",
            "readonly",
            "var",
            "string",
        ],
        line_comment: Some("//"),
        block_comments: true,
        quotes: &['"', '\''],
    },
    Language {
        names: &["js", "jsx", "ts", "tsx", "javascript", "typescript"],
        keywords: &[
            "import",
            "from",
            "export",
            "default",
            "function",
            "const",
            "let",
            "return",
            "if",
            "else",
            "new",
            "true",
            "false",
            "null",
            "async",
            "await",
            "class",
            "this",
            "for",
            "of",
            "type",
            "interface",
            "extends",
            "require",
        ],
        line_comment: Some("//"),
        block_comments: true,
        quotes: &['"', '\'', '`'],
    },
    Language {
        names: &["python"],
        keywords: &[
            "import", "from", "class", "def", "return", "if", "else", "elif", "for", "in", "self",
            "True", "False", "None", "with", "as", "lambda", "not", "and", "or",
        ],
        line_comment: Some("#"),
        block_comments: false,
        quotes: &['"', '\''],
    },
];

/// The HTML of `code` in `language`: `<b>` around keywords, `<s>` around
/// strings, `<i>` around comments and `<u>` around names that something is
/// given to. A language that is not known is shown as it is.
pub fn color(code: &str, language: &str) -> String {
    if language == "ftl" {
        return lines(code, |line| match line.split_once('=') {
            _ if line.starts_with('#') => format!("<i>{}</i>", escape(line)),
            Some((name, words)) if !name.starts_with(' ') || name.trim_start().starts_with('.') => {
                format!("<u>{}</u>=<s>{}</s>", escape(name), escape(words))
            }
            _ => format!("<s>{}</s>", escape(line)),
        });
    }
    let Some(known) = LANGUAGES.iter().find(|known| known.names.contains(&language)) else {
        return escape(code);
    };
    if language == "console" {
        // What a person types follows a `$`; the rest is what is answered.
        return lines(code, |line| match line.strip_prefix("$ ") {
            Some(typed) => format!("<u>$</u> {}", spans(typed, known)),
            None if line.starts_with('#') => format!("<i>{}</i>", escape(line)),
            None => format!("<q>{}</q>", escape(line)),
        });
    }
    spans(code, known)
}

fn lines(code: &str, line: impl Fn(&str) -> String) -> String {
    code.lines().map(line).collect::<Vec<_>>().join("\n")
}

fn spans(code: &str, language: &Language) -> String {
    let mut out = String::with_capacity(code.len() * 2);
    let mut rest = code;
    let mut before = '\n';
    while let Some(first) = rest.chars().next() {
        let (tag, length) = span(rest, first, before, language);
        let (piece, after) = rest.split_at(length);
        match tag {
            Some(tag) => out.push_str(&format!("<{tag}>{}</{tag}>", escape(piece))),
            None => out.push_str(&escape(piece)),
        }
        before = piece.chars().next_back().unwrap_or(first);
        rest = after;
    }
    out
}

/// What stands at the start of `rest`: the element it is shown in, and how
/// many bytes it is long.
fn span(
    rest: &str,
    first: char,
    before: char,
    language: &Language,
) -> (Option<&'static str>, usize) {
    if language.block_comments && rest.starts_with("/*") {
        return (Some("i"), rest.find("*/").map_or(rest.len(), |end| end + 2));
    }
    if let Some(mark) = language.line_comment
        && rest.starts_with(mark)
        && (mark == "//" && before != ':' || before.is_whitespace())
    {
        return (Some("i"), rest.find('\n').unwrap_or(rest.len()));
    }
    if language.quotes.contains(&first) {
        return (Some("s"), string_length(rest, first));
    }
    if first.is_alphabetic() || first == '_' {
        let length = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
        let is_keyword = language.keywords.contains(&&rest[..length]) && before != '.';
        return (is_keyword.then_some("b"), length);
    }
    if first == '\'' && language.names.contains(&"rust") {
        return (None, character_length(rest));
    }
    (None, first.len_utf8())
}

/// The bytes of a string with its quotes, which a `\` keeps open.
fn string_length(rest: &str, quote: char) -> usize {
    let mut escaped = false;
    for (at, c) in rest.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == quote => return at + c.len_utf8(),
            _ => {}
        }
    }
    rest.len()
}

/// The bytes of a character such as `'"'`, whose quote opens no string, or
/// of a lifetime's quote alone.
fn character_length(rest: &str) -> usize {
    let mut chars = rest.char_indices().skip(1);
    let length = match chars.next() {
        Some((_, '\\')) => rest[2..].find('\'').map(|end| end + 3),
        Some(_) => chars.next().filter(|(_, c)| *c == '\'').map(|(at, _)| at + 1),
        None => None,
    };
    length.unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_rust() {
        assert_eq!(
            color("pub fn a<'a>(b: &'a str) -> &'a str { \"x\\\"y\" } // a: https://x", "rust"),
            "<b>pub</b> <b>fn</b> a&lt;'a&gt;(b: &amp;'a str) -&gt; &amp;'a str { \
             <s>&quot;x\\&quot;y&quot;</s> } <i>// a: https://x</i>"
        );
        assert_eq!(color("'\"' '\\'' x", "rust"), "'&quot;' '\\'' x");
        assert_eq!(color("self.type", "rust"), "<b>self</b>.type");
    }

    #[test]
    fn colors_what_a_person_types_and_the_words_of_an_app() {
        assert_eq!(
            color("# First\n$ dukovo new \"a b\"\nMade a b", "console"),
            "<i># First</i>\n<u>$</u> dukovo new <s>&quot;a b&quot;</s>\n<q>Made a b</q>"
        );
        assert_eq!(
            color("# About\ncount = Count: { $n }\n    .tip = A tip\n    more", "ftl"),
            "<i># About</i>\n<u>count </u>=<s> Count: { $n }</s>\n<u>    .tip </u>=<s> A tip</s>\n\
             <s>    more</s>"
        );
        assert_eq!(color("a < b", "text"), "a &lt; b");
    }

    #[test]
    fn a_hash_inside_a_word_is_no_comment() {
        assert_eq!(color("a#b # c", "sh"), "a#b <i># c</i>");
    }
}
