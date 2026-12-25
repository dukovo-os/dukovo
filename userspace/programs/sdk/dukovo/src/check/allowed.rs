// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rules an app's code lets through: `#[dukui::allow(contrast, reason =
//! "..")]` on a function is for the elements made in its lines. DukUI's macro
//! has held each to a rule's name and a reason, so a file is only read for
//! where they are.

use std::ops::RangeInclusive;

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};

/// A rule that a function lets through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Allowed {
    /// The rule's name.
    pub(super) rule: String,
    /// The line of the attribute.
    pub(super) line: usize,
    /// The lines of the function, with its attributes.
    pub(super) of: RangeInclusive<usize>,
    /// A `cfg` stands on the function or around it, so that the previews may
    /// be built without it.
    pub(super) is_under_cfg: bool,
}

/// What a Rust file says of its previews.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Marks {
    /// The rules its functions let through, by their lines.
    pub(super) allowed: Vec<Allowed>,
    /// It has a preview.
    pub(super) previews: bool,
}

/// The marks in `text`, a file of Rust. A file that is no Rust has none:
/// the build says so.
pub(super) fn marks(text: &str) -> Marks {
    let mut marks = Marks::default();
    // Reading a whole file by its tokens takes far longer than this.
    if text.contains("preview") || text.contains("allow") {
        // Kept in a list and not in calls, so that no depth of brackets in a
        // file takes all of the stack.
        let mut pending = vec![(text.parse().unwrap_or_default(), false)];
        while let Some((tokens, is_under_cfg)) = pending.pop() {
            read(tokens, is_under_cfg, &mut marks, &mut pending);
        }
        marks.allowed.sort_by_key(|allowed| allowed.line);
        // The reader keeps each text for the lines of its tokens.
        proc_macro2::extra::invalidate_current_thread_spans();
    }
    marks
}

/// The attributes of the function that is read.
#[derive(Default)]
struct Above {
    /// The line of the first.
    first: Option<usize>,
    /// The rules it lets through, each with its line.
    rules: Vec<(String, usize)>,
    /// One is a `cfg`.
    has_cfg: bool,
}

/// Reads the marks in `tokens` but for those inside its brackets, which it
/// adds to `pending`, each with whether a `cfg` stands around them.
fn read(
    tokens: TokenStream,
    is_under_cfg: bool,
    marks: &mut Marks,
    pending: &mut Vec<(TokenStream, bool)>,
) {
    let mut above = Above::default();
    let mut tokens = tokens.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match &token {
            TokenTree::Punct(hash) if hash.as_char() == '#' => {
                let line = hash.span().start().line;
                let is_attribute = |next: &TokenTree| matches!(next, TokenTree::Group(group) if group.delimiter() == Delimiter::Bracket);
                if let Some(TokenTree::Group(group)) = tokens.next_if(is_attribute) {
                    above.first.get_or_insert(line);
                    match attribute(group.stream()) {
                        Attribute::Allows(rule) => above.rules.push((rule, line)),
                        Attribute::Preview => marks.previews = true,
                        Attribute::Cfg => above.has_cfg = true,
                        Attribute::Other => {}
                    }
                }
            }
            // It had no body.
            TokenTree::Punct(end) if end.as_char() == ';' => above = Above::default(),
            TokenTree::Group(group) => {
                let is_under_cfg = is_under_cfg || above.has_cfg;
                if group.delimiter() == Delimiter::Brace && !is_in_a_type(tokens.peek()) {
                    let Above { first, rules, .. } = std::mem::take(&mut above);
                    let end = group.span_close().end().line;
                    marks.allowed.extend(rules.into_iter().map(|(rule, line)| Allowed {
                        rule,
                        line,
                        of: first.unwrap_or(line)..=end,
                        is_under_cfg,
                    }));
                }
                pending.push((group.stream(), is_under_cfg));
            }
            _ => {}
        }
    }
}

/// Whether braces before `next` are a number in a type, as in `Few<{ N + 1
/// }>`, and no body. What is before them does not tell: a `where` often ends
/// in a comma.
pub(super) fn is_in_a_type(next: Option<&TokenTree>) -> bool {
    matches!(next, Some(TokenTree::Punct(sign)) if matches!(sign.as_char(), '>' | ','))
}

enum Attribute {
    /// `dukui::allow(RULE, ..)`.
    Allows(String),
    /// `dukui::preview`, by whatever name its module is known.
    Preview,
    /// A `cfg` that is not always so where the previews are built, as
    /// `cfg(test)` is.
    Cfg,
    Other,
}

/// What the attribute with `tokens` between its brackets is.
fn attribute(tokens: TokenStream) -> Attribute {
    let mut path = Vec::new();
    let mut given = None;
    for token in tokens {
        match token {
            TokenTree::Ident(part) => path.push(part.to_string()),
            TokenTree::Punct(colon) if colon.as_char() == ':' => {}
            TokenTree::Group(group) => {
                given = Some(group.stream());
                break;
            }
            _ => break,
        }
    }
    match (path.last().map(String::as_str), given) {
        (Some("preview"), _) => Attribute::Preview,
        // One alone is Rust's own.
        (Some("allow"), Some(given)) if path.len() > 1 => Attribute::Allows(rule(given)),
        (Some("cfg"), Some(given)) if given.to_string() != "test" => Attribute::Cfg,
        _ => Attribute::Other,
    }
}

