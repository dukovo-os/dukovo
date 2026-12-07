// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! BIOS GRUB's menus in the boot manager's colors (ADRs 0402 and 0964):
//! a GRUB theme that takes the colors the boot manager's menu draws with
//! (`radix_look::color`), so that a BIOS start looks like a UEFI one from
//! the menu to the installer's last page, and an installed system's start
//! menu looks like the stick's. GRUB draws no smooth letters, so the
//! console's Spleen font stays, and the layout is in its cells.
//!
//! `ob image` writes it into `boot/grub/theme` of the stick and the ISO,
//! and the boot archive carries it in each slot's `boot/grub/theme`, beside
//! GRUB's images and the installed menu, for an installed system's start
//! menu ([`Place`]):
//!
//! - `theme.txt`, the layout: the mark, "Dukovo" under it, the release
//!   under that, the entries with the chosen one on a box, the keys'
//!   hints, how long until the chosen entry starts, and GRUB's own credit.
//! - `spleen-24.pf2` and `spleen-32.pf2`, the console's Spleen fonts in
//!   GRUB's font format, made here from the same PSF files the console
//!   draws with (the GRUB built for the images has no `grub-mkfont`).
//! - `mark.png`, the mark 44 pixels high: the boot manager's own mask
//!   ([`radix_look::mark`]), white with its alpha.
//! - The chosen entry's pictures, PNG files made here, with colors from
//!   [`radix_look::color::blend`], so that they are the boot manager's
//!   exactly: the fill and the border laid over the ground.
//!
//! The menu is laid out in the cells of the 12x24 font, as the design's
//! is in a terminal's, and centered across the screen. The serial port
//! keeps GRUB's plain menu.

use std::fmt::Write as _;
use std::path::Path;

use radix_fbcon::{Font, builtin_font};
use radix_look::color::{self, Rgb};

use crate::{Context, Result};

/// A cell of the menu's font, in pixels.
const CELL: (u32, u32) = (12, 24);

/// The menu's width in cells, as the design has it.
const MENU_CELLS: u32 = 54;

/// The mark's width and height in pixels, as the boot manager's menu has
/// it at scale 1: 44 high, and three quarters of that wide, rounded up.
const MARK: (u32, u32) = (33, 44);

/// `rgb` as GRUB reads a color.
fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Which menu a theme is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The install stick's and the ISO's menu.
    Stick,
    /// An installed system's start menu, from its slot (ADR 0505).
    Installed,
}

/// How many entries an installed system's menu is tall: its most,
/// Dukovo, the version without its update during a try, the previous
/// version, Windows, startup trouble, Troubleshooting, Rescue and the
/// firmware's settings. A menu of fewer leaves its foot empty.
pub const INSTALLED_ENTRIES: usize = 8;

/// The fonts written, from the console's: (file, built-in font, the name
/// GRUB knows it by).
const FONTS: [(&str, &str, &str); 2] = [
    ("spleen-24.pf2", "12x24", "Spleen Regular 24"),
    ("spleen-32.pf2", "16x32", "Spleen Regular 32"),
];

/// Writes the theme into `dir`, for a menu of `entries` entries at
/// `place`, of `version`. Gives the files' names.
///
/// # Errors
///
/// If `dir` cannot be written.
pub fn write(dir: &Path, version: &str, entries: usize, place: Place) -> Result<Vec<String>> {
    crate::process::create_dir(dir)?;
    let mut names = Vec::new();
    let mut put = |name: &str, bytes: &[u8]| {
        let path = dir.join(name);
        names.push(name.to_string());
        std::fs::write(&path, bytes).context(|| format!("writing {}", path.display()))
    };
    put("theme.txt", theme(version, entries, place).as_bytes())?;
    for (file, builtin, name) in FONTS {
        let font = builtin_font(builtin).expect("the console's fonts are built in");
        put(file, &pf2(&font, name))?;
    }
    put("mark.png", &mark().png())?;
    for (name, picture) in chosen_entry() {
        put(name, &picture.png())?;
    }
    Ok(names)
}

