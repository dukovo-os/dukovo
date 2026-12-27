// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Doc comments and declarations as a reader of the site wants them: the
//! comment without what is only for a reader of the tree, and the
//! declaration as it stands in the source, without its body.

use super::json::Span;

/// A doc comment as a page's Markdown: headings one level down, code in
/// colors and without its hidden lines, and no numbers of the design's
/// sections or of decision records.
pub fn comment(docs: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for line in without_numbers(docs).lines() {
        if let Some(info) = line.trim_start().strip_prefix("```") {
            if in_code {
                out.push_str("```\n");
            } else {
                let is_rust = info.is_empty()
                    || info.split(',').any(|word| {
                        matches!(
                            word,
                            "rust" | "no_run" | "ignore" | "should_panic" | "compile_fail"
                        )
                    });
                out.push_str(&format!("```{}\n", if is_rust { "rust" } else { info }));
            }
            in_code = !in_code;
        } else if in_code {
            if line.trim() != "#" && !line.trim_start().starts_with("# ") {
                out.push_str(line);
                out.push('\n');
            }
        } else if line.starts_with('#') {
            out.push_str(&format!("#{line}\n"));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.trim_end().to_string()
}

/// The first sentence of a page's Markdown, for a list of pages: its code
/// stays code, and its links are plain words. One too long for a list ends
/// at its first colon or semicolon.
pub fn first_sentence(text: &str) -> String {
    const LONGEST: usize = 150;
    let paragraph = text.trim_start().split("\n\n").next().unwrap_or_default();
    let line = without_links(&paragraph.split_whitespace().collect::<Vec<_>>().join(" "));
    let end_at = |text: &str, marks: &[char]| {
        let mut ends = text.match_indices(marks).map(|(at, _)| at);
        ends.find(|at| text[at + 1..].starts_with(' ') && !in_code(&text[..*at]))
    };
    let sentence =
        &line[..end_at(&line, &['.']).unwrap_or(line.trim_end_matches(['.', ':']).len())];
    let is_long = sentence.chars().count() > LONGEST;
    let end = is_long.then(|| end_at(sentence, &[':', ';'])).flatten();
    format!("{}.", &sentence[..end.unwrap_or(sentence.len())])
}

/// Whether a line of Markdown that begins with `start` is inside code there.
fn in_code(start: &str) -> bool {
    start.matches('`').count() % 2 == 1
}

/// Markdown with the words of each link in place of the link.
fn without_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("](") {
        let (before, after) = rest.split_at(at);
        let Some((begin, end)) = before.rfind('[').zip(after.find(')')) else { break };
        out.push_str(&before[..begin]);
        out.push_str(&before[begin + 1..]);
        rest = &after[end + 1..];
    }
    out + rest
}

/// A member's comment for a list: its headings become the first words of
/// what follows them.
pub fn short_comment(docs: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut heading: Option<String> = None;
    for block in comment(docs).split("\n\n") {
        if let Some(words) = block.trim_start().strip_prefix("## ") {
            heading = Some(words.trim().to_string());
        } else if let Some(words) = heading.take() {
            out.push(format!("**{words}:** {block}"));
        } else {
            out.push(block.to_string());
        }
    }
    out.join("\n\n")
}

/// A comment without its lines such as ``[`Space`]: crate::layout::Space``,
/// and what those lines say: the words, and where they lead.
pub fn definitions(docs: &str) -> (String, Vec<(String, String)>) {
    let mut found = Vec::new();
    let mut kept: Vec<&str> = Vec::new();
    for line in docs.lines() {
        let definition = line.trim().strip_prefix('[').and_then(|line| line.split_once("]: "));
        match definition {
            Some((words, address)) if !address.contains(' ') => {
                found.push((words.to_string(), address.to_string()));
            }
            _ => kept.push(line),
        }
    }
    (kept.join("\n"), found)
}

/// A comment without its blocks of code that use one of `crates`.
pub fn without_code_of(docs: &str, crates: &[&str]) -> String {
    let paths: Vec<String> =
        crates.iter().map(|name| format!("{}::", name.replace('-', "_"))).collect();
    let (mut kept, mut block) = (Vec::new(), Vec::new());
    for line in docs.lines() {
        let is_fence = line.trim_start().starts_with("```");
        if block.is_empty() && !is_fence {
            kept.push(line);
            continue;
        }
        block.push(line);
        if block.len() > 1 && is_fence {
            if !block.iter().any(|line| paths.iter().any(|path| line.contains(path))) {
                kept.append(&mut block);
            }
            block.clear();
        }
    }
    kept.append(&mut block);
    kept.join("\n")
}

/// A comment whose links of these words, `[words]` and `[..](words)`, lead
/// to `address`. Without one the words stand alone: they name an item of the
/// standard library, or one that is not public, and that says enough.
pub fn linked(docs: &str, words: &str, address: Option<&str>) -> String {
    let own = format!("[{words}]");
    match address {
        Some(address) => docs
            .replace(&format!("]({words})"), &format!("]({address})"))
            .replace(&own, &format!("{own}({address})")),
        None => docs.replace(&own, words),
    }
}

/// A comment whose links to paths of Rust, `[words](crate::layout::spacer)`,
/// lead to the page of the last name on the path that has one. Without such
/// a page the words stand alone.
pub fn without_paths(docs: &str, page: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(docs.len());
    let mut rest = docs;
    while let Some(at) = rest.find("](") {
        let (before, after) = (&rest[..at], &rest[at + 2..]);
        let Some((address, next)) = after.split_once(')') else { break };
        let is_path = address.contains("::")
            && address.chars().all(|c| c.is_alphanumeric() || matches!(c, ':' | '_' | '!' | '@'));
        let place = address.rsplit("::").find_map(|name| page(name.trim_end_matches('!')));
        match (is_path, before.rfind('['), place) {
            (true, Some(open), None) => {
                out.push_str(&before[..open]);
                out.push_str(&before[open + 1..]);
            }
            (true, _, Some(place)) => out.push_str(&format!("{before}]({place})")),
            _ => out.push_str(&format!("{before}]({address})")),
        }
        rest = next;
    }
    out.push_str(rest);
    out
}

/// Takes out `(section 12)`, `(sections 3 and 4 of the design)` and
/// `(ADR 1240)`, which lead a reader of the site nowhere.
fn without_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('(') {
        let Some(close) = rest[open..].find(')') else { break };
        let inner = &rest[open + 1..open + close];
        if is_a_number(inner) {
            out.push_str(rest[..open].trim_end());
        } else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
            continue;
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

fn is_a_number(inner: &str) -> bool {
    let mut words = inner.split([' ', '\n', ',']).filter(|word| !word.is_empty());
    let first = words.next().unwrap_or_default();
    matches!(first, "section" | "sections" | "ADR" | "ADRs")
        && words.all(|word| {
            matches!(word, "and" | "to" | "of" | "the" | "design" | "ADR" | "section")
                || word.chars().all(|c| c.is_ascii_digit() || c == '.')
        })
}

/// What a text says that belongs to the tree and not to the site.
pub fn unfit(text: &str) -> Option<&'static str> {
    const UNFIT: [&str; 10] = [
        "section ",
        "sections ",
        "ADR ",
        "Phase ",
        "the user",
        "/mnt/",
        "the spec's",
        "The spec",
        "windowd",
        "notifyd",
    ];
    UNFIT.into_iter().find(|word| {
        text.split(word)
            .skip(1)
            .any(|rest| !word.ends_with(' ') || rest.starts_with(|c: char| c.is_ascii_digit()))
    })
}

/// The text of an item in its file.
pub fn source(file: &str, span: &Span) -> String {
    let ((first, _), (last, end)) = (span.begin, span.end);
    let mut lines: Vec<&str> =
        file.lines().skip(first.saturating_sub(1)).take((last + 1).saturating_sub(first)).collect();
    if let Some(line) = lines.last_mut() {
        *line = line.get(..end.saturating_sub(1)).unwrap_or(line);
    }
    crate::site::include::dedent(&lines.join("\n"))
}

/// Whether `source` is a macro's call in place of an item, as `list! {`.
pub fn is_call_of_a_macro(source: &str) -> bool {
    let first = source.split_whitespace().next().unwrap_or_default();
    let name = first.trim_end_matches(['{', '(', '[']);
    name.strip_suffix('!').is_some_and(|name| name.chars().all(|c| c.is_alphanumeric() || c == '_'))
}

/// A declaration without its body, comments and attributes.
pub fn declaration(source: &str) -> String {
    let kept: Vec<&str> = source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("//") && !line.starts_with("#[")
        })
        .collect();
    let text = kept.join("\n");
    let end = body(&text).unwrap_or(text.len());
    text[..end].trim_end().trim_end_matches([';', ',']).trim_end().to_string()
}

