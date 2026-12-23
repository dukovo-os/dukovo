// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Switches panel's switches: each has the app show or run as if the
//! system were set another way, without changing the system (section 24.1
//! of the design). Each starts at the system's own setting, its option 0,
//! and goes back to it when the inspector closes.
//!
//! What a switch changes is in the host (`host/inspecting.rs`); this is
//! what each offers, and what it makes of the system's own answers.

use std::collections::BTreeMap;

use dukui_platform::Look;

use super::seen::message;
use crate::Text;
use crate::gates::{self, Version};
use crate::network::Network;
use crate::power::{Power, PowerSource};
use crate::style::Scheme;
use crate::system::{Feature, Idiom, SizeClass};
use crate::time::settings::locale_and_extensions;
use crate::window_tree::env::Direction;

/// One switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Switch {
    Scheme,
    WindowColor,
    TextSize,
    Direction,
    Languages,
    Motion,
    Transparency,
    SizeClass,
    Idiom,
    Saving,
    Network,
    Version,
    Display,
    Record,
    Feature(Feature),
}

/// The text sizes to try, in percent.
const TEXT_SIZES: [u32; 6] = [85, 100, 125, 150, 200, 300];

const SCHEMES: [(&str, Scheme); 3] =
    [("light", Scheme::Light), ("dark", Scheme::Dark), ("contrast", Scheme::HighContrast)];

/// The test languages, by their tags.
const LANGUAGES: [&str; 2] = ["en-XA", "ar-XB"];

const CLASSES: [(&str, SizeClass); 3] = [
    ("compact", SizeClass::Compact),
    ("regular", SizeClass::Regular),
    ("expanded", SizeClass::Expanded),
];

/// The networks to try, as the network service says them.
const NETWORKS: [&str; 6] =
    ["online", "online metered", "online constrained", "local", "portal", "offline"];

impl Switch {
    /// Every switch, in the order the panel shows them.
    pub(crate) fn all() -> Vec<Switch> {
        let mut all = vec![
            Switch::Scheme,
            Switch::WindowColor,
            Switch::TextSize,
            Switch::Direction,
            Switch::Languages,
            Switch::Motion,
            Switch::Transparency,
            Switch::SizeClass,
            Switch::Idiom,
            Switch::Saving,
            Switch::Network,
            Switch::Version,
            Switch::Display,
            Switch::Record,
        ];
        all.extend(Feature::ALL.map(Switch::Feature));
        all
    }

    pub(crate) fn label(self) -> Text {
        let name = match self {
            Switch::Scheme => "scheme",
            Switch::WindowColor => "window-color",
            Switch::TextSize => "text-size",
            Switch::Direction => "direction",
            Switch::Languages => "languages",
            Switch::Motion => "motion",
            Switch::Transparency => "transparency",
            Switch::SizeClass => "size-class",
            Switch::Idiom => "idiom",
            Switch::Saving => "saving",
            Switch::Network => "network",
            Switch::Version => "version",
            Switch::Display => "display",
            Switch::Record => "record",
            // A feature is a name in the app's code, in every language.
            Switch::Feature(feature) => {
                return message("switch-feature").arg("name", format!("{feature:?}"));
            }
        };
        message(&format!("switch-{name}"))
    }

    /// What it may be turned to besides the system's own setting, in the
    /// order of their numbers from 1.
    pub(crate) fn options(self) -> Vec<Text> {
        let named = |name: &str| message(&format!("option-{name}"));
        match self {
            Switch::Scheme => SCHEMES.map(|(name, _)| named(name)).to_vec(),
            Switch::WindowColor | Switch::Display | Switch::Record => Vec::new(),
            Switch::TextSize => {
                TEXT_SIZES.map(|percent| named("percent").arg("percent", percent)).to_vec()
            }
            Switch::Direction => vec![named("left-to-right"), named("right-to-left")],
            Switch::Languages => LANGUAGES.map(Text::verbatim).to_vec(),
            Switch::Motion | Switch::Transparency | Switch::Saving | Switch::Feature(_) => {
                vec![named("on"), named("off")]
            }
            Switch::SizeClass => CLASSES.map(|(name, _)| named(name)).to_vec(),
            Switch::Idiom => vec![named("desk"), named("couch")],
            Switch::Network => NETWORKS.map(|says| named(&says.replace(' ', "-"))).to_vec(),
            Switch::Version => {
                versions().iter().map(|version| Text::data(&version.to_string())).collect()
            }
        }
    }

