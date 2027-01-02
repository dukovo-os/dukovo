// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reference: a page for each public name of the SDK, made of its doc
//! comment, its declaration as the source has it, and an example out of
//! the package `dukui-examples`, whose regions are named after what they
//! show (ADR 1254). A function that makes a widget and the type of that
//! widget are one page, as are a trait and its derive.
//!
//! `docs/developer/reference.toml` says which group each is in, by the file
//! it is written in. A name that no group takes, or that no example has,
//! fails `ob docs developer --check`.

mod examples;
mod json;
mod manuals;
mod roles;
mod words;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use self::examples::{Example, Examples};
use self::json::{Crates, Id, Item, ids};
use self::roles::Roles;
pub use self::words::unfit;
use super::layout::{Entry, Group, Look, Tree};
use super::{Page, contents, page, services};
use crate::site;
use crate::{Ctx, Error, Result};

const FILE: &str = "reference.toml";

/// How many other names a page says its type is used with.
const MOST_USES: usize = 14;

/// The reference as the site has it.
pub struct Reference {
    pub pages: Vec<Page>,
    pub tree: Tree,
    /// The address of each name: its page, and the place on it of a member.
    addresses: BTreeMap<String, String>,
    /// What is missing, for `--check`.
    pub problems: Vec<String>,
}