/// Where the body of an item starts: its first `{` outside of parentheses
/// and brackets.
fn body(text: &str) -> Option<usize> {
    let mut depth = 0;
    text.char_indices()
        .find(|(_, c)| {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
            *c == '{' && depth == 0
        })
        .map(|(at, _)| at)
}

/// A method as a list names it: `.badge(count: u32)` for one that is
/// called on a value, and `Selection::new()` for one that is not. What it
/// gives is said unless it is the value itself.
pub fn call(declaration: &str, owner: &str) -> String {
    let flat = declaration.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some((_, rest)) = flat.split_once("fn ") else { return flat };
    let name_end = rest.find(|c: char| !c.is_alphanumeric() && c != '_').unwrap_or(rest.len());
    let (name, rest) = rest.split_at(name_end);
    let generics_end = if rest.starts_with('<') { balanced(rest, '<', '>') } else { 0 };
    let (generics, rest) = rest.split_at(generics_end);
    let (inputs, after) = rest.split_at(balanced(rest, '(', ')'));
    let inputs = inputs.trim_start_matches('(').trim_end_matches(')').trim().trim_end_matches(',');
    let (receiver, others) = match inputs.split_once(',') {
        Some((first, others)) if is_receiver(first) => (true, others.trim()),
        None if is_receiver(inputs) => (true, ""),
        _ => (false, inputs),
    };
    let own = [" -> Self", &format!(" -> {owner}")].iter().any(|own| {
        after.strip_prefix(own).is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '<']))
    });
    let after = if own { after.find(" where ").map_or("", |at| &after[at..]) } else { after };
    let start = if receiver { ".".to_string() } else { format!("{owner}::") };
    format!("{start}{name}{generics}({others}){after}").trim_end().to_string()
}