/// `theme.txt`: where each part of the menu goes, in pixels from the
/// screen's top and its middle.
fn theme(version: &str, entries: usize, place: Place) -> String {
    let (cw, ch) = CELL;
    let entries = u32::try_from(entries).unwrap_or(u32::MAX).max(1);
    // The design's rows, counted from a tenth of the way down: the mark,
    // the name three rows under its top, the release two under that, the
    // entries two under the release, then the hints a row under the last
    // entry, the countdown, and GRUB's credit two rows from the bottom.
    let row = |n: u32| format!("10%+{}", n * ch);
    let hints = 7 + entries + 1;
    let (menu, release) = match place {
        Place::Stick => ("on the install stick", format!("Dukovo {version} · installer on USB")),
        Place::Installed => {
            ("of an installed system, from its slot", format!("Dukovo {version} · start menu"))
        }
    };
    let mut text = String::new();
    let _ = write!(
        text,
        "\
# Dukovo's boot menu {menu}, in the boot manager's colors
# (ADRs 0402 and 0964). `ob image` writes this file, and the fonts and
# pictures beside it (tools/xtask/src/grub_theme.rs).

title-text: \"\"
desktop-color: \"{ground}\"
terminal-font: \"{font}\"
terminal-left: \"0\"
terminal-top: \"0\"
terminal-width: \"100%\"
terminal-height: \"100%\"

+ image {{
    file = \"mark.png\"
    left = 50%-{mark_left}
    top = {mark_top}
    width = {mark_width}
    height = {mark_height}
}}

+ label {{
    left = 0
    top = {name_top}
    width = 100%
    height = 32
    align = \"center\"
    font = \"{title_font}\"
    color = \"{text_color}\"
    text = \"Dukovo\"
}}

+ label {{
    left = 0
    top = {release_top}
    width = 100%
    height = {ch}
    align = \"center\"
    font = \"{font}\"
    color = \"{quiet}\"
    text = \"{release}\"
}}

+ boot_menu {{
    left = 50%-{half}
    top = {menu_top}
    width = {menu_width}
    height = {menu_height}
    item_font = \"{font}\"
    selected_item_font = \"{font}\"
    item_color = \"{text_color}\"
    selected_item_color = \"{white}\"
    item_height = {ch}
    item_padding = 0
    item_spacing = 0
    icon_width = 0
    icon_height = 0
    item_icon_space = 0
    selected_item_pixmap_style = \"select_*.png\"
    scrollbar = false
}}

+ label {{
    left = 0
    top = {hints_top}
    width = 100%
    height = {ch}
    align = \"center\"
    font = \"{font}\"
    color = \"{hint}\"
    text = \"↑ and ↓ choose · Enter starts · e edits · c command line\"
}}

+ label {{
    id = \"__timeout__\"
    left = 0
    top = {timeout_top}
    width = 100%
    height = {ch}
    align = \"center\"
    font = \"{font}\"
    color = \"{quiet}\"
    text = \"The chosen entry starts in %d s\"
}}

+ label {{
    left = 0
    top = 100%-{credit}
    width = 100%
    height = {ch}
    align = \"center\"
    font = \"{font}\"
    color = \"{hint}\"
    text = \"GRUB {grub} (GPL-3.0), themed in Dukovo colors\"
}}
",
        ground = hex(color::NAVY),
        text_color = hex(color::TEXT),
        quiet = hex(color::QUIET),
        hint = hex(color::HINT),
        white = hex(color::WHITE),
        grub = crate::grub::VERSION,
        font = FONTS[0].2,
        title_font = FONTS[1].2,
        mark_left = MARK.0 / 2,
        mark_top = row(0),
        mark_width = MARK.0,
        mark_height = MARK.1,
        name_top = row(3),
        release_top = row(5),
        menu_top = row(7),
        half = MENU_CELLS * cw / 2,
        menu_width = MENU_CELLS * cw,
        menu_height = entries * ch,
        hints_top = row(hints),
        timeout_top = row(hints + 1),
        credit = 2 * ch,
    );
    text
}

