// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The code editor as the result of a merge: a bar over each stretch that a side
//! changed, which says how it came and offers to change it, and who each line
//! and each word is from.
//!
//! The editor stays one: [`merge_editor`](crate::merge_editor) gives it a
//! [`Merged`], and the rest of it asks here what to draw and what a press on a
//! bar does. A bar is no line of the text. The layouts leave room for it, so the
//! cursor, the search and the reader of the text know nothing of it.
//!
//! `paint` draws all of that.
//!
//! The person's letters are in the editor's text at once and in the draft only
//! with the next view. Until then the bars stand where they stood.

mod paint;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::CursorShape;
use dukui_render::geometry::{Point, Rect, Size, Vector};
use dukui_text::edit::Source;
use dukui_text::{Laid, TextStyle, Weight};

pub(super) use self::paint::paint_origin;
use super::gutter::{Beside, KIND};
use super::widget::EditorWidget;
use crate::Text;
use crate::access::{self, Action, Role};
use crate::controls::merging::link::{End, Link, Top};
use crate::controls::merging::words::Names;
use crate::controls::merging::{Sends, offers_change};
use crate::merging::{Kind, MergeDraft, MergeEdit, Origin, Standing};
use crate::widget::{AccessCx, EventCx, LayoutCx, PointerButton, PointerEvent, PointerPhase};

/// What a bar is higher than a line of the text.
const MORE: f64 = 6.0;

/// The room before a bar's words and after its link, and around the link.
const PAD: f64 = 10.0;

/// How wide the sign of who a line is from is.
pub(super) const SIGN: f64 = 10.0;

/// The bits of a part's key that say that it is a bar.
pub(super) const BAR: u64 = 3;

/// The merge whose result an editor edits.
#[derive(Clone)]
pub(in crate::controls) struct Merged {
    pub(in crate::controls) draft: MergeDraft,
    pub(in crate::controls) names: Names,
    pub(in crate::controls) sends: Sends,
    pub(in crate::controls) link: Link,
}

/// A bar over a region's lines.
#[derive(Clone, Copy, Debug)]
struct Over {
    region: usize,
    /// The line of the text that it stands over, or one past the last.
    line: usize,
    /// Where it begins in the text's heights, as of the last layout.
    top: f64,
}

/// What the editor keeps of a merge.
#[derive(Default)]
pub(super) struct Between {
    bars: Vec<Over>,
    /// The words of those in view, by their regions.
    words: HashMap<usize, Arc<Laid>>,
    high: f64,
    /// The words of the link in a bar, laid out.
    change: Option<Arc<Laid>>,
    /// The region that the next layout brings into view.
    goal: Option<usize>,
    /// How far the text was scrolled when the sides last showed the same lines.
    led: f64,
    /// The bar whose link the pointer is over.
    pointed: Option<usize>,
}

impl EditorWidget {
    fn merged(&self) -> Option<&Merged> {
        self.kind.code.as_ref()?.merged.as_ref()
    }

    /// Takes the merge that the app gave, which was `before`: the bars stand over
    /// its regions, and the cursor goes to the place that the person went to
    /// unless they are in it. Returns whether that is another one.
    pub(super) fn take_merged(&mut self, before: Option<&Merged>) -> bool {
        let Some(merged) = self.merged().cloned() else { return false };
        let draft = &merged.draft;
        if before.is_some_and(|before| before.draft.is(draft) && before.names == merged.names) {
            return false;
        }
        let changed = draft.regions().iter().enumerate();
        let changed = changed.filter(|(_, region)| region.kind != Kind::Same);
        self.between.bars = changed
            .map(|(region, _)| Over { region, line: self.line_over(draft, region), top: 0.0 })
            .collect();
        let went = before
            .is_none_or(|before| !before.draft.is_of(draft) || before.draft.at() != draft.at());
        if went && let Some(region) = draft.at() {
            let (bytes, head) = (draft.bytes(region), self.input.editing.selections()[0].head);
            if !(bytes.contains(&head) && self.focused) {
                self.between.goal = Some(region);
            }
        }
        true
    }

    /// The line that a region's bar stands over.
    fn line_over(&self, draft: &MergeDraft, region: usize) -> usize {
        let start = draft.bytes(region).start.min(self.work.len());
        let line = self.work.paragraph_index(start);
        // What was taken out at the end of the text has no line under it.
        let past = draft.bytes(region).is_empty()
            && start == self.work.len()
            && start > self.work.paragraph(start).start;
        line + usize::from(past)
    }

    /// Leaves room for the bars, before the text is laid out.
    pub(super) fn leave_room(&mut self, cx: &LayoutCx<'_>) {
        if self.merged().is_none() {
            return;
        }
        self.between.high = (self.input.line_height() + MORE).ceil();
        let words = cx.words(&Text::message("dukui-merge-change-it"));
        self.between.change = Some(cx.line(&words, &TextStyle::caption(), None));
        let lines = self.between.bars.iter().map(|bar| bar.line).collect();
        self.input.leave_room(lines, self.between.high);
    }

