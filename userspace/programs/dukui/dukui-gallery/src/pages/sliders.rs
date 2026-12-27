// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Sliders page.

use std::ops::RangeInclusive;
use std::time::Duration;

use dukui::prelude::*;
use dukui::style::NamedColor;
use dukui::{CanvasCx, progress};

use crate::code::LookCommand;

use super::{beside, shown};

pub struct Sliders {
    level: u32,
    /// The size that the slider with a mark sets.
    size: u32,
    /// The years the range slider keeps.
    years: RangeInclusive<u32>,
}

/// The size the marked slider is built with.
const BUILT: u32 = 40;

/// The shares of the track at which its chapters end.
const CHAPTERS: [f64; 3] = [0.24, 0.66, 1.0];

/// Draws a track with a gap between one chapter and the next.
fn draw_chapters(painter: &mut Painter<'_>, cx: &CanvasCx<'_, '_>) {
    let size = cx.size();
    let mut from = 0.0;
    for (at, end) in CHAPTERS.into_iter().enumerate() {
        let (start, width) = (size.width * from, size.width * (end - from) - 3.0);
        let left = if cx.right_to_left() { size.width - start - width } else { start };
        let part = Rect::new(Point::new(left, size.height / 2.0 - 3.0), Size::new(width, 6.0));
        let color = if at == 1 { Token::Accent } else { Token::Muted };
        painter.fill(&RoundedRect::new(part, 3.0), cx.color(color));
        from = end;
    }
}

impl Default for Sliders {
    fn default() -> Sliders {
        Sliders { level: 40, size: BUILT, years: 2014..=2022 }
    }
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum SlidersCommand {
    /// Sets the level the slider, meter and bar show.
    Level(u32),
    /// Sets the size, which has a mark where it is built.
    Size(u32),
    /// Keeps the years between two thumbs.
    Years(RangeInclusive<u32>),
    /// Shows an unavailable slider.
    Locked(u32),
}

impl Component for Sliders {
    type Command = SlidersCommand;

    fn view(&self) -> Element<SlidersCommand> {
        col![
            beside(
                t!("caption-slider"),
                slider(self.level, SlidersCommand::Level).range(0..=100),
                slider(50, SlidersCommand::Locked).range(0..=100),
            ),
            shown(
                t!("caption-value-shown"),
                slider(self.level, SlidersCommand::Level).range(0..=100).value_shown(),
            ),
            shown(
                t!("caption-marked"),
                slider(self.size, SlidersCommand::Size)
                    .range(28..=72)
                    .step(2)
                    .page(10)
                    .mark(BUILT)
                    .ends(t!("sliders-small"), t!("sliders-large"))
                    .said(|size| if size == BUILT {
                        t!("sliders-built", size = size)
                    } else {
                        dukui::format::number(size)
                    })
            ),
            shown(
                t!("caption-drawn-track"),
                slider(self.level, SlidersCommand::Level)
                    .range(0..=100)
                    .track_drawn(&(), draw_chapters)
            ),
            shown(
                t!("caption-range"),
                range_slider(self.years.clone(), SlidersCommand::Years)
                    .range(2010..=2026)
                    .gap(1)
                    .ends(t!("sliders-first-year"), t!("sliders-last-year"))
            ),
            shown(
                t!("caption-slider-field"),
                slider(self.level, SlidersCommand::Level).range(0..=100).field()
            ),
            shown(
                t!("caption-meter"),
                meter(f64::from(self.level), 0.0..=100.0)
                    .high(80.0)
                    .accessible_name(t!("sliders-meter"))
            ),
            shown(
                t!("caption-runs-out"),
                meter(1.0, 0.0..=1.0)
                    .fill_color(NamedColor::Purple)
                    .runs_out(Duration::from_secs(30))
                    .accessible_name(t!("sliders-shield"))
            ),
            shown(
                t!("caption-progress"),
                progress(f64::from(self.level) / 100.0).accessible_name(t!("sliders-progress"))
            ),
            shown(
                t!("caption-busy"),
                wrap![
                    progress::busy().accessible_name(t!("sliders-busy")),
                    progress::ring().accessible_name(t!("sliders-busy"))
                ]
            ),
        ]
    }

    fn run(&mut self, command: SlidersCommand, _cx: &mut Cx<Sliders>) {
        match command {
            SlidersCommand::Level(level) => self.level = level,
            SlidersCommand::Size(size) => self.size = size,
            SlidersCommand::Years(years) => self.years = years,
            SlidersCommand::Locked(_) => {}
        }
    }

    fn command_state(&self, command: &SlidersCommand) -> CommandState {
        match command {
            SlidersCommand::Locked(_) => CommandState::unavailable(t!("unavailable-reason")),
            _ => CommandState::available(),
        }
    }
}
