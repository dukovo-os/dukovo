// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A man page's source, scdoc(5), as the Markdown that the kit draws.
//!
//! Markdown has no indented paragraph, so a term with an indented text
//! below it is an item of a list, with the text in the item. Words with a
//! form are written as tags (`<strong>`), which hold beside any sign where
//! Markdown's `**` would not. `*name*(1)` links to that page.

/// The Markdown of the page `source`, without its first line.
#[must_use]
pub fn markdown(source: &str) -> String {
    let mut out = Writer::default();
    let mut lines = source.lines().peekable();
    lines.next();
    while let Some(line) = lines.next() {
        let depth = line.len() - line.trim_start_matches('\t').len();
        let text = &line[depth..];
        if text.starts_with(';') {
            continue;
        }
        if text.starts_with("```") {
            out.flush();
            let mut code = Vec::new();
            for line in lines.by_ref() {
                let cut = line.len() - line.trim_start_matches('\t').len();
                if line[cut..].starts_with("```") {
                    break;
                }
                code.push(&line[cut.min(depth)..]);
            }
            out.code(depth, &code);
        } else if text.trim().is_empty() {
            out.flush();
            out.end_table();
        } else if let Some(heading) = text.strip_prefix("## ") {
            out.heading("###", heading);
        } else if let Some(heading) = text.strip_prefix("# ") {
            out.heading("##", heading);
        } else if let Some(cell) = table_cell(text, !out.table.is_empty()) {
            out.flush();
            out.cell(cell.0, cell.1);
        } else if let Some(cell) = out.table.last_mut().and_then(|row| row.last_mut()) {
            cell.push(' ');
            cell.push_str(text.trim());
        } else {
            out.line(depth, text);
        }
    }
    out.flush();
    out.end_table();
    out.done
}

/// Whether the line is a cell of a table, and whether it begins a row. A
/// table begins with `[[`, `|[` or `][`.
fn table_cell(text: &str, within: bool) -> Option<(bool, &str)> {
    let mut chars = text.chars();
    let (first, second) = (chars.next()?, chars.next());
    let is_align = matches!(second, None | Some('[' | '-' | ']' | '<' | ' '));
    let begins = matches!(first, '[' | '|' | ']') && matches!(second, Some('[' | '-' | ']' | '<'));
    let goes_on = within && matches!(first, '|' | ':') && is_align;
    if !begins && !goes_on {
        return None;
    }
    let rest = text.get(2..).unwrap_or_default();
    Some((first != ':', rest.trim()))
}

/// The page as it grows.
#[derive(Default)]
struct Writer {
    done: String,
    /// The paragraph or item being read: its depth, its mark and its words.
    open: Option<(usize, &'static str, String)>,
    table: Vec<Vec<String>>,
}

impl Writer {
    fn line(&mut self, depth: usize, text: &str) {
        let mark = text.strip_prefix("- ").map(|rest| ("- ", rest));
        let mark = mark.or_else(|| text.strip_prefix(". ").map(|rest| ("1. ", rest)));
        if let Some((mark, rest)) = mark {
            self.flush();
            self.open = Some((depth, mark, rest.trim().to_owned()));
            return;
        }
        match &mut self.open {
            // A deeper line below a paragraph makes it a term.
            Some((open, mark, words)) if depth > *open && mark.is_empty() => {
                let (at, term) = (*open, std::mem::take(words));
                self.open = None;
                self.block(at, "- ", &term);
                self.open = Some((depth, "", text.trim().to_owned()));
            }
            Some((open, _, words)) if depth == *open => {
                words.push(' ');
                words.push_str(text.trim());
            }
            _ => {
                self.flush();
                self.open = Some((depth, "", text.trim().to_owned()));
            }
        }
    }

    fn flush(&mut self) {
        if let Some((depth, mark, words)) = self.open.take() {
            self.block(depth, mark, &words);
        }
    }

    fn block(&mut self, depth: usize, mark: &str, words: &str) {
        let pad = "  ".repeat(depth);
        self.done.push_str(&pad);
        self.done.push_str(mark);
        self.done.push_str(&inline(words));
        self.done.push_str("\n\n");
    }

    fn heading(&mut self, level: &str, words: &str) {
        self.flush();
        self.end_table();
        let words = inline(words.trim());
        self.done.push_str(&format!("{level} {words}\n\n"));
    }

    fn code(&mut self, depth: usize, lines: &[&str]) {
        let pad = "  ".repeat(depth);
        self.done.push_str(&format!("{pad}````\n"));
        for line in lines {
            self.done.push_str(&format!("{pad}{line}\n"));
        }
        self.done.push_str(&format!("{pad}````\n\n"));
    }

