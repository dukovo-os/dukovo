// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A table's columns: the layout the person or the app gives them (their
//! order, widths and which are hidden), and how that layout and the
//! columns' own defaults become the columns that show, each a number of
//! logical pixels wide (section 13.2 of the design).

use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hash;

use crate::keep::{ColumnPlace, ColumnPlaces};
use crate::key::{ElementKey, ModelKey};
use crate::layout::Align;
use crate::text::Text;
use crate::widget::Length;

/// The narrowest a column is dragged to, in logical pixels.
pub(super) const LEAST_WIDTH: f64 = 32.0;

/// The widest a column comes back from a file, in logical pixels: wider
/// than any screen.
const MOST_WIDTH: f64 = 32_768.0;

/// The order, widths and hiding of a table's columns, which the app holds
/// when it makes the layout its own state with `.columns(value, make)`.
///
/// A layout names only what differs from the columns' own defaults, by the
/// ids `table_column(..).id(key)` gave them; a column it does not name
/// keeps its place, width and visibility.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColumnLayout {
    /// The columns that come first, in their order.
    order: Vec<ModelKey>,
    settings: Vec<Setting>,
}

/// The width and visibility a layout gives one column.
#[derive(Clone, Debug, PartialEq)]
struct Setting {
    id: ModelKey,
    width: Option<Length>,
    hidden: Option<bool>,
}

impl ColumnLayout {
    /// A layout that changes nothing.
    #[must_use]
    pub fn new() -> ColumnLayout {
        ColumnLayout::default()
    }

    /// The widths the person gave columns, each by its column's name, for
    /// the window's next run; none while they gave none.
    ///
    /// Widths are all a person changes of a layout that the table keeps:
    /// the order and the hidden columns are the declaration's.
    pub(super) fn kept(&self) -> Option<ColumnPlaces> {
        let widths = self.settings.iter().filter_map(|setting| match setting.width {
            Some(Length::Fixed(width)) => {
                let place = ColumnPlace { width: Some(width), hidden: None };
                Some((format!("{:?}", setting.id), place))
            }
            _ => None,
        });
        let columns: BTreeMap<String, ColumnPlace> = widths.collect();
        (!columns.is_empty()).then(|| ColumnPlaces { order: Vec::new(), columns })
    }

    /// The layout of the widths `places` keeps for the columns `columns`
    /// names now. A name that no column has is dropped, and a width that
    /// is no width is left out.
    pub(super) fn of_kept(places: &ColumnPlaces, columns: &[Meta]) -> ColumnLayout {
        let mut layout = ColumnLayout::new();
        for column in columns {
            let place = places.columns.get(&format!("{:?}", column.id));
            if let Some(width) = place.and_then(|place| place.width)
                && width.is_finite()
            {
                let width = Length::Fixed(width.clamp(LEAST_WIDTH, MOST_WIDTH));
                layout.setting(column.id.clone()).width = Some(width);
            }
        }
        layout
    }

    /// Puts the columns `ids` first, in this order; the others follow in
    /// their declared order.
    #[must_use]
    pub fn order<K>(mut self, ids: impl IntoIterator<Item = K>) -> ColumnLayout
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + 'static,
    {
        self.order = ids.into_iter().map(ModelKey::new).collect();
        self
    }

    /// Gives the column `id` this width.
    #[must_use]
    pub fn width<K>(mut self, id: K, width: Length) -> ColumnLayout
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + 'static,
    {
        self.setting(ModelKey::new(id)).width = Some(width);
        self
    }

    /// Hides the column `id`, or shows it again. A column that is
    /// `.required()` shows whatever the layout says.
    #[must_use]
    pub fn hidden<K>(mut self, id: K, hidden: bool) -> ColumnLayout
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + 'static,
    {
        self.setting(ModelKey::new(id)).hidden = Some(hidden);
        self
    }

    /// The width the layout gives the column `id`, if it gives one.
    #[must_use]
    pub fn width_of<K>(&self, id: &K) -> Option<Length>
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + Clone + 'static,
    {
        self.width_of_key(&ModelKey::new(id.clone()))
    }

    /// Whether the layout hides the column `id`, if it says.
    #[must_use]
    pub fn is_hidden<K>(&self, id: &K) -> Option<bool>
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + Clone + 'static,
    {
        self.get(&ModelKey::new(id.clone())).and_then(|setting| setting.hidden)
    }

    /// Where the layout puts the column `id` among those it orders first.
    #[must_use]
    pub fn position<K>(&self, id: &K) -> Option<usize>
    where
        K: Hash + Eq + fmt::Debug + Send + Sync + Clone + 'static,
    {
        let id = ModelKey::new(id.clone());
        self.order.iter().position(|ordered| *ordered == id)
    }

