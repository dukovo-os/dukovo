// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A man page of a program that is not the system's own, as mandoc(1)
//! writes it in HTML, as the Markdown that the kit draws.
//!
//! Such pages are written in man(7) or mdoc(7), which mandoc reads both.
//! Its HTML has few forms: sections with headings, paragraphs, lists of
//! terms, lines that stand as they are, and tables. A tag that is not known
//! here leaves its words. As in [`scd`](crate::scd), a term with an indented
//! text below it is an item of a list, with the text in the item.

/// The Markdown of a page, without its name above it.
#[must_use]
pub fn markdown(html: &str) -> String {
    let mut page = Page::default();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        page.words(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        page.tag(&rest[..end]);
        rest = rest.get(end + 1..).unwrap_or_default();
    }
    page.words(rest);
    page.block();
    page.done
}

/// The page as it grows.
#[derive(Default)]
struct Page {
    done: String,
    /// The words of the paragraph being read, as Markdown, and what begins
    /// it: a heading's signs or an item's mark.
    open: String,
    mark: &'static str,
    /// How many items it stands in.
    depth: usize,
    /// For each list that is open, whether its items are numbered.
    lists: Vec<bool>,
    /// The words that stand as they are, within `<pre>`.
    code: Option<String>,
    /// The rows of the table that is open.
    table: Option<Vec<Vec<String>>>,
    /// In the head or the foot of the page, which say what the page's name
    /// says, or the heading's link to itself.
    left_out: bool,
    /// The last paragraph can be the term of an indented text below it.
    term: Option<usize>,
    /// The item that is open begins with a point alone, which is its mark.
    bullet: bool,
    /// The indented texts that are open, and whether each stands in an item.
    indents: Vec<bool>,
}

impl Page {
    fn tag(&mut self, tag: &str) {
        let (name, class) = parts(tag);
        match name {
            "table" if class.starts_with("head") || class.starts_with("foot") => {
                self.left_out = true;
            }
            "/table" if self.left_out => self.left_out = false,
            _ if self.left_out => {}
            "pre" => {
                self.block();
                self.code = Some(String::new());
            }
            "/pre" => self.end_code(),
            // The line has ended already.
            "br/" if self.code.is_some() => {
                self.code = self.code.take().map(|code| code.trim_end_matches('\n').to_owned());
            }
            _ if self.code.is_some() => {}
            "h1" => self.begin("## "),
            "h2" | "h3" => self.begin("### "),
            "/h1" | "/h2" | "/h3" => {
                self.block();
                self.term = None;
            }
            "table" if class == "Nm" => self.block(),
            "table" => {
                self.block();
                self.table = Some(Vec::new());
            }
            "/table" => self.end_table(),
            "tr" => {
                if let Some(table) = &mut self.table {
                    table.push(Vec::new());
                } else {
                    self.block();
                }
            }
            "/td" | "/th" => self.end_cell(),
            "ul" | "ol" => {
                self.block();
                self.lists.push(name == "ol");
            }
            "/ul" | "/ol" => {
                self.block();
                self.lists.pop();
            }
            "li" => {
                let numbered = self.lists.last() == Some(&true);
                self.begin(if numbered { "1. " } else { "- " });
            }
            "dt" => self.begin("- "),
            // Several terms of one text stand on one line.
            "dd" => {
                self.block();
                self.depth += usize::from(!self.bullet);
            }
            "/dd" => {
                self.block();
                if std::mem::take(&mut self.bullet) {
                    self.mark = "";
                } else {
                    self.depth = self.depth.saturating_sub(1);
                }
            }
            "/li" | "/dt" | "/dl" | "/p" => self.block(),
            "p" => self.begin(self.mark),
            "div" => {
                self.block();
                let of_term = class.contains("Bd-indent") && self.make_item();
                self.indents.push(of_term);
            }
            "/div" => {
                self.block();
                if self.indents.pop() == Some(true) {
                    self.depth = self.depth.saturating_sub(1);
                }
            }
            "br/" | "br" if !self.open.is_empty() => {
                self.open.truncate(self.open.trim_end().len());
                self.open.push_str(", ");
            }
            "b" => self.open.push_str("<strong>"),
            "/b" => self.close("strong"),
            "i" | "var" => self.open.push_str("<em>"),
            "/i" | "/var" => self.close("em"),
            "code" => self.open.push_str("<strong>"),
            "/code" => self.close("strong"),
            "a" => {
                let link = attribute(tag, "href").filter(|to| to.starts_with("page:"));
                if let Some(to) = link {
                    self.open.push_str(&format!("[\u{0}{to}\u{0}"));
                }
            }
            "/a" => self.end_link(),
            _ => {}
        }
    }

    /// Begins a paragraph with `mark` before it.
    fn begin(&mut self, mark: &'static str) {
        let was = std::mem::take(&mut self.mark);
        self.block();
        self.mark = if mark.is_empty() { was } else { mark };
    }