    /// Why it cannot be turned, for one that cannot.
    pub(crate) fn unavailable(self) -> Option<Text> {
        match self {
            // The window server mixes the window color into the tokens it
            // gives, so the app has no others to show.
            Switch::WindowColor => Some(message("no-window-color")),
            Switch::Version if versions().is_empty() => Some(message("no-versions")),
            Switch::Display => Some(message("no-display")),
            Switch::Record => Some(message("no-record")),
            _ => None,
        }
    }
}

/// The older versions of DukUI whose apps behave otherwise: the one before
/// each change that waits for a rebuild.
fn versions() -> Vec<Version> {
    let mut versions: Vec<Version> = gates::ALL
        .iter()
        .filter_map(|switch| {
            let minor = switch.version.minor.checked_sub(1)?;
            Some(Version::new(switch.version.major, minor))
        })
        .collect();
    versions.sort_unstable();
    versions.dedup();
    versions
}

/// What the switches are turned to: those that are, by their options'
/// numbers from 1.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Switches(BTreeMap<Switch, u32>);

impl Switches {
    /// The option `switch` is turned to, or 0 for the system's setting.
    pub(crate) fn get(&self, switch: Switch) -> u32 {
        self.0.get(&switch).copied().unwrap_or_default()
    }

    /// Turns `switch` to `option`, if it has it.
    pub(crate) fn turn(&mut self, switch: Switch, option: u32) {
        if option == 0 {
            self.0.remove(&switch);
        } else if option as usize <= switch.options().len() {
            self.0.insert(switch, option);
        }
    }

    /// The place of `switch`'s option among those of
    /// [`Switch::options`], when it is turned.
    fn chosen(&self, switch: Switch) -> Option<usize> {
        self.0.get(&switch).map(|option| *option as usize - 1)
    }

    /// Whether `switch`, which goes on and off, is turned to one of them.
    fn on(&self, switch: Switch) -> Option<bool> {
        self.chosen(switch).map(|option| option == 0)
    }

    /// The look `real` with the switches turned.
    pub(crate) fn look(&self, real: &Look) -> Look {
        let mut look = real.clone();
        if let Some((_, scheme)) = self.chosen(Switch::Scheme).and_then(|at| SCHEMES.get(at))
            && *scheme != look.scheme
        {
            look.scheme = *scheme;
            // The tokens are of the scheme that shows: the built-in
            // theme's stand in for another's.
            look.tokens = Vec::new();
        }
        if let Some(size) = self.chosen(Switch::TextSize).and_then(|at| TEXT_SIZES.get(at)) {
            look.text_size = *size;
        }
        if let Some(tag) = self.chosen(Switch::Languages).and_then(|at| LANGUAGES.get(at)) {
            look.languages = vec![(*tag).to_owned()];
            // The clock and the week stay the person's.
            look.formats = format!("{tag}{}", locale_and_extensions(&look.formats).1);
        }
        look.reduce_motion = self.on(Switch::Motion).unwrap_or(look.reduce_motion);
        look.reduce_transparency =
            self.on(Switch::Transparency).unwrap_or(look.reduce_transparency);
        look
    }

    pub(crate) fn direction(&self) -> Option<Direction> {
        let at = self.chosen(Switch::Direction)?;
        [Direction::LeftToRight, Direction::RightToLeft].get(at).copied()
    }

    pub(crate) fn class(&self) -> Option<SizeClass> {
        let at = self.chosen(Switch::SizeClass)?;
        CLASSES.get(at).map(|(_, class)| *class)
    }

    pub(crate) fn idiom(&self) -> Option<Idiom> {
        [Idiom::Desk, Idiom::Couch].get(self.chosen(Switch::Idiom)?).copied()
    }