/// The name before the first comma: words with `-` between them.
fn rule(given: TokenStream) -> String {
    let of_the_name = |token: &TokenTree| match token {
        TokenTree::Ident(_) => true,
        TokenTree::Punct(sign) => sign.as_char() == '-' && sign.spacing() == Spacing::Alone,
        _ => false,
    };
    given.into_iter().take_while(of_the_name).map(|token| token.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(text: &str) -> Vec<(String, usize, RangeInclusive<usize>)> {
        marks(text).allowed.into_iter().map(|a| (a.rule, a.line, a.of)).collect()
    }

    #[test]
    fn a_rule_is_let_through_in_the_lines_of_its_function() {
        let text = r#"use dukui::prelude::*;

/// The logo, "{" and all.
#[must_use]
#[dukui::allow(contrast, reason = "the title says it too }")]
#[dukui::allow(
    cut-words,
    reason = "the tooltip has all of it",
)]
fn logo<'a>(name: &'a str) -> Few<{ 1 + 1 }> {
    // A brace in words: }
    if name.is_empty() { few('}') } else { few(r"\") }
}

impl Editor {
    fn plain(&self) {}

    #[dukui::allow(overlap, reason = "the badge is over its icon")] fn badge(&self) {
        text("a")
    }
}
"#;
        let wanted = [("contrast", 5, 3..=13), ("cut-words", 6, 3..=13), ("overlap", 18, 18..=20)];
        assert_eq!(allowed(text), wanted.map(|(rule, line, of)| (rule.to_string(), line, of)));
        assert!(!marks(text).previews);
    }

    #[test]
    fn a_body_is_known_after_a_where_that_ends_in_a_comma() {
        let text = "#[dukui::allow(contrast, reason = \"the logo\")]
fn logo<T, const N: usize>(name: T) -> Few<{ N + 1 }, T>
where
    T: Into<Text>,
{
    few(name)
}

fn plain() {}
";
        assert_eq!(allowed(text), [("contrast".to_string(), 1, 1..=7)]);
    }

    #[test]
    fn a_function_that_the_previews_may_lack_is_known() {
        let allows = "#[dukui::allow(overlap, reason = \"a badge\")] fn a() {}";
        for (text, is_under_cfg) in [
            (allows.to_string(), false),
            (format!("#[cfg(target_os = \"radix\")]\n{allows}"), true),
            (format!("#[cfg(not(test))]\nmod b {{ impl C {{ {allows} }} }}"), true),
            (format!("#[cfg(test)]\nmod b {{ {allows} }}"), false),
            (format!("#[cfg(unix)]\nfn b() {{}}\n{allows}"), false),
        ] {
            let found: Vec<_> = marks(&text).allowed.iter().map(|a| a.is_under_cfg).collect();
            assert_eq!(found, [is_under_cfg], "{text}");
        }
    }

    #[test]
    fn lines_are_those_of_the_compiler_whatever_ends_them_and_stands_in_them() {
        let text = "// ä\u{2028}ö\r\nconst A: &str = \"é\r\n\t\";\r\n\t#[dukui::allow(names, reason = \
                    \"日本\")]\r\n\tfn a() {\r\n\t}\r\n";
        assert_eq!(allowed(text), [("names".to_string(), 4, 4..=6)]);
        assert_eq!(text.lines().nth(3).map(|line| line.contains("allow")), Some(true));
    }

    #[test]
    fn brackets_within_brackets_take_no_stack() {
        let depth = 200_000;
        let inside = "#[dukui::preview] fn a() {}";
        let text = format!("{}{inside}{}", "{".repeat(depth), "}".repeat(depth));
        assert!(marks(&text).previews);
    }

    #[test]
    fn rust_s_own_allow_and_what_is_no_code_let_nothing_through() {
        for text in [
            "#[allow(dead_code)]\nfn a() {}",
            "// #[dukui::allow(contrast, reason = \"\")]\nfn a() {}",
            "const A: &str = \"#[dukui::allow(contrast)] fn a() {}\";",
            "#[dukui::allow(contrast, reason = \"none has it\")]\nfn a();\nfn b() {}",
            "#[dukui::allow(contrast)] fn a() {",
        ] {
            assert_eq!(marks(text), Marks::default(), "{text}");
        }
    }

    #[test]
    fn a_preview_is_known_by_its_attribute() {
        for text in ["#[dukui::preview]\nfn a() {}", "mod b {\n#[preview(golden)] fn a() {} }"] {
            assert!(marks(text).previews, "{text}");
        }
        for text in ["fn preview() {}", "// #[dukui::preview]", "#[cfg(preview)] fn a() {}"] {
            assert!(!marks(text).previews, "{text}");
        }
    }
}
