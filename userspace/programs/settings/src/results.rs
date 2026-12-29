// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a search found, in the place of the page: each setting with the
//! page it is on and its own control, so that it can be changed right
//! there. The first is lit, and Enter in the search box goes to it.
//!
//! What is found, and in which order, is [`search`](crate::search)'s. A
//! setting whose control only its page can hold has a link to there.

use std::ops::Range;

use dukui::Mark;
use dukui::icon::decorative;
use dukui::prelude::*;

use crate::look::{Face, press, title};
use crate::pages::{PAGES, Page};
use crate::rows::{Owns, Row};
use crate::search::{Found, found};
use crate::store::Store;
use crate::window::WindowCommand;

/// The most results that show. Whoever does not see theirs types a word
/// more.
const SHOWN_MOST: usize = 20;

/// How wide the column of the controls is.
const CONTROL: f64 = 260.0;

/// The room between two parts, beside or under each other.
const INSIDE: f64 = 14.0;

/// A list and what it is about: side by side where the room is `beside` wide,
/// the list as wide as `list` there, else the second under the first.
pub(crate) struct Split {
    pub(crate) beside: f64,
    pub(crate) list: f64,
}

impl Split {
    /// Where the second part is and how large both are, in a room this `wide`.
    fn parts(&self, wide: f64, children: &mut Children<'_>) -> ([Size; 2], Point) {
        let free = |wide: f64| Constraints::loose(Size::new(wide, f64::INFINITY));
        if wide < self.beside {
            let list = children.measure(0, free(wide));
            let about = children.measure(1, free(wide));
            return ([list, about], Point::new(0.0, list.height + INSIDE));
        }
        let rest = wide - self.list - INSIDE;
        let about = children.measure(1, free(rest));
        // The list's box reaches as far down as what is beside it.
        let high = children.measure(0, free(self.list)).height.max(about.height);
        let list = children.measure(0, Constraints::tight(Size::new(self.list, high)));
        ([list, about], Point::new(self.list + INSIDE, 0.0))
    }
}

impl Layout for Split {
    fn size(&self, room: Constraints, children: &mut Children<'_>) -> Size {
        let wide = room.max_width();
        let ([list, about], at) = self.parts(wide, children);
        room.fit(Size::new(wide, list.height.max(at.y + about.height)))
    }

    fn place(&self, bounds: Rect, children: &mut Children<'_>) {
        let ([list, about], at) = self.parts(bounds.width(), children);
        children.place(0, bounds.origin, list);
        children.place(1, Point::new(bounds.left() + at.x, bounds.top() + at.y), about);
    }
}

/// The bytes of `name` that the words of `asked` are, without regard to case.
fn marks(name: &str, asked: &str) -> Vec<Range<usize>> {
    let small = |text: &str| text.chars().map(|c| c.to_lowercase().next()).collect::<Vec<_>>();
    let letters: Vec<usize> = name.char_indices().map(|(at, _)| at).chain([name.len()]).collect();
    let name = small(name);
    let mut marks: Vec<Range<usize>> = Vec::new();
    for word in asked.split_whitespace() {
        let word = small(word);
        if let Some(at) = name.windows(word.len()).position(|part| part == word) {
            marks.push(letters[at]..letters[at + word.len()]);
        }
    }
    marks.sort_by_key(|mark| mark.start);
    marks.dedup_by(|next, first| {
        let overlaps = next.start <= first.end;
        if overlaps {
            first.end = first.end.max(next.end);
        }
        overlaps
    });
    marks
}

/// The row of `found`, with the heading that it stands under.
fn row_of(found: &Found, store: &Store) -> Option<(Row, Option<Text>)> {
    let name = found.row?;
    let mut heading = None;
    for row in (Page::named(found.page)?.rows)() {
        if let Some(words) = row.heading() {
            heading = Some(words.clone());
        } else if row.name() == Some(name) && row.is_there(store) {
            return Some((row, heading));
        }
    }
    None
}

