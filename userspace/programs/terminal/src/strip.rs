// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row of tabs: how wide each tab is, which of them show, and what
//! the pointer is on (ADR 0861).
//!
//! The row is laid out along one line, in window units from its left
//! end: the tabs with a gap between them, then the button for a new
//! tab. Nothing here draws or knows where the row lies in the window:
//! [`crate::paint`] draws what [`lay`] says, in the title bar's region
//! or in a row of the terminal's own.
//!
//! A tab is as wide as its name needs, within [`LEAST`] and [`MOST`].
//! When the row has less room than that, every tab gives way down to
//! one width that fits, and names that no longer fit are cut. When the
//! tabs do not fit at [`LEAST`] either, the row scrolls: it shows the
//! tabs from one of them on, with an arrow at each end.

/// The least and the most a tab is wide.
pub const LEAST: i32 = 96;
/// See [`LEAST`].
pub const MOST: i32 = 220;

/// The gap between two tabs, and between the last and the button for a
/// new tab.
pub const GAP: i32 = 3;

/// How wide the button for a new tab is, and an arrow.
pub const NEW: i32 = 30;
/// See [`NEW`].
pub const ARROW: i32 = 22;

/// The side of a tab's close button, which a mark takes the place of
/// on a tab that is not in front.
pub const CLOSE: i32 = 16;

/// What lies beside a tab's name: the ground before it, between it and
/// the close button, and after the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pads {
    /// Before the name.
    pub before: i32,
    /// Between the name and the close button.
    pub between: i32,
    /// After the close button.
    pub after: i32,
}

/// A tab at its own width.
pub const ROOMY: Pads = Pads { before: 12, between: 8, after: 8 };

/// A tab that gave way: less ground, more name.
pub const SLIM: Pads = Pads { before: 10, between: 4, after: 6 };

impl Pads {
    /// What a tab is wide beside its name.
    const fn beside(self) -> i32 {
        self.before + self.between + CLOSE + self.after
    }
}

/// A stretch of the row: where it starts and how wide it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// Where it starts.
    pub x: i32,
    /// How wide it is.
    pub w: i32,
}

impl Span {
    /// Where it ends: the unit after its last.
    pub const fn end(self) -> i32 {
        self.x + self.w
    }

    /// Whether `x` is in it.
    pub const fn holds(self, x: i32) -> bool {
        x >= self.x && x < self.end()
    }

    /// Its middle.
    pub const fn middle(self) -> i32 {
        self.x + self.w / 2
    }
}

/// A tab that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shown {
    /// Which tab: its place among the window's tabs.
    pub tab: usize,
    /// Where it is.
    pub span: Span,
    /// The ground beside its name.
    pub pads: Pads,
}

impl Shown {
    /// Where the tab's close button is, or its mark.
    pub const fn close(&self) -> Span {
        Span { x: self.span.end() - self.pads.after - CLOSE, w: CLOSE }
    }

    /// The room the tab's name has.
    pub const fn name(&self) -> Span {
        Span { x: self.span.x + self.pads.before, w: self.span.w - self.pads.beside() }
    }
}

/// An arrow of a row that scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrow {
    /// Where it is.
    pub span: Span,
    /// Whether there are tabs beyond it.
    pub more: bool,
}

/// The row as it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Laid {
    /// The tabs that show, in their order.
    pub tabs: Vec<Shown>,
    /// The button for a new tab.
    pub new: Span,
    /// The arrows towards the first tab and towards the last, in a row
    /// that scrolls.
    pub arrows: Option<[Arrow; 2]>,
    /// How wide the row is, from its start to the end of its last part.
    pub width: i32,
}

/// What the pointer is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The tab at this place.
    Tab(usize),
    /// The close button of the tab at this place.
    Close(usize),
    /// The button for a new tab.
    New,
    /// The arrow towards the first tab.
    Earlier,
    /// The arrow towards the last tab.
    Later,
}

/// How wide the tab of a name `name` wide is when nothing presses it.
pub fn own_width(name: i32) -> i32 {
    (name + ROOMY.beside()).clamp(LEAST, MOST)
}

/// The widest every tab may be so that tabs of the widths `own` fit
/// `room`: each is its own width or this, whichever is less. `None`
/// when they do not fit at [`LEAST`].
fn width_that_fits(own: &[i32], room: i32) -> Option<i32> {
    let taken = |most: i32| own.iter().map(|&width| width.min(most)).sum::<i32>();
    if taken(LEAST) > room {
        return None;
    }
    // The sum grows with the width, so the widest that fits is found
    // by halving.
    let (mut fits, mut too_wide) = (LEAST, MOST + 1);
    while too_wide - fits > 1 {
        let middle = fits + (too_wide - fits) / 2;
        if taken(middle) <= room {
            fits = middle;
        } else {
            too_wide = middle;
        }
    }
    Some(fits)
}

