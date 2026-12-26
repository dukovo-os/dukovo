// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid of icons as a file manager lays them out, by the photos on a
//! camera's card in its reader.

use dukui::access::Role;
use dukui::drag::drag_stack;
use dukui::prelude::*;
use dukui::testing::TestApp;

use crate::shown;

#[derive(Default)]
struct CardReader {
    copying: Option<u32>,
}

const PHOTOS: [u32; 5] = [101, 102, 103, 104, 105];

#[derive(Commands)]
enum CardReaderCommand {
    /// Copies a photo from the card.
    Copy(u32),
}

impl CardReader {
    fn photos(&self) -> &[u32] {
        &PHOTOS
    }

    fn photo(&self, number: &u32) -> Element<CardReaderCommand> {
        col![
            icon::decorative("image-x-generic"),
            text(Text::data(&format!("P{number}.jpg"))).caption(),
        ]
        .align(Align::Center)
        .padding(Space::Related)
    }

    // ANCHOR: RowState
    /// The photo that is being copied says so, until it is a photo as the
    /// rest again.
    fn state(&self, number: &u32) -> RowState<CardReaderCommand> {
        if self.copying == Some(*number) {
            RowState::busy(t!("card-reader-copying"))
        } else {
            RowState::plain()
        }
    }
    // ANCHOR_END: RowState

    fn carry(&self, numbers: &Keys<u32>) -> DragData {
        DragData::own(numbers.clone())
    }

    // ANCHOR: drag_stack
    /// What `.drag_preview(Self::in_hand)` shows at the pointer: a pile of
    /// the photos the person drags.
    fn in_hand(&self, numbers: &Keys<u32>) -> Element<CardReaderCommand> {
        drag_stack(numbers.iter().map(|_| icon::decorative("image-x-generic")))
    }
    // ANCHOR_END: drag_stack
}

impl Component for CardReader {
    type Command = CardReaderCommand;

    fn view(&self) -> Element<CardReaderCommand> {
        // ANCHOR: GridColumns
        // ANCHOR: GridFlow
        grid_list(Self::photos, Self::photo)
            .columns(GridColumns::Spread(96.0))
            .flow(GridFlow::Down)
            // ANCHOR_END: GridFlow
            // ANCHOR_END: GridColumns
            .row_state(Self::state)
            .drag(Self::carry)
            .drag_preview(Self::in_hand)
            .on_activate(CardReaderCommand::Copy)
            .accessible_name(t!("card-reader-title"))
    }

    fn run(&mut self, command: CardReaderCommand, _cx: &mut Cx<Self>) {
        match command {
            CardReaderCommand::Copy(number) => self.copying = Some(number),
        }
    }
}

fn copying() -> CardReader {
    CardReader { copying: Some(102) }
}

#[dukui::preview]
fn grid_columns_picture() -> App {
    shown(copying, 320.0, 170.0)
}

#[dukui::preview]
fn grid_flow_picture() -> App {
    grid_columns_picture()
}

#[dukui::preview]
fn row_state_picture() -> App {
    grid_columns_picture()
}

#[test]
fn a_photo_says_that_it_is_copied() {
    let mut app = TestApp::showing(CardReader::default());
    app.double_click(Role::GridCell, "P102.jpg");
    let photo = app.find(Role::GridCell, "P102.jpg");
    assert!(photo.description().contains("Copying"));
}