impl Reference {
    pub fn addresses(&self) -> BTreeMap<String, String> {
        self.addresses.clone()
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Plan {
    /// Names that an app gets from elsewhere, which have their own pages
    /// there.
    elsewhere: Vec<String>,
    /// The names that no app writes: what a builder or an iterator is on its
    /// way, and traits that only DukUI's own types have. Their pages say what
    /// gives them, and need no example.
    unwritten: BTreeSet<String>,
    /// The macros that make an element, which their declarations do not say.
    elements: BTreeSet<String>,
    /// The traits whose methods an app calls and never writes.
    called: BTreeSet<String>,
    /// What people who know another kit look for, by the title of the page
    /// that has it here.
    other_names: BTreeMap<String, Vec<String>>,
    /// What the first page says.
    words: String,
    group: Vec<PlannedGroup>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlannedGroup {
    title: String,
    /// Its folder below `reference/`.
    at: String,
    words: String,
    /// The files whose items it takes, or folders of them.
    from: Vec<String>,
    /// Names it takes from files that are another group's.
    #[serde(default)]
    also: Vec<String>,
    /// What its page shows first, by what each is for. The names that are in
    /// none come last.
    #[serde(default)]
    topic: Vec<Topic>,
}

/// Names of a group that belong together, in the order they are read.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Topic {
    title: String,
    /// The titles of the pages, such as `row!`.
    names: Vec<String>,
}

/// A public name, and every way an app can reach it.
struct Public {
    id: Id,
    name: String,
    /// The modules it is in, from the crate: the shortest that is not the
    /// prelude's.
    modules: Vec<String>,
    /// The innermost module of each way to it, which tells it from another
    /// of its name.
    inside: BTreeSet<String>,
    in_prelude: bool,
}

/// What one page is about.
struct Subject {
    title: String,
    name: String,
    modules: Vec<String>,
    inside: BTreeSet<String>,
    in_prelude: bool,
    /// What it is about, the first of which gives the page its words, and
    /// the type that its function makes.
    items: Vec<Id>,
    makes: Option<Id>,
    group: usize,
    path: String,
}

/// Reads the reference, whose tree is number `tree` of the site's.
pub fn read(ctx: &Ctx, tree: usize) -> Result<Reference> {
    let file = Path::new(contents::FOLDER).join(FILE);
    let plan: Plan = toml::from_str(&site::read(ctx, &file)?)
        .map_err(|error| Error::new(format!("{}: {error}", file.display())))?;
    let crates = Crates::read(ctx)?;
    let mut problems = Vec::new();
    let publics = publics(&crates, &plan.elsewhere, &mut problems);
    let subjects = subjects(&crates, publics, &plan, &mut problems);
    let addresses = addresses(&crates, &subjects);
    let mut book = Book {
        ctx,
        crates: &crates,
        examples: Examples::read(ctx)?,
        addresses: &addresses,
        plan: &plan,
        roles: Roles::read(ctx)?,
        pages: HashMap::new(),
        uses: Uses::default(),
        files: HashMap::new(),
        problems,
    };
    book.index(&subjects);

    let (services, wrong) = services::page(ctx)?;
    book.problems.extend(wrong);
    let mut pages = vec![first_page(&plan, tree), services];
    let mut entries = vec![entry(&pages[0]), entry(&pages[1])];
    for (at, group) in plan.group.iter().enumerate() {
        let mine: Vec<&Subject> = subjects.iter().filter(|subject| subject.group == at).collect();
        let mut made = Vec::new();
        for subject in &mine {
            made.push(book.page(subject, group, tree)?);
        }
        let (page, wrong) = group_page(group, &made, tree);
        book.problems.extend(wrong);
        let mut entry = entry(&page);
        entry.under = made.iter().map(|page| (page.title.clone(), page.path.clone())).collect();
        entries.push(entry);
        pages.push(page);
        pages.extend(made);
    }
    let (manuals, manual_entry) = manuals::read(ctx, tree)?;
    pages.extend(manuals);
    entries.push(manual_entry);
    let Book { examples, roles, mut problems, .. } = book;
    problems.extend(examples.unused(&subjects.iter().flat_map(keys).collect()));
    let has_page = |name: &String| subjects.iter().any(|subject| subject.title == *name);
    for name in plan.other_names.keys().chain(&plan.elements).chain(&plan.called) {
        if !has_page(name) {
            problems.push(format!("{FILE} names {name}, which has no page"));
        }
    }
    for name in roles.elements().filter(|name| !has_page(name)) {
        problems.push(format!("the guide to keys and roles names {name}, which has no page"));
    }
    Ok(Reference {
        pages,
        tree: Tree { groups: vec![Group { title: "Reference".into(), entries }] },
        addresses,
        problems,
    })
}

/// The trait whose methods every element has.
const ELEMENT: &str = "IntoElement";

/// What the page of an element says of them.
const EVERY_ELEMENT: &str = "It also takes what [every element takes](reference:IntoElement), such as its \
    size, the room around it, a tooltip, a menu and its name for a screen reader.\n\n";

fn entry(page: &Page) -> Entry {
    Entry { title: page.title.clone(), path: page.path.clone(), under: Vec::new() }
}

/// Every public name of the SDK, once.
fn publics(crates: &Crates, elsewhere: &[String], problems: &mut Vec<String>) -> Vec<Public> {
    let mut found: BTreeMap<Id, Public> = BTreeMap::new();
    let mut pending = vec![(crates.root(), Vec::new())];
    let mut walked = BTreeSet::new();
    while let Some((module, path)) = pending.pop() {
        if !walked.insert((module, path.clone())) {
            continue;
        }
        let Some(items) = crates.item(module).map(|item| &item.inner()["items"]) else { continue };
        for id in ids(items) {
            let own = (module.0, id);
            let Some(item) = crates.item(own) else { continue };
            let (name, id) = if item.kind() == "use" {
                let used = item.inner();
                let name = used["name"].as_str().unwrap_or_default().to_string();
                let target = used["id"].as_u64().and_then(|id| u32::try_from(id).ok());
                match target.and_then(|id| crates.resolve((module.0, id))) {
                    Some(id) if used["is_glob"] == true => {
                        pending.push((id, path.clone()));
                        continue;
                    }
                    Some(id) => (name, id),
                    None => {
                        if !elsewhere.contains(&name) {
                            problems.push(format!("{name} comes from no crate of the SDK"));
                        }
                        continue;
                    }
                }
            } else {
                (item.name().to_string(), own)
            };
            // What a macro of the SDK writes into an app is not for people.
            if name.starts_with("__") {
                continue;
            }
            if let Some(module) = crates.item(id).filter(|item| item.kind() == "module") {
                // A macro's `pub use` names a private module that is called
                // the same, too.
                if module.inner()["is_stripped"] != true {
                    pending.push((id, [&path[..], &[name]].concat()));
                }
                continue;
            }
            let in_prelude = path.first().is_some_and(|first| first == "prelude");
            let modules = path[usize::from(in_prelude)..].to_vec();
            let public = found.entry(id).or_insert_with(|| Public {
                id,
                name,
                modules: modules.clone(),
                inside: BTreeSet::new(),
                in_prelude,
            });
            public.in_prelude |= in_prelude;
            public.inside.extend(modules.last().cloned());
            if (modules.len(), &modules) < (public.modules.len(), &public.modules) {
                public.modules = modules;
            }
        }
    }
    found.into_values().collect()
}

/// Puts what belongs together on one page, and gives each its group and
/// address.
fn subjects(
    crates: &Crates,
    publics: Vec<Public>,
    plan: &Plan,
    problems: &mut Vec<String>,
) -> Vec<Subject> {
    let made = made_by_one_function(crates, &publics);
    let mut by_name: BTreeMap<(String, bool), Vec<Public>> = BTreeMap::new();
    for public in publics {
        if made.values().any(|made| *made == public.id) {
            continue;
        }
        // A trait and its derive, and a macro and its function, share a
        // name. A trait `Transform` of one module and a type of another
        // do not belong together.
        let kind = crates.item(public.id).map_or("", Item::kind);
        let shares = matches!(kind, "trait" | "proc_macro" | "macro" | "function");
        let key = if shares {
            (public.name.clone(), true)
        } else {
            (format!("{}::{}", public.modules.join("::"), public.name), false)
        };
        by_name.entry(key).or_default().push(public);
    }
    let by_name = functions_apart(by_name, |public| {
        let is_function = crates.item(public.id).is_some_and(|item| item.kind() == "function");
        is_function.then(|| group_of(crates, public, plan))
    });
    let mut subjects = Vec::new();
    for mut publics in by_name {
        publics.sort_by_key(|public| rank(crates.item(public.id).map_or("", Item::kind)));
        let first = &publics[0];
        let title = title(crates, &publics);
        let makes = publics.iter().find_map(|public| made.get(&public.id).copied());
        let Some(group) = group_of(crates, first, plan) else {
            let file = crates.item(first.id).and_then(file).unwrap_or("no file");
            problems.push(format!("no group of {FILE} takes {} of {file}", first.name));
            continue;
        };
        subjects.push(Subject {
            title,
            name: first.name.clone(),
            modules: publics
                .iter()
                .map(|p| p.modules.clone())
                .min_by_key(Vec::len)
                .unwrap_or_default(),
            inside: publics.iter().flat_map(|public| public.inside.clone()).collect(),
            in_prelude: publics.iter().any(|public| public.in_prelude),
            items: publics.iter().map(|public| public.id).collect(),
            makes,
            group,
            path: String::new(),
        });
    }
    tell_apart(&mut subjects);
    subjects.sort_by_key(|subject| (subject.title.to_lowercase(), subject.title.clone()));
    give_addresses(crates, &mut subjects, plan, problems);
    subjects
}

/// `by_name` with functions that share no more than their name, such as
/// `pdf::write` and `stored::write`, each on a page of its own: those that
/// are in different groups, which `group` gives for a function.
fn functions_apart(
    by_name: BTreeMap<(String, bool), Vec<Public>>,
    group: impl Fn(&Public) -> Option<Option<usize>>,
) -> Vec<Vec<Public>> {
    let mut apart = Vec::new();
    for publics in by_name.into_values() {
        let groups: Option<Vec<_>> = publics.iter().map(&group).collect();
        let Some(groups) = groups else {
            apart.push(publics);
            continue;
        };
        let mut by_group: BTreeMap<Option<usize>, Vec<Public>> = BTreeMap::new();
        for (public, group) in publics.into_iter().zip(groups) {
            by_group.entry(group).or_default().push(public);
        }
        apart.extend(by_group.into_values());
    }
    apart
}

/// Titles that several subjects have say their modules: `print::Text`
/// beside `Text`.
fn tell_apart(subjects: &mut [Subject]) {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for subject in subjects.iter() {
        *count.entry(subject.title.clone()).or_default() += 1;
    }
    for subject in subjects {
        if count[&subject.title] > 1
            && let Some(module) = subject.modules.last()
        {
            subject.title = format!("{module}::{}", subject.title);
        }
    }
}

/// Which of the items that share a page gives it its words.
fn rank(kind: &str) -> usize {
    ["macro", "function", "trait", "proc_macro"].iter().position(|k| *k == kind).unwrap_or(0)
}

fn title(crates: &Crates, publics: &[Public]) -> String {
    let name = &publics[0].name;
    let kind = |public: &Public| {
        crates.item(public.id).map_or(("", ""), |item| {
            (item.kind(), item.inner()["kind"].as_str().unwrap_or_default())
        })
    };
    match kind(&publics[0]) {
        ("macro", _) | ("proc_macro", "bang") => format!("{name}!"),
        ("proc_macro", "attr") => format!("#[dukui::{name}]"),
        _ => name.clone(),
    }
}

/// The type that each function makes, when no other function of its file
/// makes it: `Button` for `button`.
fn made_by_one_function(crates: &Crates, publics: &[Public]) -> BTreeMap<Id, Id> {
    let known: BTreeSet<Id> = publics.iter().map(|public| public.id).collect();
    let mut makers: BTreeMap<Id, Vec<Id>> = BTreeMap::new();
    for public in publics {
        let Some(item) = crates.item(public.id).filter(|item| item.kind() == "function") else {
            continue;
        };
        let output = &item.inner()["sig"]["output"]["resolved_path"]["id"];
        let Some(id) = output.as_u64().and_then(|id| u32::try_from(id).ok()) else { continue };
        let Some(made) = crates.resolve((public.id.0, id)) else { continue };
        let same_file = crates.item(made).is_some_and(|made| {
            // `memo` gives an element as every view does, and none of its own.
            made.kind() == "struct"
                && made.name.as_deref() != Some("Element")
                && file(made).is_some()
                && file(made) == file(item)
        });
        if same_file && known.contains(&made) {
            makers.entry(made).or_default().push(public.id);
        }
    }
    makers.into_iter().filter(|(_, by)| by.len() == 1).map(|(made, by)| (by[0], made)).collect()
}

fn file(item: &Item) -> Option<&str> {
    item.span.as_ref().map(|span| span.filename.as_str())
}

/// The group whose `also` names an item, or else the one with the longest
/// path to its file.
fn group_of(crates: &Crates, public: &Public, plan: &Plan) -> Option<usize> {
    let named = |group: &PlannedGroup| {
        let whole = [&public.modules[..], std::slice::from_ref(&public.name)].concat().join("::");
        group.also.iter().any(|name| *name == public.name || *name == whole)
    };
    if let Some(at) = plan.group.iter().position(named) {
        return Some(at);
    }
    let file = file(crates.item(public.id)?)?;
    let length = |group: &PlannedGroup| {
        group.from.iter().filter(|from| file.starts_with(from.as_str())).map(String::len).max()
    };
    plan.group
        .iter()
        .enumerate()
        .filter_map(|(at, group)| Some((length(group)?, at)))
        .max()
        .map(|(_, at)| at)
}

/// Gives each its address: its name in small letters, and where another of
/// the group has that, its name and kind.
fn give_addresses(
    crates: &Crates,
    subjects: &mut [Subject],
    plan: &Plan,
    problems: &mut Vec<String>,
) {
    let mut taken: BTreeMap<String, String> = BTreeMap::new();
    let mut order: Vec<&mut Subject> = subjects.iter_mut().collect();
    // Functions keep their plain names, which people type.
    order.sort_by_key(|subject| subject.name.starts_with(char::is_uppercase));
    for subject in order {
        let kind = match crates.item(subject.items[0]).map_or("", Item::kind) {
            "trait" => "trait",
            "macro" => "macro",
            _ => "type",
        };
        let folder = &plan.group[subject.group].at;
        let plain = super::snake(&subject.name).replace('_', "-");
        let modules = subject.modules.join("-");
        let path = [plain.clone(), format!("{plain}-{kind}"), format!("{modules}-{plain}")]
            .into_iter()
            .map(|name| format!("reference/{folder}/{name}"))
            .find(|path| !taken.contains_key(path) && !path.ends_with("/index"));
        match path {
            Some(path) => {
                taken.insert(path.clone(), subject.title.clone());
                subject.path = path;
            }
            None => problems.push(format!("{} has the address of another name", subject.title)),
        }
    }
}

/// The names an example of a subject may have, the plainest last.
fn keys(subject: &Subject) -> Vec<String> {
    let longer = subject.inside.iter().map(|module| format!("{module}-{}", subject.name));
    longer.chain([subject.name.clone()]).collect()
}

/// The page of each name that a page may link to: `Button`, `row!`,
/// `Cx::notify` and `testing::TestApp`. A name that two pages have is the
/// one's that an app has without a module, as `Text` beside `print::Text`,
/// or else is left to its longer form.
fn addresses(crates: &Crates, subjects: &[Subject]) -> BTreeMap<String, String> {
    let mut found: BTreeMap<String, Named> = BTreeMap::new();
    for subject in subjects {
        let mut add = |name: String, address: String| {
            let named = found.entry(name).or_default();
            if subject.modules.is_empty() {
                named.plain.insert(address.clone());
            }
            named.all.insert(address);
        };
        add(subject.title.clone(), subject.path.clone());
        for id in subject.items.iter().chain(&subject.makes) {
            let Some(item) = crates.item(*id) else { continue };
            add(item.name().to_string(), subject.path.clone());
            if !subject.modules.is_empty() {
                let name = format!("{}::{}", subject.modules.join("::"), item.name());
                add(name, subject.path.clone());
            }
            for member in members(crates, *id) {
                if let Some(member) = crates.item(member) {
                    let address = member_address(&subject.path, member.name());
                    add(format!("{}::{}", item.name(), member.name()), address);
                }
            }
        }
    }
    found.into_iter().filter_map(|(name, named)| Some((name, named.one()?))).collect()
}

/// The place of the member called `name` on the page at `path`.
fn member_address(path: &str, name: &str) -> String {
    format!("{path}#{}", page::member_id(name))
}

/// The addresses of one name.
#[derive(Default)]
struct Named {
    all: BTreeSet<String>,
    /// Those of what an app has without a module.
    plain: BTreeSet<String>,
}

impl Named {
    /// The address that the name stands for, if it does for one.
    fn one(&self) -> Option<String> {
        let one = [&self.all, &self.plain].into_iter().find(|pages| pages.len() == 1)?;
        one.first().cloned()
    }
}

/// The public methods, constants, variants, fields and required parts of
/// an item.
fn members(crates: &Crates, id: Id) -> Vec<Id> {
    let Some(item) = crates.item(id) else { return Vec::new() };
    let inner = item.inner();
    let mut found: Vec<Id> = Vec::new();
    for list in [&inner["variants"], &inner["items"], &inner["kind"]["plain"]["fields"]] {
        found.extend(ids(list).map(|member| (id.0, member)));
    }
    for block in ids(&inner["impls"]) {
        let Some(block) = crates.item((id.0, block)).map(Item::inner) else { continue };
        if block["trait"].is_null() {
            found.extend(ids(&block["items"]).map(|member| (id.0, member)));
        }
    }
    found.retain(|id| {
        let shown = |item: &Item| item.is_public() || item.visibility == "default";
        crates.item(*id).is_some_and(shown)
    });
    found
}

fn first_page(plan: &Plan, tree: usize) -> Page {
    let mut page =
        Page::new("reference/index".into(), "The reference".into(), "Reference", "Reference");
    page.tree = Some(tree);
    page.look = Look::Index;
    page.source = Some(format!("{}/{FILE}", contents::FOLDER));
    let groups: Vec<String> = plan
        .group
        .iter()
        .map(|group| {
            format!("- [{}](page:reference/{}/index)\\\n  {}", group.title, group.at, group.words)
        })
        .collect();
    page.text = format!(
        "{}\n\n- [What an app can use of the system](page:{})\\\n  The clipboard, files, \
         notifications and the rest, and which permission each needs.\n{}\n- [Commands and \
         files](page:{})\\\n  `dukovo`, `bundle.toml` and the other files of a project.\n",
        plan.words.trim(),
        services::PATH,
        groups.join("\n"),
        manuals::PATH,
    );
    page
}

/// The page of a group: its topics, each with its names, those with a
/// picture as cards. Gives what is wrong with the topics too.
fn group_page(group: &PlannedGroup, pages: &[Page], tree: usize) -> (Page, Vec<String>) {
    let path = format!("reference/{}/index", group.at);
    let mut page = Page::new(path, group.title.clone(), "Reference", "Reference");
    page.tree = Some(tree);
    page.crumbs = vec![("Reference".into(), "reference/index".into())];
    page.text = format!("{}\n\n", group.words);
    page.source = Some(format!("{}/{FILE}", contents::FOLDER));
    let mut problems = Vec::new();
    let mut left: Vec<&Page> = pages.iter().collect();
    for topic in &group.topic {
        let mut named = Vec::new();
        for name in &topic.names {
            match left.iter().position(|page| page.title == *name) {
                Some(at) => named.push(left.remove(at)),
                None => problems.push(format!("{}: {name} is not there, or twice", group.title)),
            }
        }
        page.text.push_str(&format!("## {}\n\n{}", topic.title, listed(&named)));
    }
    if !left.is_empty() {
        if !group.topic.is_empty() {
            page.text.push_str("## Beside these\n\n");
        }
        page.text.push_str(&listed(&left));
    }
    (page, problems)
}

/// A list of pages, each with its first sentence: those with a picture as
/// cards, and then the others.
fn listed(pages: &[&Page]) -> String {
    let picture =
        |page: &Page| Some(page.text.split_once("](picture:")?.1.split_once(')')?.0.to_string());
    let (mut cards, mut lines) = (String::new(), String::new());
    for page in pages {
        let link = format!("[`{}`](page:{})", page.title, page.path);
        let words = words::first_sentence(&page.text);
        match picture(page) {
            Some(address) => cards
                .push_str(&format!("- ![{}](picture:{address}) {link}\\\n  {words}\n", page.title)),
            None => lines.push_str(&format!("- {link}: {words}\n")),
        }
    }
    // A comment keeps the two lists apart.
    let apart = if cards.is_empty() || lines.is_empty() { "" } else { "\n<!-- -->\n\n" };
    format!("{cards}{apart}{lines}\n")
}

/// The functions that take a type and those that give it.
#[derive(Default)]
struct Uses {
    taken: HashMap<Id, BTreeSet<(String, String)>>,
    given: HashMap<Id, BTreeSet<(String, String)>>,
}

/// What the pages are made with.
struct Book<'a> {
    ctx: &'a Ctx,
    crates: &'a Crates,
    examples: Examples,
    /// The page of each name.
    addresses: &'a BTreeMap<String, String>,
    plan: &'a Plan,
    roles: Roles,
    /// The address of each item and of each member of one.
    pages: HashMap<Id, String>,
    uses: Uses,
    /// The source files read so far.
    files: HashMap<String, String>,
    problems: Vec<String>,
}

impl Book<'_> {
    fn index(&mut self, subjects: &[Subject]) {
        for subject in subjects {
            for id in subject.items.iter().chain(&subject.makes) {
                self.pages.insert(*id, subject.path.clone());
                for member in members(self.crates, *id) {
                    let name = self.crates.item(member).map_or("", Item::name);
                    self.pages.insert(member, member_address(&subject.path, name));
                }
            }
        }
        for subject in subjects {
            for id in subject.items.iter().chain(&subject.makes) {
                let owner = self.crates.item(*id).map_or("", Item::name).to_string();
                self.uses_in(*id, &owner, &subject.path);
                for member in members(self.crates, *id) {
                    let name = self.crates.item(member).map_or("", Item::name);
                    let address = member_address(&subject.path, name);
                    self.uses_in(member, &format!("{owner}::{name}"), &address);
                }
            }
        }
    }

