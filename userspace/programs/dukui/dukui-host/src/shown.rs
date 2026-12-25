// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a preview is shown with: each thing a person sets, or their machine
//! says, that an app is to live with.

use dukui_platform::{Look, Scheme, Size};
use serde::{Deserialize, Serialize};

/// The language that makes every message two letters in five longer, and
/// marks its letters, so that what will not fit in German is seen before
/// there is a translation.
pub const LONG_WORDS: &str = "en-XA";

/// The languages and regions of the usual look.
const ENGLISH: &str = "en-US";
const UNITED_STATES: &str = "US";

/// What the app may do that a person is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Allowed {
    /// The developer answers each question as it comes.
    #[default]
    AsAsked,
    /// Everything.
    Everything,
    /// Nothing, and the network neither.
    Nothing,
    /// The network alone is refused.
    NoNetwork,
}

/// What the app's clock says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Clock {
    /// The time it is.
    #[default]
    Now,
    /// This instant, in the form of RFC 3339, and on from there.
    From(String),
}

/// What a preview is shown with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    /// The theme.
    pub scheme: Scheme,
    /// The text size in percent.
    pub text: u32,
    /// The language, as a BCP 47 tag, or [`LONG_WORDS`].
    pub language: String,
    /// Whether lines run from right to left; with none, as the language is
    /// written.
    pub right_to_left: Option<bool>,
    /// The size of the app's first window in points; with none, as the app
    /// opens it.
    pub size: Option<Size>,
    /// Pixels to a point.
    pub scale: f64,
    /// Nothing moves or fades on the way.
    pub still: bool,
    /// What the app may do.
    pub allowed: Allowed,
    /// What its clock says.
    pub clock: Clock,
    /// Where the person is, as the two letters of ISO 3166: how numbers and
    /// dates are written, and what is measured in.
    pub region: String,
}

impl Default for Shown {
    fn default() -> Shown {
        Shown {
            scheme: Scheme::Dark,
            text: 100,
            language: ENGLISH.to_owned(),
            right_to_left: None,
            size: None,
            scale: 1.0,
            still: false,
            allowed: Allowed::AsAsked,
            clock: Clock::Now,
            region: UNITED_STATES.to_owned(),
        }
    }
}

impl Shown {
    /// The look the app is told, with the tokens of the built-in theme.
    #[must_use]
    pub fn look(&self) -> Look {
        use dukui_platform::{Measurement, Temperature};

        let language = self.language.split(['-', '_']).next().unwrap_or_default();
        let (measurement, temperature) = match self.region.as_str() {
            "US" => (Measurement::Us, Temperature::Fahrenheit),
            "GB" => (Measurement::Uk, Temperature::Celsius),
            _ => (Measurement::Metric, Temperature::Celsius),
        };
        Look {
            scheme: self.scheme,
            text_size: self.text,
            reduce_motion: self.still,
            languages: vec![self.language.clone()],
            formats: format!("{language}-{}{}", self.region, clock_and_week(&self.region)),
            measurement,
            temperature,
            ..Look::default()
        }
    }

    /// Whether the app has the network.
    #[must_use]
    pub fn online(&self) -> bool {
        !matches!(self.allowed, Allowed::Nothing | Allowed::NoNetwork)
    }
}

/// The extensions of the formats that say how many hours the clocks of
/// `region` have and the day its week begins on, as Dukovo's own settings
/// have them (`Formats` in `settings-file`), for the regions that the window
/// offers.
fn clock_and_week(region: &str) -> &'static str {
    match region {
        "US" | "IN" => "-u-hc-h12-fw-sun",
        "EG" => "-u-hc-h12-fw-sat",
        "BR" | "JP" => "-u-hc-h23-fw-sun",
        _ => "-u-hc-h23-fw-mon",
    }
}

#[cfg(test)]
mod tests {
    use dukui_platform::{Measurement, Temperature};

    use super::*;

    /// The formats of an American: a clock of 12 hours, and a week that
    /// begins on Sunday.
    const AMERICAN: &str = "en-US-u-hc-h12-fw-sun";

    #[test]
    fn the_usual_look_is_a_dark_american_one() {
        let look = Shown::default().look();
        assert_eq!((look.scheme, look.text_size), (Scheme::Dark, 100));
        assert_eq!((look.languages, look.formats.as_str()), (vec!["en-US".into()], AMERICAN));
        assert_eq!(look.measurement, Measurement::Us);
        assert!(look.tokens.is_empty() && !look.reduce_motion);
    }

    #[test]
    fn numbers_are_written_in_the_language_as_the_region_does() {
        let shown = Shown { language: "de-DE".into(), region: "CH".into(), ..Shown::default() };
        let look = shown.look();
        assert_eq!(look.formats, "de-CH-u-hc-h23-fw-mon");
        assert_eq!(
            (look.measurement, look.temperature),
            (Measurement::Metric, Temperature::Celsius)
        );
    }

    #[test]
    fn long_words_keep_the_numbers_of_english() {
        let shown = Shown { language: LONG_WORDS.into(), ..Shown::default() };
        assert_eq!(shown.look().formats, AMERICAN);
    }

    #[test]
    fn the_network_is_there_unless_it_is_refused() {
        for (allowed, online) in [
            (Allowed::AsAsked, true),
            (Allowed::Everything, true),
            (Allowed::Nothing, false),
            (Allowed::NoNetwork, false),
        ] {
            assert_eq!(Shown { allowed, ..Shown::default() }.online(), online, "{allowed:?}");
        }
    }

    #[test]
    fn what_an_older_window_does_not_say_is_as_usual() {
        let shown: Shown = serde_json::from_str(r#"{"text":200}"#).unwrap();
        assert_eq!(shown, Shown { text: 200, ..Shown::default() });
    }
}
