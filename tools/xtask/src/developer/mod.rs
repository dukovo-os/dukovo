// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ob docs developer`: developer.dukovo.org, made of what is in the tree
//! (ADR 1254): the pages of `docs/developer` and the handbook's chapters
//! on DukUI ([`contents`]), the doc comments of the SDK's crates
//! ([`reference`]), what an app can use of the system ([`services`]) and
//! the samples ([`samples`]). The code on a page is part of a file that is
//! built and tested ([`apps`]), and its picture is drawn by that build
//! ([`pictures`]).
//!
//! Every page is written as Markdown first. That text is the page's `.md`,
//! its HTML is made of it ([`page`], [`layout`]), and the search index and
//! `llms.txt` are made of it as well. The same tree gives the same bytes.

mod alike;
mod apps;
mod check;
mod code;
mod contents;
mod layout;
mod page;
mod pictures;
mod reference;
mod samples;
mod services;
mod where_used;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dev_pages::Index;

use self::contents::{Written, WrittenGroup};
use self::layout::{Frame, Look, Sheet, Tree};
use self::page::{Dress, PICTURE, Picture, Sharpness, Shown};
use self::pictures::Wanted;
use crate::process::{self, step};
use crate::site::{self, include};
use crate::{Context, Ctx, Error, Result, image, userspace};

/// How a link to an item of the reference begins, in a page's Markdown.
const ITEM: &str = "reference:";

/// How a link to a page by its address from the top begins, for the pages
/// that no file of the tree is behind.
const PAGE: &str = "page:";

/// A page before it is shown.
pub struct Page {
    /// Its address from the top of the release, without `.html`.
    pub path: String,
    pub title: String,
    /// What search shows it as.
    pub kind: String,
    /// The name in the bar it is under.
    pub tab: String,
    pub tree: Option<usize>,
    pub crumbs: Vec<(String, String)>,
    pub look: Look,
    /// Its Markdown without its title, with every include in place.
    pub text: String,
    /// The folder its links and pictures start from, from the top of the
    /// tree.
    pub from: PathBuf,
    /// The file to change it in.
    pub source: Option<String>,
    /// The file its example is in.
    pub example: Option<String>,
    /// Other names that search finds it by.
    pub names: Vec<String>,
    /// Its HTML, when it is not made of its Markdown.
    pub ready: Option<Ready>,
}

/// A page that another tool made the HTML of.
#[derive(Clone)]
pub struct Ready {
    pub body: String,
    pub headings: Vec<(String, String)>,
    pub summary: String,
}

impl Page {
    pub fn new(path: String, title: String, kind: &str, tab: &str) -> Page {
        Page {
            path,
            title,
            kind: kind.to_string(),
            tab: tab.to_string(),
            tree: None,
            crumbs: Vec::new(),
            look: Look::Page,
            text: String::new(),
            from: PathBuf::new(),
            source: None,
            example: None,
            names: Vec::new(),
            ready: None,
        }
    }
}

/// Everything the site is made of, once it has been read.
struct Release {
    /// The top of the tree.
    root: PathBuf,
    sdk: String,
    pages: Vec<Page>,
    trees: Vec<Tree>,
    tabs: Vec<(String, String)>,
    icons: Vec<String>,
    /// The page of each file of the tree that is one.
    files: BTreeMap<String, String>,
    /// The page of each public name of the SDK.
    items: BTreeMap<String, String>,
    pictures: BTreeMap<String, Picture>,
    /// What the reference lacks.
    problems: Vec<String>,
}