    fn cell(&mut self, begins_row: bool, text: &str) {
        if begins_row || self.table.is_empty() {
            self.table.push(Vec::new());
        }
        if let Some(row) = self.table.last_mut() {
            row.push(text.to_owned());
        }
    }

    fn end_table(&mut self) {
        let table = std::mem::take(&mut self.table);
        let columns = table.iter().map(Vec::len).max().unwrap_or(0);
        for (at, row) in table.iter().enumerate() {
            for column in 0..columns {
                let cell = row.get(column).map_or_else(String::new, |cell| inline(cell));
                self.done.push_str(&format!("| {cell} "));
            }
            self.done.push_str("|\n");
            if at == 0 {
                self.done.push_str(&"|---".repeat(columns));
                self.done.push_str("|\n");
            }
        }
        if columns > 0 {
            self.done.push('\n');
        }
    }
}

/// The words of a line with their form: `*bold*`, `_underlined_`, `\x` for
/// `x` itself, `++` at the end for a line that ends there.
fn inline(text: &str) -> String {
    let (text, breaks) = match text.strip_suffix("++") {
        Some(text) => (text, true),
        None => (text, false),
    };
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let (mut bold, mut under) = (false, false);
    // What the bold run holds, for a link to another page.
    let mut held = (0, String::new());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        at += 1;
        let in_word = |other: Option<&char>| other.is_some_and(|c| c.is_alphanumeric());
        match c {
            '\\' => {
                if let Some(&next) = chars.get(at) {
                    at += 1;
                    push(&mut out, next);
                    held.1.push(next);
                }
            }
            '*' if !bold => {
                bold = true;
                held = (out.len(), String::new());
                out.push_str("<strong>");
            }
            '*' => {
                bold = false;
                out.push_str("</strong>");
                if let Some((section, end)) = section(&chars, at) {
                    let name = held.1.clone();
                    at = end;
                    let shown = out.split_off(held.0);
                    out.push_str(&format!("[{shown}\\({section}\\)](<page:{name}({section})>)"));
                }
            }
            '_' if under && !in_word(chars.get(at)) => {
                under = false;
                out.push_str("</em>");
            }
            '_' if !under && !in_word(at.checked_sub(2).and_then(|b| chars.get(b))) => {
                under = true;
                out.push_str("<em>");
            }
            _ => {
                push(&mut out, c);
                held.1.push(c);
            }
        }
    }
    if bold {
        out.push_str("</strong>");
    }
    if under {
        out.push_str("</em>");
    }
    if breaks {
        out.push('\\');
        out.push('\n');
    }
    out
}

/// The section in parentheses at `at`, as `(8)` or `(3pm)`, and where it
/// ends.
fn section(chars: &[char], at: usize) -> Option<(String, usize)> {
    if chars.get(at) != Some(&'(') || !chars.get(at + 1)?.is_ascii_digit() {
        return None;
    }
    let end = at + chars[at..].iter().take(6).position(|&c| c == ')')?;
    Some((chars[at + 1..end].iter().collect(), end + 1))
}

/// `c` as itself in Markdown.
fn push(out: &mut String, c: char) {
    if "\\`*_[]<>#|~&!".contains(c) || (matches!(c, '-' | '+') && out.is_empty()) {
        out.push('\\');
    }
    // A number with a dot at the start of a line would begin a list.
    if matches!(c, '.' | ')') && !out.is_empty() && out.chars().all(|c| c.is_ascii_digit()) {
        out.push('\\');
    }
    out.push(c);
}

#[cfg(test)]
mod tests {
    use super::markdown;

    fn page(body: &str) -> String {
        markdown(&format!("x(1)\n{body}"))
    }

    #[test]
    fn words_keep_their_form_beside_any_sign() {
        assert_eq!(
            page("*ssh://*_user_*@* a_b \\*.txt"),
            "<strong>ssh://</strong><em>user</em><strong>@</strong> a\\_b \\*.txt\n\n"
        );
    }

    #[test]
    fn another_page_is_a_link_to_it() {
        assert_eq!(
            page("See *bundle*(1)."),
            "See [<strong>bundle</strong>\\(1\\)](<page:bundle(1)>).\n\n"
        );
    }

    #[test]
    fn a_term_with_a_text_below_is_an_item() {
        assert_eq!(
            page("*mcp*\n\tServes the\n\tprotocol.\n\n# NEXT"),
            "- <strong>mcp</strong>\n\n  Serves the protocol.\n\n## NEXT\n\n"
        );
    }

    #[test]
    fn tables_code_and_comments() {
        assert_eq!(
            page("; SPDX\n[[ *Keys*\n:- What\n|  _F1_\n:  Help\n\n```\n*a*\n```"),
            "| <strong>Keys</strong> | What |\n|---|---|\n| <em>F1</em> | Help |\n\n````\n*a*\n````\n\n"
        );
    }
}