/// Lays the row of the tabs whose names are `names` wide into `room`.
/// `first` is the first tab a row that scrolls shows; a row that does
/// not scroll shows them all.
pub fn lay(names: &[i32], room: i32, first: usize) -> Laid {
    let own: Vec<i32> = names.iter().map(|&name| own_width(name)).collect();
    let count = own.len() as i32;
    // Every tab has a gap after it, and then comes the button.
    let for_tabs = room - count * GAP - NEW;
    if let Some(most) = width_that_fits(&own, for_tabs) {
        let mut x = 0;
        let mut tabs = Vec::with_capacity(own.len());
        for (tab, &width) in own.iter().enumerate() {
            let pads = if width > most { SLIM } else { ROOMY };
            let span = Span { x, w: width.min(most) };
            tabs.push(Shown { tab, span, pads });
            x = span.end() + GAP;
        }
        let new = Span { x, w: NEW };
        return Laid { tabs, new, arrows: None, width: new.end() };
    }
    // The row scrolls: an arrow, the tabs that fit at the least width,
    // an arrow, the button. At least one tab shows, however little
    // room there is.
    let for_tabs = room - 2 * (ARROW + GAP) - NEW;
    let fit = (for_tabs / (LEAST + GAP)).max(1) as usize;
    let first = first.min(own.len().saturating_sub(fit));
    let earlier = Span { x: 0, w: ARROW };
    let mut x = earlier.end() + GAP;
    let mut tabs = Vec::with_capacity(fit);
    for tab in (first..own.len()).take(fit) {
        let span = Span { x, w: LEAST };
        tabs.push(Shown { tab, span, pads: SLIM });
        x = span.end() + GAP;
    }
    let later = Span { x, w: ARROW };
    let new = Span { x: later.end() + GAP, w: NEW };
    let arrows = [
        Arrow { span: earlier, more: first > 0 },
        Arrow { span: later, more: first + fit < own.len() },
    ];
    Laid { tabs, new, arrows: Some(arrows), width: new.end() }
}

impl Laid {
    /// How many tabs show.
    pub fn shown(&self) -> usize {
        self.tabs.len()
    }

    /// The tab at the place `tab`, if it shows.
    pub fn tab(&self, tab: usize) -> Option<&Shown> {
        self.tabs.iter().find(|shown| shown.tab == tab)
    }

    /// What is at `x` of the row.
    pub fn part_at(&self, x: i32) -> Option<Part> {
        if let Some(shown) = self.tabs.iter().find(|shown| shown.span.holds(x)) {
            let part = if shown.close().holds(x) { Part::Close } else { Part::Tab };
            return Some(part(shown.tab));
        }
        if self.new.holds(x) {
            return Some(Part::New);
        }
        let [earlier, later] = self.arrows?;
        if earlier.span.holds(x) {
            Some(Part::Earlier)
        } else if later.span.holds(x) {
            Some(Part::Later)
        } else {
            None
        }
    }

    /// The place a tab that is carried along the row takes when its
    /// middle is at `x`: before every tab whose middle lies beyond.
    /// `carried` is the place it has.
    pub fn place_at(&self, carried: usize, x: i32) -> usize {
        let Some(first) = self.tabs.first() else { return carried };
        let before =
            self.tabs.iter().filter(|shown| shown.tab != carried && shown.span.middle() <= x);
        // Among the tabs that show, the carried one lies after those
        // whose middles it has passed; the tabs a scrolled row hides
        // before them stay before it.
        let passed = before.count();
        let hidden_before = first.tab - usize::from(first.tab > carried);
        (hidden_before + passed).min(self.tabs.last().map_or(carried, |last| last.tab))
    }
}

