// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A page of the developer site, from its Markdown to its HTML. The
//! Markdown is read as the support center reads it; what differs is shown
//! here: code in colors under the names of its files, a picture beside its
//! code, a right and a wrong picture beside each other, and tables that
//! turn into cards on a phone.

use std::collections::BTreeMap;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Parser, Tag, TagEnd, html};

use super::code;
use crate::site::layout::escape;
use crate::site::markdown;
use crate::{Error, Result};

/// How the address of a picture begins in the Markdown of a page.
pub const PICTURE: &str = "picture:";

/// The longest line of code, in letters, that is seen whole beside its
/// picture. Code with a longer one has its picture below it.
const BESIDE: usize = 70;

/// The words under a picture beside its code.
const CAPTION: &str = "What the example shows.";

/// A picture as a page shows it: the same thing in dark and in light, each
/// at one and at two pixels for a point.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Its address from the top of the pages, without `.dark.webp`.
    pub path: String,
    pub width: u32,
    pub height: u32,
}

/// Which files of a picture go with the pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sharpness {
    /// One pixel for a point.
    One,
    /// That, and two pixels for a point, which a screen with many shows.
    OneAndTwo,
}

/// What a page is dressed with.
pub struct Dress<'a> {
    /// The way from the page to the top of the pages: empty or `../`.
    pub top: &'a str,
    /// Every picture, by the words after [`PICTURE`].
    pub pictures: &'a BTreeMap<String, Picture>,
    /// Which files of a picture are beside the page.
    pub sharpness: Sharpness,
    /// The address of each public name of the SDK, from the top: its page,
    /// with the place on it of a member.
    pub items: &'a BTreeMap<String, String>,
    /// The page itself, which no link in it needs to lead to.
    pub path: &'a str,
}

/// A page's HTML and what its frame needs of it.
#[derive(Debug, Default)]
pub struct Shown {
    pub body: String,
    /// The second-level headings, as (id, words).
    pub headings: Vec<(String, String)>,
    pub summary: String,
    /// Its words without its code, for the search.
    pub words: String,
}

/// A piece of the page that stands beside another.
enum Piece<'a> {
    Plain(Vec<Event<'a>>),
    Code(Vec<File>),
    Picture { html: String, side: Option<Side> },
}

/// One file of a code box.
struct File {
    title: String,
    html: String,
    /// How many letters its longest line has.
    width: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Right,
    Wrong,
}

/// Shows the Markdown of a page, whose links `link` turns into the site's.
///
/// # Errors
///
/// If it shows a picture that there is not.
pub fn show(text: &str, dress: &Dress, link: &dyn Fn(&str) -> String) -> Result<Shown> {
    let (read, events) = markdown::read(text, link);
    let words = plain_words(&events);
    let mut body = String::new();
    let mut boxes = 0;
    let mut pieces = pieces(events, dress)?.into_iter().peekable();
    while let Some(piece) = pieces.next() {
        match piece {
            Piece::Plain(events) => {
                let events = events.into_iter().map(|event| match event {
                    Event::Code(code) => Event::InlineHtml(inline_code(&code).into()),
                    event => event,
                });
                html::push_html(&mut body, events);
            }
            Piece::Code(files) => {
                boxes += 1;
                let code = code_box(&files, boxes);
                let is_narrow = files.first().is_some_and(|file| file.width <= BESIDE);
                match pieces.next_if(|next| matches!(next, Piece::Picture { side: None, .. })) {
                    Some(Piece::Picture { html, .. }) if is_narrow => {
                        body.push_str(&format!("<div class=\"beside\">{code}{html}</div>\n"));
                    }
                    Some(Piece::Picture { html, .. }) => {
                        body.push_str(&code);
                        body.push_str(&html);
                    }
                    _ => body.push_str(&code),
                }
            }
            Piece::Picture { html, side: None } => body.push_str(&html),
            Piece::Picture { html, side: Some(_) } => {
                body.push_str("<div class=\"pair\">");
                body.push_str(&html);
                while let Some(Piece::Picture { html, .. }) =
                    pieces.next_if(|next| matches!(next, Piece::Picture { side: Some(_), .. }))
                {
                    body.push_str(&html);
                }
                body.push_str("</div>\n");
            }
        }
    }
    Ok(Shown { body, headings: read.headings, summary: read.summary, words })
}

