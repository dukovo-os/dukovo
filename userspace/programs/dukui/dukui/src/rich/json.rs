// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text as a command, a file and a client carry it: a list of blocks, each
//! an object with its `kind`.
//!
//! ```json
//! [
//!   {"kind": "heading", "level": 1, "words": [{"text": "Trash"}]},
//!   {"kind": "paragraph", "words": [
//!     {"text": "Kept for "},
//!     {"text": "30 days", "spans": [{"kind": "strong"}]}
//!   ]}
//! ]
//! ```
//!
//! What stands in an item, a quote or a note has a `depth`, from 1. Kinds are
//! open: a block of one that this version does not know keeps all of its
//! fields and is written back with them, and a span of such a kind is left
//! out while its words stay. In the place of the list, Markdown in a string
//! is taken as well, which is what a person and a client write. DukUI's own
//! encoding, which has no place for fields it does not know, holds the JSON
//! as its text.

use std::collections::BTreeMap;
use std::fmt;

use dukui_text::TextAlign;
use serde::de::{self, SeqAccess, Visitor};
use serde::ser::{self, SerializeSeq as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::words::{Link, SpanStyle, StyledText, TextColor};
use super::{Block, BlockKind, Code, ListMark, NoteKind, Other, Picture, RichText, Table};
use crate::arg::CommandArg;
use crate::encoding::Value;
use crate::folder::{FolderType, TypeRef, Types};

/// A block with the fields that one of the kinds has.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct BlockForm {
    kind: String,
    #[serde(skip_serializing_if = "is_zero")]
    depth: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    level: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    done: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    columns: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rows: Option<Vec<Vec<StyledText>>>,
    #[serde(skip_serializing_if = "StyledText::is_empty")]
    words: StyledText,
    /// The fields that a kind of a later version has besides.
    #[serde(flatten)]
    rest: BTreeMap<String, serde_json::Value>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde gives a reference")]
fn is_zero(number: &u32) -> bool {
    *number == 0
}

impl BlockForm {
    pub(super) fn kind(&self) -> &str {
        &self.kind
    }

    pub(super) fn words(&self) -> &StyledText {
        &self.words
    }

    fn of(block: &Block) -> BlockForm {
        let form = |kind: &str| BlockForm {
            kind: kind.into(),
            depth: block.depth.into(),
            ..BlockForm::default()
        };
        let worded =
            |kind: &str, words: &StyledText| BlockForm { words: words.clone(), ..form(kind) };
        let given = |text: &str| Some(text.to_owned()).filter(|text| !text.is_empty());
        match &block.kind {
            BlockKind::Paragraph(words) => worded("paragraph", words),
            BlockKind::Heading(level, words) => {
                BlockForm { level: Some(*level), ..worded("heading", words) }
            }
            BlockKind::Item(ListMark::Bullet, words) => worded("bullet", words),
            BlockKind::Item(ListMark::Number(number), words) => {
                BlockForm { number: Some(*number), ..worded("number", words) }
            }
            BlockKind::Item(ListMark::Task(done), words) => {
                BlockForm { done: Some(*done), ..worded("task", words) }
            }
            BlockKind::Quote(words) => worded("quote", words),
            BlockKind::Note(kind, words) => {
                BlockForm { note: Some(note_name(*kind).into()), ..worded("note", words) }
            }
            BlockKind::Code(code) => BlockForm {
                language: given(code.info()),
                text: Some(code.text().into()),
                ..form("code")
            },
            BlockKind::Table(table) => BlockForm {
                columns: Some(table.columns.iter().map(|side| side_name(*side).into()).collect()),
                rows: Some(table.rows.clone()),
                ..form("table")
            },
            BlockKind::Picture(picture) => BlockForm {
                address: Some(picture.address().into()),
                description: given(picture.description()),
                title: picture.title.clone(),
                link: picture.link().map(Into::into),
                ..form("picture")
            },
            BlockKind::Break => form("break"),
            BlockKind::Source(source) => BlockForm { text: Some(source.clone()), ..form("source") },
            BlockKind::Other(other) => {
                BlockForm { depth: block.depth.into(), ..(*other.0).clone() }
            }
        }
    }

    fn block(self) -> Block {
        let depth = usize::try_from(self.depth).unwrap_or(usize::MAX);
        let kind = match self.kind.as_str() {
            "paragraph" => BlockKind::Paragraph(self.words),
            "heading" => BlockKind::Heading(self.level.unwrap_or(1), self.words),
            "bullet" => BlockKind::Item(ListMark::Bullet, self.words),
            "number" => BlockKind::Item(ListMark::Number(self.number.unwrap_or(1)), self.words),
            "task" => BlockKind::Item(ListMark::Task(self.done.unwrap_or(false)), self.words),
            "quote" => BlockKind::Quote(self.words),
            "note" => {
                let named = |kind: &NoteKind| Some(note_name(*kind)) == self.note.as_deref();
                let kind = NOTES.into_iter().find(named).unwrap_or(NoteKind::Note);
                BlockKind::Note(kind, self.words)
            }
            "code" => BlockKind::Code(Code::new(
                self.language.unwrap_or_default(),
                self.text.unwrap_or_default(),
            )),
            "table" => {
                let side = |name: String| match name.as_str() {
                    "center" => TextAlign::Center,
                    "end" => TextAlign::End,
                    _ => TextAlign::Start,
                };
                let columns = self.columns.unwrap_or_default().into_iter().map(side).collect();
                BlockKind::Table(Table::of(columns, self.rows.unwrap_or_default()))
            }
            "picture" => {
                let description = self.description.unwrap_or_default();
                let picture = Picture::new(self.address.unwrap_or_default(), description);
                let picture = picture.titled(self.title);
                BlockKind::Picture(match self.link {
                    Some(link) => picture.linked(link),
                    None => picture,
                })
            }
            "break" => BlockKind::Break,
            "source" => {
                let text = super::cleaned_code(self.text.unwrap_or_default());
                BlockKind::Source(text.trim().to_owned())
            }
            _ => BlockKind::Other(Other(Box::new(BlockForm { depth: 0, ..self }))),
        };
        Block::new(depth, kind)
    }
}

const NOTES: [NoteKind; 5] =
    [NoteKind::Note, NoteKind::Tip, NoteKind::Important, NoteKind::Warning, NoteKind::Caution];

fn note_name(kind: NoteKind) -> &'static str {
    match kind {
        NoteKind::Note => "note",
        NoteKind::Tip => "tip",
        NoteKind::Important => "important",
        NoteKind::Warning => "warning",
        NoteKind::Caution => "caution",
    }
}