/// `ob docs developer [--out FOLDER] [--check]`.
///
/// # Errors
///
/// If a page, an example or a picture is not there or not right.
pub fn build(ctx: &Ctx, out: Option<&Path>, check: bool) -> Result<()> {
    let out = out.map_or_else(|| ctx.out.join("docs/developer"), Path::to_path_buf);
    let release = read(ctx, check)?;
    let older = older_sdks(&out, &release.sdk)?;
    let newest = older.first().is_none_or(|other| number(other) < number(&release.sdk));

    step(&format!("Writing {} pages to {}", release.pages.len(), ctx.display(&out)));
    let folder = out.join(&release.sdk);
    empty(&folder)?;
    let (index, problems) = release.write(ctx, &folder, "../", Sharpness::OneAndTwo)?;
    if newest {
        // The newest SDK's pages have no number in their address.
        empty_but_numbers(&out)?;
        release.write(ctx, &out, "", Sharpness::OneAndTwo)?;
    }
    let mut sdks = older;
    sdks.push(release.sdk.clone());
    sdks.sort_by_key(|sdk| std::cmp::Reverse(number(sdk)));
    write_versions(&out, &sdks)?;

    if check {
        step("Checking the developer site's links, pictures and search (ADR 1254)");
        check::all(ctx, &release, &index, &out, problems)?;
    }
    step(&format!("Developer site ready: {}/index.html", ctx.display(&out)));
    Ok(())
}

/// Writes the pages of this tree's SDK into `folder`, which is made anew,
/// for the SDK's package `dev`: they name no other SDK, and their pictures
/// are there at one pixel for a point, so that the package stays small.
///
/// # Errors
///
/// If a page, an example or a picture is not there or not right.
pub fn package(ctx: &Ctx, folder: &Path) -> Result<()> {
    read(ctx, false)?.write_alone(ctx, folder)
}

/// Writes what the pages in `out` know of `sdks`, the newest first: the page
/// that lists them, and the list a page of an older one looks itself up in.
fn write_versions(out: &Path, sdks: &[String]) -> Result<()> {
    site::write(&out.join("versions.html"), &layout::versions(sdks))?;
    let list: Vec<String> = sdks.iter().map(|sdk| site::json_string(sdk)).collect();
    site::write(&out.join("versions.js"), &format!("var SDKS = [{}];\n", list.join(", ")))
}

/// Reads every page and builds what the pages show.
fn read(ctx: &Ctx, test: bool) -> Result<Release> {
    let contents = contents::read(ctx)?;
    let mut trees: Vec<Tree> = contents.tree.iter().map(contents::WrittenTree::tree).collect();
    let mut pages = vec![front(ctx)?];
    for page in &contents.alone {
        pages.push(written(ctx, page, "News", "", None)?);
    }
    for (at, tree) in contents.tree.iter().enumerate() {
        if let Some((index, text)) = tree.listed()? {
            let tab = tree.group.first().map_or("", |group| group.tab.as_str());
            let mut page = Page::new(index.at.clone(), index.title.clone(), "Guide", tab);
            page.look = Look::Index;
            page.tree = Some(at);
            page.text = text;
            page.source = Some(format!("{}/contents.toml", contents::FOLDER));
            pages.push(page);
        }
        for group in &tree.group {
            for page in &group.page {
                pages.push(in_a_tree(ctx, page, group, at)?);
                for page in &page.under {
                    pages.push(in_a_tree(ctx, page, group, at)?);
                }
            }
        }
    }

    let reference = reference::read(ctx, trees.len())?;
    let items = reference.addresses();
    let problems = reference.problems;
    pages.extend(reference.pages);
    trees.push(reference.tree);
    let (sample_pages, sample_tree) = samples::read(ctx, trees.len())?;
    pages.extend(sample_pages);
    trees.push(sample_tree);
    where_used::note(&mut pages, &items);

    let mut files = BTreeMap::new();
    for page in &pages {
        if let Some(source) = &page.source {
            // A generated page's source is code, which other pages link to
            // where it is.
            if Path::new(source).extension().is_some_and(|extension| extension == "md") {
                files.insert(source.clone(), page.path.clone());
            }
        }
    }
    let wanted = wanted(&pages)?;
    step("Building the examples, the samples and the steps");
    let programs = apps::build(ctx, test)?;
    let pictures = pictures::take(ctx, &programs, &wanted)?;
    Ok(Release {
        root: ctx.root.clone(),
        sdk: app_build::bundle::sdk_of_this_release(),
        tabs: tabs(&trees, &pages),
        pages,
        trees,
        icons: contents.icons,
        files,
        items,
        pictures,
        problems,
    })
}