/// The words of a page outside its code blocks.
fn plain_words(events: &[Event]) -> String {
    let mut out = String::new();
    let mut in_code = false;
    for event in events {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            Event::Text(text) | Event::Code(text) if !in_code => {
                out.push_str(text);
                out.push(' ');
            }
            _ => {}
        }
    }
    out
}

/// Cuts a page into its code, its pictures and what stands between them.
fn pieces<'a>(events: Vec<Event<'a>>, dress: &Dress) -> Result<Vec<Piece<'a>>> {
    let mut pieces: Vec<Piece> = Vec::new();
    let mut plain: Vec<Event> = Vec::new();
    let mut linked: Vec<String> = Vec::new();
    let mut table = Table::default();
    // Names stay as they are inside a heading, a link and a list's title.
    let mut quiet = 0;
    let mut members: Vec<String> = Vec::new();
    let mut events = events.into_iter().peekable();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let file = file(&kind, &mut events);
                flush(&mut plain, &mut pieces);
                // Files that follow each other share one box, which the
                // picture of one of them stands beside.
                let last = match &pieces[..] {
                    [.., Piece::Code(_), Piece::Picture { side: None, .. }] => pieces.len() - 2,
                    _ => pieces.len().saturating_sub(1),
                };
                match pieces.get_mut(last) {
                    Some(Piece::Code(files))
                        if !file.title.is_empty() && files.iter().all(|f| !f.title.is_empty()) =>
                    {
                        files.push(file);
                    }
                    _ => pieces.push(Piece::Code(vec![file])),
                }
            }
            Event::Start(Tag::Paragraph)
                if matches!(events.peek(), Some(Event::Start(Tag::Image { .. }))) =>
            {
                let (images, rest) = images(&mut events);
                if rest.is_empty() {
                    flush(&mut plain, &mut pieces);
                    for image in images {
                        pieces.push(image.piece(dress)?);
                    }
                } else {
                    return Err(Error::new("a picture stands in a paragraph of its own"));
                }
            }
            Event::Start(Tag::Item)
                if matches!(events.peek(), Some(Event::Start(Tag::Image { .. }))) =>
            {
                plain.push(event);
                plain.push(card_picture(&mut events, dress)?);
            }
            Event::Start(Tag::DefinitionListTitle) => {
                quiet += 1;
                let id = match events.peek() {
                    Some(Event::Code(term)) => member_id(member_of(term)),
                    _ => String::new(),
                };
                if id.is_empty() || members.contains(&id) {
                    plain.push(event);
                } else {
                    plain.push(Event::Html(CowStr::from(format!("<dt id=\"{id}\">"))));
                    members.push(id);
                }
            }
            Event::Start(Tag::Heading { .. } | Tag::Link { .. }) => {
                quiet += 1;
                plain.push(event);
            }
            Event::End(TagEnd::Heading(_) | TagEnd::Link | TagEnd::DefinitionListTitle) => {
                quiet -= 1;
                plain.push(event);
            }
            Event::Code(name) if quiet == 0 => {
                plain.push(item_link(&name, dress, &mut linked).unwrap_or(Event::Code(name)));
            }
            event => plain.push(table.dress(event)),
        }
    }
    flush(&mut plain, &mut pieces);
    Ok(pieces)
}

fn flush<'a>(plain: &mut Vec<Event<'a>>, pieces: &mut Vec<Piece<'a>>) {
    if !plain.is_empty() {
        pieces.push(Piece::Plain(std::mem::take(plain)));
    }
}

/// The picture that begins an item of a list, which makes the item a card.
fn card_picture<'a>(
    events: &mut impl Iterator<Item = Event<'a>>,
    dress: &Dress,
) -> Result<Event<'a>> {
    let (mut address, mut words) = (String::new(), String::new());
    for event in events {
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => address = dest_url.to_string(),
            Event::End(TagEnd::Image) => break,
            Event::Text(text) | Event::Code(text) => words.push_str(&text),
            _ => {}
        }
    }
    let html = picture_html(picture(&address, dress)?, dress, &words);
    Ok(Event::InlineHtml(CowStr::from(html)))
}