    /// Notes which types the function `id` takes and gives.
    fn uses_in(&mut self, id: Id, name: &str, address: &str) {
        let page = page::split_place(address).0;
        let Some(item) = self.crates.item(id).filter(|item| item.kind() == "function") else {
            return;
        };
        let inner = item.inner();
        let (mut taken, mut given) = (Vec::new(), Vec::new());
        types(&inner["sig"]["inputs"], &mut taken);
        types(&inner["generics"], &mut taken);
        types(&inner["sig"]["output"], &mut given);
        for (found, uses) in [(taken, &mut self.uses.taken), (given, &mut self.uses.given)] {
            for used in found.into_iter().filter_map(|used| self.crates.resolve((id.0, used))) {
                if self.pages.get(&used).is_some_and(|own| own != page) {
                    uses.entry(used).or_default().insert((name.to_string(), address.to_string()));
                }
            }
        }
    }

    fn page(&mut self, subject: &Subject, group: &PlannedGroup, tree: usize) -> Result<Page> {
        let mut page =
            Page::new(subject.path.clone(), subject.title.clone(), self.kind(subject), "Reference");
        page.tree = Some(tree);
        page.crumbs = vec![
            ("Reference".into(), "reference/index".into()),
            (group.title.clone(), format!("reference/{}/index", group.at)),
        ];
        let first = subject.items[0];
        // The example of a crate behind DukUI names that crate, which no app
        // has.
        let docs = words::without_code_of(&self.docs(first), &json::CRATES[1..]);
        let (intro, sections) = split_sections(&words::comment(&docs));
        page.text = format!("{intro}\n\n");

        let example = self.examples.of(&keys(subject));
        let shown_in_docs = docs.contains("```");
        if let Some(Example { file, text, picture }) = &example {
            page.text.push_str(&format!("```rust\n{text}\n```\n\n"));
            if let Some(function) = picture {
                page.text.push_str(&super::picture_line(file, function));
                page.text.push_str("\n\n");
            }
            page.example = Some(file.clone());
        } else if !shown_in_docs && !self.plan.unwritten.contains(&subject.name) {
            self.problems.push(format!("{} has no example", subject.title));
        }
        for id in subject.items.iter().skip(1) {
            page.text.push_str(&self.beside(*id));
        }
        for id in subject.makes.iter().chain(&subject.items) {
            page.text.push_str(&self.member_lists(*id, subject.makes == Some(*id))?);
        }
        if self.is_an_element(subject) {
            page.text.push_str(EVERY_ELEMENT);
        }
        page.text.push_str(self.roles.section(&subject.title));
        if !sections.is_empty() {
            page.text.push_str(&format!("{sections}\n\n"));
        }
        page.text.push_str(&self.in_full(subject)?);
        page.text.push_str(&self.used_with(subject));

        page.source = self.crates.item(first).and_then(file).map(in_the_tree);
        page.names = self.names(subject);
        if let Some(what) = words::unfit(&page.text) {
            self.problems.push(format!("the doc comment of {} says \"{what}\"", subject.title));
        }
        Ok(page)
    }

