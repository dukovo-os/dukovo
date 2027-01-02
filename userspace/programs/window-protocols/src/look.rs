// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo_look_v1`: the person's look, which windowd tells every
//! program (ADR 1024, `protocols/dukovo-look-v1.xml`). What the table
//! of tokens holds is `dukui-tokens`' to say (dukovo-look(7)).

use wayland_backend::protocol::{AllowNull, ArgumentType, Interface, MessageDesc};

use crate::WL_OUTPUT;

/// How many bytes the file of tokens has at the most: the compact
/// form's limit.
pub const TOKENS_MOST: u32 = 64 * 1024;

/// How many bytes a string of an event has at the most, so that an
/// event fits the 4096 bytes a Wayland message may have.
pub const TEXT_MOST: usize = 1024;

/// The version that has the `subpixel` event.
pub const SUBPIXEL_SINCE: u32 = 2;

/// The version of the look global that tells how long things are to stay
/// and how the cursor moves.
pub const ACCESS_SINCE: u32 = 3;

/// The version that tells an app the person's keys for its commands.
pub const APP_KEYS_SINCE: u32 = 4;

const fn event(name: &'static str, signature: &'static [ArgumentType]) -> MessageDesc {
    MessageDesc {
        name,
        signature,
        since: 1,
        is_destructor: false,
        child_interface: None,
        arg_interfaces: &[],
    }
}

/// `dukovo_look_v1`: the global every program may bind.
pub static LOOK: Interface = Interface {
    name: "dukovo_look_v1",
    version: 4,
    requests: &[MessageDesc {
        name: "destroy",
        signature: &[],
        since: 1,
        is_destructor: true,
        child_interface: None,
        arg_interfaces: &[],
    }],
    events: &[
        event("tokens", &[ArgumentType::Fd, ArgumentType::Uint]),
        event("scheme", &[ArgumentType::Uint]),
        event(
            "window_color",
            &[ArgumentType::Str(AllowNull::No), ArgumentType::Uint, ArgumentType::Uint],
        ),
        event("text_size", &[ArgumentType::Uint]),
        event("reduce", &[ArgumentType::Uint]),
        event("renderer", &[ArgumentType::Uint]),
        event("desktop_style", &[ArgumentType::Str(AllowNull::No)]),
        event("languages", &[ArgumentType::Str(AllowNull::No)]),
        event("formats", &[ArgumentType::Str(AllowNull::No)]),
        event("units", &[ArgumentType::Uint, ArgumentType::Uint]),
        event("done", &[]),
        MessageDesc {
            name: "subpixel",
            signature: &[ArgumentType::Object(AllowNull::No), ArgumentType::Uint],
            since: SUBPIXEL_SINCE,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[&WL_OUTPUT],
        },
        MessageDesc {
            name: "reading_time",
            signature: &[ArgumentType::Uint],
            since: ACCESS_SINCE,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "cursor_movement",
            signature: &[ArgumentType::Uint],
            since: ACCESS_SINCE,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
        MessageDesc {
            name: "app_keys",
            signature: &[ArgumentType::Fd, ArgumentType::Uint],
            since: APP_KEYS_SINCE,
            is_destructor: false,
            child_interface: None,
            arg_interfaces: &[],
        },
    ],
    c_ptr: None,
};

/// The numbers of the look object's request and events.
pub mod object {
    /// The request `destroy`.
    pub const DESTROY: u16 = 0;
    /// The event `tokens`: the file, then its size.
    pub const TOKENS: u16 = 0;
    /// The event `scheme`: the scheme.
    pub const SCHEME: u16 = 1;
    /// The event `window_color`: name, rgb, intensity.
    pub const WINDOW_COLOR: u16 = 2;
    /// The event `text_size`: percent.
    pub const TEXT_SIZE: u16 = 3;
    /// The event `reduce`: bits.
    pub const REDUCE: u16 = 4;
    /// The event `renderer`: the renderer.
    pub const RENDERER: u16 = 5;
    /// The event `desktop_style`: the style's name.
    pub const DESKTOP_STYLE: u16 = 6;
    /// The event `languages`: tags separated by spaces.
    pub const LANGUAGES: u16 = 7;
    /// The event `formats`: a locale.
    pub const FORMATS: u16 = 8;
    /// The event `units`: measurement, temperature.
    pub const UNITS: u16 = 9;
    /// The event `done`.
    pub const DONE: u16 = 10;
    /// The event `subpixel`, of version 2: the output, then its order.
    pub const SUBPIXEL: u16 = 11;
    /// The event `reading_time`, of version 3: percent.
    pub const READING_TIME: u16 = 12;
    /// The event `cursor_movement`, of version 3: 1 for logical.
    pub const CURSOR_MOVEMENT: u16 = 13;
    /// The event `app_keys`, of version 4: the file, then its size.
    pub const APP_KEYS: u16 = 14;
}

/// The bits of the `reduce` event.
pub mod reduce {
    /// Nothing moves or fades on the way.
    pub const MOTION: u32 = 1;
    /// Translucent surfaces are solid.
    pub const TRANSPARENCY: u32 = 2;
}

/// Which of the desktop's schemes shows, as the `scheme` event says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    /// Light things on dark grounds.
    #[default]
    Dark = 0,
    /// Dark things on light grounds.
    Light = 1,
    /// Black and white, with lines that show.
    HighContrast = 2,
}