/// The names in the bar, each with the first page under it.
fn tabs(trees: &[Tree], pages: &[Page]) -> Vec<(String, String)> {
    let first = |tab: &str| {
        let mut order = trees.iter().flat_map(Tree::in_order);
        order.find(|(_, path)| pages.iter().any(|page| page.path == *path && page.tab == tab))
    };
    ["Start", "Learn", "Guides", "Design", "Reference", "Samples"]
        .iter()
        .filter_map(|tab| Some((tab.to_string(), first(tab)?.1.to_string())))
        .collect()
}

/// The front page, `docs/developer/front.md`.
fn front(ctx: &Ctx) -> Result<Page> {
    let source = format!("{}/front.md", contents::FOLDER);
    let mut page = Page::new("index".into(), "Write an app for Dukovo".into(), "Start", "");
    page.look = Look::Front;
    fill(ctx, &mut page, source)?;
    Ok(page)
}

fn in_a_tree(ctx: &Ctx, page: &Written, group: &WrittenGroup, tree: usize) -> Result<Page> {
    written(ctx, page, &group.kind, page.tab.as_deref().unwrap_or(&group.tab), Some(tree))
}

fn written(
    ctx: &Ctx,
    written: &Written,
    kind: &str,
    tab: &str,
    tree: Option<usize>,
) -> Result<Page> {
    let mut page = Page::new(written.at.clone(), written.title.clone(), kind, tab);
    page.tree = tree;
    fill(ctx, &mut page, written.from())?;
    Ok(page)
}

/// Gives `page` the text of the file `source`, without its title.
fn fill(ctx: &Ctx, page: &mut Page, source: String) -> Result<()> {
    let text = site::read(ctx, Path::new(&source))?;
    page.from = Path::new(&source).parent().unwrap_or(Path::new("")).to_path_buf();
    let (text, example) = with_files(ctx, &text, &page.from)
        .map_err(|error| Error::new(format!("{source}: {error}")))?;
    page.text = without_title(&text);
    page.example = example;
    page.source = Some(source);
    Ok(())
}

/// Puts the files that `text` includes in their places. A part of a file
/// that has a picture is followed by it. Gives the first file of code as
/// the page's example.
fn with_files(ctx: &Ctx, text: &str, from: &Path) -> Result<(String, Option<String>)> {
    let mut example = None;
    let expanded = include::expand(text, &mut |named| {
        let path = site::normalize(&from.join(named.path));
        let file = site::read(ctx, Path::new(&path))?;
        let taken = site::taken(&file, &path, named)?;
        if example.is_none() && Path::new(&path).extension().is_some_and(|end| end == "rs") {
            example = Some(path.clone());
        }
        let function = match named.part {
            Some(part) => picture_of(&file, part),
            None => apps::preview_of(&path, &file),
        };
        Ok(include::Taken {
            text: taken,
            title: Some(title_of(&path)),
            after: function.map(|function| picture_line(&path, &function)),
        })
    })?;
    Ok((expanded, example))
}

/// The Markdown of the picture that `function` of the file `path` draws.
pub fn picture_line(path: &str, function: &str) -> String {
    format!("![The example's window]({PICTURE}{path}#{function})")
}

/// The function of `file` that draws the part `part`: a `#[dukui::preview]`
/// named after it, `new_note_picture` for `new-note`.
pub fn picture_of(file: &str, part: &str) -> Option<String> {
    let name = format!("{}_picture", snake(part));
    previews(file).contains(&name.as_str()).then_some(name)
}

/// The names of the `#[dukui::preview]` functions of a file.
pub fn previews(file: &str) -> Vec<&str> {
    file.split("#[dukui::preview")
        .skip(1)
        .filter_map(|after| after.split_once("fn ")?.1.split_once('(').map(|(name, _)| name))
        .collect()
}

/// `CommandState`, `new-note` and `MOST_SORTS` as a function would be named.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut after_capital = false;
    for c in name.chars() {
        if c.is_uppercase() && !after_capital && !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        after_capital = c.is_uppercase();
        if c.is_alphanumeric() { out.extend(c.to_lowercase()) } else { out.push('_') }
    }
    out
}

/// The files with parts of a `bundle.toml` that the guides show. The reader
/// of `bundle.toml` is tested with them.
const BUNDLES: &str = "/app-build/src/bundle/";