    fn kind(&self, subject: &Subject) -> &'static str {
        match self.crates.item(subject.items[0]).map_or("", Item::kind) {
            "function" => "Function",
            "macro" => "Macro",
            "proc_macro" if subject.title.starts_with('#') => "Attribute",
            "proc_macro" => "Macro",
            "trait" => "Trait",
            "constant" => "Constant",
            _ => "Type",
        }
    }

    /// The other names that search finds a page by: the types and members
    /// on it, and the words that a name is put together of.
    fn names(&self, subject: &Subject) -> Vec<String> {
        let mut names = BTreeSet::new();
        for id in subject.items.iter().chain(&subject.makes) {
            for id in [*id].into_iter().chain(members(self.crates, *id)) {
                names.insert(self.crates.item(id).map_or("", Item::name).to_string());
            }
        }
        let apart = super::snake(&subject.name).replace('_', " ");
        if apart.contains(' ') {
            names.insert(apart);
        }
        names.remove(&subject.title);
        names.extend(self.plan.other_names.get(&subject.title).into_iter().flatten().cloned());
        names.into_iter().filter(|name| !name.is_empty()).collect()
    }

    /// Whether an app puts it in a view: a function or a macro that makes an
    /// element.
    fn is_an_element(&self, subject: &Subject) -> bool {
        let makes_one = |id: &Id| {
            let Some(item) = self.crates.item(*id) else { return false };
            let inner = item.inner();
            let output = inner["sig"]["output"].to_string();
            output.contains("\"path\":\"Element\"")
                || output.contains("\"path\":\"IntoElement\"")
                || ids(&inner["impls"]).any(|block| {
                    let block = self.crates.item((id.0, block)).map(Item::inner);
                    block.is_some_and(|block| {
                        block["trait"]["path"] == ELEMENT && block["blanket_impl"].is_null()
                    })
                })
        };
        subject.title != ELEMENT
            && (self.plan.elements.contains(&subject.title)
                || subject.items.iter().chain(&subject.makes).any(makes_one))
    }

    /// An item's doc comment, whose links lead to pages of the reference.
    fn docs(&self, id: Id) -> String {
        let Some(item) = self.crates.item(id) else { return String::new() };
        let (mut docs, addresses) = words::definitions(item.docs.as_deref().unwrap_or_default());
        for (words, address) in addresses {
            let place = item.links.get(&address).and_then(|target| self.page_of(id, *target));
            let place = place.or_else(|| address.contains("://").then_some(address));
            docs = words::linked(&docs, &words, place.as_deref());
        }
        for (words, target) in &item.links {
            docs = words::linked(&docs, words, self.page_of(id, *target).as_deref());
        }
        // Rustdoc's JSON leaves out where a link to a function leads.
        docs = words::without_paths(&docs, |name| {
            self.addresses.get(name).map(|path| format!("page:{path}"))
        });
        // Rustdoc's marks of what kind a link is about are not for reading.
        docs.replace("[`macro@", "[`").replace("[`fn@", "[`").replace("[`mod@", "[`")
    }

    /// The page about an item of the crate that `id` is in, as a link of the
    /// site's Markdown.
    fn page_of(&self, id: Id, target: u32) -> Option<String> {
        let target = self.crates.resolve((id.0, target))?;
        self.pages.get(&target).map(|path| format!("page:{path}"))
    }

    /// The derive beside its trait, or the function beside its macro.
    fn beside(&self, id: Id) -> String {
        let Some(item) = self.crates.item(id) else { return String::new() };
        let heading = match (item.kind(), item.inner()["kind"].as_str()) {
            ("proc_macro", Some("derive")) => format!("`#[derive({})]`", item.name()),
            ("function", _) => format!("`{}` as a function", item.name()),
            ("trait", _) => "The trait".to_string(),
            _ => format!("`{}`", item.name()),
        };
        format!("## {heading}\n\n{}\n\n", words::comment(&self.docs(id)).replace("\n## ", "\n### "))
    }

    /// The lists of an item's members, by what each is for. Those that give
    /// back the value itself are the options of what a function makes.
    fn member_lists(&mut self, id: Id, is_made: bool) -> Result<String> {
        const HEADINGS: [&str; 8] = [
            "Values",
            "Fields",
            "What you write",
            "What you may write",
            "Constants",
            "Making one",
            "Options",
            "What it can do",
        ];
        let mut lists: [Vec<String>; 8] = Default::default();
        let owner = self.crates.item(id).map_or("", Item::name).to_string();
        for member in members(self.crates, id) {
            let Some(item) = self.crates.item(member) else { continue };
            let declaration = words::declaration(&self.source(item)?);
            let inner = item.inner();
            let plain = declaration.trim_start_matches("pub ").to_string();
            let (list, term) = match item.kind() {
                "variant" => (0, plain),
                "struct_field" => (1, plain),
                "function" if self.plan.called.contains(&owner) => (7, plain),
                "function" if item.visibility == "default" => {
                    (if inner["has_body"] == true { 3 } else { 2 }, plain)
                }
                "assoc_type" => (if inner["type"].is_null() { 2 } else { 3 }, plain),
                "function" => {
                    let call = words::call(&declaration, &owner);
                    let gives_itself = !call.contains(" -> ") && declaration.contains(" -> ");
                    let list = match (call.starts_with('.'), gives_itself) {
                        (true, true) => 6,
                        (false, _) if gives_itself || declaration.contains("Self") => 5,
                        _ => 7,
                    };
                    (list, call)
                }
                _ => (4, plain),
            };
            let docs = words::short_comment(&self.docs(member));
            let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
            let docs = docs.replace('\n', "\n  ").replace("\n  \n", "\n\n");
            lists[list].push(format!("`{term}`\n: {docs}\n\n"));
        }
        // What a function makes is made by it alone.
        if is_made {
            lists[5].clear();
        }
        let shown: Vec<String> = HEADINGS
            .iter()
            .zip(lists)
            .filter(|(_, list)| !list.is_empty())
            .map(|(heading, list)| format!("## {heading}\n\n{}", list.concat()))
            .collect();
        Ok(shown.concat())
    }

    /// How an app names it and how it is declared.
    fn in_full(&mut self, subject: &Subject) -> Result<String> {
        let mut out = String::from("## In full\n\n```rust\n");
        let place = [&["dukui".to_string()], &subject.modules[..]].concat().join("::");
        out.push_str(&if subject.in_prelude {
            "use dukui::prelude::*;\n".to_string()
        } else {
            format!("use {place}::{};\n", subject.name)
        });
        for id in &subject.items {
            let Some(item) = self.crates.item(*id) else { continue };
            match item.kind() {
                "macro" => {
                    out.push_str(&format!("\n{}\n", item.inner().as_str().unwrap_or_default()));
                }
                "proc_macro" => {}
                _ => out.push_str(&format!("\n{}\n", words::declaration(&self.source(item)?))),
            }
        }
        out.push_str("```\n\n");
        let can = self.implements(subject);
        if !can.is_empty() {
            let can: Vec<String> = can.iter().map(|name| format!("`{name}`")).collect();
            out.push_str(&format!("It is {}.\n\n", can.join(", ")));
        }
        Ok(out)
    }

    /// The traits of its own that a type has, without those every type has.
    fn implements(&self, subject: &Subject) -> BTreeSet<String> {
        const COMMON: [&str; 2] = ["StructuralPartialEq", "Debug"];
        let mut found = BTreeSet::new();
        for id in &subject.items {
            let Some(item) = self.crates.item(*id) else { continue };
            for block in ids(&item.inner()["impls"]) {
                let Some(block) = self.crates.item((id.0, block)).map(Item::inner) else {
                    continue;
                };
                let own = block["is_synthetic"] == false && block["blanket_impl"].is_null();
                if let Some(name) = block["trait"]["path"].as_str().filter(|_| own)
                    && !COMMON.contains(&name)
                    && !name.contains("::")
                {
                    found.insert(name.to_string());
                }
            }
        }
        found
    }

    /// The functions that take it and give it.
    fn used_with(&self, subject: &Subject) -> String {
        let mut out = String::new();
        for (words, uses) in [("Given by", &self.uses.given), ("Taken by", &self.uses.taken)] {
            let uses: BTreeSet<&(String, String)> =
                subject.items.iter().filter_map(|id| uses.get(id)).flatten().collect();
            if uses.is_empty() {
                continue;
            }
            let links: Vec<String> = uses
                .iter()
                .take(MOST_USES)
                .map(|(name, path)| format!("[`{name}`](page:{path})"))
                .collect();
            let more = if uses.len() > MOST_USES { " and others" } else { "" };
            out.push_str(&format!("{words} {}{more}.\n\n", links.join(", ")));
        }
        if out.is_empty() { out } else { format!("## Used with\n\n{out}") }
    }

    fn source(&mut self, item: &Item) -> Result<String> {
        let Some(span) = &item.span else { return Ok(item.name().to_string()) };
        if !self.files.contains_key(&span.filename) {
            let text = site::read(self.ctx, Path::new(&in_the_tree(&span.filename)))?;
            self.files.insert(span.filename.clone(), text);
        }
        let text = words::source(&self.files[&span.filename], span);
        // What a macro wrote stands at the macro's call, which says nothing
        // of how it is declared.
        let own = text.contains(item.name()) && !words::is_call_of_a_macro(&text);
        Ok(if own { text } else { item.name().to_string() })
    }
}