impl Scheme {
    /// The scheme `value` names. One this version does not name is one
    /// of a later version, which a program draws for as the dark
    /// scheme.
    pub const fn of(value: u32) -> Scheme {
        match value {
            1 => Scheme::Light,
            2 => Scheme::HighContrast,
            _ => Scheme::Dark,
        }
    }
}

/// How the window server draws frames, as the `renderer` event says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Renderer {
    /// Frames of glass.
    #[default]
    Glass = 0,
    /// Frames that are a tint.
    Basic = 1,
}

impl Renderer {
    /// The renderer `value` names; one this version does not name is
    /// drawn for as the basic look is.
    pub const fn of(value: u32) -> Renderer {
        match value {
            0 => Renderer::Glass,
            _ => Renderer::Basic,
        }
    }
}

/// How an output's pixels are striped, as the `subpixel` event says it
/// and `wl_output.subpixel` does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Subpixel {
    /// Not striped, or not known: text is drawn in gray.
    #[default]
    None = 0,
    /// Red, green and blue from left to right.
    HorizontalRgb = 1,
    /// Blue, green and red from left to right.
    HorizontalBgr = 2,
    /// Red, green and blue from top to bottom.
    VerticalRgb = 3,
    /// Blue, green and red from top to bottom.
    VerticalBgr = 4,
}

impl Subpixel {
    /// The order `value` names; one this version does not name is none,
    /// which draws gray text.
    pub const fn of(value: u32) -> Subpixel {
        match value {
            1 => Subpixel::HorizontalRgb,
            2 => Subpixel::HorizontalBgr,
            3 => Subpixel::VerticalRgb,
            4 => Subpixel::VerticalBgr,
            _ => Subpixel::None,
        }
    }
}

/// The system of measurement, as the `units` event says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Measurement {
    /// Meters, grams and liters.
    #[default]
    Metric = 0,
    /// The United States' customary units.
    Us = 1,
    /// Miles and pints with metric weights.
    Uk = 2,
}

impl Measurement {
    /// The system `value` names; one this version does not name is
    /// metric.
    pub const fn of(value: u32) -> Measurement {
        match value {
            1 => Measurement::Us,
            2 => Measurement::Uk,
            _ => Measurement::Metric,
        }
    }
}

/// The temperature scale, as the `units` event says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Temperature {
    /// Degrees Celsius.
    #[default]
    Celsius = 0,
    /// Degrees Fahrenheit.
    Fahrenheit = 1,
}