/// How a file is called in its own project: `src/main.rs`.
fn title_of(path: &str) -> String {
    if path.contains(BUNDLES) {
        return "bundle.toml".to_string();
    }
    ["/src/", "/i18n/", "/commands/", "/resources/"]
        .iter()
        .find_map(|folder| path.rfind(folder))
        .or_else(|| path.rfind('/'))
        .map_or(path, |at| &path[at + 1..])
        .to_string()
}

/// A page without its license comment and its first heading, which the
/// frame shows.
fn without_title(text: &str) -> String {
    let body = match text.trim_start().strip_prefix("<!--") {
        Some(rest) => rest.split_once("-->").map_or("", |(_, body)| body),
        None => text,
    };
    let body = body.trim_start();
    let body = match body.strip_prefix("# ") {
        Some(rest) => rest.split_once('\n').map_or("", |(_, body)| body),
        None => body,
    };
    body.trim_start().to_string()
}

/// The pictures that the pages show.
fn wanted(pages: &[Page]) -> Result<BTreeSet<Wanted>> {
    let mut wanted = BTreeSet::new();
    for page in pages {
        for part in page.text.split(&format!("]({PICTURE}")).skip(1) {
            let address = part.split([')', ' ']).next().unwrap_or_default();
            let address = picture_address(address, &page.from);
            wanted.insert(Wanted::read(&address).ok_or_else(|| {
                Error::new(format!("{}: {address} names no function", page.path))
            })?);
        }
    }
    Ok(wanted)
}

/// A picture's address from the top of the tree. A page gives it from its
/// own folder, as it gives its includes, or from the top.
fn picture_address(address: &str, from: &Path) -> String {
    if address.starts_with("../") || address.starts_with("./") {
        site::normalize(&from.join(address))
    } else {
        address.to_string()
    }
}

impl Release {
    /// Writes the pages into `folder`, which is made anew, as the only ones
    /// there are, with their pictures at one pixel for a point.
    fn write_alone(&self, ctx: &Ctx, folder: &Path) -> Result<()> {
        empty(folder)?;
        self.write(ctx, folder, "", Sharpness::One)?;
        write_versions(folder, std::slice::from_ref(&self.sdk))
    }

    /// Writes the pages into `folder`, whose site is `up` of it, with
    /// pictures as sharp as `sharpness` says, and gives the index and what
    /// is wrong with the pages.
    fn write(
        &self,
        ctx: &Ctx,
        folder: &Path,
        up: &str,
        sharpness: Sharpness,
    ) -> Result<(Index, Vec<String>)> {
        let frame = Frame { sdk: &self.sdk, up, tabs: &self.tabs };
        let mut index = Index::default();
        let problems = RefCell::new(Vec::new());
        let mut listed = format!(
            "# Dukovo for developers\n\n> How to write an app for Dukovo in Rust with DukUI, for SDK \
             {}. Each page is here as Markdown.\n",
            self.sdk
        );
        let mut tab = "";
        for page in &self.pages {
            let top = layout::top_of(&page.path);
            let (text, shown) = self.shown(page, &top, sharpness, &problems)?;
            let body = match page.look {
                Look::Front => {
                    let title = format!("<h1>{}</h1>\n{}", page.title, shown.body);
                    layout::front(&title, &self.icons)
                }
                _ => shown.body.clone(),
            };
            let tree = page.tree.map(|tree| &self.trees[tree]);
            let html = layout::page(
                &frame,
                &Sheet {
                    path: &page.path,
                    title: &page.title,
                    description: &shown.summary,
                    look: page.look,
                    tab: &page.tab,
                    tree,
                    crumbs: &page.crumbs,
                    body: &body,
                    headings: &shown.headings,
                    source: page.source.as_deref(),
                    example: page.example.as_deref(),
                    beside: tree
                        .filter(|_| page.crumbs.is_empty())
                        .map_or((None, None), |tree| tree.beside(&page.path)),
                    markdown: true,
                },
            );
            site::write(&folder.join(format!("{}.html", page.path)), &html)?;
            let markdown = format!("# {}\n\n{text}", page.title);
            site::write(&folder.join(format!("{}.md", page.path)), &markdown)?;
            if page.tab != tab || listed.ends_with("Markdown.\n") {
                tab = &page.tab;
                let heading = if tab.is_empty() { "The site" } else { tab };
                listed.push_str(&format!("\n## {heading}\n\n"));
            }
            listed.push_str(&format!("- [{}]({}.md): {}\n", page.title, page.path, shown.summary));
            index.pages.push(entry(page, &shown));
        }
        site::write(&folder.join("llms.txt"), &listed)?;
        site::write(&folder.join(dev_pages::FILE), &index.write())?;
        let assets = ctx.root.join(contents::FOLDER).join("site");
        image::copy_tree(&assets, &folder.join("site"))?;
        for icon in &self.icons {
            let file = format!("{icon}.svg");
            // One of the site's own came with the folder.
            if assets.join("icons").join(&file).exists() {
                continue;
            }
            process::copy(
                &ctx.root.join(userspace::ICONS).join(&file),
                &folder.join("site/icons").join(&file),
            )?;
        }
        pictures::copy(ctx, &self.pictures, sharpness, folder)?;
        Ok((index, problems.into_inner()))
    }