/// A file as rustdoc names it, from the top of the tree.
fn in_the_tree(file: &str) -> String {
    format!("userspace/programs/{file}")
}

/// Cuts a comment before its first heading.
fn split_sections(text: &str) -> (String, String) {
    match text.find("\n## ") {
        Some(at) => (text[..at].trim_end().to_string(), text[at + 1..].to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// The IDs of every type and trait that `value` names.
fn types(value: &Value, found: &mut Vec<u32>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                if matches!(name.as_str(), "resolved_path" | "trait") {
                    found.extend(value["id"].as_u64().and_then(|id| u32::try_from(id).ok()));
                }
                types(value, found);
            }
        }
        Value::Array(values) => values.iter().for_each(|value| types(value, found)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_name_of_two_pages_is_the_one_s_without_a_module() {
        let one = |all: &[&str], plain: &[&str]| {
            let [all, plain] =
                [all, plain].map(|list| list.iter().map(ToString::to_string).collect());
            super::Named { all, plain }.one()
        };
        let both = ["printing/text", "words/text"];
        assert_eq!(one(&both, &["words/text"]).as_deref(), Some("words/text"));
        assert_eq!(one(&both, &[]), None);
        assert_eq!(one(&["printing/text"], &[]).as_deref(), Some("printing/text"));
    }

    #[test]
    fn functions_of_one_name_in_two_groups_have_a_page_each() {
        let public = |id, module: &str| Public {
            id: (0, id),
            name: "write".into(),
            modules: vec![module.into()],
            inside: BTreeSet::new(),
            in_prelude: false,
        };
        let by_name = || {
            let both = vec![public(1, "pdf"), public(2, "stored")];
            BTreeMap::from([(("write".to_string(), true), both)])
        };
        let sizes = |group: fn(&Public) -> Option<Option<usize>>| {
            let apart = functions_apart(by_name(), group);
            apart.iter().map(Vec::len).collect::<Vec<_>>()
        };
        assert_eq!(sizes(|public| Some(Some(public.id.1 as usize))), [1, 1]);
        assert_eq!(sizes(|_| Some(Some(1))), [2]);
        // A macro and its function stay together.
        assert_eq!(sizes(|public| (public.id.1 == 1).then_some(None)), [2]);
    }

    #[test]
    fn finds_every_type_a_signature_names() {
        let sig = json!([["a", {"borrowed_ref": {"type": {"resolved_path": {"id": 3, "args": {
            "angle_bracketed": {"args": [{"type": {"resolved_path": {"id": 4}}}]}}}}}}],
            ["b", {"impl_trait": [{"trait_bound": {"trait": {"id": 5}}}]}]]);
        let mut found = Vec::new();
        types(&sig, &mut found);
        found.sort_unstable();
        assert_eq!(found, [3, 4, 5]);
    }

    #[test]
    fn an_example_is_named_after_a_module_where_two_things_have_the_name() {
        let subject = Subject {
            title: "Edge".into(),
            name: "Edge".into(),
            modules: Vec::new(),
            inside: ["widget".to_string()].into(),
            in_prelude: true,
            items: Vec::new(),
            makes: None,
            group: 0,
            path: String::new(),
        };
        assert_eq!(keys(&subject), ["widget-Edge", "Edge"]);
    }

    #[test]
    fn a_comments_sections_come_after_its_words() {
        let (intro, sections) = split_sections("One.\n\n## Panics\n\nTwo.");
        assert_eq!((intro.as_str(), sections.as_str()), ("One.", "## Panics\n\nTwo."));
        assert_eq!(split_sections("One.").1, "");
    }
}