    /// The power `real` with the switches turned.
    pub(crate) fn power(&self, real: Power) -> Power {
        let on_battery = real.source() == PowerSource::Battery;
        self.on(Switch::Saving).map_or(real, |saving| real.powered(on_battery, saving))
    }

    /// The network `real` with the switches turned.
    pub(crate) fn network(&self, real: Network) -> Network {
        let chosen = self.chosen(Switch::Network).and_then(|at| NETWORKS.get(at));
        chosen.map_or(real, |says| Network::parse(says))
    }

    pub(crate) fn version(&self) -> Option<Version> {
        versions().get(self.chosen(Switch::Version)?).copied()
    }

    /// The features that are turned, with whether each is there.
    pub(crate) fn features(&self) -> impl Iterator<Item = (Feature, bool)> {
        self.0.iter().filter_map(|(switch, option)| match switch {
            Switch::Feature(feature) => Some((*feature, *option == 1)),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_that_is_not_turned_leaves_the_look_as_it_is() {
        let real = Look {
            tokens: vec![1],
            scheme: Scheme::Dark,
            text_size: 125,
            languages: vec!["de-DE".into()],
            formats: "de-DE-u-hc-h12".into(),
            reduce_motion: true,
            ..Look::default()
        };
        let mut switches = Switches::default();
        assert_eq!(switches.look(&real), real);
        switches.turn(Switch::Scheme, 2);
        assert_eq!(switches.look(&real), real, "the scheme that shows keeps its tokens");
        switches.turn(Switch::Scheme, 1);
        switches.turn(Switch::TextSize, 5);
        switches.turn(Switch::Languages, 2);
        switches.turn(Switch::Motion, 2);
        let look = switches.look(&real);
        assert_eq!((look.scheme, look.text_size, look.reduce_motion), (Scheme::Light, 200, false));
        assert_eq!(look.languages, ["ar-XB"]);
        assert_eq!(look.formats, "ar-XB-u-hc-h12", "the clock is the person's still");
        assert!(look.tokens.is_empty(), "the tokens were another scheme's");
        for switch in [Switch::Scheme, Switch::TextSize, Switch::Languages, Switch::Motion] {
            switches.turn(switch, 0);
        }
        assert_eq!(switches, Switches::default());
    }

    #[test]
    fn every_option_of_every_switch_turns_something() {
        let mut switches = Switches::default();
        for switch in Switch::all() {
            let options = switch.options();
            assert_eq!(options.is_empty(), switch.unavailable().is_some(), "{switch:?}");
            for option in 1..=u32::try_from(options.len()).unwrap() {
                switches.turn(switch, option);
                assert_eq!(switches.get(switch), option);
                let real = Look { text_size: 40, reduce_motion: option == 2, ..Look::default() };
                let turned = match switch {
                    Switch::Scheme => switches.look(&real).tokens.is_empty(),
                    Switch::TextSize => switches.look(&real).text_size != 40,
                    Switch::Motion => switches.look(&real).reduce_motion == (option == 1),
                    Switch::Transparency => {
                        switches.look(&real).reduce_transparency == (option == 1)
                    }
                    Switch::Languages => !switches.look(&real).languages.is_empty(),
                    Switch::Direction => switches.direction().is_some(),
                    Switch::SizeClass => switches.class().is_some(),
                    Switch::Idiom => switches.idiom().is_some(),
                    Switch::Saving => {
                        let real = Power::default().powered(true, option == 2);
                        switches.power(real) == real.powered(true, option == 1)
                    }
                    Switch::Network => {
                        let unlike = Network::parse(if option == 1 { "offline" } else { "online" });
                        switches.network(unlike) != unlike
                    }
                    Switch::Version => switches.version().is_some(),
                    Switch::Feature(feature) => {
                        switches.features().any(|told| told == (feature, option == 1))
                    }
                    Switch::WindowColor | Switch::Display | Switch::Record => false,
                };
                assert!(turned, "{switch:?} {option}");
            }
            switches.turn(switch, 99);
            assert_ne!(switches.get(switch), 99, "an option it does not have");
            switches.turn(switch, 0);
        }
        assert_eq!(switches, Switches::default());
    }
}