/// Where the member called `name` stands on its page.
pub fn member_id(name: &str) -> String {
    if name.is_empty() { String::new() } else { format!("member.{name}") }
}

/// The member that the title of a list's entry is about: `primary` for
/// `.primary()`, `key` for `fn key<K>(self, key: K)`, `new` for `Url::new(..)`
/// and `Share` for `Share(u16)`.
fn member_of(term: &str) -> &str {
    let mut term = term.trim_start_matches('.');
    for word in ["const ", "async ", "fn ", "type "] {
        term = term.strip_prefix(word).unwrap_or(term);
    }
    let term = term.split(['(', '<', ' ']).next().unwrap_or(term).trim_end_matches(':');
    let name = term.rsplit("::").next().unwrap_or(term);
    let is_name = name.chars().all(|letter| letter.is_alphanumeric() || letter == '_');
    if is_name { name } else { "" }
}

/// Reads a code block to its end.
fn file<'a>(kind: &CodeBlockKind, events: &mut impl Iterator<Item = Event<'a>>) -> File {
    let mut text = String::new();
    for event in events {
        match event {
            Event::Text(piece) => text.push_str(&piece),
            _ => break,
        }
    }
    let info = match kind {
        CodeBlockKind::Fenced(info) => info.as_ref(),
        CodeBlockKind::Indented => "",
    };
    let (language, title) = fence(info);
    File {
        title: title.unwrap_or_default().to_string(),
        html: code::color(text.trim_end(), language),
        width: text.lines().map(|line| line.chars().count()).max().unwrap_or(0),
    }
}

/// The language and the title that the first line of a code block gives.
pub fn fence(info: &str) -> (&str, Option<&str>) {
    let language = info.split([' ', ',']).next().unwrap_or_default();
    let title = info.split_once("title=\"").and_then(|(_, rest)| Some(rest.split_once('"')?.0));
    (language, title)
}

/// A box of code. One with several files shows the names of all, and the
/// one chosen; radio buttons do that without a script.
fn code_box(files: &[File], number: usize) -> String {
    let mut out = String::from("<div class=\"code\">");
    match files {
        [file] if file.title.is_empty() => {}
        [file] => out.push_str(&format!("<b class=\"file\">{}</b>", escape(&file.title))),
        _ => {
            for (at, file) in files.iter().enumerate() {
                let checked = if at == 0 { " checked" } else { "" };
                out.push_str(&format!(
                    "<input type=\"radio\" name=\"code{number}\" id=\"code{number}-{at}\"{checked}>\
                     <label class=\"file\" for=\"code{number}-{at}\">{}</label>",
                    escape(&file.title)
                ));
            }
        }
    }
    for file in files {
        out.push_str(&format!("<pre tabindex=\"0\"><code>{}</code></pre>", file.html));
    }
    out.push_str("</div>\n");
    out
}

/// An image of the Markdown.
struct Image {
    address: String,
    words: String,
    caption: String,
}

/// The images of a paragraph, and whatever else it holds.
fn images<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> (Vec<Image>, Vec<Event<'a>>) {
    let mut images = Vec::new();
    let mut rest = Vec::new();
    let mut open: Option<Image> = None;
    for event in events {
        match (event, open.as_mut()) {
            (Event::End(TagEnd::Paragraph), _) => break,
            (Event::Start(Tag::Image { dest_url, title, .. }), _) => {
                open = Some(Image {
                    address: dest_url.to_string(),
                    words: String::new(),
                    caption: title.to_string(),
                });
            }
            (Event::End(TagEnd::Image), _) => images.extend(open.take()),
            (Event::Text(text) | Event::Code(text), Some(image)) => image.words.push_str(&text),
            (Event::SoftBreak, Some(image)) => image.words.push(' '),
            (Event::SoftBreak, None) => {}
            (event, _) => rest.push(event),
        }
    }
    (images, rest)
}

