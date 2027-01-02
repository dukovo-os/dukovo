// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The page of a text to read: a page of a guide with its headings beside
//! it, and a field that finds words in it.

use dukui::prelude::*;
use dukui::rich::{BlockId, Find, Link, RichText, SourceMap, StyledText};
use dukui::{Edit, Measure, RemotePictures, TextDocument};

use crate::code::LookCommand;

use super::shown;

/// The guide's page, as its writer keeps it.
const GUIDE: &str = "\
# A walk to the lake

The way is *easy*, and **four hours** long. Dogs are welcome.

> [!TIP]
> Go early: the car park is full by ten.

## What to pack

- [x] Water, a liter each
- [ ] Something warm
- [ ] The map of the [hut](guide:hut)

## The way

1. From the station go up the lane.
2. At the chapel turn left:
   - by the bridge, when it is dry
   - by the road, when it is not
3. Follow the red marks.

| Place | Hours | Height |
| --- | --: | --: |
| Station | 0 | 520 m |
| Chapel | 1 | 780 m |
| Lake | 4 | 1,640 m |

> [!WARNING]
> No water from the lake is fit to drink.

## Maps on your computer

Press <kbd>Ctrl</kbd> <kbd>O</kbd> and open `lake.gpx`, or fetch it:

```sh
fetch https://maps.example/lake.gpx --to ~/Documents/walks/lake.gpx
open ~/Documents/walks/lake.gpx
```