fn is_receiver(input: &str) -> bool {
    let name = input.split(':').next().unwrap_or_default().trim();
    name.rsplit([' ', '&']).next() == Some("self")
}

/// How long the bracketed text at the start of `text` is. The `>` of `->`
/// closes nothing.
fn balanced(text: &str, open: char, close: char) -> usize {
    let mut depth = 0;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close && !(c == '>' && before == '-') {
            depth -= 1;
            if depth == 0 {
                return at + c.len_utf8();
            }
        }
        before = c;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_leads_to_the_page_of_its_last_name() {
        let page = |name: &str| (name == "Cx").then(|| "page:cx".to_string());
        let docs = "See [`shut`](crate::Cx::shut), [`json!`](crate::json) and [it](page:a).";
        assert_eq!(without_paths(docs, page), "See [`shut`](page:cx), `json!` and [it](page:a).");
        assert_eq!(without_paths("f(a[0](b", page), "f(a[0](b");
    }

    #[test]
    fn the_words_of_a_link_lead_to_its_page_and_stand_alone_without_one() {
        let (docs, addresses) = definitions("A [`Space`] and [a b].\n\n[`Space`]: crate::Space\n");
        assert_eq!(docs, "A [`Space`] and [a b].\n");
        assert_eq!(addresses, [("`Space`".to_string(), "crate::Space".to_string())]);
        assert_eq!(
            linked(&docs, "`Space`", Some("page:space")),
            "A [`Space`](page:space) and [a b].\n"
        );
        assert_eq!(linked(&docs, "`Space`", None), "A `Space` and [a b].\n");
        assert_eq!(linked("[words](Space)", "Space", Some("page:space")), "[words](page:space)");
    }

    #[test]
    fn code_that_names_a_crate_behind_dukui_is_left_out() {
        let ours = "```\nuse dukui::Color;\n```";
        let docs = format!("A.\n\n```\nuse dukui_render::Color;\nx();\n```\n\nB.\n{ours}");
        assert_eq!(without_code_of(&docs, &["dukui-render"]), format!("A.\n\n\nB.\n{ours}"));
        assert_eq!(without_code_of("```\nopen", &["dukui-render"]), "```\nopen");
    }

    #[test]
    fn a_comment_leaves_out_what_is_for_the_tree() {
        let docs = "Sends its\ncommand (section 12). A row (a wide one) stays (sections 3 and\n4.1 of the design).\n\n\
                    # Panics\n\nNever.\n\n```no_run\n# use a::b;\nb();\n```";
        assert_eq!(
            comment(docs),
            "Sends its\ncommand. A row (a wide one) stays.\n\n## Panics\n\nNever.\n\n```rust\nb();\n```"
        );
        assert_eq!(short_comment("Adds.\n\n# Panics\n\nNever."), "Adds.\n\n**Panics:** Never.");
        assert_eq!(unfit("as in section 12"), Some("section "));
        assert_eq!(unfit("a section of it"), None);
        assert_eq!(unfit("comes in Phase 45"), Some("Phase "));
    }

    #[test]
    fn a_macros_call_is_told_from_an_item() {
        assert!(is_call_of_a_macro("currencies! {\n    AED => Some(2),\n}"));
        assert!(!is_call_of_a_macro("pub const AED: Currency = currency!(2);"));
        assert!(!is_call_of_a_macro("#[doc = \"!\"]\nfn a() {}"));
    }

    #[test]
    fn a_declaration_ends_before_its_body() {
        assert_eq!(
            declaration(
                "#[must_use]\npub fn a<C>(b: [u8; { 2 }]) -> C\nwhere\n    C: D,\n{\n    c\n}"
            ),
            "pub fn a<C>(b: [u8; { 2 }]) -> C\nwhere\n    C: D"
        );
        assert_eq!(declaration("pub const A: usize = 4;"), "pub const A: usize = 4");
        let span = Span { filename: String::new(), begin: (2, 5), end: (3, 6) };
        assert_eq!(source("x\n    fn a() {\n    }  \n", &span), "fn a() {\n}");
    }

    #[test]
    fn a_list_has_the_first_sentence_with_its_code() {
        assert_eq!(
            first_sentence(
                "Shows [`Text`](page:a) as `a. b` does,\nor not: always. More.\n\nNext."
            ),
            "Shows `Text` as `a. b` does, or not: always."
        );
        assert_eq!(first_sentence("One word"), "One word.");
        let long = format!("It ends here: {}.", "and goes on ".repeat(20));
        assert_eq!(first_sentence(&long), "It ends here.");
    }

    #[test]
    fn a_method_is_named_as_it_is_called() {
        let call = |text: &str| call(text, "Button");
        assert_eq!(call("pub fn primary(mut self) -> Self"), ".primary()");
        assert_eq!(call("pub fn badge(self, count: u32) -> Button<C, G>"), ".badge(count: u32)");
        assert_eq!(call("pub fn count(&self) -> usize"), ".count() -> usize");
        assert_eq!(
            call("pub fn on<F: Fn(u32) -> bool>(\n    self,\n    f: F,\n) -> Self"),
            ".on<F: Fn(u32) -> bool>(f: F)"
        );
        assert_eq!(
            call("pub fn of<T>(self, t: T) -> Self where T: Into<Text>"),
            ".of<T>(t: T) where T: Into<Text>"
        );
        assert_eq!(call("pub const fn new(name: &str) -> Self"), "Button::new(name: &str)");
        assert_eq!(call("pub fn take(self: Rc<Self>) -> u8"), ".take() -> u8");
    }
}