impl Image {
    fn piece<'a>(self, dress: &Dress) -> Result<Piece<'a>> {
        let (side, words) = if let Some(words) = self.words.strip_prefix("Right: ") {
            (Some(Side::Right), words)
        } else if let Some(words) = self.words.strip_prefix("Wrong: ") {
            (Some(Side::Wrong), words)
        } else {
            (None, self.words.as_str())
        };
        let picture = picture(&self.address, dress)?;
        let caption = match side {
            Some(Side::Right) => format!("<b class=\"right\">Right</b> {}", escape(&self.caption)),
            Some(Side::Wrong) => format!("<b class=\"wrong\">Wrong</b> {}", escape(&self.caption)),
            None if self.caption.is_empty() => CAPTION.to_string(),
            None => escape(&self.caption),
        };
        let html = format!(
            "<figure>{}<figcaption>{caption}</figcaption></figure>\n",
            picture_html(picture, dress, words)
        );
        Ok(Piece::Picture { html, side })
    }
}

/// The picture that a page of `dress` shows at `address`.
fn picture<'a>(address: &str, dress: &'a Dress) -> Result<&'a Picture> {
    let name = address.strip_prefix(PICTURE).ok_or_else(|| {
        let what = "is no picture of a preview; write";
        Error::new(format!("{address} {what} `{PICTURE}FILE#FUNCTION`"))
    })?;
    dress.pictures.get(name).ok_or_else(|| {
        Error::new(format!("there is no picture of {name}; is it a `#[dukui::preview]`?"))
    })
}

/// A picture in both looks, of which the page's style shows one.
fn picture_html(picture: &Picture, dress: &Dress, words: &str) -> String {
    let Picture { path, width, height } = picture;
    let top = dress.top;
    let words = escape(words);
    ["dark", "light"]
        .map(|look| {
            let sharper = match dress.sharpness {
                Sharpness::One => String::new(),
                Sharpness::OneAndTwo => format!("srcset=\"{top}{path}.{look}@2x.webp 2x\" "),
            };
            format!(
                "<img class=\"in-{look}\" src=\"{top}{path}.{look}.webp\" \
                 {sharper}width=\"{width}\" height=\"{height}\" \
                 loading=\"lazy\" alt=\"{words}\">"
            )
        })
        .concat()
}

/// A name of the SDK in the text leads to its page, the first time.
fn item_link<'a>(name: &str, dress: &Dress, linked: &mut Vec<String>) -> Option<Event<'a>> {
    let address = item_address(name, dress.items)?;
    if address == dress.path || linked.iter().any(|known| known == address) {
        return None;
    }
    linked.push(address.to_string());
    let (path, place) = split_place(address);
    Some(Event::InlineHtml(CowStr::from(format!(
        "<a href=\"{}{path}.html{place}\">{}</a>",
        dress.top,
        inline_code(name)
    ))))
}

/// The most letters of code in a sentence that a line, also a phone's, keeps
/// together.
const UNBROKEN: usize = 28;

/// Code within a sentence. A line may end only in long code: `--fix` is one
/// word.
fn inline_code(code: &str) -> String {
    let class = if code.chars().count() > UNBROKEN { " class=\"long\"" } else { "" };
    format!("<code{class}>{}</code>", escape(code))
}

/// The address of a name as the text of a page writes it: `button`,
/// `Url::parse(..)`, or `cx.notify`, where `cx` stands for the type that
/// every page calls so.
pub fn item_address<'a>(name: &str, items: &'a BTreeMap<String, String>) -> Option<&'a str> {
    let called = name.split('(').next().unwrap_or(name);
    let of_cx = called.strip_prefix("cx.").map(|method| format!("Cx::{method}"));
    let found = items.get(name).or_else(|| items.get(called));
    found.or_else(|| items.get(&of_cx?)).map(String::as_str)
}

/// An address without its place on the page, and that place with its `#`.
pub fn split_place(address: &str) -> (&str, &str) {
    address.split_at(address.find('#').unwrap_or(address.len()))
}

