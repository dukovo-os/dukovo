// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The document's tree: what each stretch of its pages is, in the order it
//! is read.
//!
//! A part of the tree is made when the first thing of it is drawn, so the
//! tree is in the order of the page, and a part of nothing is not in it. A
//! part with a key that goes on over the edge of a page is one part of the
//! tree with stretches on both pages.

use std::collections::HashMap;
use std::num::NonZeroU16;
use std::ops::Range;

use dukui_render::paper::{Glyphs, Tag, Tagged};
use krilla::destination::XyzDestination;
use krilla::geom::Point;
use krilla::outline::{Outline, OutlineNode};
use krilla::tagging::{Identifier, ListNumbering, Node, TableHeaderScope, Tag as Kind, TagGroup};
use krilla::tagging::{TagKind, TagTree};

/// The parts of the documents so far, each after what it lies in.
#[derive(Default)]
pub(crate) struct Tags {
    parts: Vec<Part>,
    /// The parts that lie in nothing.
    roots: Vec<usize>,
    /// By what they lie in and their key.
    keyed: HashMap<(Option<usize>, u64), usize>,
    headings: Vec<Heading>,
    /// How many pages were finished.
    pages: usize,
}

/// A heading, for the list of them that a reader shows beside the pages.
struct Heading {
    part: usize,
    level: u8,
    /// The letters of its texts before the last one.
    title: String,
    /// Its last text, and what of it was drawn: its glyphs come line by line
    /// and from left to right, whichever way it is read.
    text: String,
    of: Range<usize>,
    page: usize,
    at: Point,
}

impl Heading {
    /// What it says.
    fn title(&self) -> String {
        [&self.title, &self.text[self.of.clone()]].concat().trim().to_owned()
    }
}

struct Part {
    tag: Tag,
    children: Vec<Child>,
}

enum Child {
    Part(usize),
    Stretch(Identifier),
}

/// The tagged parts of one scene, and the part of the document each is.
pub(crate) struct Scene<'a> {
    tags: &'a [Tagged],
    /// The part each thing the scene draws lies in, innermost.
    owners: Vec<Option<usize>>,
    made: Vec<Option<usize>>,
}

/// What a stretch of a page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Owner {
    /// The tagged part of the scene with this index.
    Part(usize),
    /// Text nobody told of.
    Untold,
    /// The page's number.
    Number,
    /// Not read.
    Decoration,
}

impl<'a> Scene<'a> {
    pub(crate) fn new(scene: &'a dukui_render::scene::Scene) -> Scene<'a> {
        let tags = scene.tags();
        let mut owners = vec![None; scene.parts().len()];
        for (at, tagged) in tags.iter().enumerate() {
            owners[tagged.parts.clone()].fill(Some(at));
        }
        Scene { tags, owners, made: vec![None; tags.len()] }
    }

    /// What the thing at `at` is, `text` if it is words.
    pub(crate) fn owner(&self, at: usize, text: bool) -> Owner {
        let Some(part) = self.owners[at] else {
            return if text { Owner::Untold } else { Owner::Decoration };
        };
        let mut around = Some(part);
        while let Some(at) = around {
            match self.tags[at].tag {
                Tag::Artifact => return Owner::Decoration,
                Tag::PageNumber => return Owner::Number,
                _ => around = self.tags[at].inside,
            }
        }
        // A line under a heading or the ground of a cell says nothing; what
        // is drawn of a figure is the figure.
        let figure = matches!(self.tags[part].tag, Tag::Figure(_));
        if text || figure { Owner::Part(part) } else { Owner::Decoration }
    }

    /// What the group that begins at `from` and ends at `to` is, which has
    /// one owner, as nothing in it can be told apart.
    pub(crate) fn owner_of_group(&self, from: usize, to: usize, texts: &[usize]) -> Owner {
        match self.owner(from, true) {
            Owner::Untold => {
                let text = texts.iter().find(|text| (from..to).contains(text));
                text.map_or(Owner::Decoration, |text| self.owner(*text, true))
            }
            Owner::Part(part) if !texts.iter().any(|text| (from..to).contains(text)) => {
                self.owner(self.tags[part].parts.start.max(from), false)
            }
            owner => owner,
        }
    }

    /// The words that stand for a figure, if `owner` is one.
    pub(crate) fn figure(&self, owner: Owner) -> bool {
        matches!(owner, Owner::Part(at) if matches!(self.tags[at].tag, Tag::Figure(_)))
    }
}

impl Tags {
    /// Puts `stretch` of a page in the part `owner` of `scene`.
    pub(crate) fn add(&mut self, scene: &mut Scene<'_>, owner: Owner, stretch: Identifier) {
        let part = match owner {
            Owner::Part(at) => self.part(scene, at),
            Owner::Untold => self.make(Tag::Paragraph, None),
            Owner::Number | Owner::Decoration => return,
        };
        self.parts[part].children.push(Child::Stretch(stretch));
    }

