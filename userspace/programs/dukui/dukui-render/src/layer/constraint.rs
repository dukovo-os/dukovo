// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What follows a scroll: layers the render thread places at each frame
//! from the scroll offset it samples (section 35.4).
//!
//! A pinned section header, the scroll bar's thumb and its marks, and the
//! section index's highlight move with the rows during a coast or a settle
//! while the UI thread is busy, as Chromium's compositor moves sticky
//! elements and scroll bars on its own thread. Each sets only where its
//! layer sits down the scroll's axis.

use std::sync::Arc;

use super::LayerId;

/// How a layer follows a scroll layer.
#[derive(Clone, Debug, PartialEq)]
pub enum Constraint {
    /// A section's header, a layer inside the scroll layer: it holds the
    /// top of the view while its section is in view, and the section's end
    /// pushes it away (section 13.1). The section runs from the content's
    /// row `start` to `end`.
    Pinned {
        /// The section's first row.
        start: f64,
        /// The row after the section's last.
        end: f64,
    },
    /// A scroll bar's thumb: as far along its track as the view is along
    /// the content of the scroll layer `scroll`.
    Thumb {
        /// The scroll layer.
        scroll: LayerId,
        /// The thumb's track.
        track: Track,
    },
    /// A mark on a scroll bar's track, centered where the content's row
    /// `row` of the scroll layer `scroll` falls along it.
    Mark {
        /// The scroll layer.
        scroll: LayerId,
        /// The track.
        track: Track,
        /// The content's row it marks.
        row: f64,
    },
    /// A section index's highlight: at the entry of the section in view of
    /// the scroll layer `scroll`.
    Index {
        /// The scroll layer.
        scroll: LayerId,
        /// The sections, first to last.
        sections: Arc<[Section]>,
    },
}

/// A scroll bar's track, down the scroll's axis, in the pixels of its
/// thumb's parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    /// Where it starts.
    pub start: f64,
    /// Its length.
    pub length: f64,
}

/// A section of a scroll layer's content, as its index shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Section {
    /// The content's row the section starts at.
    pub start: f64,
    /// Where the highlight sits while it is in view, in the pixels of the
    /// highlight's parent.
    pub at: f64,
}

/// A scroll layer as a frame samples it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Scrolled {
    /// The content's row at the view's top.
    pub(crate) offset: f64,
    /// The view's rows.
    pub(crate) view: f64,
    /// The content's rows.
    pub(crate) length: f64,
}

impl Constraint {
    /// The scroll layer it follows, for a layer inside `parent`.
    pub(crate) fn scroll(&self, parent: Option<LayerId>) -> Option<LayerId> {
        match self {
            Constraint::Pinned { .. } => parent,
            Constraint::Thumb { scroll, .. }
            | Constraint::Mark { scroll, .. }
            | Constraint::Index { scroll, .. } => Some(*scroll),
        }
    }

    /// Where a layer `height` pixels tall sits down the axis, in its
    /// parent's pixels, with its scroll layer as `scrolled` says. A pinned
    /// header's is a row of its scroll layer's content.
    pub(crate) fn place(&self, height: f64, scrolled: &Scrolled) -> f64 {
        match self {
            Constraint::Pinned { start, end } => scrolled.offset.max(*start).min(end - height),
            Constraint::Thumb { track, .. } => {
                let travel = (scrolled.length - scrolled.view).max(0.0);
                let along =
                    if travel > 0.0 { (scrolled.offset / travel).clamp(0.0, 1.0) } else { 0.0 };
                track.start + (track.length - height).max(0.0) * along
            }
            Constraint::Mark { track, row, .. } => {
                let along = if scrolled.length > 0.0 { row / scrolled.length } else { 0.0 };
                let center = track.start + track.length * along.clamp(0.0, 1.0);
                let last = track.start + (track.length - height).max(0.0);
                (center - height / 2.0).min(last).max(track.start)
            }
            Constraint::Index { sections, .. } => {
                let shown = sections.iter().take_while(|section| section.start <= scrolled.offset);
                shown.last().or(sections.first()).map_or(0.0, |section| section.at)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: Scrolled = Scrolled { offset: 0.0, view: 500.0, length: 2_500.0 };

    fn at(offset: f64) -> Scrolled {
        Scrolled { offset, ..LIST }
    }

    #[test]
    fn a_pinned_header_scrolls_in_holds_the_top_and_is_pushed_away_by_its_sections_end() {
        let header = Constraint::Pinned { start: 300.0, end: 900.0 };
        assert_eq!(header.place(40.0, &at(0.0)), 300.0, "below the top, it scrolls with its rows");
        assert_eq!(header.place(40.0, &at(500.0)), 500.0, "at the view's top");
        assert_eq!(header.place(40.0, &at(870.0)), 860.0, "the section's end pushes it up");
        assert_eq!(header.scroll(Some(LayerId(4))), Some(LayerId(4)));
    }

    #[test]
    fn a_thumb_runs_its_track_as_the_view_runs_the_content() {
        let thumb =
            Constraint::Thumb { scroll: LayerId(1), track: Track { start: 10.0, length: 500.0 } };
        assert_eq!(thumb.place(100.0, &at(0.0)), 10.0);
        assert_eq!(thumb.place(100.0, &at(1_000.0)), 210.0);
        assert_eq!(thumb.place(100.0, &at(2_000.0)), 410.0);
        assert_eq!(
            thumb.place(100.0, &at(2_300.0)),
            410.0,
            "an overscroll holds the thumb at the end"
        );
        assert_eq!(thumb.place(100.0, &at(-80.0)), 10.0);
        let short = Scrolled { length: 300.0, ..LIST };
        assert_eq!(thumb.place(100.0, &short), 10.0, "content that fits has nowhere to go");
    }

    #[test]
    fn a_mark_sits_where_its_row_falls_along_the_track() {
        let track = Track { start: 0.0, length: 500.0 };
        let mark = Constraint::Mark { scroll: LayerId(1), track, row: 1_250.0 };
        assert_eq!(mark.place(4.0, &at(0.0)), 248.0);
        assert_eq!(mark.place(4.0, &at(900.0)), 248.0, "marks do not move with the view");
        let last = Constraint::Mark { scroll: LayerId(1), track, row: 2_500.0 };
        assert_eq!(last.place(4.0, &at(0.0)), 496.0, "kept on the track");
    }

    #[test]
    fn the_index_highlight_follows_the_section_in_view() {
        let sections: Arc<[Section]> = Arc::from(vec![
            Section { start: 0.0, at: 0.0 },
            Section { start: 800.0, at: 20.0 },
            Section { start: 1_600.0, at: 40.0 },
        ]);
        let index = Constraint::Index { scroll: LayerId(1), sections };
        assert_eq!(index.place(20.0, &at(0.0)), 0.0);
        assert_eq!(index.place(20.0, &at(799.0)), 0.0);
        assert_eq!(index.place(20.0, &at(800.0)), 20.0);
        assert_eq!(index.place(20.0, &at(2_000.0)), 40.0);
        assert_eq!(index.place(20.0, &at(-50.0)), 0.0, "an overscroll at the top shows the first");
    }
}