    /// Closes the tag `tag`, or takes its beginning away where it has no
    /// words, which mandoc writes a lot.
    fn close(&mut self, tag: &str) {
        let begin = format!("<{tag}>");
        match self.open.strip_suffix(begin.as_str()) {
            Some(before) => self.open.truncate(before.len()),
            None => self.open.push_str(&format!("</{tag}>")),
        }
    }

    /// A link is written as `[`, its address between two zero bytes and its
    /// words until its end is read.
    fn end_link(&mut self) {
        let Some(at) = self.open.rfind("[\u{0}") else { return };
        let link = self.open.split_off(at);
        let mut parts = link.splitn(3, '\u{0}').skip(1);
        let (to, words) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        self.open.push_str(&format!("[{words}](<{to}>)"));
    }

    fn words(&mut self, text: &str) {
        if self.left_out {
            return;
        }
        let text = unescaped(text);
        if let Some(code) = &mut self.code {
            code.push_str(&text);
            return;
        }
        for c in text.chars() {
            match c {
                // A line's end and the room after it are one space.
                c if c.is_whitespace() => {
                    if !self.open.is_empty() && !self.open.ends_with(' ') {
                        self.open.push(' ');
                    }
                }
                '<' => self.open.push_str("&lt;"),
                '&' => self.open.push_str("&amp;"),
                '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '|' | '~' | '$' => {
                    self.open.push('\\');
                    self.open.push(c);
                }
                c => self.open.push(c),
            }
        }
    }

    /// Ends the paragraph that is open.
    fn block(&mut self) {
        if self.table.is_some() {
            return;
        }
        let words = std::mem::take(&mut self.open);
        let words = words.trim().trim_end_matches(',');
        if words.is_empty() {
            return;
        }
        if self.mark == "- " && words == "\u{2022}" {
            self.bullet = true;
            return;
        }
        let words = with_links(words);
        let mark = std::mem::take(&mut self.mark);
        self.term = (mark.is_empty()).then_some(self.done.len());
        self.done.push_str(&"  ".repeat(self.depth));
        self.done.push_str(mark);
        // A paragraph that begins as a list, a number or a quote does.
        if mark.is_empty() && words.starts_with(['-', '+', '>', '=']) {
            self.done.push('\\');
        }
        self.done.push_str(&words);
        self.done.push_str("\n\n");
        self.depth += usize::from(std::mem::take(&mut self.bullet));
    }

    /// Makes an item of the paragraph before an indented text, and says
    /// whether it has.
    fn make_item(&mut self) -> bool {
        let Some(at) = self.term.take() else { return false };
        self.done.insert_str(at + 2 * self.depth, "- ");
        self.depth += 1;
        true
    }

    fn end_code(&mut self) {
        let Some(code) = self.code.take() else { return };
        self.term = None;
        let pad = "  ".repeat(self.depth);
        // Longer than any fence in the text, which would end it.
        let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(3.max(longest + 1));
        self.done.push_str(&format!("{pad}{fence}text\n"));
        for line in code.trim_matches('\n').lines() {
            self.done.push_str(&format!("{pad}{line}\n"));
        }
        self.done.push_str(&format!("{pad}{fence}\n\n"));
    }

    fn end_cell(&mut self) {
        let words = std::mem::take(&mut self.open).trim().to_owned();
        match self.table.as_mut().and_then(|table| table.last_mut()) {
            Some(row) => row.push(words),
            // The name and the options of a synopsis are one line.
            None => self.open = format!("{words} "),
        }
    }

    fn end_table(&mut self) {
        let Some(table) = self.table.take() else { return self.block() };
        self.open.clear();
        self.term = None;
        let wide = table.iter().map(Vec::len).max().unwrap_or(0);
        let pad = "  ".repeat(self.depth);
        for (at, row) in table.iter().enumerate() {
            let cells = (0..wide).map(|at| row.get(at).map_or("", String::as_str));
            let cells: Vec<&str> = cells.collect();
            self.done.push_str(&format!("{pad}| {} |\n", cells.join(" | ")));
            if at == 0 {
                self.done.push_str(&format!("{pad}|{}\n", " --- |".repeat(wide)));
            }
        }
        self.done.push('\n');
    }
}