    /// The Markdown of a page as the site gives it out, and the page shown.
    fn shown(
        &self,
        page: &Page,
        top: &str,
        sharpness: Sharpness,
        problems: &RefCell<Vec<String>>,
    ) -> Result<(String, Shown)> {
        let resolve = |url: &str, end: &str| {
            self.address(url, page, top, end).unwrap_or_else(|| {
                problems.borrow_mut().push(format!("{}: {url} leads nowhere", page.path));
                url.to_string()
            })
        };
        let dress = Dress {
            top,
            pictures: &self.pictures,
            sharpness,
            items: &self.items,
            path: &page.path,
        };
        let named = |error: Error| Error::new(format!("{}: {error}", page.path));
        let mut shown = page::show(&page.text, &dress, &|url| match url.strip_prefix(PICTURE) {
            Some(address) => format!("{PICTURE}{}", picture_address(address, &page.from)),
            None => resolve(url, ".html"),
        })
        .map_err(named)?;
        if let Some(ready) = &page.ready {
            shown.body.clone_from(&ready.body);
            shown.headings.clone_from(&ready.headings);
            shown.summary.clone_from(&ready.summary);
            shown.words.clone_from(&page.text);
        }
        let text = page::relink(&page.text, &|url| match url.strip_prefix(PICTURE) {
            Some(address) => {
                let picture = self.pictures.get(&picture_address(address, &page.from));
                picture.map_or_else(String::new, |p| format!("{top}{}.dark.webp", p.path))
            }
            None => resolve(url, ".md"),
        })
        .map_err(named)?;
        Ok((text, shown))
    }

    /// Where a link of `page` leads: to another page, whose address ends
    /// with `end`, or to a file of the tree where its source is read. None
    /// if there is neither.
    fn address(&self, url: &str, page: &Page, top: &str, end: &str) -> Option<String> {
        if url.starts_with('#') || url.contains("://") || url.starts_with("mailto:") {
            return Some(url.to_string());
        }
        let (file, anchor) = url.split_at(url.find('#').unwrap_or(url.len()));
        if let Some(name) = file.strip_prefix(ITEM) {
            let (path, place) = page::split_place(self.items.get(name)?);
            let place = if anchor.is_empty() { place } else { anchor };
            return Some(format!("{top}{path}{end}{place}"));
        }
        if let Some(path) = file.strip_prefix(PAGE) {
            let known = self.pages.iter().any(|page| page.path == path);
            return known.then(|| format!("{top}{path}{end}{anchor}"));
        }
        let file = site::normalize(&page.from.join(file));
        if let Some(path) = self.files.get(&file) {
            return Some(format!("{top}{path}{end}{anchor}"));
        }
        self.root
            .join(&file)
            .exists()
            .then(|| format!("https://github.com/dukovo-os/dukovo/blob/main/{file}{anchor}"))
    }
}

