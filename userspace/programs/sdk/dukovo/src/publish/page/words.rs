// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Markdown of a page, as HTML. What is written there is the
//! developer's, but a page shows it beside a button that installs a
//! program, so it is text alone: HTML in it is shown as it is written,
//! links lead to other sites or to an address of mail, and pictures, which
//! would be fetched from elsewhere, are their descriptions.

use std::fmt::Write as _;

use pulldown_cmark::{CowStr, Event, Options, Parser, Tag, TagEnd};

/// `text` with the characters that HTML gives a meaning written as text.
#[must_use]
pub fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            letter if letter.is_control() && letter != '\n' => out.push(' '),
            letter => out.push(letter),
        }
    }
    out
}

fn events(markdown: &str) -> impl Iterator<Item = Event<'_>> {
    Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TABLES)
}

/// `markdown` as HTML.
#[must_use]
pub fn html(markdown: &str) -> String {
    write(events(markdown))
}

/// The first paragraph of `markdown` that says something in words, as HTML
/// and as text: not a heading, and not the badges many a README begins
/// with.
#[must_use]
pub fn first_paragraph(markdown: &str) -> Option<(String, String)> {
    let mut all = events(markdown);
    while all.by_ref().any(|event| event == Event::Start(Tag::Paragraph)) {
        let paragraph: Vec<Event<'_>> =
            all.by_ref().take_while(|event| *event != Event::End(TagEnd::Paragraph)).collect();
        let (mut in_link, mut words) = (0_u32, false);
        let mut text = String::new();
        for event in &paragraph {
            match event {
                Event::Start(Tag::Link { .. } | Tag::Image { .. }) => in_link += 1,
                Event::End(TagEnd::Link | TagEnd::Image) => in_link -= 1,
                Event::Text(said) | Event::Code(said) => {
                    words |= in_link == 0 && said.chars().any(char::is_alphanumeric);
                    text.push_str(said);
                }
                Event::SoftBreak | Event::HardBreak => text.push(' '),
                _ => {}
            }
        }
        if words {
            let whole = std::iter::once(Event::Start(Tag::Paragraph))
                .chain(paragraph)
                .chain([Event::End(TagEnd::Paragraph)]);
            return Some((write(whole), text.trim().to_string()));
        }
    }
    None
}

/// Whether a link may lead to `address`.
fn leads_out(address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    ["https://", "http://", "mailto:"].iter().any(|scheme| address.starts_with(scheme))
}

/// `events` as HTML. A link that may not lead where it says is its words.
fn write<'a>(events: impl Iterator<Item = Event<'a>>) -> String {
    let mut out = String::new();
    // Whether each open link is one, and how many lists' numbers are open.
    let mut links = Vec::new();
    let mut in_head = false;
    for event in events {
        match event {
            Event::Start(tag) => start(&mut out, &tag, &mut links, &mut in_head),
            Event::End(tag) => end(&mut out, tag, &mut links, &mut in_head),
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.push_str(&escaped(&text));
            }
            Event::Code(text) => said(&mut out, "code", &text),
            Event::SoftBreak => out.push('\n'),
            Event::HardBreak => out.push_str("<br>\n"),
            Event::Rule => out.push_str("<hr>\n"),
            Event::InlineMath(text) | Event::DisplayMath(text) | Event::FootnoteReference(text) => {
                out.push_str(&escaped(&text));
            }
            Event::TaskListMarker(done) => out.push_str(if done { "&#9745; " } else { "&#9744; " }),
        }
    }
    out
}

fn said(out: &mut String, tag: &str, text: &CowStr<'_>) {
    // Writing to a string does not fail.
    let _ = write!(out, "<{tag}>{}</{tag}>", escaped(text));
}