    /// Finds where the bars are once the text is laid out, and brings the place
    /// that the person went to into view.
    pub(super) fn find_bars(&mut self, cx: &LayoutCx<'_>) {
        let Some(merged) = self.merged().cloned() else { return };
        self.place_bars();
        if let Some(region) = self.between.goal.take() {
            let bytes = merged.draft.bytes(region);
            let start = bytes.start.min(self.work.len());
            self.input.choose(&(start..start), &self.work);
            self.open_at_cursor();
            self.place_bars();
            let first = self.line_over(&merged.draft, region);
            let last = self.work.paragraph_index(bytes.end.min(self.work.len()));
            let top = self.input.top_of(&self.work, first) - self.between.high;
            let bottom = self.input.top_of(&self.work, last.max(first + 1));
            let (scroll, tall) = (self.input.scroll(), self.input.view().height());
            let around = (2.0 * self.input.line_height()).min(tall / 4.0);
            let to = if top - around < scroll.y || bottom - top + 2.0 * around > tall {
                top - around
            } else if bottom + around > scroll.y + tall {
                bottom + around - tall
            } else {
                scroll.y
            };
            self.input.scroll_to(&self.work, Vector::new(scroll.x, to));
            self.place_bars();
        }
        self.between.led = self.input.scroll().y;
        let laid = self.bars_in_view().map(|(region, bar)| {
            let words = cx.words(&merged.names.over(&merged.draft, region));
            let style = TextStyle::caption();
            let style =
                if needs(&merged.draft, region) { style.weight(Weight::Semibold) } else { style };
            let room = self.words_in(&merged.draft, region, bar).width().max(0.0);
            (region, cx.line(&words, &style, Some(room)))
        });
        self.between.words = laid.collect();
    }

    fn place_bars(&mut self) {
        let high = self.between.high;
        let tops = self.input.tops_of(&self.work, self.between.bars.iter().map(|bar| bar.line));
        // Those over one line stand one under the other.
        let over_one_line = self.between.bars.chunk_by_mut(|one, next| one.line == next.line);
        let mut from = 0;
        for bars in over_one_line {
            let (count, under) = (bars.len(), tops[from]);
            for (at, bar) in bars.iter_mut().enumerate() {
                bar.top = under - (count - at) as f64 * high;
            }
            from += count;
        }
    }

    /// The bars in view, each where it is in the control.
    fn bars_in_view(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let (view, scroll) = (self.input.view(), self.input.scroll().y);
        let (edge, high) = (self.edge(), self.between.high);
        let first = self.between.bars.partition_point(|bar| bar.top + high <= scroll);
        let width = self.size.width - self.bar_room() - 2.0 * edge;
        self.between.bars[first..]
            .iter()
            .take_while(move |bar| bar.top < scroll + view.height())
            .map(move |bar| {
                let at = Point::new(edge, view.top() + bar.top - scroll);
                (bar.region, Rect::new(at, Size::new(width, high)))
            })
    }

    /// Where the words of a region's bar are, which is at `bar`.
    fn words_in(&self, draft: &MergeDraft, region: usize, bar: Rect) -> Rect {
        let change = offers_change(draft, region).then(|| self.change_at(bar));
        let right = change.map_or(bar.right() - PAD, |change| change.left());
        let left = bar.left() + PAD;
        Rect::new(Point::new(left, bar.top()), Size::new(right - left, bar.height()))
    }

    /// Where the link of a bar at `bar` is.
    fn change_at(&self, bar: Rect) -> Rect {
        let wide = self.between.change.as_ref().map_or(0.0, |words| words.size().width) + 2.0 * PAD;
        Rect::new(Point::new(bar.right() - wide, bar.top()), Size::new(wide, bar.height()))
    }

    /// Who the line `range` of the text is from.
    pub(super) fn origin_of(&self, range: &std::ops::Range<usize>) -> Option<Origin> {
        self.merged()?.draft.line_in(self.work.paragraph(range.start)).origin
    }

    /// Whether lines have a sign of who they are from.
    pub(super) fn has_origins(&self) -> bool {
        self.merged().is_some()
    }

    /// The bar at `at`, a point of the control, and whether its link is there.
    fn bar_at(&self, at: Point) -> Option<(usize, bool)> {
        if !self.input.view().contains(Point::new(self.input.view().left(), at.y)) {
            return None;
        }
        let (region, bar) = self.bars_in_view().find(|(_, bar)| bar.contains(at))?;
        let draft = &self.merged()?.draft;
        Some((region, offers_change(draft, region) && self.change_at(bar).contains(at)))
    }