/// What the search knows of a page.
fn entry(page: &Page, shown: &Shown) -> dev_pages::Page {
    let headings: Vec<&str> = shown.headings.iter().map(|(_, words)| words.as_str()).collect();
    let once = |text: &str, but: &str| {
        let mut seen: BTreeSet<String> = dev_pages::words(but).collect();
        let words = dev_pages::words(text).filter(|word| seen.insert(word.clone()));
        words.collect::<Vec<_>>().join(" ")
    };
    let headings = once(&headings.join(" "), "");
    let known = format!("{} {} {headings} {}", page.title, page.names.join(" "), shown.summary);
    dev_pages::Page {
        title: page.title.clone(),
        kind: page.kind.clone(),
        path: page.path.clone(),
        summary: shown.summary.clone(),
        names: page.names.clone(),
        words: once(&shown.words, &known),
        headings,
    }
}

/// An SDK's number for comparing: 1.10 comes after 1.9.
fn number(sdk: &str) -> Vec<u32> {
    sdk.split('.').filter_map(|part| part.parse().ok()).collect()
}

/// The other SDKs that `out` has pages of, the newest first.
fn older_sdks(out: &Path, but: &str) -> Result<Vec<String>> {
    let mut sdks: Vec<String> =
        numbered(out)?.into_iter().map(|(name, _)| name).filter(|name| name != but).collect();
    sdks.sort_by_key(|sdk| std::cmp::Reverse(number(sdk)));
    Ok(sdks)
}

/// The folders of `out` named by an SDK's number.
fn numbered(out: &Path) -> Result<Vec<(String, PathBuf)>> {
    if !out.exists() {
        return Ok(Vec::new());
    }
    let reading = || format!("reading {}", out.display());
    let mut found = Vec::new();
    for entry in std::fs::read_dir(out).context(reading)? {
        let path = entry.context(reading)?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let is_number =
            name.contains('.') && name.split('.').all(|part| part.parse::<u32>().is_ok());
        if path.is_dir() && is_number {
            found.push((name, path));
        }
    }
    Ok(found)
}

fn empty(folder: &Path) -> Result<()> {
    if folder.exists() {
        std::fs::remove_dir_all(folder).context(|| format!("emptying {}", folder.display()))?;
    }
    process::create_dir(folder)
}