impl Temperature {
    /// The scale `value` names; one this version does not name is
    /// Celsius.
    pub const fn of(value: u32) -> Temperature {
        match value {
            1 => Temperature::Fahrenheit,
            _ => Temperature::Celsius,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml;

    const XML: &str = include_str!("../protocols/dukovo-look-v1.xml");

    #[test]
    fn the_tables_are_the_xml() {
        let entries = [
            ("scheme.dark", Scheme::Dark as u32),
            ("scheme.light", Scheme::Light as u32),
            ("scheme.high_contrast", Scheme::HighContrast as u32),
            ("reduce.motion", reduce::MOTION),
            ("reduce.transparency", reduce::TRANSPARENCY),
            ("renderer.glass", Renderer::Glass as u32),
            ("renderer.basic", Renderer::Basic as u32),
            ("measurement.metric", Measurement::Metric as u32),
            ("measurement.us", Measurement::Us as u32),
            ("measurement.uk", Measurement::Uk as u32),
            ("temperature.celsius", Temperature::Celsius as u32),
            ("temperature.fahrenheit", Temperature::Fahrenheit as u32),
            ("subpixel.none", Subpixel::None as u32),
            ("subpixel.horizontal_rgb", Subpixel::HorizontalRgb as u32),
            ("subpixel.horizontal_bgr", Subpixel::HorizontalBgr as u32),
            ("subpixel.vertical_rgb", Subpixel::VerticalRgb as u32),
            ("subpixel.vertical_bgr", Subpixel::VerticalBgr as u32),
        ];
        assert_eq!(vec![xml::written(&LOOK, &entries)], xml::read(XML));
    }

    #[test]
    fn the_numbers_are_the_messages_places() {
        assert_eq!(LOOK.requests[usize::from(object::DESTROY)].name, "destroy");
        let events = [
            (object::TOKENS, "tokens"),
            (object::SCHEME, "scheme"),
            (object::WINDOW_COLOR, "window_color"),
            (object::TEXT_SIZE, "text_size"),
            (object::REDUCE, "reduce"),
            (object::READING_TIME, "reading_time"),
            (object::CURSOR_MOVEMENT, "cursor_movement"),
            (object::RENDERER, "renderer"),
            (object::DESKTOP_STYLE, "desktop_style"),
            (object::LANGUAGES, "languages"),
            (object::FORMATS, "formats"),
            (object::UNITS, "units"),
            (object::DONE, "done"),
            (object::SUBPIXEL, "subpixel"),
            (object::APP_KEYS, "app_keys"),
        ];
        assert_eq!(LOOK.events.len(), events.len());
        for (number, name) in events {
            assert_eq!(LOOK.events[usize::from(number)].name, name);
        }
    }

    #[test]
    fn the_xml_says_how_large_the_tokens_may_be() {
        assert!(XML.contains(&format!("at most {TOKENS_MOST}")));
    }

    #[test]
    fn a_value_a_later_version_names_is_drawn_for_as_the_first_of_its_kind() {
        for scheme in [Scheme::Dark, Scheme::Light, Scheme::HighContrast] {
            assert_eq!(Scheme::of(scheme as u32), scheme);
        }
        assert_eq!(Scheme::of(3), Scheme::Dark);
        for measurement in [Measurement::Metric, Measurement::Us, Measurement::Uk] {
            assert_eq!(Measurement::of(measurement as u32), measurement);
        }
        assert_eq!(Measurement::of(3), Measurement::Metric);
        for order in [
            Subpixel::None,
            Subpixel::HorizontalRgb,
            Subpixel::HorizontalBgr,
            Subpixel::VerticalRgb,
            Subpixel::VerticalBgr,
        ] {
            assert_eq!(Subpixel::of(order as u32), order);
        }
        assert_eq!(Subpixel::of(5), Subpixel::None);
        assert_eq!(Temperature::of(1), Temperature::Fahrenheit);
        assert_eq!(Temperature::of(2), Temperature::Celsius);
        assert_eq!(
            (Renderer::of(0), Renderer::of(1), Renderer::of(2)),
            (Renderer::Glass, Renderer::Basic, Renderer::Basic)
        );
    }
}