/// The state of a table while it is shown.
#[derive(Default)]
struct Table {
    columns: Vec<String>,
    /// The cell being read: its column, counted from 0.
    column: usize,
    in_head: bool,
}

impl Table {
    /// Gives each cell the name of its column, which a phone shows in place
    /// of the head.
    fn dress<'a>(&mut self, event: Event<'a>) -> Event<'a> {
        let tag = |text: &str| Event::Html(CowStr::from(text.to_string()));
        match event {
            Event::Start(Tag::Table(_)) => {
                self.columns.clear();
                tag("<table>\n")
            }
            Event::End(TagEnd::Table) => tag("</tbody></table>\n"),
            Event::Start(Tag::TableHead) => {
                self.in_head = true;
                self.column = 0;
                tag("<thead><tr>")
            }
            Event::End(TagEnd::TableHead) => {
                self.in_head = false;
                tag("</tr></thead><tbody>\n")
            }
            Event::Start(Tag::TableRow) => {
                self.column = 0;
                tag("<tr>")
            }
            Event::End(TagEnd::TableRow) => tag("</tr>\n"),
            Event::Start(Tag::TableCell) if self.in_head => {
                self.columns.push(String::new());
                tag("<th scope=\"col\">")
            }
            Event::Start(Tag::TableCell) => {
                let column = self.columns.get(self.column).map_or("", String::as_str);
                self.column += 1;
                tag(&format!("<td data-of=\"{}\">", escape(column)))
            }
            Event::End(TagEnd::TableCell) => tag(if self.in_head { "</th>" } else { "</td>" }),
            Event::Text(text) if self.in_head => {
                if let Some(column) = self.columns.last_mut() {
                    column.push_str(&text);
                }
                Event::Text(text)
            }
            event => event,
        }
    }
}