More walks are on [the club's page](https://walks.example/).
";

/// A letter that somebody else wrote, with a picture on the web.
const LETTER: &str = "\
Hello Ada,

this is the sign for the door:

![A mountain in a circle](https://raw.githubusercontent.com/dukovo-os/dukovo/main/userspace/admin/icons/app-192.png)
";

/// What the person writes, with its page beside it.
const LIST: &str = "\
# Before the walk

- [x] Ask Duke
- [ ] Look at the **weather**
- [ ] Tell the hut that we are four
";

// ANCHOR: writing
/// A text in Markdown with its page beside it.
pub struct Writing {
    source: TextDocument,
    page: RichText,
    /// The lines of the source that each block of the page was read from.
    lines: SourceMap,
}

#[derive(Commands)]
pub enum WritingCommand {
    /// Changes the text.
    #[command(internal)]
    Write(Edit),
    /// The box of a task is ticked in the page, or not.
    #[command(internal)]
    Tick(BlockId, bool),
}

impl Default for Writing {
    fn default() -> Writing {
        let (page, lines) = RichText::from_markdown_mapped(LIST);
        Writing { source: TextDocument::from(LIST), page, lines }
    }
}

impl Component for Writing {
    type Command = WritingCommand;

    fn view(&self) -> Element<WritingCommand> {
        let source = text_editor(&self.source, WritingCommand::Write)
            .accessible_name(t!("writing-source"))
            .id("source");
        let page = rich_text(&self.page)
            .on_tick(WritingCommand::Tick)
            .scrolls_with("source", &self.lines)
            .accessible_name(t!("writing-page"));
        let sides = [source.width(Length::Fill), page.width(Length::Fill)];
        row(sides.map(|side| side.height(Length::Fixed(120.0)))).into_element()
    }

    fn run(&mut self, command: WritingCommand, _cx: &mut Cx<Writing>) {
        let edit = match command {
            WritingCommand::Write(edit) => Some(edit),
            WritingCommand::Tick(task, ticked) => self.lines.tick(task, ticked, &self.source),
        };
        if edit.is_some_and(|edit| self.source.apply(edit).is_ok()) {
            (self.page, self.lines) = RichText::from_markdown_mapped(&self.source.to_string());
        }
    }
}
// ANCHOR_END: writing

// ANCHOR: reading
pub struct Reading {
    guide: RichText,
    letter: RichText,
    /// The heading that the person reads under.
    at: Option<String>,
    looked_for: String,
    find: Find,
    /// The page of the guide that a link named last.
    opened: Option<String>,
    writing: Part<Writing>,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum ReadingCommand {
    /// Goes to a heading.
    #[command(view)]
    Pick(String),
    /// Keeps the heading that the person reads under.
    #[command(internal)]
    Read(String),
    /// Looks for words in the guide.
    #[command(view)]
    LookFor(String),
    /// Goes to the next place that has the words.
    #[command(view)]
    Next,
    /// Opens another page of the guide.
    #[command(view)]
    Open(String),
}

impl Default for Reading {
    fn default() -> Reading {
        Reading {
            guide: RichText::from_markdown(GUIDE),
            letter: RichText::from_markdown(LETTER),
            at: None,
            looked_for: String::new(),
            find: Find::default(),
            opened: None,
            writing: Part::new(Writing::default()),
        }
    }
}

impl Component for Reading {
    type Command = ReadingCommand;

    fn view(&self) -> Element<ReadingCommand> {
        // The guide opens its own pages itself, and the browser all else.
        let own_page = |link: &Link| {
            let page = link.as_str().strip_prefix("guide:")?;
            Some(ReadingCommand::Open(page.to_owned()))
        };
        let guide = rich_text(&self.guide)
            .on_link(own_page)
            .on_place(|heading| ReadingCommand::Read(heading.anchor().to_owned()))
            .find(&self.find)
            .measure(Measure::Start)
            .accessible_name(t!("reading-name"))
            .id("guide");
        let both = row![self.beside(), guide.width(Length::Fill)]
            .align(Align::Start)
            .height(Length::Fixed(440.0));
        // Whoever wrote the letter learns that it is read when its picture is
        // fetched, so the person is asked first.
        let letter = rich_text(&self.letter)
            .remote_pictures(RemotePictures::Ask)
            .accessible_name(t!("reading-letter"))
            .width(Length::Fixed(320.0));
        col![
            shown(t!("caption-reading"), both),
            shown(t!("caption-writing"), part!(self.writing)),
            shown(t!("caption-letter"), letter),
        ]
    }

    fn run(&mut self, command: ReadingCommand, cx: &mut Cx<Reading>) {
        match command {
            ReadingCommand::Pick(anchor) => {
                let headings = self.guide.outline();
                if let Some(picked) = headings.iter().find(|it| it.anchor() == anchor) {
                    cx.reveal("guide", picked.block());
                }
            }
            ReadingCommand::Read(anchor) => self.at = Some(anchor),
            ReadingCommand::LookFor(words) => {
                self.find = Find::new(&self.guide, &words);
                self.looked_for = words;
            }
            ReadingCommand::Next => self.find.go_on(),
            ReadingCommand::Open(page) => self.opened = Some(page),
        }
    }
}
// ANCHOR_END: reading

impl Reading {
    /// What stands beside the guide: a field that finds, and its headings.
    fn beside(&self) -> Element<ReadingCommand> {
        let found = match self.find.chosen() {
            Some(at) => t!("reading-found", at = at + 1, count = self.find.count()),
            None => t!("reading-nothing-found"),
        };
        let headings = self.guide.outline().iter().fold(RichText::builder(), |list, heading| {
            let is_here = self.at.as_deref() == Some(heading.anchor());
            let mark = if is_here { "› " } else { "" };
            let address = format!("#{}", heading.anchor());
            list.paragraph(StyledText::new().strong(mark).link(heading.words(), address))
        });
        let pick = |link: &Link| link.anchor().map(|it| ReadingCommand::Pick(it.to_owned()));
        let headings =
            rich_text(&headings.build()).on_link(pick).accessible_name(t!("reading-headings"));
        col![
            search_field(&self.looked_for, ReadingCommand::LookFor)
                .accessible_name(t!("reading-look-for")),
            (!self.looked_for.is_empty()).then(|| row![text(found), button(ReadingCommand::Next)]),
            text(t!("reading-headings")).caption(),
            headings,
            self.opened.as_ref().map(|page| text(t!("reading-opened", page = page.as_str()))),
        ]
        .width(Length::Fixed(180.0))
        .into_element()
    }
}
