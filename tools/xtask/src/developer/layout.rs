// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frame around a page of the developer site: the bar with the search
//! box and the SDK's number, the tree at the left, and what is on the page
//! at the right. On a phone the bar's menu holds the first two.

use crate::site::layout::escape;

/// Where the site's source is read and changed.
const REPO: &str = "https://github.com/dukovo-os/dukovo";

/// What a page may load: its own files, and nothing from elsewhere.
const POLICY: &str = "default-src 'none'; img-src 'self'; style-src 'self'; script-src 'self'; \
                      font-src 'self'; base-uri 'none'; form-action 'none'";

const ORB: &str = "<svg viewBox=\"0 0 32 32\" aria-hidden=\"true\"><defs><radialGradient id=\"orb\" \
    cx=\".4\" cy=\".3\" r=\".8\"><stop offset=\"0\" stop-color=\"#8fcbff\"/><stop offset=\".5\" \
    stop-color=\"#2c73c2\"/><stop offset=\"1\" stop-color=\"#0e2d55\"/></radialGradient></defs>\
    <circle cx=\"16\" cy=\"16\" r=\"15\" fill=\"url(#orb)\" stroke=\"#cfe6ff\" stroke-opacity=\".6\"/>\
    <path d=\"M11 9h6.2a7 7 0 0 1 0 14H11z\" fill=\"none\" stroke=\"#fff\" stroke-width=\"3\"/></svg>";

const HALF: &str = "<svg viewBox=\"0 0 24 24\" aria-hidden=\"true\"><circle cx=\"12\" cy=\"12\" r=\"9\" \
    fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\"/><path d=\"M12 3a9 9 0 0 1 0 18z\" \
    fill=\"currentColor\"/></svg>";

/// The pages at the left of a page, in groups.
#[derive(Debug, Default)]
pub struct Tree {
    pub groups: Vec<Group>,
}

#[derive(Debug, Default)]
pub struct Group {
    pub title: String,
    pub entries: Vec<Entry>,
}

/// A line of the tree. The pages under it show while the reader is on it or
/// on one of them.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub title: String,
    pub path: String,
    pub under: Vec<(String, String)>,
}

/// The page before or after another, with its title and its address.
type Neighbor<'a> = Option<(&'a str, &'a str)>;

impl Tree {
    /// Every page of the tree in the order it is read.
    pub fn in_order(&self) -> impl Iterator<Item = (&str, &str)> {
        self.groups.iter().flat_map(|group| &group.entries).flat_map(|entry| {
            let own = (entry.title.as_str(), entry.path.as_str());
            let under = entry.under.iter().map(|(title, path)| (title.as_str(), path.as_str()));
            std::iter::once(own).chain(under)
        })
    }

    /// The pages before and after `path`, as (title, page).
    pub fn beside(&self, path: &str) -> (Neighbor<'_>, Neighbor<'_>) {
        let all: Vec<(&str, &str)> = self.in_order().collect();
        match all.iter().position(|(_, at)| *at == path) {
            Some(at) => (at.checked_sub(1).map(|at| all[at]), all.get(at + 1).copied()),
            None => (None, None),
        }
    }
}

/// How a page is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// The front page.
    Front,
    /// A table over the page's whole width, without a tree.
    Wide,
    /// A page in its tree.
    Page,
    /// The page that lists its tree.
    Index,
}

/// What every page of a release shares.
pub struct Frame<'a> {
    /// The SDK's number, such as `1.0`.
    pub sdk: &'a str,
    /// The way from the top of the release's pages to the top of the site:
    /// nothing for the newest, and `../` for one under its number.
    pub up: &'a str,
    /// The names in the bar, with the page each leads to.
    pub tabs: &'a [(String, String)],
}

/// A page for the frame to go around.
pub struct Sheet<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub description: &'a str,
    pub look: Look,
    pub tab: &'a str,
    pub tree: Option<&'a Tree>,
    /// What the page belongs to, as (words, page).
    pub crumbs: &'a [(String, String)],
    pub body: &'a str,
    pub headings: &'a [(String, String)],
    /// The files, from the top of the tree, that the page is written in and
    /// that its example is.
    pub source: Option<&'a str>,
    pub example: Option<&'a str>,
    /// The pages to read before this one and after it, as (title, page).
    pub beside: (Neighbor<'a>, Neighbor<'a>),
    /// Whether the page is there as Markdown too.
    pub markdown: bool,
}