fn start(out: &mut String, tag: &Tag<'_>, links: &mut Vec<bool>, in_head: &mut bool) {
    match tag {
        Tag::Paragraph => out.push_str("<p>"),
        // The page has its own headings above these.
        Tag::Heading { .. } => out.push_str("<h3>"),
        Tag::BlockQuote(_) => out.push_str("<blockquote>"),
        Tag::CodeBlock(_) => out.push_str("<pre><code>"),
        Tag::List(None) => out.push_str("<ul>"),
        Tag::List(Some(first)) => {
            let _ = write!(out, "<ol start=\"{first}\">");
        }
        Tag::Item => out.push_str("<li>"),
        Tag::Table(_) => out.push_str("<table>"),
        Tag::TableHead => {
            *in_head = true;
            out.push_str("<tr>");
        }
        Tag::TableRow => out.push_str("<tr>"),
        Tag::TableCell => out.push_str(if *in_head { "<th>" } else { "<td>" }),
        Tag::Emphasis => out.push_str("<em>"),
        Tag::Strong => out.push_str("<strong>"),
        Tag::Strikethrough => out.push_str("<del>"),
        Tag::Link { dest_url, .. } => {
            links.push(leads_out(dest_url));
            if leads_out(dest_url) {
                let _ = write!(out, "<a href=\"{}\" rel=\"nofollow\">", escaped(dest_url));
            }
        }
        _ => {}
    }
}

fn end(out: &mut String, tag: TagEnd, links: &mut Vec<bool>, in_head: &mut bool) {
    out.push_str(match tag {
        TagEnd::Paragraph => "</p>\n",
        TagEnd::Heading(_) => "</h3>\n",
        TagEnd::BlockQuote(_) => "</blockquote>\n",
        TagEnd::CodeBlock => "</code></pre>\n",
        TagEnd::List(false) => "</ul>\n",
        TagEnd::List(true) => "</ol>\n",
        TagEnd::Item => "</li>\n",
        TagEnd::Table => "</table>\n",
        TagEnd::TableHead => {
            *in_head = false;
            "</tr>\n"
        }
        TagEnd::TableRow => "</tr>\n",
        TagEnd::TableCell => {
            if *in_head {
                "</th>"
            } else {
                "</td>"
            }
        }
        TagEnd::Emphasis => "</em>",
        TagEnd::Strong => "</strong>",
        TagEnd::Strikethrough => "</del>",
        TagEnd::Link if links.pop() == Some(true) => "</a>",
        _ => "",
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_could_do_something_is_only_words() {
        for (markdown, wanted) in [
            ("A **bold** `word`.", "<p>A <strong>bold</strong> <code>word</code>.</p>\n"),
            ("<script>alert(1)</script>", "&lt;script&gt;alert(1)&lt;/script&gt;"),
            ("a <b onclick=\"x\">b</b>", "<p>a &lt;b onclick=&quot;x&quot;&gt;b&lt;/b&gt;</p>\n"),
            ("[go](javascript:alert)", "<p>go</p>\n"),
            ("[go](page.html)", "<p>go</p>\n"),
            (
                "[go](https://example.org/?a=1&b=\"2)",
                "<p><a href=\"https://example.org/?a=1&amp;b=&quot;2\" rel=\"nofollow\">go</a></p>\n",
            ),
            ("![A picture](https://example.org/x.png)", "<p>A picture</p>\n"),
            ("# One\n- a\n- b", "<h3>One</h3>\n<ul><li>a</li>\n<li>b</li>\n</ul>\n"),
        ] {
            assert_eq!(html(markdown), wanted, "{markdown}");
        }
    }

    #[test]
    fn a_readmes_first_words_come_after_its_title_and_badges() {
        let readme = "# Notes\n\n[![Build](https://x.org/b.svg)](https://x.org) \
                      ![License](l.svg)\n\nWrite it down,\nfind [it][1] again.\n\nMore.\n\n\
                      [1]: https://example.org\n";
        let (html, text) = first_paragraph(readme).unwrap();
        assert_eq!(text, "Write it down, find it again.");
        assert!(html.contains("<a href=\"https://example.org\""), "{html}");
        assert_eq!(first_paragraph("# Notes\n"), None);
        assert_eq!(first_paragraph(""), None);
    }
}