fn side_name(side: TextAlign) -> &'static str {
    match side {
        TextAlign::Start => "start",
        TextAlign::Center => "center",
        TextAlign::End => "end",
    }
}

/// Words that are in one style.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RunForm {
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    spans: Vec<SpanForm>,
}

/// One part of a style.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct SpanForm {
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

/// The parts of a style that are there or not, by their names.
macro_rules! plain_parts {
    ($style:ident) => {
        [
            ("strong", &mut $style.strong),
            ("emphasis", &mut $style.emphasis),
            ("struck", &mut $style.struck),
            ("underlined", &mut $style.underlined),
            ("code", &mut $style.code),
            ("key", &mut $style.key),
            ("source", &mut $style.source),
        ]
    };
}

impl RunForm {
    fn of(text: &str, mut style: SpanStyle) -> RunForm {
        let named = |kind: &str| SpanForm { kind: kind.into(), ..SpanForm::default() };
        let plain = plain_parts!(style).into_iter().filter(|(_, is)| **is);
        let mut spans: Vec<SpanForm> = plain.map(|(kind, _)| named(kind)).collect();
        if let Some(color) = style.color {
            spans.push(SpanForm { color: Some(color.name().into()), ..named("color") });
        }
        if let Some(link) = &style.link {
            spans.push(SpanForm {
                address: Some(link.as_str().into()),
                title: link.title().map(Into::into),
                ..named("link")
            });
        }
        RunForm { text: text.into(), spans }
    }

    fn style(spans: Vec<SpanForm>) -> SpanStyle {
        let mut style = SpanStyle::default();
        for span in spans {
            match span.kind.as_str() {
                "color" => style.color = span.color.as_deref().and_then(TextColor::named),
                "link" => {
                    let address = span.address.unwrap_or_default();
                    style.link = Some(Link::to(&address).titled(span.title));
                }
                kind => {
                    for (name, is) in plain_parts!(style) {
                        *is |= name == kind;
                    }
                }
            }
        }
        style
    }
}

impl Serialize for StyledText {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_seq(self.runs().map(|(text, style)| RunForm::of(text, style)))
    }
}

impl<'de> Deserialize<'de> for StyledText {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<StyledText, D::Error> {
        let mut words = StyledText::new();
        for RunForm { text, spans } in Vec::<RunForm>::deserialize(from)? {
            words.push(&text, RunForm::style(spans));
        }
        Ok(words)
    }
}

impl Serialize for RichText {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let mut blocks = to.serialize_seq(Some(self.blocks().len()))?;
        for block in self.blocks() {
            blocks.serialize_element(&BlockForm::of(block))?;
        }
        blocks.end()
    }
}

impl<'de> Deserialize<'de> for RichText {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<RichText, D::Error> {
        struct Blocks;

        impl<'de> Visitor<'de> for Blocks {
            type Value = RichText;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list of blocks, or Markdown in a string")
            }

            fn visit_str<E: de::Error>(self, source: &str) -> Result<RichText, E> {
                Ok(RichText::from_markdown(source))
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut from: A) -> Result<RichText, A::Error> {
                let mut blocks = Vec::new();
                while let Some(form) = from.next_element::<BlockForm>()? {
                    blocks.push(form.block());
                }
                Ok(RichText::of(blocks))
            }
        }

        from.deserialize_any(Blocks)
    }
}

impl Value for RichText {
    fn write<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        if to.is_human_readable() {
            return self.serialize(to);
        }
        let json = serde_json::to_string(self).map_err(ser::Error::custom)?;
        to.serialize_str(&json)
    }

    fn read<'de, D: Deserializer<'de>>(from: D) -> Result<RichText, D::Error> {
        if from.is_human_readable() {
            return RichText::deserialize(from);
        }
        let json = String::deserialize(from)?;
        serde_json::from_str(&json).map_err(de::Error::custom)
    }
}

impl FolderType for RichText {
    fn folder_type(_types: &mut Types) -> TypeRef {
        TypeRef::Builtin("rich-text")
    }
}

impl CommandArg for RichText {}
