// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text to read: a page of a guide, with its headings, its links and a
//! search in it.

use dukui::access::Role;
use dukui::prelude::*;
use dukui::rich::{
    Block, BlockId, BlockKind, Code, Find, Heading, Link, ListMark, NoteKind, Picture, RichText,
    SourceMap, Span, SpanStyle, StyledText, Table, TextColor,
};
use dukui::testing::TestApp;
use dukui::{Measure, Pictures, RemotePictures, TextAlign};

use crate::shown;

const SOURCE: &str = "\
# The lake

The way is *easy*. See [the hut](guide:hut).

![The hut by the water](hut.png)

## To pack

- Water
- Something warm
";

struct Guide {
    text: RichText,
    find: Find,
}

#[derive(Commands)]
enum GuideCommand {
    /// Opens a page of the guide.
    #[command(view)]
    Open(String),
}

impl Default for Guide {
    fn default() -> Guide {
        // ANCHOR: RichText
        let text = RichText::from_markdown(SOURCE);
        assert_eq!(text.outline().len(), 2);
        // ANCHOR_END: RichText
        // ANCHOR: Find
        let find = Find::new(&text, "wa");
        // The first place is the chosen one.
        assert_eq!((find.chosen(), find.count()), (Some(0), 3));
        // ANCHOR_END: Find
        Guide { text, find }
    }
}

impl Component for Guide {
    type Command = GuideCommand;

    fn view(&self) -> Element<GuideCommand> {
        // ANCHOR: rich_text
        // ANCHOR: Link
        // The guide opens its own pages, and the browser all else.
        let own_page = |link: &Link| {
            let page = link.as_str().strip_prefix("guide:")?;
            Some(GuideCommand::Open(page.to_owned()))
        };
        // ANCHOR_END: Link
        rich_text(&self.text)
            .on_link(own_page)
            .find(&self.find)
            // ANCHOR: Pictures
            .pictures(Pictures::in_assets("guide"))
            // ANCHOR_END: Pictures
            // ANCHOR: RemotePictures
            .remote_pictures(RemotePictures::Ask)
            // ANCHOR_END: RemotePictures
            // ANCHOR: Measure
            .measure(Measure::Start)
            // ANCHOR_END: Measure
            .accessible_name(t!("guide-name"))
            .into_element()
        // ANCHOR_END: rich_text
    }

    fn run(&mut self, command: GuideCommand, _cx: &mut Cx<Self>) {
        let GuideCommand::Open(page) = command;
        self.text = RichText::from_markdown(&format!("# {page}"));
    }
}

#[dukui::preview]
fn rich_text_picture() -> App {
    shown(Guide::default, 420.0, 300.0)
}

// ANCHOR: Heading
fn entry(heading: &Heading) -> (u8, &str, &str) {
    (heading.level(), heading.words(), heading.anchor())
}
// ANCHOR_END: Heading

#[test]
fn a_link_opens_a_page_of_the_guide() {
    let mut app = TestApp::showing(Guide::default());
    app.click(Role::Link, "the hut");
    app.expect(Role::Heading, "hut");
}

#[test]
fn a_text_tells_its_headings_and_its_blocks() {
    // ANCHOR: StyledText
    let words = StyledText::new().plain("Press ").key("Ctrl").plain(" to ").strong("save");
    // ANCHOR_END: StyledText
    // ANCHOR: ListMark
    let text = RichText::builder().heading(1, "Keys").item(ListMark::Number(1), words).build();
    // ANCHOR_END: ListMark
    assert_eq!(entry(&text.outline()[0]), (1, "Keys", "keys"));
    // ANCHOR: Block
    // ANCHOR: BlockKind
    let items = |block: &&Block| matches!(block.kind(), BlockKind::Item(..));
    assert_eq!(text.blocks().iter().filter(items).count(), 1);
    // ANCHOR_END: BlockKind
    // ANCHOR_END: Block
}

#[test]
fn a_text_is_made_of_blocks_and_styles() {
    // ANCHOR: SpanStyle
    let mut old = SpanStyle::default();
    old.struck = true;
    let price = StyledText::new().styled("9 €", old).plain(" 7 €");
    // ANCHOR_END: SpanStyle
    // ANCHOR: Span
    let struck: Vec<&Span> = price.spans().iter().filter(|span| span.style().struck).collect();
    assert_eq!(&price.text()[struck[0].range()], "9 €");
    // ANCHOR_END: Span
    // ANCHOR: TextColor
    let state = StyledText::new().colored("Open", TextColor::Ok).plain(" until ten");
    // ANCHOR_END: TextColor
    // ANCHOR: Table
    let prices = Table::new(
        [("Bed".into(), TextAlign::Start), ("Price".into(), TextAlign::End)],
        [vec!["In a room of four".into(), price]],
    );
    // ANCHOR_END: Table
    // ANCHOR: Picture
    let hut = Picture::new("hut.png", "The hut by the water").linked("guide:hut");
    // ANCHOR_END: Picture
    // ANCHOR: Builder
    // ANCHOR: NoteKind
    let text = RichText::builder()
        .heading(1, "The hut")
        .paragraph(state)
        .note(NoteKind::Warning, "No fires inside.")
        .table(prices)
        .picture(hut)
        .code("sh", "book --beds 2")
        .build();
    // ANCHOR_END: NoteKind
    // ANCHOR_END: Builder
    // ANCHOR: BlockId
    let id: BlockId = text.outline()[0].block();
    assert_eq!(text.block(id), text.blocks().first());
    // ANCHOR_END: BlockId
    // ANCHOR: Code
    let code = |block: &Block| match block.kind() {
        BlockKind::Code(code) => Some(Code::text(code).to_owned()),
        _ => None,
    };
    assert_eq!(text.blocks().iter().find_map(code), Some("book --beds 2".into()));
    // ANCHOR_END: Code
}

#[test]
fn a_block_knows_its_lines_in_the_source() {
    // ANCHOR: SourceMap
    let (text, lines): (RichText, SourceMap) = RichText::from_markdown_mapped(SOURCE);
    let pack = text.outline()[1].block();
    let line = lines.lines_of(pack).start;
    assert_eq!(lines.block_at_line(line), Some(pack));
    // ANCHOR_END: SourceMap
}