    /// The part of the document that the part `at` of `scene` is.
    fn part(&mut self, scene: &mut Scene<'_>, at: usize) -> usize {
        if let Some(part) = scene.made[at] {
            return part;
        }
        let tagged = &scene.tags[at];
        let inside = tagged.inside.map(|inside| self.part(scene, inside));
        let known = tagged.key.and_then(|key| self.keyed.get(&(inside, key)).copied());
        let part = known.unwrap_or_else(|| {
            let part = self.make(tagged.tag.clone(), inside);
            if let Some(key) = tagged.key {
                self.keyed.insert((inside, key), part);
            }
            part
        });
        scene.made[at] = Some(part);
        part
    }

    /// Adds the letters of `glyphs`, which begin at `at`, to the title of
    /// the heading they are in, if `owner` is one.
    pub(crate) fn title(&mut self, scene: &Scene<'_>, owner: Owner, glyphs: Glyphs<'_>, at: Point) {
        let Owner::Part(owner) = owner else { return };
        let (Tag::Heading(level), Some(part)) = (&scene.tags[owner].tag, scene.made[owner]) else {
            return;
        };
        let Some((text, of)) = glyphs.letters() else { return };
        let start = of.iter().map(|range| range.start).min().unwrap_or(0);
        let end = of.iter().map(|range| range.end).max().unwrap_or(0);
        if text.get(start..end).is_none() {
            return;
        }
        match self.headings.last_mut() {
            Some(last) if last.part == part && last.text == text => {
                last.of = last.of.start.min(start)..last.of.end.max(end);
            }
            Some(last) if last.part == part => {
                last.title.push_str(&last.text[last.of.clone()]);
                (last.text, last.of) = (text.to_owned(), start..end);
            }
            _ => self.headings.push(Heading {
                part,
                level: (*level).clamp(1, 6),
                title: String::new(),
                text: text.to_owned(),
                of: start..end,
                page: self.pages,
                at,
            }),
        }
    }

    /// Notes that what comes next is on the next page.
    pub(crate) fn next_page(&mut self) {
        self.pages += 1;
    }

    /// The headings, each under the last one of a higher rank.
    pub(crate) fn outline(&self) -> Option<Outline> {
        fn under(
            rest: &mut std::iter::Peekable<std::slice::Iter<'_, Heading>>,
            level: u8,
        ) -> Vec<OutlineNode> {
            let mut nodes = Vec::new();
            while let Some(heading) = rest.next_if(|heading| heading.level > level) {
                let at = XyzDestination::new(heading.page, heading.at);
                let mut node = OutlineNode::new(heading.title(), at);
                for child in under(rest, heading.level) {
                    node.push_child(child);
                }
                nodes.push(node);
            }
            nodes
        }
        if self.headings.is_empty() {
            return None;
        }
        let mut outline = Outline::new();
        for node in under(&mut self.headings.iter().peekable(), 0) {
            outline.push_child(node);
        }
        Some(outline)
    }

    fn make(&mut self, tag: Tag, inside: Option<usize>) -> usize {
        let part = self.parts.len();
        self.parts.push(Part { tag, children: Vec::new() });
        match inside {
            Some(inside) => self.parts[inside].children.push(Child::Part(part)),
            None => self.roots.push(part),
        }
        part
    }

    /// The tree of a document in `language`.
    pub(crate) fn tree(&mut self, language: Option<String>) -> TagTree {
        let mut tree = TagTree::new().with_lang(language);
        for root in std::mem::take(&mut self.roots) {
            tree.push(self.group(root));
        }
        self.keyed.clear();
        tree
    }

    fn group(&mut self, at: usize) -> TagGroup {
        let Part { tag, children } =
            std::mem::replace(&mut self.parts[at], Part { tag: Tag::Group, children: Vec::new() });
        let children: Vec<Node> = children
            .into_iter()
            .map(|child| match child {
                Child::Part(part) => Node::Group(self.group(part)),
                Child::Stretch(stretch) => Node::Leaf(stretch),
            })
            .collect();
        match tag {
            // An item is its label and its body, and DukUI's bullets are drawn.
            Tag::Item => {
                let body = Node::Group(TagGroup::with_children(Kind::LBody, children));
                TagGroup::with_children(Kind::LI, vec![body])
            }
            Tag::Heading(level) => {
                let level = NonZeroU16::new(level.clamp(1, 6).into()).unwrap_or(NonZeroU16::MIN);
                let title = self.headings.iter().find(|heading| heading.part == at);
                let title = title.map(Heading::title);
                TagGroup::with_children(Kind::Hn(level, title), children)
            }
            tag => TagGroup::with_children(kind(&tag), children),
        }
    }
}

/// `tag` in PDF's terms.
fn kind(tag: &Tag) -> TagKind {
    match tag {
        Tag::Paragraph => Kind::P.into(),
        Tag::List => Kind::L(ListNumbering::None).into(),
        Tag::Item => Kind::LI.into(),
        Tag::Table => Kind::Table.into(),
        Tag::Row => Kind::TR.into(),
        Tag::ColumnHeader => Kind::TH(TableHeaderScope::Column).into(),
        Tag::Cell => Kind::TD.into(),
        Tag::Figure(shows) => Kind::Figure(Some(shows.to_string())).into(),
        _ => Kind::Div.into(),
    }
}