/// A picture: its width, height and pixels, red, green, blue and alpha.
struct Picture {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

impl Picture {
    /// A picture of `width` by `height` filled with `rgb`.
    fn filled(width: u32, height: u32, [r, g, b]: [u8; 3]) -> Picture {
        Picture { width, height, pixels: vec![[r, g, b, 0xff]; (width * height) as usize] }
    }

    /// Paints the pixels from (`x0`, `y0`) to before (`x1`, `y1`) in `rgb`.
    fn fill(&mut self, (x0, y0): (u32, u32), (x1, y1): (u32, u32), [r, g, b]: [u8; 3]) {
        for y in y0..y1.min(self.height) {
            for x in x0..x1.min(self.width) {
                self.pixels[(y * self.width + x) as usize] = [r, g, b, 0xff];
            }
        }
    }

    /// The picture as a PNG file: RGBA, eight bits a channel, its rows in
    /// zlib's stored blocks, uncompressed, which GRUB's reader reads.
    fn png(&self) -> Vec<u8> {
        let mut raw = Vec::new();
        for row in self.pixels.chunks(self.width as usize) {
            // Each row starts with its filter: none.
            raw.push(0);
            raw.extend(row.iter().flatten());
        }
        let mut header = Vec::new();
        header.extend(self.width.to_be_bytes());
        header.extend(self.height.to_be_bytes());
        // Eight bits a channel, RGBA, deflate, adaptive filters, no interlace.
        header.extend([8, 6, 0, 0, 0]);
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        chunk(&mut png, *b"IHDR", &header);
        chunk(&mut png, *b"IDAT", &zlib_stored(&raw));
        chunk(&mut png, *b"IEND", &[]);
        png
    }
}

/// The mark, white with its alpha: the mask the boot manager's menu
/// draws, so that the two menus show the same pixels.
fn mark() -> Picture {
    let mask = radix_look::mark(MARK.1 as usize).expect("the kernel's marks hold a menu's");
    let [r, g, b] = color::WHITE;
    let pixels = mask.alphas().into_iter().map(|alpha| [r, g, b, alpha]).collect();
    // A mark is a few dozen pixels wide.
    Picture { width: mask.width() as u32, height: MARK.1, pixels }
}

/// The chosen entry's box, as GRUB's nine-part pictures with only the
/// west, middle and east parts, as tall as an entry: [`color::CHOSEN_FILL`]
/// laid over the ground at its alpha, with a border of
/// [`color::CHOSEN_BORDER`] over the ground at its alpha, a pixel wide.
/// The sides are a cell wide, which is how far in the entry's words start;
/// the middle is stretched to the menu's width.
fn chosen_entry() -> [(&'static str, Picture); 3] {
    let (cw, ch) = CELL;
    let fill = color::blend(color::NAVY, color::CHOSEN_FILL, color::CHOSEN_FILL_ALPHA);
    let border = color::blend(color::NAVY, color::CHOSEN_BORDER, color::CHOSEN_BORDER_ALPHA);
    let part = |width: u32, left: bool, right: bool| {
        let mut picture = Picture::filled(width, ch, fill);
        picture.fill((0, 0), (width, 1), border);
        picture.fill((0, ch - 1), (width, ch), border);
        if left {
            picture.fill((0, 0), (1, ch), border);
        }
        if right {
            picture.fill((width - 1, 0), (width, ch), border);
        }
        picture
    };
    [
        ("select_w.png", part(cw, true, false)),
        ("select_c.png", part(1, false, false)),
        ("select_e.png", part(cw, false, true)),
    ]
}

/// Appends a PNG chunk of `kind` holding `data` to `png`.
fn chunk(png: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    png.extend(u32::try_from(data.len()).expect("a small picture").to_be_bytes());
    let start = png.len();
    png.extend(kind);
    png.extend(data);
    let crc = crc32(&png[start..]);
    png.extend(crc.to_be_bytes());
}

/// `data` as a zlib stream of stored, uncompressed, blocks.
fn zlib_stored(data: &[u8]) -> Vec<u8> {
    // Deflate, a 32 KiB window, and the check bits that make the header
    // a multiple of 31.
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(0xffff).peekable();
    if blocks.peek().is_none() {
        out.extend([1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        let len = u16::try_from(block.len()).expect("blocks of 65535 bytes at most");
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend(block);
    }
    out.extend(adler32(data).to_be_bytes());
    out
}

/// CRC-32 as PNG checks its chunks with (ISO 3309), bit by bit.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// Adler-32, the check zlib ends its stream with.
fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// `font` in GRUB's font format, PF2, called `name`: every character the
/// console draws, each a whole cell's bitmap standing on the baseline as
/// the console's does, so that GRUB's command line and editor draw boxes
/// and text as the console does.
///
/// A PF2 file is a run of sections, each a four-letter name, its length
/// (big-endian, as every number in the file) and its data: the format,
/// the font's names and size, its widest and tallest character, its
/// ascent and descent, the index of characters (each its code point,
/// how it is stored, and where its glyph is), then the glyphs to the end
/// of the file, each its size, offsets and advance, then its bits row by
/// row, packed with no padding between rows.
fn pf2(font: &Font<'_>, name: &str) -> Vec<u8> {
    let (width, height) = (font.width, font.height);
    // The baseline is under the lowest row of `H`.
    let h = font.glyph('H');
    let ascent = (0..height).rev().find(|&y| h.row_bits(y) != 0).map_or(height, |y| y + 1);
    let descent = height - ascent;
    let mut chars = Vec::new();
    font.each_char(|c| chars.push(c));
    chars.sort_unstable();
    chars.dedup();

    let short = |value: usize| u16::try_from(value).expect("a console font's size").to_be_bytes();
    let string = |text: &str| [text.as_bytes(), b"\0"].concat();
    let sections: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"FILE", b"PFF2".to_vec()),
        (b"NAME", string(name)),
        (b"FAMI", string("Spleen")),
        (b"WEIG", string("normal")),
        (b"SLAN", string("normal")),
        (b"PTSZ", short(height).to_vec()),
        (b"MAXW", short(width).to_vec()),
        (b"MAXH", short(height).to_vec()),
        (b"ASCE", short(ascent).to_vec()),
        (b"DESC", short(descent).to_vec()),
    ];
    let mut file = Vec::new();
    for (kind, data) in &sections {
        file.extend(*kind);
        file.extend(u32::try_from(data.len()).expect("a short section").to_be_bytes());
        file.extend(data);
    }
    // The index's entries are nine bytes; the glyphs start after it and
    // the data section's header, whose length is "to the end".
    let index_len = chars.len() * 9;
    let glyph_len = 10 + (width * height).div_ceil(8);
    let first_glyph = file.len() + 8 + index_len + 8;
    file.extend(b"CHIX");
    file.extend(u32::try_from(index_len).expect("a font's index").to_be_bytes());
    for (i, &c) in chars.iter().enumerate() {
        file.extend(u32::from(c).to_be_bytes());
        // Stored uncompressed.
        file.push(0);
        let at = first_glyph + i * glyph_len;
        file.extend(u32::try_from(at).expect("a font under 4 GiB").to_be_bytes());
    }
    file.extend(b"DATA");
    file.extend(u32::MAX.to_be_bytes());
    let descent_offset = -i16::try_from(descent).expect("a console font's descent");
    for &c in &chars {
        let glyph = font.glyph(c);
        file.extend(short(width));
        file.extend(short(height));
        // No offset across; the bitmap's bottom `descent` under the
        // baseline; the next character a cell on.
        file.extend(0i16.to_be_bytes());
        file.extend(descent_offset.to_be_bytes());
        file.extend(short(width));
        let mut bits = vec![0u8; (width * height).div_ceil(8)];
        for y in 0..height {
            for x in 0..width {
                if glyph.pixel(x, y) {
                    let n = y * width + x;
                    bits[n / 8] |= 0x80 >> (n % 8);
                }
            }
        }
        file.extend(bits);
    }
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_places_the_menu_for_its_entries() {
        let text = theme("0.14.0", 3, Place::Stick);
        assert!(text.contains("text = \"Dukovo 0.14.0 · installer on USB\""), "{text}");
        assert!(text.contains("menu on the install stick,"), "{text}");
        // The mark, centered over the name, with the name under it.
        assert!(
            text.contains("file = \"mark.png\"\n    left = 50%-16\n    top = 10%+0\n"),
            "{text}"
        );
        assert!(text.contains("width = 33\n    height = 44\n"), "{text}");
        assert!(text.contains("top = 10%+72\n    width = 100%\n    height = 32\n"), "{text}");
        assert!(text.contains("text = \"Dukovo\"\n"), "{text}");
        assert!(!text.contains("D U K O V O"), "{text}");
        assert!(text.contains("left = 50%-324\n    top = 10%+168\n    width = 648\n"), "{text}");
        assert!(text.contains("height = 72\n"), "{text}");
        // The hints a row under the entries, the countdown under them.
        assert!(text.contains("top = 10%+264\n"), "{text}");
        assert!(text.contains("id = \"__timeout__\"\n    left = 0\n    top = 10%+288\n"));
    }

    #[test]
    fn the_theme_takes_the_boot_managers_colors() {
        let text = theme("0.14.0", 3, Place::Stick);
        let color_of = |what: &str| {
            let at = text.find(what).unwrap_or_else(|| panic!("{what}: {text}"));
            let rest = &text[..at];
            let from = rest.rfind("color = \"").unwrap() + 9;
            rest[from..from + 7].to_string()
        };
        assert!(text.contains("desktop-color: \"#050b16\""), "{text}");
        assert_eq!(color_of("text = \"Dukovo\""), "#dce8f7");
        assert_eq!(color_of("text = \"Dukovo 0.14.0"), "#8fa6c4");
        assert_eq!(color_of("text = \"↑ and"), "#7f95b2");
        assert_eq!(color_of("text = \"The chosen"), "#8fa6c4");
        assert_eq!(color_of("text = \"GRUB "), "#7f95b2");
        assert!(text.contains("item_color = \"#dce8f7\""), "{text}");
        assert!(text.contains("selected_item_color = \"#ffffff\""), "{text}");
        assert!(text.contains("themed in Dukovo colors"), "{text}");
        assert!(!text.contains("menu_pixmap_style"), "{text}");
        assert!(!text.contains("colour"), "{text}");
    }

    #[test]
    fn an_installed_systems_menu_names_itself_and_fits_its_most_entries() {
        let text = theme("0.15.0", INSTALLED_ENTRIES, Place::Installed);
        assert!(text.contains("text = \"Dukovo 0.15.0 · start menu\""), "{text}");
        assert!(text.contains("menu of an installed system, from its slot,"), "{text}");
        assert!(!text.contains("USB"), "{text}");
        // Eight rows, one to each entry.
        assert!(text.contains("height = 192\n"), "{text}");
        // The hints a row under the entries, then the countdown, whose
        // foot, at 60 + 408 + 24 = 492 pixels, clears GRUB's credit two
        // rows from the bottom of the smallest screen, 800 by 600, at 552.
        assert!(text.contains("top = 10%+384\n"), "{text}");
        assert!(text.contains("id = \"__timeout__\"\n    left = 0\n    top = 10%+408\n"));
        assert!(text.contains("top = 100%-48\n"), "{text}");
    }

    #[test]
    fn the_chosen_entry_is_the_boot_managers_box_over_the_ground() {
        let fill = color::blend(color::NAVY, color::CHOSEN_FILL, color::CHOSEN_FILL_ALPHA);
        let border = color::blend(color::NAVY, color::CHOSEN_BORDER, color::CHOSEN_BORDER_ALPHA);
        let rgba = |[r, g, b]: Rgb| [r, g, b, 0xff];
        let [(_, west), (_, middle), (_, east)] = chosen_entry();
        // A pixel of border all round the box, fill inside it.
        let at =
            |picture: &Picture, x: u32, y: u32| picture.pixels[(y * picture.width + x) as usize];
        assert_eq!((west.width, middle.width, east.width), (12, 1, 12));
        for picture in [&west, &middle, &east] {
            assert_eq!(picture.height, 24);
            assert_eq!(at(picture, picture.width / 2, 0), rgba(border));
            assert_eq!(at(picture, picture.width / 2, 23), rgba(border));
            assert_eq!(at(picture, picture.width / 2, 1), rgba(fill));
        }
        assert_eq!((at(&west, 0, 12), at(&west, 1, 12)), (rgba(border), rgba(fill)));
        assert_eq!((at(&east, 11, 12), at(&east, 10, 12)), (rgba(border), rgba(fill)));
        // The numbers a browser gets laying the colors on the navy.
        assert_eq!(fill, [28, 56, 95]);
        assert_eq!(border, [98, 127, 162]);
    }

    #[test]
    fn the_mark_is_white_with_its_alpha_and_44_high() {
        let mark = mark();
        assert_eq!((mark.width, mark.height), MARK, "the theme's layout has the mark's size");
        assert!(mark.pixels.iter().all(|&[r, g, b, _]| [r, g, b] == color::WHITE));
        let solid = mark.pixels.iter().filter(|pixel| pixel[3] == 0xff).count();
        let clear = mark.pixels.iter().filter(|pixel| pixel[3] == 0).count();
        assert!(solid > 100 && clear > 100, "{solid} solid, {clear} clear");
    }

    #[test]
    fn the_theme_is_written_whole() {
        let dir = std::env::temp_dir().join(format!("grub-theme-{}", std::process::id()));
        let names = write(&dir, "0.15.0", INSTALLED_ENTRIES, Place::Installed).unwrap();
        for name in ["theme.txt", "spleen-24.pf2", "spleen-32.pf2", "mark.png", "select_c.png"] {
            assert!(names.iter().any(|n| n == name), "{name}: {names:?}");
            assert!(dir.join(name).is_file(), "{name}");
        }
        assert!(!names.iter().any(|name| name.starts_with("menu_")), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_fonts_grub_reads() {
        let font = builtin_font("12x24").unwrap();
        let file = pf2(&font, "Spleen Regular 24");
        assert!(file.starts_with(b"FILE\0\0\0\x04PFF2NAME\0\0\0\x12Spleen Regular 24\0"));
        // The index, in order of code point, each entry pointing at a
        // glyph of the cell's size, inside the file.
        let at = file.windows(4).position(|w| w == b"CHIX").unwrap();
        let len = u32::from_be_bytes(file[at + 4..at + 8].try_into().unwrap()) as usize;
        let index: Vec<(u32, usize)> = file[at + 8..at + 8 + len]
            .chunks(9)
            .map(|e| {
                let code = u32::from_be_bytes(e[..4].try_into().unwrap());
                (code, u32::from_be_bytes(e[5..9].try_into().unwrap()) as usize)
            })
            .collect();
        assert!(index.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for code in ['A', '·', '↑', '✓', '─'] {
            let &(_, offset) = index.iter().find(|(c, _)| *c == u32::from(code)).unwrap();
            assert_eq!(&file[offset..offset + 4], &[0, 12, 0, 24], "{code}");
            assert!(offset + 10 + 36 <= file.len());
        }
        // `H` stands on the baseline: its descent is under it.
        let descent = file.windows(4).position(|w| w == b"DESC").unwrap();
        assert_eq!(&file[descent + 4..descent + 10], &[0, 0, 0, 2, 0, 5]);
    }

    #[test]
    fn writes_pngs_with_their_checks() {
        let png = Picture::filled(2, 1, color::CHOSEN_FILL).png();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01\x08\x06"));
        // The IEND chunk's CRC, as every PNG file ends with it.
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        let stream = zlib_stored(&[0, 1, 2]);
        assert_eq!(stream, [0x78, 0x01, 1, 3, 0, 0xfc, 0xff, 0, 1, 2, 0, 0x07, 0, 0x04]);
    }
}