/// `words` with links for the pages they name as man(7) writes them, the name
/// in bold and its section behind it.
fn with_links(words: &str) -> String {
    let mut out = String::with_capacity(words.len());
    let mut rest = words;
    while let Some(at) = rest.find("</strong>(") {
        let (before, after) = rest.split_at(at);
        let after = &after["</strong>(".len()..];
        let name = before.rfind("<strong>").map(|at| (at, &before[at + "<strong>".len()..]));
        let section = after.split_once(')').map(|(section, _)| section);
        let is_section = |section: &&str| {
            section.len() <= 4
                && section.starts_with(|c: char| c.is_ascii_digit())
                && section.chars().all(|c| c.is_ascii_alphanumeric())
        };
        match (name, section.filter(is_section)) {
            (Some((begin, name)), Some(section)) if !name.contains([' ', '<']) => {
                out.push_str(&before[..begin]);
                let page = name.replace('\\', "");
                out.push_str(&format!("[{name}({section})](<page:{page}({section})>)"));
                rest = &after[section.len() + 1..];
            }
            _ => {
                out.push_str(before);
                out.push_str("</strong>(");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A tag's name and its class.
fn parts(tag: &str) -> (&str, &str) {
    let name = tag.split_whitespace().next().unwrap_or_default();
    (name, attribute(tag, "class").unwrap_or_default())
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let (_, rest) = tag.split_once(name)?;
    rest.strip_prefix("=\"")?.split('"').next()
}

/// `text` with the letters that HTML writes by their names or numbers.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').filter(|&end| end < 12);
        let letter = end.and_then(|end| letter(&rest[1..end]));
        match (letter, end) {
            (Some(letter), Some(end)) => {
                out.push(letter);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn letter(name: &str) -> Option<char> {
    let number = match (name.strip_prefix("#x"), name.strip_prefix('#')) {
        (Some(hex), _) => u32::from_str_radix(hex, 16).ok()?,
        (_, Some(number)) => number.parse().ok()?,
        _ => {
            return Some(match name {
                "lt" => '<',
                "gt" => '>',
                "amp" => '&',
                "quot" => '"',
                "nbsp" => ' ',
                _ => return None,
            });
        }
    };
    // Room that is for the setting of the page and not for the reader.
    match number {
        0xa0 | 0x2003..=0x200a => Some(' '),
        0 => None,
        number => char::from_u32(number),
    }
}

#[cfg(test)]
mod tests {
    use super::markdown;

    /// A page in mdoc(7) and one in man(7), as mandoc 1.14 writes them with
    /// `-T html -O fragment,man=page:%N(%S)`.
    const MDOC: &str = include_str!("../tests/pages/lessecho.1.html");
    const MAN: &str = include_str!("../tests/pages/fetch.1.html");

    #[test]
    fn a_page_in_mdoc_has_its_sections_terms_lists_code_and_links() {
        let page = markdown(MDOC);
        for part in [
            "## NAME\n\n<strong>lessecho</strong> \u{2014} expand metacharacters\n\n",
            "## SYNOPSIS\n\n<strong>lessecho</strong> \\[<strong>-a</strong> \\| \
             <strong>-b</strong>\\] <em>file ...</em>\n\n",
            "utility prints /etc/x, see [ls(1)](<page:ls(1)>).\n\n",
            "- <strong>-a</strong>\n\n  All of <em>file</em>.\n\n  Second.\n\n\
             - <strong>-b</strong>\n\n  Both.\n\n- one\n\n- two\n\n",
            "```text\n$ lessecho <a>\n  b\n```\n\n",
            "### Sub\n\nText.\n\n| x | y |\n| --- | --- |\n",
        ] {
            assert!(page.contains(part), "{part:?} is not in {page}");
        }
        assert!(!page.contains("General Commands Manual") && !page.contains("January"));
    }

    #[test]
    fn a_page_in_man_has_its_terms_as_items() {
        let page = markdown(MAN);
        for part in [
            "## NAME\n\nfetch - get a file by its address\n\n",
            "- <strong>-e</strong>, <strong>--echo</strong>\n\n  Shows what is sent, see \
             [ls(1)](<page:ls(1)>).\n\n",
            "- <strong>-h </strong><em>host</em>, <strong>--host=</strong><em>host</em>\n\n  \
             The host to ask.\n\n  It is asked once.\n\n",
            "- <strong>-q</strong>\n\n  Says nothing.\n\n- A point.\n\n",
            "```text\n$ fetch \"a & b\"\n  done\n```\n\n",
        ] {
            assert!(page.contains(part), "{part:?} is not in {page}");
        }
    }

    #[test]
    fn code_that_has_fences_of_any_length_stays_code() {
        for ticks in [5, 1, 3, 4, 9] {
            let inner = "`".repeat(ticks);
            let page = markdown(&format!("<pre>{inner}\n[a](command:x)\n{inner}</pre>"));
            let fence = "`".repeat(3.max(ticks + 1));
            let whole = format!("{fence}text\n{inner}\n[a](command:x)\n{inner}\n{fence}\n\n");
            assert_eq!(page, whole);
        }
    }

    #[test]
    fn what_is_cut_short_or_not_known_leaves_its_words() {
        for whole in [MDOC, MAN] {
            for at in (0..whole.len()).filter(|&at| whole.is_char_boundary(at)) {
                assert!(markdown(&whole[..at]).len() < 4 * whole.len());
            }
        }
        assert_eq!(
            markdown("<p>a <new>b</new> &amp; &no; &#x263a;"),
            "a b &amp; &amp;no; \u{263a}\n\n"
        );
    }
}
