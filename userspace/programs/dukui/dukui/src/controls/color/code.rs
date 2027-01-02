// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The code of a color as the chooser's box writes and reads it. It reads
//! what [`Color::parse`] does, a code with no `#` before it and CSS's names
//! too: a person types or pastes those, while a value that crosses to a
//! script or a client keeps to the forms every language reads.

use dukui_render::color::Color;

/// The longest text that is read as a color, in bytes: every form is
/// shorter, and what is pasted may be anything.
pub(super) const LONGEST: usize = 100;

/// `color` as the box shows it: `#5C8FCB`, with two more digits for one that
/// lets something through, and in the words of CSS where it is no sRGB color
/// of eight bits a channel.
pub(super) fn write(color: Color) -> String {
    let written = color.to_string();
    if written.starts_with('#') { written.to_uppercase() } else { written }
}

/// The color that `text` names, if it names one.
pub(super) fn read(text: &str) -> Option<Color> {
    let text = text.trim();
    if text.len() > LONGEST {
        return None;
    }
    // `rgb(92, 143, 203)` is how code from before CSS Color 4 has it.
    let small = text.to_ascii_lowercase().replace(',', " ");
    let bare = !small.is_empty() && small.bytes().all(|byte| byte.is_ascii_hexdigit());
    named(&small)
        .or_else(|| Color::parse(&small).ok())
        .or_else(|| bare.then(|| Color::parse(&format!("#{small}")).ok()).flatten())
}

fn named(name: &str) -> Option<Color> {
    if name == "transparent" {
        return Some(Color::rgb8(0, 0, 0).with_alpha(0.0));
    }
    let at = NAMES.binary_search_by_key(&name, |(known, _)| known).ok()?;
    let [_, red, green, blue] = NAMES[at].1.to_be_bytes();
    Some(Color::rgb8(red, green, blue))
}