    /// The width the layout gives the column `id`, if it gives one.
    pub(super) fn width_of_key(&self, id: &ModelKey) -> Option<Length> {
        self.get(id).and_then(|setting| setting.width)
    }

    fn get(&self, id: &ModelKey) -> Option<&Setting> {
        self.settings.iter().find(|setting| setting.id == *id)
    }

    fn setting(&mut self, id: ModelKey) -> &mut Setting {
        let at = match self.settings.iter().position(|setting| setting.id == id) {
            Some(at) => at,
            None => {
                self.settings.push(Setting { id, width: None, hidden: None });
                self.settings.len() - 1
            }
        };
        &mut self.settings[at]
    }

    /// The layout with the column `id` given `width`.
    pub(super) fn widened(&self, id: &ModelKey, width: Length) -> ColumnLayout {
        let mut layout = self.clone();
        layout.setting(id.clone()).width = Some(width);
        layout
    }

    /// The columns that show, in their order, each with the length the
    /// layout or the column gives it.
    pub(super) fn arrange(&self, columns: &[Meta]) -> Vec<Shown> {
        let mut order: Vec<usize> = Vec::with_capacity(columns.len());
        for id in &self.order {
            if let Some(at) = columns.iter().position(|column| column.id == *id)
                && !order.contains(&at)
            {
                order.push(at);
            }
        }
        let unnamed: Vec<usize> = (0..columns.len()).filter(|at| !order.contains(at)).collect();
        order.extend(unnamed);
        order
            .into_iter()
            .filter_map(|at| {
                let column = &columns[at];
                let setting = self.get(&column.id);
                let hidden = setting.and_then(|setting| setting.hidden).unwrap_or(column.hidden);
                (column.required || !hidden).then(|| Shown {
                    column: at,
                    width: setting.and_then(|setting| setting.width).unwrap_or(column.width),
                })
            })
            .collect()
    }
}

/// A column as `table_column` declared it, without its cell.
#[derive(Clone, Debug)]
pub(super) struct Meta {
    pub(super) id: ModelKey,
    pub(super) title: Text,
    pub(super) width: Length,
    pub(super) align: Align,
    pub(super) hidden: bool,
    pub(super) required: bool,
    /// Whether the menu of columns lists it under More.
    pub(super) rare: bool,
    /// The least it is wide, when it shares the room, before the columns
    /// that leave do.
    pub(super) least: f64,
    /// Its turn to leave a table that is too narrow, if it leaves.
    pub(super) leaves: Option<u32>,
    /// What a click on the header sorts by.
    pub(super) sort: Option<ElementKey>,
}

/// A column that shows: its place among those declared, and how wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shown {
    pub(super) column: usize,
    pub(super) width: Length,
}