/// Takes the pages of the newest SDK out of `out` and leaves those that
/// have a number. A folder that holds something else is not the site's and
/// is not emptied.
fn empty_but_numbers(out: &Path) -> Result<()> {
    let kept: Vec<PathBuf> = numbered(out)?.into_iter().map(|(_, path)| path).collect();
    let reading = || format!("reading {}", out.display());
    let others: Vec<PathBuf> = std::fs::read_dir(out)
        .context(reading)?
        .map(|entry| entry.map(|entry| entry.path()).context(reading))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .filter(|path| !kept.contains(path))
        .collect();
    if !others.is_empty() && !out.join("versions.js").is_file() {
        return Err(Error::new(format!(
            "{} holds something other than the developer site; name an empty folder with --out",
            out.display()
        )));
    }
    for path in others {
        let removing = || format!("removing {}", path.display());
        if path.is_dir() {
            std::fs::remove_dir_all(&path).context(removing)?;
        } else {
            std::fs::remove_file(&path).context(removing)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_the_function_that_takes_its_picture() {
        assert_eq!(snake("CommandState"), "command_state");
        assert_eq!(snake("new-note"), "new_note");
        assert_eq!(snake("MOST_SORTS"), "most_sorts");
        assert_eq!(snake("t"), "t");
    }

    #[test]
    fn a_file_is_named_as_in_its_project() {
        assert_eq!(title_of("userspace/programs/sdk/samples/notes/src/main.rs"), "src/main.rs");
        assert_eq!(
            title_of("docs/developer/learn/notes/step-1/i18n/en-US/a.ftl"),
            "i18n/en-US/a.ftl"
        );
        assert_eq!(title_of("userspace/programs/dukui/dukui/examples/clock.rs"), "clock.rs");
        assert_eq!(title_of("userspace/programs/sdk/samples/notes/Cargo.toml"), "Cargo.toml");
        let part_of_one = "userspace/programs/sdk/app-build/src/bundle/guide_app.toml";
        assert_eq!(title_of(part_of_one), "bundle.toml");
    }

    #[test]
    fn a_page_starts_after_its_title() {
        assert_eq!(without_title("<!-- SPDX\n-->\n\n# Lists\n\nRows.\n"), "Rows.\n");
        assert_eq!(without_title("Rows.\n"), "Rows.\n");
    }

    #[test]
    fn finds_the_preview_of_a_part() {
        let file = "#[dukui::preview]\npub fn other() -> A {}\n\n#[dukui::preview]\n/// Rows.\n\
                    fn text_field_picture() -> B {}\nfn list_picture() {}\n";
        assert_eq!(picture_of(file, "text_field").as_deref(), Some("text_field_picture"));
        assert_eq!(picture_of(file, "TextField").as_deref(), Some("text_field_picture"));
        assert_eq!(picture_of(file, "list"), None);
    }

    /// Every file below `folder` with its bytes.
    fn files(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut folders = vec![folder.to_path_buf()];
        while let Some(next) = folders.pop() {
            for entry in std::fs::read_dir(&next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let below = path.strip_prefix(folder).unwrap().to_path_buf();
                    files.insert(below, std::fs::read(&path).unwrap());
                }
            }
        }
        files
    }

    #[test]
    fn the_package_s_pages_name_only_what_is_beside_them_and_are_the_same_each_time() {
        let scratch =
            std::env::temp_dir().join(format!("xtask-developer-package-{}", std::process::id()));
        let mut ctx = Ctx::load(false).unwrap();
        ctx.target = scratch.join("target");
        for look in ["dark", "dark@2x", "light", "light@2x"] {
            let picture = ctx.target.join(format!("developer/pictures/a.{look}.webp"));
            site::write(&picture, look).unwrap();
        }
        let mut front = Page::new("index".into(), "Front".into(), "Start", "");
        front.text = "Read [Lists](page:guides/lists).\n".into();
        let mut guide = Page::new("guides/lists".into(), "Lists".into(), "Guide", "Guides");
        guide.text = format!("Rows.\n\n![Two rows]({PICTURE}a.rs#a)\n");
        let picture = Picture { path: "pictures/a".into(), width: 40, height: 30 };
        let release = Release {
            root: ctx.root.clone(),
            sdk: "1.1".into(),
            pages: vec![front, guide],
            trees: Vec::new(),
            tabs: vec![("Guides".into(), "guides/lists".into())],
            icons: Vec::new(),
            files: BTreeMap::new(),
            items: BTreeMap::new(),
            pictures: BTreeMap::from([("a.rs#a".into(), picture)]),
            problems: Vec::new(),
        };
        let docs = scratch.join("docs");
        site::write(&docs.join("old.md"), "of the package made before").unwrap();
        release.write_alone(&ctx, &docs).unwrap();
        let first = files(&docs);
        release.write_alone(&ctx, &docs).unwrap();
        assert!(first == files(&docs), "the same tree gives the same bytes");

        assert_eq!(site::check::link_problems(&docs).unwrap(), Vec::<String>::new());
        let page = |name: &str| String::from_utf8(first[Path::new(name)].clone()).unwrap();
        assert!(page("guides/lists.md").contains("![Two rows](../pictures/a.dark.webp)"));
        assert!(!page("guides/lists.html").contains("@2x"));
        let has = |name: &str| first.contains_key(Path::new(name));
        assert!(has("pictures/a.light.webp") && !has("pictures/a.light@2x.webp"));
        assert!(has(dev_pages::FILE) && has("llms.txt") && has("site/site.js"));
        assert!(!has("old.md"));
        assert_eq!(page("versions.js"), "var SDKS = [\"1.1\"];\n");
        std::fs::remove_dir_all(&scratch).unwrap();
    }

    #[test]
    fn orders_sdks_by_number_and_leaves_other_folders_alone() {
        assert!(number("1.10") > number("1.9"));
        let out = std::env::temp_dir().join(format!("xtask-developer-{}", std::process::id()));
        for folder in ["1.0", "1.10", "1.9", "guides"] {
            std::fs::create_dir_all(out.join(folder)).unwrap();
        }
        assert_eq!(older_sdks(&out, "1.9").unwrap(), ["1.10", "1.0"]);
        assert!(empty_but_numbers(&out).is_err());
        std::fs::write(out.join("versions.js"), "").unwrap();
        empty_but_numbers(&out).unwrap();
        assert!(!out.join("guides").exists() && out.join("1.0").exists());
        std::fs::remove_dir_all(&out).unwrap();
    }
}
