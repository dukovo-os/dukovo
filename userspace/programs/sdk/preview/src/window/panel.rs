// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the preview is shown with: a control for each thing, with a mark at
//! those that are not as usual.

use dukui::prelude::*;
use dukui::style::NamedColor;
use dukui::{Choices, CommandArg};
use dukui_host::shown::LONG_WORDS;

use super::Window;
use super::command::PreviewCommand;
use super::with::{ENGLISH, Extent, REGIONS, SCALES, TEXT_SIZES, With, WithCommand};
use super::words::{Look, said};
use crate::session::screen::Starts;

/// How wide each control is at least. It fills what its name leaves, and
/// where the names have no room beside that they stand above.
const CONTROL: f64 = 121.0;

impl<S: Starts + 'static> Window<S> {
    /// The pane "Shown with".
    pub(super) fn panel_pane(&self) -> Element<PreviewCommand> {
        let with = self.with.get();
        let count = with.changed();
        // Where there is no room for both, the words have a tooltip.
        let foot = row![
            link(WithCommand::BackToUsual).shrink_priority(1),
            spacer(),
            said(t!("with-changed", count = count), Look::Quiet),
        ];
        col![
            text(t!("preview-shown-with")).group_header(),
            scroll(self.controls(&with)).height(Length::Fill),
            foot.align(Align::Center),
        ]
        .spacing(Space::Related)
        .padding(Space::Margin)
    }

    /// The languages to choose from, `own` among them.
    fn languages_and(&self, own: &str) -> Vec<String> {
        let mut all = self.languages.clone();
        if !all.iter().any(|tag| tag == own) {
            // That of the long words stays the last.
            all.insert(all.len().saturating_sub(1), own.to_owned());
        }
        all
    }

    fn controls(&self, with: &With) -> Element<PreviewCommand> {
        let usual = With::default();
        let languages = choice(with.language.clone(), WithCommand::Language)
            .of(self.languages_and(&with.language))
            .label(|tag| language_name(tag))
            .combo();
        let percent = |size: &u32| format::percent(f64::from(*size) / 100.0);
        let sizes = choice(with.text, WithCommand::Text)
            .of(those_and(TEXT_SIZES, with.text))
            .label(percent)
            .combo();
        // That of this screen is what it is shown with until the person
        // chooses another, and to choose it is to go back to that.
        let here = self.stage.map_or(100, |stage| stage.scale());
        let other = |scale: &u32| *scale != here;
        let scales = choice(with.scale.filter(other), WithCommand::Scale)
            .of(those_and(SCALES, here).into_iter().map(|scale| Some(scale).filter(other)))
            .label(|scale| format::number(f64::from(scale.unwrap_or(here)) / 100.0))
            .combo();
        let regions = choice(with.region.clone(), WithCommand::Region)
            .of(REGIONS.map(str::to_owned))
            .label(|region| t!("with-region-name", region = region.as_str()))
            .combo();
        let own = self.session.screen().scene().and_then(|scene| scene.size);
        let sizes_of_window = choice(with.size, WithCommand::Size)
            .of(Extent::all().iter().copied())
            .label(move |extent| match (extent, own) {
                (Extent::Own, Some(own)) => {
                    t!("with-own-size", width = own.width, height = own.height)
                }
                _ => extent.label(),
            })
            .combo();
        form![
            marked(with.theme != usual.theme, listed(with.theme, WithCommand::Theme)),
            marked(with.text != usual.text, sizes),
            marked(with.language != usual.language, languages),
            marked(with.has_other_lines(), listed(with.lines(), WithCommand::Direction)),
            marked(with.size != usual.size, sizes_of_window),
            marked(with.scale.is_some(), scales),
            marked(with.motion != usual.motion, listed(with.motion, WithCommand::Motion)),
            marked(
                with.permissions != usual.permissions,
                listed(with.permissions, WithCommand::Permissions),
            ),
            marked(with.clock != usual.clock, listed(with.clock, WithCommand::Clock)),
            marked(with.region != usual.region, regions),
        ]
    }
}

/// The variants of `value`'s type, to choose one of.
fn listed<V>(value: V, make: fn(V) -> WithCommand) -> Element<PreviewCommand>
where
    V: CommandArg + dukui::Choices,
    WithCommand: SetsValue<V>,
{
    choice(value, make).combo().into_element()
}

/// `control`, with a mark if what it shows is not as usual.
fn marked(changed: bool, control: impl IntoElement<PreviewCommand>) -> Element<PreviewCommand> {
    let control = control.into_element().width(Length::Fill).min_width(CONTROL);
    if changed {
        control.marker(NamedColor::Blue).description(t!("with-is-changed"))
    } else {
        control
    }
}

/// `values`, with `own` where it belongs if it is none of them.
fn those_and<const N: usize>(values: [u32; N], own: u32) -> Vec<u32> {
    let mut all = values.to_vec();
    if let Err(place) = all.binary_search(&own) {
        all.insert(place, own);
    }
    all
}

/// The name of the language `tag` in the person's.
pub(super) fn language_name(tag: &str) -> Text {
    if tag == LONG_WORDS {
        return t!("with-long-words-name");
    }
    t!("with-language-name", language = tag)
}

/// What of `with` is said of it where there is no room for the panel:
/// "Dark, 100%, English".
pub(super) fn in_short(with: &With) -> Text {
    let text = format::percent(f64::from(with.text) / 100.0);
    t!(
        "with-in-short",
        theme = with.theme.label(),
        text = text,
        language = language_name(&with.language)
    )
}

/// The languages to choose from: English, those the app is translated
/// into, whose folders are `found`, and that of the long words.
pub(super) fn languages(found: impl IntoIterator<Item = String>) -> Vec<String> {
    /// More than an app is translated into.
    const LANGUAGES_MOST: usize = 200;
    let mut others: Vec<String> = found
        .into_iter()
        .filter(|tag| tag != ENGLISH && tag.len() <= 35)
        .filter(|tag| tag.chars().all(|one| one.is_ascii_alphanumeric() || one == '-'))
        .take(LANGUAGES_MOST)
        .collect();
    others.sort_unstable();
    others.dedup();
    let last = LONG_WORDS.to_owned();
    std::iter::once(ENGLISH.to_owned()).chain(others).chain([last]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_is_first_and_the_long_words_are_last_of_the_languages() {
        let found = ["de", "en-US", "ar", "not a language", "de"].map(str::to_owned);
        assert_eq!(languages(found), ["en-US", "ar", "de", LONG_WORDS]);
    }

    #[test]
    fn a_value_that_is_none_of_those_to_choose_from_is_among_them_in_its_place() {
        assert_eq!(those_and([100, 200], 150), [100, 150, 200]);
        assert_eq!(those_and([100, 200], 200), [100, 200]);
    }
}