/// The widths in logical pixels of columns of `lengths` in a row `room`
/// wide: a fixed column takes its width, and the columns that share take
/// what is left in proportion to their shares. A column that shrinks has
/// no content to shrink to here and takes one share.
pub(super) fn pixel_widths(lengths: &[Length], room: f64) -> Vec<f64> {
    let share_of = |length: &Length| match length {
        Length::Fixed(_) => 0,
        other => other.shares().unwrap_or(1),
    };
    let fixed: f64 = lengths
        .iter()
        .map(|length| match length {
            Length::Fixed(width) => *width,
            _ => 0.0,
        })
        .sum();
    // Summed as floats, as shares of u32::MAX would overflow integers.
    let shares: f64 = lengths.iter().map(|length| f64::from(share_of(length))).sum();
    let left = (room - fixed).max(0.0);
    // Where no column holds a share, the last column that is not fixed
    // takes what is left.
    let last = lengths.iter().rposition(|length| !matches!(length, Length::Fixed(_)));
    lengths
        .iter()
        .enumerate()
        .map(|(at, length)| match length {
            Length::Fixed(width) => *width,
            other if shares > 0.0 => left * f64::from(share_of(other)) / shares,
            _ if Some(at) == last => left,
            _ => 0.0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &'static str, hidden: bool, required: bool) -> Meta {
        Meta {
            id: ModelKey::new(id),
            title: Text::verbatim("title"),
            width: Length::Share(1),
            align: Align::Start,
            hidden,
            required,
            rare: false,
            least: 0.0,
            leaves: None,
            sort: None,
        }
    }

    fn shown(layout: &ColumnLayout, columns: &[Meta]) -> Vec<usize> {
        layout.arrange(columns).iter().map(|shown| shown.column).collect()
    }

    #[test]
    fn a_layout_that_says_nothing_keeps_the_columns_as_declared() {
        let columns = [meta("name", false, false), meta("size", false, false)];
        assert_eq!(shown(&ColumnLayout::new(), &columns), [0, 1]);
    }

    #[test]
    fn a_column_hidden_by_default_shows_when_the_layout_shows_it() {
        let columns = [meta("name", false, false), meta("owner", true, false)];
        assert_eq!(shown(&ColumnLayout::new(), &columns), [0]);
        assert_eq!(shown(&ColumnLayout::new().hidden("owner", false), &columns), [0, 1]);
    }

    #[test]
    fn a_required_column_shows_whatever_the_layout_says() {
        let columns = [meta("name", true, true), meta("size", false, false)];
        let layout = ColumnLayout::new().hidden("name", true).hidden("size", true);
        assert_eq!(shown(&layout, &columns), [0]);
    }

    #[test]
    fn ordering_columns_puts_those_named_first_and_the_rest_after_them() {
        let columns = [meta("a", false, false), meta("b", false, false), meta("c", false, false)];
        let layout = ColumnLayout::new().order(["c", "a"]);
        assert_eq!(shown(&layout, &columns), [2, 0, 1]);
        assert_eq!(layout.position(&"c"), Some(0));
        assert_eq!(layout.position(&"a"), Some(1));
        assert_eq!(layout.position(&"b"), None);
    }

    #[test]
    fn ordering_columns_keeps_the_widths_the_layout_gave() {
        let columns = [meta("a", false, false), meta("b", false, false)];
        let layout = ColumnLayout::new().width("b", Length::Fixed(90.0)).order(["b", "a"]);
        let arranged = layout.arrange(&columns);
        assert_eq!(arranged[0], Shown { column: 1, width: Length::Fixed(90.0) });
        assert_eq!(arranged[1].column, 0);
    }

    #[test]
    fn a_name_that_is_no_column_is_left_out() {
        let columns = [meta("a", false, false)];
        assert_eq!(shown(&ColumnLayout::new().order(["gone", "a"]), &columns), [0]);
    }

    #[test]
    fn a_layout_answers_for_the_columns_it_names() {
        let layout = ColumnLayout::new().width("a", Length::Fixed(10.0)).hidden("b", true);
        assert_eq!(layout.width_of(&"a"), Some(Length::Fixed(10.0)));
        assert_eq!(layout.width_of(&"b"), None);
        assert_eq!(layout.is_hidden(&"b"), Some(true));
        assert_eq!(layout.is_hidden(&"a"), None);
    }

    #[test]
    fn widths_kept_go_back_to_the_columns_of_those_names() {
        let columns = [meta("name", false, false), meta("size", false, false)];
        assert_eq!(ColumnLayout::new().kept(), None);
        let layout = ColumnLayout::new().width("size", Length::Fixed(90.0));
        let mut kept = layout.kept().expect("a width was given");
        assert_eq!(kept.columns.len(), 1, "only what was changed");
        assert_eq!(ColumnLayout::of_kept(&kept, &columns), layout);
        assert_eq!(ColumnLayout::of_kept(&kept, &columns[..1]), ColumnLayout::new());

        let width = |width| ColumnPlace { width: Some(width), hidden: None };
        kept.columns.insert("\"name\"".to_owned(), width(f64::NAN));
        kept.columns.insert("\"size\"".to_owned(), width(-1e30));
        let read = ColumnLayout::of_kept(&kept, &columns);
        assert_eq!(read, ColumnLayout::new().width("size", Length::Fixed(LEAST_WIDTH)));
        kept.columns.insert("\"size\"".to_owned(), width(1e30));
        let read = ColumnLayout::of_kept(&kept, &columns);
        assert_eq!(read, ColumnLayout::new().width("size", Length::Fixed(MOST_WIDTH)));
    }

    #[test]
    fn shares_split_what_fixed_columns_leave() {
        let lengths = [Length::Share(3), Length::Fixed(60.0), Length::Fill];
        assert_eq!(pixel_widths(&lengths, 380.0), [240.0, 60.0, 80.0]);
    }

    #[test]
    fn fixed_columns_wider_than_the_room_leave_nothing_to_the_shares() {
        let lengths = [Length::Fixed(300.0), Length::Fill];
        assert_eq!(pixel_widths(&lengths, 200.0), [300.0, 0.0]);
    }

    #[test]
    fn shares_as_large_as_a_number_goes_do_not_overflow() {
        let lengths = [Length::Share(u32::MAX), Length::Share(u32::MAX)];
        assert_eq!(pixel_widths(&lengths, 100.0), [50.0, 50.0]);
    }

    #[test]
    fn columns_of_no_share_leave_what_is_left_to_the_last_of_them() {
        let lengths = [Length::Share(0), Length::Fixed(40.0), Length::Share(0)];
        assert_eq!(pixel_widths(&lengths, 100.0), [0.0, 40.0, 60.0]);
    }

    #[test]
    fn a_column_that_shrinks_takes_one_share() {
        assert_eq!(pixel_widths(&[Length::Shrink, Length::Share(3)], 100.0), [25.0, 75.0]);
    }
}