/// The way from a page to the top of its release.
pub fn top_of(path: &str) -> String {
    "../".repeat(path.matches('/').count())
}

/// The whole HTML of a page.
pub fn page(frame: &Frame, sheet: &Sheet) -> String {
    let top = top_of(sheet.path);
    let class = match sheet.look {
        Look::Front => " class=\"front\"",
        Look::Wide => " class=\"wide\"",
        Look::Index => " class=\"index\"",
        Look::Page => "",
    };
    let site = format!("{top}{}", frame.up);
    let mut out = head(&top, &site, sheet);
    out.push_str(&format!(
        "<body{class} data-top=\"{top}\" data-site=\"{site}\">\n\
         <a class=\"skip\" href=\"#page\">Go to the page</a>\n"
    ));
    out.push_str(&bar(frame, &top, &site, sheet.tab));
    out.push_str("<div class=\"frame\">\n");
    if let Some(tree) = sheet.tree {
        out.push_str(&tree_html(tree, &top, sheet.path));
    }
    out.push_str("<main id=\"page\">\n");
    if sheet.look != Look::Front {
        out.push_str(&crumbs(sheet.crumbs, &top));
        out.push_str(&format!("<h1>{}</h1>\n", escape(sheet.title)));
    }
    out.push_str(sheet.body);
    if sheet.beside != (None, None) {
        let link = |words: &str, page: Option<(&str, &str)>| {
            page.map_or_else(String::new, |(title, path)| {
                format!("<span>{words}: <a href=\"{top}{path}.html\">{}</a></span>", escape(title))
            })
        };
        let (before, after) = (link("Before", sheet.beside.0), link("Next", sheet.beside.1));
        out.push_str(&format!("<p class=\"next\">{before}{after}</p>\n"));
    }
    let own = own_links(sheet);
    if matches!(sheet.look, Look::Page | Look::Index) {
        out.push_str(&format!("<p class=\"at-foot\">{own}</p>\n</main>\n"));
        out.push_str(&beyond(sheet.headings, &own));
    } else {
        out.push_str("</main>\n");
    }
    out.push_str("</div>\n");
    out.push_str(FOOTER);
    out.push_str("</body>\n</html>\n");
    out
}

const FOOTER: &str = "<footer>© 2026 The Dukovo contributors. Dukovo™ is a trademark (U.S. serial no. \
    50194034). The pages and their code are under Apache-2.0 or MIT, as you choose. No cookies, no \
    trackers, no analytics.</footer>\n";