/// The same Markdown with each link's address passed through `link`, for
/// the page's `.md`.
///
/// # Errors
///
/// If a link is not written as `[words](address)`.
pub fn relink(text: &str, link: &dyn Fn(&str) -> String) -> Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    let mut addresses: Vec<(usize, String)> = Vec::new();
    for (event, range) in
        Parser::new_ext(text, pulldown_cmark::Options::ENABLE_TABLES).into_offset_iter()
    {
        let Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) = event else {
            continue;
        };
        if dest_url.contains("://") || dest_url.starts_with('#') {
            continue;
        }
        let place = text[range.clone()].rfind(&format!("]({dest_url}")).ok_or_else(|| {
            Error::new(format!("write the link to {dest_url} as [words](address)"))
        })?;
        addresses.push((range.start + place + 2, dest_url.to_string()));
    }
    addresses.sort();
    for (at, address) in addresses {
        out.push_str(&text[done..at]);
        out.push_str(&link(&address));
        done = at + address.len();
    }
    out.push_str(&text[done..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(text: &str) -> Result<Shown> {
        shown_with(Sharpness::OneAndTwo, text)
    }

    fn shown_with(sharpness: Sharpness, text: &str) -> Result<Shown> {
        let picture = Picture { path: "pictures/a".into(), width: 40, height: 30 };
        let pictures = BTreeMap::from([("a.rs#a".to_string(), picture)]);
        let items = BTreeMap::from([("Selection".to_string(), "reference/selection".to_string())]);
        let dress =
            Dress { top: "../", pictures: &pictures, sharpness, items: &items, path: "guides/a" };
        show(text, &dress, &|url| url.replace(".md", ".html"))
    }

    #[test]
    fn files_that_follow_each_other_share_a_box_beside_their_picture() {
        let (code, words) = (
            "```rust title=\"src/main.rs\"\nfn a() {}\n```\n\n",
            "```ftl title=\"main.ftl\"\na = b\n```\n\n",
        );
        let picture = "![A window](picture:a.rs#a)\n\n";
        let page = shown(&format!("{code}{words}{picture}")).unwrap();
        assert_eq!(page.body, shown(&format!("{code}{picture}{words}")).unwrap().body);
        assert!(page.body.starts_with("<div class=\"beside\"><div class=\"code\"><input"));
        assert!(page.body.contains("<label class=\"file\" for=\"code1-1\">main.ftl</label>"));
        assert!(page.body.contains("<b>fn</b> a() {}"));
        assert!(page.body.contains("src=\"../pictures/a.dark.webp\""));
        assert!(page.body.contains(CAPTION));
    }

    #[test]
    fn code_with_a_long_line_has_its_picture_below_it() {
        let page = |length: usize| {
            let line = "a".repeat(length);
            shown(&format!("```rust\n{line}\n```\n\n![A window](picture:a.rs#a)\n")).unwrap().body
        };
        assert!(page(BESIDE).starts_with("<div class=\"beside\">"));
        let below = page(BESIDE + 1);
        assert!(!below.contains("beside") && below.contains("<figure>"), "{below}");
    }

    #[test]
    fn a_line_ends_within_code_only_where_that_is_long() {
        let long = "a".repeat(UNBROKEN + 1);
        let page = shown(&format!("Type `<b> --fix` or `{long}`.\n")).unwrap();
        assert!(page.body.contains("<code>&lt;b&gt; --fix</code>"), "{}", page.body);
        assert!(page.body.contains(&format!("<code class=\"long\">{long}</code>")));
    }

    #[test]
    fn a_right_and_a_wrong_picture_stand_beside_each_other() {
        let page = shown(
            "![Right: One button](picture:a.rs#a \"One main button.\")\n\
             ![Wrong: Three](picture:a.rs#a \"Three.\")\n",
        )
        .unwrap();
        assert!(page.body.starts_with("<div class=\"pair\"><figure>"));
        assert!(page.body.contains("<b class=\"right\">Right</b> One main button."));
        assert!(page.body.contains("alt=\"Three\""));
        assert_eq!(page.body.matches("<div").count(), 1);
    }

    #[test]
    fn a_page_names_no_sharper_picture_than_there_is() {
        let picture = "![A window](picture:a.rs#a)\n";
        let both = shown(picture).unwrap().body;
        assert!(both.contains(" srcset=\"../pictures/a.light@2x.webp 2x\" width=\"40\""));
        let one = shown_with(Sharpness::One, picture).unwrap().body;
        assert!(one.contains("src=\"../pictures/a.light.webp\" width=\"40\""), "{one}");
        assert!(!one.contains("srcset") && !one.contains("@2x"));
    }

    #[test]
    fn a_picture_that_is_not_there_is_an_error() {
        let failed = shown("![x](picture:b.rs#b)\n").unwrap_err().to_string();
        assert!(failed.contains("no picture of b.rs#b"), "{failed}");
        assert!(shown("![x](picture:a.rs#a) and more\n").is_err());
        assert!(shown("![x](a.png)\n").is_err());
    }

    #[test]
    fn a_name_of_the_sdk_leads_to_its_page_once() {
        let page = shown("## `Selection`\n\nA `Selection`, and `Selection` again.\n").unwrap();
        let link = "<a href=\"../reference/selection.html\"><code>Selection</code></a>";
        assert_eq!(page.body.matches(link).count(), 1);
        assert!(page.body.contains("<h2 id=\"selection\"><code>"));
    }

    #[test]
    fn cells_know_their_column() {
        let page = shown("| What | Since |\n|---|---|\n| `cx.copy` | 1.0 |\n").unwrap();
        assert!(page.body.contains("<th scope=\"col\">What</th>"));
        assert!(page.body.contains("<td data-of=\"Since\">1.0</td>"));
        assert!(page.body.contains("<td data-of=\"What\"><code>cx.copy</code></td>"));
    }

    #[test]
    fn links_are_changed_in_the_markdown_itself() {
        let text =
            "See [a](a.md#b), `[c](c.md)`, [d](https://d.org) and ![e](picture:e.rs#e \"t\").\n";
        let changed = relink(text, &|url| format!("../{url}")).unwrap();
        assert_eq!(
            changed,
            "See [a](../a.md#b), `[c](c.md)`, [d](https://d.org) and ![e](../picture:e.rs#e \"t\").\n"
        );
    }
}