/// The first tab a row that scrolls shows so that the tab `front` is
/// in view, moving as little as it can from `first`. `shown` is how
/// many tabs show.
pub fn first_with(front: usize, first: usize, shown: usize) -> usize {
    if front < first {
        front
    } else if front >= first + shown {
        front + 1 - shown.max(1)
    } else {
        first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The name of a tab that is `width` wide at its own width.
    const fn name_for(width: i32) -> i32 {
        width - ROOMY.beside()
    }

    #[test]
    fn a_tab_is_as_wide_as_its_name_needs_within_its_bounds() {
        assert_eq!(own_width(0), LEAST);
        assert_eq!(own_width(name_for(150)), 150);
        assert_eq!(own_width(1000), MOST);
    }

    #[test]
    fn tabs_that_fit_stand_side_by_side_with_the_button_after_them() {
        let laid = lay(&[name_for(120), name_for(150)], 800, 0);
        assert_eq!(laid.tabs.len(), 2);
        assert_eq!(laid.tabs[0].span, Span { x: 0, w: 120 });
        assert_eq!(laid.tabs[1].span, Span { x: 123, w: 150 });
        assert_eq!(laid.new, Span { x: 276, w: NEW });
        assert_eq!((laid.width, laid.arrows), (306, None));
        assert!(laid.tabs.iter().all(|shown| shown.pads == ROOMY));
        // The name's room and the close button lie inside the tab.
        assert_eq!(laid.tabs[0].name(), Span { x: 12, w: name_for(120) });
        assert_eq!(laid.tabs[0].close(), Span { x: 120 - 8 - CLOSE, w: CLOSE });
    }

    #[test]
    fn tabs_give_way_to_one_width_before_the_row_scrolls() {
        // Three tabs of 200 and one of 100 in room for 620 of tabs.
        let names = [name_for(200), name_for(200), name_for(200), name_for(100)];
        let room = 620 + 4 * GAP + NEW;
        let laid = lay(&names, room, 0);
        let widths: Vec<i32> = laid.tabs.iter().map(|shown| shown.span.w).collect();
        // The narrow one keeps its width; the others share what is left.
        assert_eq!(widths, [173, 173, 173, 100]);
        assert_eq!(laid.tabs[0].pads, SLIM);
        assert_eq!(laid.tabs[3].pads, ROOMY);
        assert!(laid.width <= room);
        assert_eq!(laid.arrows, None);
        // 519 of the 520 the three share are taken: a unit less room
        // changes nothing, and one more has them give way again.
        assert_eq!(lay(&names, room - 1, 0).tabs[0].span.w, 173);
        assert_eq!(lay(&names, room - 2, 0).tabs[0].span.w, 172);
    }

    #[test]
    fn a_row_with_no_room_at_the_least_width_scrolls() {
        let names = [name_for(120); 6];
        // Room for three tabs between the arrows.
        let room = 2 * (ARROW + GAP) + 3 * (LEAST + GAP) + NEW;
        let laid = lay(&names, room, 2);
        let shown: Vec<usize> = laid.tabs.iter().map(|shown| shown.tab).collect();
        assert_eq!(shown, [2, 3, 4]);
        assert!(laid.tabs.iter().all(|shown| shown.span.w == LEAST && shown.pads == SLIM));
        let [earlier, later] = laid.arrows.unwrap();
        assert_eq!((earlier.more, later.more), (true, true));
        assert_eq!(laid.width, room);
        // At either end one arrow has nothing beyond it, and the row
        // never starts so late that room is left empty.
        assert!(!lay(&names, room, 0).arrows.unwrap()[0].more);
        let last = lay(&names, room, 9);
        assert_eq!(last.tabs[0].tab, 3);
        assert!(!last.arrows.unwrap()[1].more);
        // However little room, one tab shows.
        assert_eq!(lay(&names, 10, 4).tabs.len(), 1);
    }

    #[test]
    fn the_pointer_is_on_a_tab_its_close_button_the_button_or_an_arrow() {
        let laid = lay(&[name_for(120), name_for(150)], 800, 0);
        assert_eq!(laid.part_at(0), Some(Part::Tab(0)));
        assert_eq!(laid.part_at(96), Some(Part::Close(0)));
        assert_eq!(laid.part_at(111), Some(Part::Close(0)));
        assert_eq!(laid.part_at(112), Some(Part::Tab(0)));
        // The gap is nobody's.
        assert_eq!(laid.part_at(121), None);
        assert_eq!(laid.part_at(123), Some(Part::Tab(1)));
        assert_eq!(laid.part_at(276), Some(Part::New));
        assert_eq!(laid.part_at(306), None);
        assert_eq!(laid.part_at(-1), None);
        let scrolling = lay(&[name_for(120); 6], 2 * 25 + 3 * 99 + NEW, 1);
        assert_eq!(scrolling.part_at(0), Some(Part::Earlier));
        assert_eq!(scrolling.part_at(25), Some(Part::Tab(1)));
        let later = scrolling.arrows.unwrap()[1].span;
        assert_eq!(scrolling.part_at(later.x), Some(Part::Later));
    }

    #[test]
    fn a_carried_tab_takes_the_place_its_middle_has_reached() {
        let laid = lay(&[name_for(100); 4], 800, 0);
        // Tabs at 0, 103, 206, 309, each 100 wide: middles 50, 153,
        // 256, 359.
        assert_eq!(laid.place_at(1, 153), 1);
        assert_eq!(laid.place_at(1, 255), 1);
        assert_eq!(laid.place_at(1, 256), 2);
        assert_eq!(laid.place_at(1, 2000), 3);
        assert_eq!(laid.place_at(1, 50), 1);
        assert_eq!(laid.place_at(1, 49), 0);
        assert_eq!(laid.place_at(3, -40), 0);
        // In a row that scrolls, the tabs before the first shown stay
        // before the carried one.
        let scrolling = lay(&[name_for(120); 6], 2 * 25 + 3 * 99 + NEW, 2);
        let middles: Vec<i32> = scrolling.tabs.iter().map(|shown| shown.span.middle()).collect();
        assert_eq!(scrolling.place_at(3, middles[1]), 3);
        assert_eq!(scrolling.place_at(3, middles[0] - 1), 2);
        assert_eq!(scrolling.place_at(3, middles[2]), 4);
    }

    #[test]
    fn a_row_scrolls_no_further_than_brings_the_front_tab_into_view() {
        assert_eq!(first_with(4, 2, 3), 2);
        assert_eq!(first_with(1, 2, 3), 1);
        assert_eq!(first_with(5, 2, 3), 3);
        assert_eq!(first_with(0, 0, 0), 0);
    }
}