/// A page's name in its own folder, for the links to what is beside it.
fn own(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn head(top: &str, site: &str, sheet: &Sheet) -> String {
    let title = match sheet.look {
        Look::Front => "Dukovo for developers".to_string(),
        _ => format!("{} · Dukovo for developers", escape(sheet.title)),
    };
    let markdown = if sheet.markdown {
        format!("<link rel=\"alternate\" type=\"text/markdown\" href=\"{}.md\">\n", own(sheet.path))
    } else {
        String::new()
    };
    format!(
        "<!doctype html>\n<html lang=\"en-US\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n<title>{title}</title>\n\
         <meta name=\"description\" content=\"{}\">\n\
         <link rel=\"icon\" href=\"{top}site/icon.svg\" type=\"image/svg+xml\">\n\
         {markdown}<link rel=\"stylesheet\" href=\"{top}site/site.css\">\n\
         <script src=\"{top}site/theme.js\"></script>\n\
         <script defer src=\"{site}versions.js\"></script>\n\
         <script defer src=\"{top}site/site.js\"></script>\n</head>\n",
        escape(sheet.description)
    )
}

fn bar(frame: &Frame, top: &str, site: &str, tab: &str) -> String {
    let mut tabs = String::new();
    for (name, path) in frame.tabs {
        let here = if name == tab { " aria-current=\"true\"" } else { "" };
        tabs.push_str(&format!("<a href=\"{top}{path}.html\"{here}>{name}</a>"));
    }
    format!(
        "<header class=\"bar\"><div>\
         <a class=\"home\" href=\"{top}index.html\">{ORB}<span>Dukovo<span> for developers</span></span></a>\
         <input class=\"menu\" type=\"checkbox\" id=\"menu\" aria-label=\"Menu\">\
         <label for=\"menu\" aria-hidden=\"true\">☰</label>\
         <nav aria-label=\"Site\">{tabs}</nav>\
         <div class=\"find\"><input type=\"search\" placeholder=\"Search the pages\" \
         aria-label=\"Search the pages\" role=\"combobox\" aria-expanded=\"false\" \
         aria-controls=\"found\" autocomplete=\"off\" spellcheck=\"false\">\
         <div class=\"found\" id=\"found\" role=\"listbox\" aria-label=\"Pages\" hidden></div></div>\
         <details class=\"sdk\"><summary>SDK {}</summary><div>\
         <a href=\"{site}versions.html\">Every SDK</a></div></details>\
         <button class=\"look\" type=\"button\" title=\"Dark or light\" \
         aria-label=\"Switch between dark and light\">{HALF}</button>\
         </div></header>\n",
        escape(frame.sdk)
    )
}

fn tree_html(tree: &Tree, top: &str, here: &str) -> String {
    let link = |title: &str, path: &str, class: &str| {
        let current = if path == here { " aria-current=\"page\"" } else { "" };
        format!("<a{class} href=\"{top}{path}.html\"{current}>{}</a>", escape(title))
    };
    let mut out = String::from("<nav class=\"tree\" aria-label=\"Pages\"><div>");
    for group in &tree.groups {
        out.push_str(&format!("<h2>{}</h2>", escape(&group.title)));
        for entry in &group.entries {
            out.push_str(&link(&entry.title, &entry.path, ""));
            if entry.path == here || entry.under.iter().any(|(_, path)| path == here) {
                for (title, path) in &entry.under {
                    out.push_str(&link(title, path, " class=\"under\""));
                }
            }
        }
    }
    out.push_str("</div></nav>\n");
    out
}

fn crumbs(crumbs: &[(String, String)], top: &str) -> String {
    if crumbs.is_empty() {
        return String::new();
    }
    let links: Vec<String> = crumbs
        .iter()
        .map(|(words, path)| format!("<a href=\"{top}{path}.html\">{}</a>", escape(words)))
        .collect();
    format!("<div class=\"crumbs\">{}</div>\n", links.join(" › "))
}

/// The links to the page's Markdown, its example and its source.
fn own_links(sheet: &Sheet) -> String {
    let mut out = format!("<a href=\"{}.md\">As Markdown</a>", own(sheet.path));
    if let Some(example) = sheet.example {
        out.push_str(&format!("<a href=\"{REPO}/blob/main/{example}\">Its example</a>"));
    }
    if let Some(source) = sheet.source {
        out.push_str(&format!("<a href=\"{REPO}/edit/main/{source}\">Change it</a>"));
    }
    out
}

fn beyond(headings: &[(String, String)], own: &str) -> String {
    let mut out = String::from("<aside class=\"beyond\">");
    if !headings.is_empty() {
        out.push_str("<div><b>On this page</b>");
        for (id, words) in headings {
            out.push_str(&format!("<a href=\"#{id}\">{}</a>", escape(words)));
        }
        out.push_str("</div>");
    }
    out.push_str(&format!("<div><b>This page</b>{own}</div></aside>\n"));
    out
}

/// The front page's body: what stands before its first heading beside the
/// picture, a card with its icon for each of the first headings, columns of
/// links for the rest, and the news in a line.
pub fn front(body: &str, icons: &[String]) -> String {
    let mut parts = body.split("<h2");
    let hero = parts.next().unwrap_or_default();
    let (words, picture) = hero.split_at(hero.find("<figure>").unwrap_or(hero.len()));
    let mut cards = String::new();
    let mut ways = String::new();
    let mut news = String::new();
    let mut icons = icons.iter();
    for part in parts {
        if part.starts_with(" id=\"news\"") {
            news = format!("<section class=\"news\"><h2{part}</section>\n");
            continue;
        }
        match icons.next() {
            Some(icon) => cards.push_str(&format!(
                "<section><img src=\"site/icons/{icon}.svg\" width=\"30\" height=\"30\" alt=\"\">\
                 <h2{part}</section>\n"
            )),
            None => ways.push_str(&format!("<section><h2{part}</section>\n")),
        }
    }
    if !ways.is_empty() {
        ways = format!("<div class=\"ways\">\n{ways}</div>\n");
    }
    format!(
        "<div class=\"hero\"><div>{words}</div>{picture}</div>\n<div class=\"cards\">\n{cards}</div>\n\
         {ways}{news}"
    )
}

/// `versions.html`: every SDK that has pages, the newest first, for a
/// reader without a script.
pub fn versions(sdks: &[String]) -> String {
    let mut list = String::from("<ul>");
    for (at, sdk) in sdks.iter().enumerate() {
        let (folder, note) =
            if at == 0 { (String::new(), ", the newest") } else { (format!("{sdk}/"), "") };
        list.push_str(&format!("<li><a href=\"{folder}index.html\">SDK {sdk}</a>{note}</li>"));
    }
    list.push_str("</ul>\n");
    let newest = sdks.first().map_or("", String::as_str);
    let sheet = Sheet {
        path: "versions",
        title: "Every SDK",
        description: "The pages of each SDK.",
        look: Look::Wide,
        tab: "",
        tree: None,
        crumbs: &[],
        body: &format!("<p>Each SDK keeps its own pages.</p>\n{list}"),
        headings: &[],
        source: None,
        example: None,
        beside: (None, None),
        markdown: false,
    };
    page(&Frame { sdk: newest, up: "", tabs: &[] }, &sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet<'a>(tree: Option<&'a Tree>, body: &'a str) -> Sheet<'a> {
        Sheet {
            path: "guides/lists",
            title: "Lists & more",
            description: "Rows",
            look: Look::Page,
            tab: "Guides",
            tree,
            crumbs: &[],
            body,
            headings: &[],
            source: Some("docs/a.md"),
            example: None,
            beside: (Some(("Forms", "guides/forms")), Some(("Layout", "guides/layout"))),
            markdown: true,
        }
    }

    #[test]
    fn a_page_reaches_its_release_and_the_whole_site() {
        let tabs = [("Guides".to_string(), "guides/commands".to_string())];
        let frame = Frame { sdk: "1.0", up: "../", tabs: &tabs };
        let html = page(&frame, &sheet(None, "<p>x</p>"));
        assert!(html.contains("<h1>Lists &amp; more</h1>"));
        assert!(html.contains("href=\"../site/site.css\""));
        assert!(html.contains("src=\"../../versions.js\""));
        assert!(html.contains("href=\"../guides/commands.html\" aria-current=\"true\">Guides<"));
        assert!(html.contains("Before: <a href=\"../guides/forms.html\">Forms</a>"));
        assert!(html.contains("Next: <a href=\"../guides/layout.html\">Layout</a>"));
        assert!(html.contains("/edit/main/docs/a.md"));
        assert!(!html.contains(" style="));
    }

    #[test]
    fn the_pages_under_an_entry_show_only_there() {
        let entry = |path: &str| Entry {
            title: path.into(),
            path: path.into(),
            under: vec![(format!("{path} under"), format!("{path}/under"))],
        };
        let group = Group { title: "G".into(), entries: vec![entry("guides/lists"), entry("b")] };
        let tree = Tree { groups: vec![group] };
        let html = tree_html(&tree, "../", "guides/lists/under");
        assert!(html.contains("class=\"under\" href=\"../guides/lists/under.html\" aria-current"));
        assert!(!html.contains("b under"));
        let order: Vec<&str> = tree.in_order().map(|(_, path)| path).collect();
        assert_eq!(order, ["guides/lists", "guides/lists/under", "b", "b/under"]);
        let (before, after) = tree.beside("guides/lists/under");
        assert_eq!((before.unwrap().1, after.unwrap().1), ("guides/lists", "b"));
        assert_eq!(tree.beside("guides/lists").0, None);
    }

    #[test]
    fn the_front_page_has_a_card_for_each_heading_and_a_line_of_news() {
        let body =
            "<p>a</p><figure>f</figure><h2 id=\"one\">One</h2><p>1</p><h2 id=\"news\">News</h2>n";
        let html = front(body, &["shield".to_string()]);
        assert!(!html.contains("ways"));
        assert!(front(body, &[]).contains("<div class=\"ways\">\n<section><h2 id=\"one\">"));
        assert!(
            html.starts_with("<div class=\"hero\"><div><p>a</p></div><figure>f</figure></div>")
        );
        assert!(html.contains("<section><img src=\"site/icons/shield.svg\""));
        assert!(html.ends_with("<section class=\"news\"><h2 id=\"news\">News</h2>n</section>\n"));
    }
}