/// The named colors of CSS Color 4 (section 6.1), by name.
const NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xF0F8FF),
    ("antiquewhite", 0xFAEBD7),
    ("aqua", 0x00FFFF),
    ("aquamarine", 0x7FFFD4),
    ("azure", 0xF0FFFF),
    ("beige", 0xF5F5DC),
    ("bisque", 0xFFE4C4),
    ("black", 0x000000),
    ("blanchedalmond", 0xFFEBCD),
    ("blue", 0x0000FF),
    ("blueviolet", 0x8A2BE2),
    ("brown", 0xA52A2A),
    ("burlywood", 0xDEB887),
    ("cadetblue", 0x5F9EA0),
    ("chartreuse", 0x7FFF00),
    ("chocolate", 0xD2691E),
    ("coral", 0xFF7F50),
    ("cornflowerblue", 0x6495ED),
    ("cornsilk", 0xFFF8DC),
    ("crimson", 0xDC143C),
    ("cyan", 0x00FFFF),
    ("darkblue", 0x00008B),
    ("darkcyan", 0x008B8B),
    ("darkgoldenrod", 0xB8860B),
    ("darkgray", 0xA9A9A9),
    ("darkgreen", 0x006400),
    ("darkgrey", 0xA9A9A9),
    ("darkkhaki", 0xBDB76B),
    ("darkmagenta", 0x8B008B),
    ("darkolivegreen", 0x556B2F),
    ("darkorange", 0xFF8C00),
    ("darkorchid", 0x9932CC),
    ("darkred", 0x8B0000),
    ("darksalmon", 0xE9967A),
    ("darkseagreen", 0x8FBC8F),
    ("darkslateblue", 0x483D8B),
    ("darkslategray", 0x2F4F4F),
    ("darkslategrey", 0x2F4F4F),
    ("darkturquoise", 0x00CED1),
    ("darkviolet", 0x9400D3),
    ("deeppink", 0xFF1493),
    ("deepskyblue", 0x00BFFF),
    ("dimgray", 0x696969),
    ("dimgrey", 0x696969),
    ("dodgerblue", 0x1E90FF),
    ("firebrick", 0xB22222),
    ("floralwhite", 0xFFFAF0),
    ("forestgreen", 0x228B22),
    ("fuchsia", 0xFF00FF),
    ("gainsboro", 0xDCDCDC),
    ("ghostwhite", 0xF8F8FF),
    ("gold", 0xFFD700),
    ("goldenrod", 0xDAA520),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("greenyellow", 0xADFF2F),
    ("grey", 0x808080),
    ("honeydew", 0xF0FFF0),
    ("hotpink", 0xFF69B4),
    ("indianred", 0xCD5C5C),
    ("indigo", 0x4B0082),
    ("ivory", 0xFFFFF0),
    ("khaki", 0xF0E68C),
    ("lavender", 0xE6E6FA),
    ("lavenderblush", 0xFFF0F5),
    ("lawngreen", 0x7CFC00),
    ("lemonchiffon", 0xFFFACD),
    ("lightblue", 0xADD8E6),
    ("lightcoral", 0xF08080),
    ("lightcyan", 0xE0FFFF),
    ("lightgoldenrodyellow", 0xFAFAD2),
    ("lightgray", 0xD3D3D3),
    ("lightgreen", 0x90EE90),
    ("lightgrey", 0xD3D3D3),
    ("lightpink", 0xFFB6C1),
    ("lightsalmon", 0xFFA07A),
    ("lightseagreen", 0x20B2AA),
    ("lightskyblue", 0x87CEFA),
    ("lightslategray", 0x778899),
    ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xB0C4DE),
    ("lightyellow", 0xFFFFE0),
    ("lime", 0x00FF00),
    ("limegreen", 0x32CD32),
    ("linen", 0xFAF0E6),
    ("magenta", 0xFF00FF),
    ("maroon", 0x800000),
    ("mediumaquamarine", 0x66CDAA),
    ("mediumblue", 0x0000CD),
    ("mediumorchid", 0xBA55D3),
    ("mediumpurple", 0x9370DB),
    ("mediumseagreen", 0x3CB371),
    ("mediumslateblue", 0x7B68EE),
    ("mediumspringgreen", 0x00FA9A),
    ("mediumturquoise", 0x48D1CC),
    ("mediumvioletred", 0xC71585),
    ("midnightblue", 0x191970),
    ("mintcream", 0xF5FFFA),
    ("mistyrose", 0xFFE4E1),
    ("moccasin", 0xFFE4B5),
    ("navajowhite", 0xFFDEAD),
    ("navy", 0x000080),
    ("oldlace", 0xFDF5E6),
    ("olive", 0x808000),
    ("olivedrab", 0x6B8E23),
    ("orange", 0xFFA500),
    ("orangered", 0xFF4500),
    ("orchid", 0xDA70D6),
    ("palegoldenrod", 0xEEE8AA),
    ("palegreen", 0x98FB98),
    ("paleturquoise", 0xAFEEEE),
    ("palevioletred", 0xDB7093),
    ("papayawhip", 0xFFEFD5),
    ("peachpuff", 0xFFDAB9),
    ("peru", 0xCD853F),
    ("pink", 0xFFC0CB),
    ("plum", 0xDDA0DD),
    ("powderblue", 0xB0E0E6),
    ("purple", 0x800080),
    ("rebeccapurple", 0x663399),
    ("red", 0xFF0000),
    ("rosybrown", 0xBC8F8F),
    ("royalblue", 0x4169E1),
    ("saddlebrown", 0x8B4513),
    ("salmon", 0xFA8072),
    ("sandybrown", 0xF4A460),
    ("seagreen", 0x2E8B57),
    ("seashell", 0xFFF5EE),
    ("sienna", 0xA0522D),
    ("silver", 0xC0C0C0),
    ("skyblue", 0x87CEEB),
    ("slateblue", 0x6A5ACD),
    ("slategray", 0x708090),
    ("slategrey", 0x708090),
    ("snow", 0xFFFAFA),
    ("springgreen", 0x00FF7F),
    ("steelblue", 0x4682B4),
    ("tan", 0xD2B48C),
    ("teal", 0x008080),
    ("thistle", 0xD8BFD8),
    ("tomato", 0xFF6347),
    ("turquoise", 0x40E0D0),
    ("violet", 0xEE82EE),
    ("wheat", 0xF5DEB3),
    ("white", 0xFFFFFF),
    ("whitesmoke", 0xF5F5F5),
    ("yellow", 0xFFFF00),
    ("yellowgreen", 0x9ACD32),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_reads_codes_functions_and_the_names_of_css() {
        let blue = Color::rgb8(0x5C, 0x8F, 0xCB);
        for text in ["#5C8FCB", "5c8fcb", " #5c8fcb ", "rgb(92 143 203)", "RGB(92, 143, 203)"] {
            assert_eq!(read(text), Some(blue), "{text}");
        }
        assert_eq!(read("#abc"), Some(Color::rgb8(0xAA, 0xBB, 0xCC)));
        assert_eq!(read("Tomato"), Some(Color::rgb8(0xFF, 0x63, 0x47)));
        assert_eq!(read("rebeccapurple"), Some(Color::rgb8(0x66, 0x33, 0x99)));
        assert_eq!(read("transparent").map(Color::alpha), Some(0.0));
        for text in ["", "#", "#12", "blu", "hsl(1 2 3)", "rgb(1 2)", &"f".repeat(4000)] {
            assert_eq!(read(text), None, "{text:.20}");
        }
    }

    #[test]
    fn every_name_is_found() {
        assert!(NAMES.is_sorted_by_key(|(name, _)| name));
        assert!(NAMES.iter().all(|(name, _)| read(name).is_some()));
    }

    #[test]
    fn a_color_is_written_as_the_box_reads_it() {
        let blue = Color::rgb8(0x5C, 0x8F, 0xCB);
        assert_eq!(write(blue), "#5C8FCB");
        for color in [blue, blue.with_alpha(0.5), Color::display_p3(1.0, 0.25, 0.1)] {
            assert_eq!(read(&write(color)).map(write), Some(write(color)));
        }
    }
}
