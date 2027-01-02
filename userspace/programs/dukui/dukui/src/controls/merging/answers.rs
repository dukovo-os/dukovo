// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The row between the sides and the result: what the place that the person is
//! at can have, and what it has. It is put together from buttons and words, and
//! all of it follows from the draft.

use std::rc::Rc;

use super::words::{Names, place_in_words, rule_in_words};
use crate::command::{Commands, Uses};
use crate::element::{Element, IntoElement};
use crate::layout::{Align, Inset, Space, spacer};
use crate::merging::{Answer, Kind, MergeDraft, MergeEdit, Rule, Standing, Warning};
use crate::style::Ground;
use crate::{Text, button, col, first_fit, icon, link, row, text, wrap};

/// The room around what stands between the sides and the result.
pub(super) fn inset() -> Inset {
    Inset::vertical(Space::Related).horizontal(Space::Margin)
}

/// What makes an app's command of an edit.
pub(super) type Make<G> = Rc<dyn Fn(MergeEdit) -> G>;

/// The row for where the person is in `draft`.
pub(super) fn answers<C, G>(draft: &MergeDraft, names: &Names, make: &Make<G>) -> Element<C>
where
    C: Uses<G> + 'static,
    G: Commands,
{
    let way = Way { draft, names, make };
    let tools = match (draft.at(), draft.here()) {
        (_, Some(place)) if place.standing() == Standing::LookOver => {
            let rule = place.rule().unwrap_or(Rule::Neighbors);
            col![way.rule(place.region, rule), way.accept(place.region, rule)]
                .spacing(Space::Related)
                .into_element()
        }
        (_, Some(place)) => way.take(place.region),
        (Some(region), None) => way.settled(region),
        (None, None) => text(Text::message("dukui-merge-no-places")).muted().into_element(),
    };
    let warning = draft.here().and_then(|place| draft.warning(place.region));
    let warning = warning.map(|warning| match warning {
        Warning::MixedOperators { looser, tighter } => Text::message("dukui-merge-mixed-operators")
            .arg("looser", Text::data(looser))
            .arg("tighter", Text::data(tighter)),
    });
    let warning = warning.map_or_else(Element::empty, |words| {
        let sign = icon("dialog-warning", Text::message("dukui-merge-warning"));
        row![sign, text(words)].spacing(Space::Related).align(Align::Center)
    });
    col![tools, warning].spacing(Space::Related).padding(inset()).ground(Ground::Pane)
}

struct Way<'a, G> {
    draft: &'a MergeDraft,
    names: &'a Names,
    make: &'a Make<G>,
}

impl<G: Commands> Way<'_, G> {
    /// A button for `edit` with the words `words`, and the keys that do the same.
    fn press<C: Uses<G> + 'static>(
        &self,
        edit: MergeEdit,
        words: &Text,
        keys: Option<&str>,
        taken: bool,
    ) -> Element<C> {
        let keys_shown = keys.map_or_else(Element::empty, |keys| {
            text(Text::data(keys)).caption().muted().into_element()
        });
        let content = row![text(words.clone()).single_line(), keys_shown]
            .spacing(Space::Related)
            .align(Align::Center);
        let button = button((self.make)(edit)).content(content);
        let button = if taken { button.primary() } else { button };
        let named = match (taken, keys) {
            (true, _) => Text::message("dukui-merge-taken").arg("answer", words.clone()),
            (false, _) => words.clone(),
        };
        button.accessible_name(named)
    }

    /// "Take": the one, the other, both, neither.
    fn take<C: Uses<G> + 'static>(&self, region: usize) -> Element<C> {
        let has = self.draft.place_at(region).and_then(|place| place.answer().cloned());
        let option = |answer: Answer, words: Text, keys: &str| {
            let taken = has.as_ref() == Some(&answer);
            self.press(MergeEdit::answer(region, answer), &words, Some(keys), taken)
        };
        let both = Answer::Both { one_first: true };
        let buttons = || {
            let take = text(Text::message("dukui-merge-take")).subheading();
            vec![
                take.key("take"),
                option(Answer::One, self.names.one.clone(), "Ctrl+1").key("one"),
                option(Answer::Other, self.names.other.clone(), "Ctrl+2").key("other"),
                option(both.clone(), Text::message("dukui-merge-both"), "Ctrl+3").key("both"),
                option(Answer::Neither, Text::message("dukui-merge-neither"), "Ctrl+0")
                    .key("neither"),
            ]
        };
        self.with_before(buttons)
    }

    /// `tools`, each with a key, and at the end what opens the text from before.
    fn with_before<C: Uses<G> + 'static>(&self, tools: impl Fn() -> Vec<Element<C>>) -> Element<C> {
        let before = || {
            let shown = self.draft.shows_before();
            let words = Text::message(if shown {
                "dukui-merge-hide-before"
            } else {
                "dukui-merge-show-before"
            });
            self.press(MergeEdit::show_before(!shown), &words, None, false).key("before")
        };
        let mut wide = tools();
        wide.extend([spacer().key("room"), before()]);
        let mut narrow = tools();
        narrow.push(before());
        first_fit([
            row(wide).spacing(Space::Related).align(Align::Center).into_element(),
            wrap(narrow).spacing(Space::Related).line_spacing(Space::Related).into_element(),
        ])
    }

    /// The place and the rule that filled it in, in a sentence.
    fn rule<C: 'static>(&self, region: usize, rule: Rule) -> Element<C> {
        let place = self.draft.place_at(region);
        let count = self.draft.places().count();
        let stands = place.map_or_else(Element::empty, |place| {
            text(place_in_words(&place, count)).subheading().into_element()
        });
        col![stands, text(rule_in_words(rule))].spacing(Space::Tight)
    }

    /// What to do with what a rule filled in.
    fn accept<C: Uses<G> + 'static>(&self, region: usize, rule: Rule) -> Element<C> {
        let like_it = self
            .draft
            .places()
            .filter(|place| place.standing() == Standing::LookOver && place.rule() == Some(rule));
        let several = like_it.count() > 1;
        let press = |edit, message| self.press(edit, &Text::message(message), None, false);
        self.with_before(|| {
            let accept = button((self.make)(MergeEdit::accept(region)))
                .content(text(Text::message("dukui-merge-accept")).single_line())
                .primary()
                .accessible_name(Text::message("dukui-merge-accept"))
                .key("accept");
            let all = several.then(|| {
                press(MergeEdit::accept_all(rule), "dukui-merge-accept-all").key("accept all")
            });
            let own = press(MergeEdit::reopen(region), "dukui-merge-solve-it").key("solve");
            [accept].into_iter().chain(all).chain([own]).collect()
        })
    }

    /// What was settled without the person, with the way to change it.
    fn settled<C: Uses<G> + 'static>(&self, region: usize) -> Element<C> {
        let change = if offers_change(self.draft, region) {
            link((self.make)(MergeEdit::make_place(region)))
                .words(Text::message("dukui-merge-change-it"))
                .into_element()
        } else {
            Element::empty()
        };
        wrap![text(self.names.over(self.draft, region)), change].spacing(Space::Related)
    }
}

/// Whether a region's lines were settled without the person, who can make a
/// place of it.
pub(in crate::controls) fn offers_change(draft: &MergeDraft, region: usize) -> bool {
    match (draft.regions()[region].kind, draft.place_at(region)) {
        (Kind::Same, _) => false,
        (_, None) => true,
        (_, Some(place)) => place.rule().is_some() && place.standing() == Standing::Settled,
    }
}