/// Where what was found is, and for the first what else it is called.
fn place(found: &Found, heading: Option<Text>, also: Option<Text>) -> Text {
    let page = PAGES.iter().find(|page| page.id == found.page);
    let Some(page) = page else { return Text::verbatim("") };
    let under = |first: Text, second: Text| t!("found-beside", first = first, second = second);
    let group = (!page.group.is_page()).then(|| page.group.title());
    let at = match (group, found.row) {
        (Some(group), _) if found.row.is_some() || found.its.is_some() => {
            under(group, (page.title)())
        }
        (Some(group), _) => group,
        (None, Some(_)) => match heading {
            Some(heading) => under((page.title)(), heading),
            None => (page.title)(),
        },
        (None, None) => t!("app-name"),
    };
    match also {
        Some(also) => t!("found-also", at = at, also = also),
        None => at,
    }
}

/// One result. `first` is the one that Enter goes to. `shown` has the keys
/// that a result above has a control for: a setting that stands on two pages
/// is listed once, and no two controls change one key.
fn result(
    found: &Found,
    asked: &str,
    first: bool,
    shown: &mut Vec<&'static str>,
    named: &mut Vec<(&'static str, String)>,
    store: &Store,
) -> Option<BoxLine<WindowCommand>> {
    let (row, heading) = row_of(found, store).map_or((None, None), |(row, h)| (Some(row), h));
    let keys: Vec<&'static str> =
        row.iter().flat_map(Row::keys).map(crate::key::Key::name).collect();
    let taken = keys.iter().filter(|key| shown.contains(key)).count();
    if taken > 0 && taken == keys.len() {
        return None;
    }
    let name = row.as_ref().and_then(Row::title);
    let name = name.map_or_else(|| found.title.clone(), |name| name.in_english());
    // A name such as "Speed" says what it is under the heading that was
    // asked for.
    let name = match &heading {
        Some(heading) if marks(&name, asked).is_empty() => {
            let under = t!("found-headed", heading = heading.clone(), row = Text::data(&name));
            let under = under.in_english();
            if marks(&under, asked).is_empty() { name } else { under }
        }
        _ => name,
    };
    // Two rows of one page that are called the same are one result.
    if named.iter().any(|(page, its)| *page == found.page && *its == name) {
        return None;
    }
    named.push((found.page, name.clone()));
    let also = row.as_ref().filter(|_| first).and_then(Row::also_called);
    let at = place(found, heading, also);
    let marked = text(Text::data(&name)).marked(marks(&name, asked), Mark::Highlight);
    let words = col![marked, text(at).caption()].spacing(2.0);
    // A control of the page's own lives on the page.
    let row = row.filter(|row| row.has_control() && taken == 0);
    let control = row.map(|row| {
        shown.extend(keys);
        let owns = Owns::default();
        row.bare().shown(store, &owns)
    });
    let control = control.unwrap_or_else(|| {
        let open = t!("found-open", name = Text::data(&name));
        press(Face::Link, t!("found-open-short"), found.command())
            .into_element()
            .accessible_name(open)
    });
    // Every control begins where the others do, however wide it is.
    let control = row![control].width(Length::Fixed(CONTROL));
    Some(box_line(words).icon(decorative(found.icon)).beside(control).chosen(first))
}

/// What `asked` finds, under a heading that says what was asked for.
pub(crate) fn view(asked: &str, store: &Store) -> Vec<Element<WindowCommand>> {
    let heading = t!("search-results", asked = Text::data(asked.trim()));
    let heading = title(heading, TextStyle::heading().size(18.0), 1).into_element().key("title");
    let all = found(asked, store);
    if all.is_empty() {
        return vec![heading, text(t!("search-none")).into_element().key("none")];
    }
    let (mut shown, mut named) = (Vec::new(), Vec::new());
    let rows = all.into_iter().enumerate().filter_map(|(at, found)| {
        Some(result(&found, asked, at == 0, &mut shown, &mut named, store)?.key(at))
    });
    let rows: Vec<_> = rows.take(SHOWN_MOST).collect();
    let how = text(t!("search-how")).caption().into_element().key("how");
    std::iter::once(heading).chain([line_box(rows).into_element().key("results"), how]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_that_were_asked_for_are_marked_without_regard_to_case() {
        assert_eq!(marks("Bigger pointer", "pointer BIG"), [0..3, 7..14]);
        assert_eq!(marks("\u{dc}ber", "\u{fc}b"), std::slice::from_ref(&(0..3)));
        // Words that overlap are marked once.
        assert_eq!(marks("Screen", "scre reen"), std::slice::from_ref(&(0..6)));
        assert!(marks("Text size", "letters").is_empty());
    }
}