    /// What a press on a bar and a move over one do. Returns whether the pointer
    /// is at a bar.
    pub(super) fn point_between(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> bool {
        if self.merged().is_none() || self.input.dragging() {
            return false;
        }
        let on = self.bar_at(pointer.position());
        let pointed = on.filter(|(_, link)| *link).map(|(region, _)| region);
        match pointer.phase() {
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {
                let Some((region, link)) = on else { return false };
                self.press_bar(cx, region, link);
                true
            }
            PointerPhase::Move | PointerPhase::Leave => {
                if pointed != self.between.pointed {
                    self.between.pointed = pointed;
                    cx.repaint();
                }
                if on.is_none() || pointer.phase() == PointerPhase::Leave {
                    return false;
                }
                let over = pointed.is_some();
                cx.set_cursor(if over { CursorShape::Pointer } else { CursorShape::Default });
                true
            }
            _ => false,
        }
    }

    /// Goes to a bar's region, or with `change` makes it a place of the
    /// person's.
    pub(super) fn press_bar(&mut self, cx: &mut EventCx<'_>, region: usize, change: bool) {
        let Some(merged) = self.merged() else { return };
        let edit = if change && offers_change(&merged.draft, region) {
            MergeEdit::make_place(region)
        } else {
            MergeEdit::go_to(region)
        };
        cx.send((merged.sends)(edit));
    }

    /// Tells the draft which place the person went to with the cursor.
    pub(super) fn went_to(&self, cx: &mut EventCx<'_>) {
        let Some(merged) = self.merged() else { return };
        // Letters that the draft does not have yet move its regions.
        if !self.own.is_empty() {
            return;
        }
        let draft = &merged.draft;
        let region = draft.region_at(self.input.editing.selections()[0].head);
        if draft.at() != Some(region) && draft.regions()[region].kind != Kind::Same {
            cx.send((merged.sends)(MergeEdit::go_to(region)));
        }
    }

    /// Has the sides show the lines that the person scrolled to.
    pub(super) fn lead_sides(&mut self) {
        let scroll = self.input.scroll().y;
        let Some(merged) = self.merged() else { return };
        if scroll == self.between.led {
            return;
        }
        let top = self.input.lines_in_view().next().map(|line| {
            let region = merged.draft.region_at(line.range.start);
            let first = self.line_over(&merged.draft, region);
            let out = (self.input.view().top() - line.top) / line.height.max(1.0);
            Top { region, lines: line.number as f64 - first as f64 + out.clamp(0.0, 1.0) }
        });
        if let Some(top) = top {
            merged.link.lead(End::Result, top);
        }
        self.between.led = scroll;
    }

    /// When the text is to follow the sides, if it is.
    pub(super) fn follows_sides(&self) -> Option<Duration> {
        let leads = self.merged().is_some_and(|merged| merged.link.leads(End::Result));
        leads.then_some(Duration::ZERO)
    }

    /// Scrolls to the lines that the sides show. Returns whether it was to.
    pub(super) fn follow_sides(&mut self) -> bool {
        let Some(merged) = self.merged() else { return false };
        let Some(top) = merged.link.follow(End::Result) else { return false };
        let bytes = merged.draft.bytes(top.region.min(merged.draft.regions().len() - 1));
        let first = self.work.paragraph_index(bytes.start.min(self.work.len()));
        let last = self.work.paragraph_index(bytes.end.min(self.work.len()));
        // A region that is shorter here stays until the sides are past it.
        let into = top.lines.clamp(0.0, last.saturating_sub(first) as f64);
        let line = first + into.floor() as usize;
        let mut y = self.input.top_of(&self.work, line) + into.fract() * self.input.line_height();
        if into == 0.0 && self.between.bars.iter().any(|bar| bar.region == top.region) {
            y -= self.between.high;
        }
        let across = self.input.scroll().x;
        self.input.scroll_to(&self.work, Vector::new(across, y));
        self.between.led = self.input.scroll().y;
        true
    }

    /// Gives the reader a part for each bar in view.
    pub(super) fn describe_bars(&self, cx: &AccessCx, node: &mut access::Node) {
        let Some(merged) = self.merged() else { return };
        let corner = cx.bounds().origin;
        for (region, bar) in self.bars_in_view() {
            let at = Point::new(corner.x + bar.left(), corner.y + bar.top());
            let words = merged.names.over(&merged.draft, region);
            let mut part = access::Node::default();
            part.set_in_line();
            part.set_role(Role::Button);
            if offers_change(&merged.draft, region) {
                part.set_name(Text::message("dukui-merge-bar-change").arg("words", words));
            } else {
                part.set_name(words);
            }
            part.add_action(Action::Default);
            node.add_part(BAR << KIND | region as u64, Rect::new(at, bar.size), part);
        }
    }

    /// What the reader's part `key` is, where it is a bar.
    pub(super) fn bar_of(&self, key: u64) -> Option<Beside> {
        let region = usize::try_from(key & ((1 << KIND) - 1)).ok()?;
        let count = self.merged()?.draft.regions().len();
        (key >> KIND == BAR && region < count).then_some(Beside::Bar(region))
    }
}

/// Whether a region is a place that needs the person.
fn needs(draft: &MergeDraft, region: usize) -> bool {
    draft.place_at(region).is_some_and(|place| place.standing() == Standing::Open)
}
