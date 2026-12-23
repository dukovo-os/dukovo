// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Typing in Notes while the app's blocking tasks wait in reads that never
//! return (`dukui_speed::hung`).

use dukui_speed::hung::HUNG;

use super::notes::set_to_type;
use super::{Pace, Play, Row, Step};
use crate::machine;
use crate::stage::Stage;

pub(super) const ROWS: &[Row] = &[Row {
    name: "typing_hung",
    about: "a letter in a note's title while 64 reads of the app never return",
    play: Play::Steps {
        counted: None,
        timed: Some(Pace::timed(200)),
        wire: None,
        set: typing_hung,
    },
}];

fn typing_hung(stage: &mut Stage) -> Result<Step, String> {
    let step = set_to_type(stage, &["--hung"])?;
    for app in stage.apps() {
        let threads = machine::threads(app)?.len();
        if threads < HUNG {
            return Err(format!("{threads} threads cannot hold {HUNG} reads that wait"));
        }
    }
    Ok(step)
}
