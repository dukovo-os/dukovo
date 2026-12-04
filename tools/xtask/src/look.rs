// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot screens' mark (ADR 0964), drawn from `image/boot/mark.svg`
//! with resvg into the run-length coded alpha masks of `radix-look`.
//!
//! The kernel draws the mark on its startup screen and has no way to read
//! a drawing, so the masks are kept in the tree, in
//! `kernel/lib/look/src/marks.bin`, at every height the screens draw: 44
//! pixels on a menu and 64 on the startup screen, at each scale. `ob lint`
//! draws them again and fails when the file differs from the drawing;
//! after a change to the drawing, the ignored test `draw_the_kernels_marks`
//! writes the file:
//!
//! ```text
//! cargo test --manifest-path tools/xtask/Cargo.toml draw_the_kernels_marks -- --ignored
//! ```
//!
//! The boot menu's letters are drawn here too ([`sheets`]): each face the
//! menu's look asks for ([`boot_manager::look::wanted`]), at each scale,
//! from Noto Sans' hinted files at whole pixels, as the boot manager's
//! `sheet` module reads them. A face holds every character the menu can
//! show, but one that draws only the program's own few words (the name,
//! the crumbs) holds only theirs. The font is the `noto-sans` port's pinned
//! source. The arrows the font lacks are drawn with tiny-skia, as heavy as
//! the face's own letters.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use boot_manager::look::{self, Layout};
use boot_manager::menu::{Key, Menu};
use boot_manager::plan::{
    Image, Inputs, Kind, LiveDefault, Plan, RescueFiles, Settings, SlotFiles, SlotImage, decide,
};
use boot_manager::sheet::Sheet;
use boot_manager::sheet::{FaceDraft, GlyphDraft, Kerning, Weight};
use boot_manager::text::Scene;
use boot_manager::words;
use resvg::tiny_skia::{Color, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};
use slots::state::{Slot, State};
use startup_image::about::{About, Kind as ImageKind};
use swash::scale::image::Content;
use swash::scale::{Render, ScaleContext, Source};
use swash::shape::ShapeContext;
use swash::text::Script;
use swash::{FontRef, GlyphId};

use crate::process::step;
use crate::{Context, Ctx, Error, Result};

/// The drawing of the mark, from the repository's top.
pub const MARK_SVG: &str = "image/boot/mark.svg";
/// The masks the kernel reads, from the repository's top.
pub const MARKS_BIN: &str = "kernel/lib/look/src/marks.bin";

/// The heights the mark is drawn at: a menu's 44 and the startup screen's
/// 64, each at scale 1, 1.5 and 2.
fn heights() -> Vec<usize> {
    [radix_look::Scale::ONE, radix_look::Scale::ONE_AND_A_HALF, radix_look::Scale::TWO]
        .iter()
        .flat_map(|scale| [scale.px(44), scale.px(radix_look::MARK_HEIGHT)])
        .collect()
}

/// The drawing's size: its view box, 144 by 192.
const DRAWING: (f32, f32) = (144.0, 192.0);

/// `ob lint`'s check that the kernel's marks are what the drawing draws.
///
/// # Errors
///
/// When either file cannot be read, the drawing cannot be drawn, or the
/// marks differ from it.
pub fn check(ctx: &Ctx) -> Result<()> {
    step("Checking the kernel's marks against image/boot/mark.svg");
    let read = |path: &str| {
        std::fs::read(ctx.root.join(path)).map_err(|why| Error::new(format!("{path}: {why}")))
    };
    let svg = String::from_utf8(read(MARK_SVG)?)
        .map_err(|_| Error::new(format!("{MARK_SVG} is not UTF-8")))?;
    let drawn = marks(&svg).map_err(Error::new)?;
    if read(MARKS_BIN)? != drawn {
        return Err(Error::new(format!("{MARKS_BIN} is not what {MARK_SVG} draws")).hint(
            "run `cargo test --manifest-path tools/xtask/Cargo.toml draw_the_kernels_marks -- \
             --ignored` to draw it again",
        ));
    }
    Ok(())
}

/// The marks' file for the drawing `svg`.
///
/// # Errors
///
/// When `svg` is not a drawing 144 by 192, or a picture cannot be made.
pub fn marks(svg: &str) -> Result<Vec<u8>, String> {
    // Nothing outside the drawing's own text is read.
    let options = Options {
        image_href_resolver: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Options::default()
    };
    let tree = Tree::from_str(svg, &options).map_err(|why| format!("{MARK_SVG}: {why}"))?;
    let size = (tree.size().width(), tree.size().height());
    if size != DRAWING {
        return Err(format!("{MARK_SVG} is {} by {}, not 144 by 192", size.0, size.1));
    }
    let masks = heights()
        .into_iter()
        .map(|height| {
            let width = (height * 3).div_ceil(4);
            let mut pixmap = Pixmap::new(width as u32, height as u32)
                .ok_or_else(|| format!("no picture {width} by {height}"))?;
            let zoom = height as f32 / DRAWING.1;
            let left = (width as f32 - DRAWING.0 * zoom) / 2.0;
            let place = Transform::from_row(zoom, 0.0, 0.0, zoom, left, 0.0);
            resvg::render(&tree, place, &mut pixmap.as_mut());
            let alphas: Vec<u8> = pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect();
            Ok(radix_look::encode(width, height, &alphas))
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(radix_look::marks_file(&masks))
}

/// The arrows the font lacks, which the look's hints use.
const ARROWS: [char; 4] = ['\u{2191}', '\u{2193}', '\u{2190}', '\u{2192}'];

/// Characters every face holds besides those of the words: printable ASCII,
/// the cut's ellipsis, the list's mark and the stand-in for a character a
/// face lacks.
const EXTRA: [char; 3] = ['\u{2026}', '\u{203a}', '?'];

/// The sheets' file: every face the boot menu's look draws, at every scale.
///
/// # Errors
///
/// When the font cannot be fetched or read, or lacks a character the menu's
/// words use, which the message names with the sentence it is in.
pub fn sheets(ctx: &Ctx) -> Result<Vec<u8>> {
    let dir = font_dir(ctx)?;
    let read = |name: &str| {
        let file = dir.join(name);
        std::fs::read(&file).context(|| format!("reading {}", file.display()))
    };
    draw_sheets(&read("NotoSans-Regular.ttf")?, &read("NotoSans-Bold.ttf")?)
}

/// Where Noto Sans' hinted files are: the port's pinned source, fetched as
/// the port's build fetches it.
fn font_dir(ctx: &Ctx) -> Result<PathBuf> {
    let (recipe, _) = crate::ports::recipes(ctx)?
        .into_iter()
        .find(|(recipe, _)| recipe.name == "noto-sans")
        .ok_or_else(|| Error::new("no port named noto-sans"))?;
    let source = &recipe.source;
    let repo = crate::ports::fetch(ctx, &recipe.name, &source.git, &source.commit, &source.paths)?;
    Ok(repo.join("fonts/NotoSans/hinted/ttf"))
}

/// The sheets' file drawn from the two font files.
///
/// # Errors
///
/// When a file is not a font, a character is missing from one, or a face
/// cannot be written.
pub fn draw_sheets(regular: &[u8], bold: &[u8]) -> Result<Vec<u8>> {
    let font = |data| FontRef::from_index(data, 0).ok_or_else(|| Error::new("not a font file"));
    let (regular, bold) = (font(regular)?, font(bold)?);
    let characters = characters(&[regular, bold], words::all())?;
    let mut kerning = BTreeMap::new();
    for (weight, font) in [(Weight::Regular, regular), (Weight::Bold, bold)] {
        kerning.insert(weight, kerned(font, &characters));
    }
    let mut context = ScaleContext::new();
    let mut faces = Vec::new();
    for wanted in look::wanted() {
        let font = if wanted.weight == Weight::Bold { bold } else { regular };
        // A face that draws only the program's own few words holds only
        // their characters, which keeps the boot manager small.
        let held = match &wanted.only {
            Some(only) => {
                if let Some(&lacked) = only.iter().find(|c| !characters.contains(c)) {
                    return Err(Error::new(format!(
                        "the boot menu's look draws {lacked:?} (U+{:04X}) at {} pixels, which no \
                         sentence of the menu's words has",
                        u32::from(lacked),
                        wanted.size
                    )));
                }
                only.clone()
            }
            None => characters.clone(),
        };
        let pairs: Vec<_> = kerning[&wanted.weight]
            .iter()
            .copied()
            .filter(|(left, right, _)| held.contains(left) && held.contains(right))
            .collect();
        faces.push(face(&mut context, font, wanted.size, wanted.weight, &held, &pairs)?);
    }
    boot_manager::sheet::write(faces).map_err(|why| Error::new(format!("the letters: {why:?}")))
}

/// Every character a face holds, which both fonts must have, but for the
/// arrows. A character the font lacks is named with its sentence.
fn characters(fonts: &[FontRef<'_>], mut sentences: Vec<String>) -> Result<Vec<char>> {
    sentences.push(EXTRA.iter().collect());
    let mut found: BTreeSet<char> = (' '..='~').chain(ARROWS).collect();
    for sentence in &sentences {
        for character in sentence.chars().filter(|c| !c.is_control()) {
            if !ARROWS.contains(&character)
                && fonts.iter().any(|font| font.charmap().map(character) == 0)
            {
                return Err(Error::new(format!(
                    "Noto Sans lacks {character:?} (U+{:04X}), which the boot menu says in \
                     \"{sentence}\"",
                    u32::from(character)
                )));
            }
            found.insert(character);
        }
    }
    Ok(found.into_iter().collect())
}

/// How a pair of characters is set closer or farther apart, in the font's
/// units, for each pair that is not set as two single letters.
fn kerned(font: FontRef<'_>, characters: &[char]) -> Vec<(char, char, i32)> {
    let letters: Vec<char> =
        characters.iter().copied().filter(|c| !ARROWS.contains(c) && !c.is_whitespace()).collect();
    let mut context = ShapeContext::new();
    // The advances of the first glyph of `text`, and how many glyphs it
    // makes. No size is asked for, so the numbers are in font units.
    let mut first = |text: &str| -> (f32, usize) {
        let mut shaper = context
            .builder(font)
            .script(Script::Latin)
            .features([("liga", 0), ("clig", 0), ("kern", 1)])
            .build();
        shaper.add_str(text);
        let (mut advance, mut count) = (0.0, 0);
        shaper.shape_with(|cluster| {
            for glyph in cluster.glyphs {
                if count == 0 {
                    advance = glyph.advance;
                }
                count += 1;
            }
        });
        (advance, count)
    };
    let mut pairs = Vec::new();
    for &left in &letters {
        let alone = first(&left.to_string()).0;
        for &right in &letters {
            let (together, count) = first(&format!("{left}{right}"));
            let units = (together - alone).round();
            if count == 2 && units != 0.0 {
                pairs.push((left, right, units as i32));
            }
        }
    }
    pairs
}

/// The face of `size` pixels.
fn face(
    context: &mut ScaleContext,
    font: FontRef<'_>,
    size: u16,
    weight: Weight,
    characters: &[char],
    pairs: &[(char, char, i32)],
) -> Result<FaceDraft> {
    let metrics = font.metrics(&[]);
    let em = f32::from(metrics.units_per_em);
    let px = f32::from(size);
    let pixels = |units: f32| (units * px / em).round().max(0.0) as u16;
    let sixty_fourths = |units: f32| (units * px * 64.0 / em).round();
    let mut scaler = context.builder(font).size(px).hint(true).build();
    let widths = font.glyph_metrics(&[]);
    let mut glyphs = Vec::new();
    let mut stem = 0.0f32;
    for &character in characters.iter().filter(|c| !ARROWS.contains(c)) {
        let id: GlyphId = font.charmap().map(character);
        let image = Render::new(&[Source::Outline])
            .format(swash::zeno::Format::Alpha)
            .render(&mut scaler, id);
        let (left, top, width, height, alphas) = match image {
            Some(image) if image.content == Content::Mask && image.placement.width > 0 => (
                image.placement.left,
                image.placement.top,
                image.placement.width as usize,
                image.placement.height as usize,
                image.data,
            ),
            _ => (0, 0, 0, 0, Vec::new()),
        };
        if character == 'l' {
            stem = alphas.iter().map(|&a| f32::from(a)).sum::<f32>() / 255.0 / height.max(1) as f32;
        }
        let advance = sixty_fourths(widths.advance_width(id));
        glyphs.push(GlyphDraft {
            character,
            advance: u16::try_from(advance as i64).map_err(|_| Error::new("an advance is huge"))?,
            left: i16::try_from(left).map_err(|_| Error::new("a bearing is huge"))?,
            top: i16::try_from(top).map_err(|_| Error::new("a bearing is huge"))?,
            mask: radix_look::encode(width, height, &alphas),
        });
    }
    let x_height = metrics.x_height * px / em;
    for arrow in ARROWS.into_iter().filter(|arrow| characters.contains(arrow)) {
        glyphs.push(arrow_glyph(arrow, px, stem, x_height)?);
    }
    let kerning = pairs
        .iter()
        .filter_map(|&(left, right, units)| {
            let adjust = i16::try_from(sixty_fourths(units as f32) as i64).ok()?;
            (adjust != 0).then_some(Kerning { left, right, adjust })
        })
        .collect();
    Ok(FaceDraft {
        size,
        weight,
        ascent: pixels(metrics.ascent),
        descent: pixels(metrics.descent.abs()),
        line_height: (6 * size + 2) / 5,
        glyphs,
        kerning,
    })
}

/// One of the arrows at `px` pixels: a shaft and a head, `stem` pixels
/// thick, centered on half the x-height above the baseline.
fn arrow_glyph(arrow: char, px: f32, stem: f32, x_height: f32) -> Result<GlyphDraft> {
    let length = (0.56 * px).round();
    let head = (0.2 * px).round();
    let side = (length + stem).ceil() as u32 + 3;
    let top = (x_height / 2.0 + side as f32 / 2.0).round();
    let middle = (side as f32 / 2.0, top - x_height / 2.0);
    // Along the arrow and across it, to the picture's columns and rows.
    let to = |along: f32, across: f32| match arrow {
        '\u{2192}' => (middle.0 + along, middle.1 + across),
        '\u{2190}' => (middle.0 - along, middle.1 + across),
        '\u{2191}' => (middle.0 + across, middle.1 - along),
        _ => (middle.0 + across, middle.1 + along),
    };
    let mut path = PathBuilder::new();
    let points = [
        (-length / 2.0, 0.0, true),
        (length / 2.0, 0.0, false),
        (length / 2.0 - head, -head, true),
        (length / 2.0, 0.0, false),
        (length / 2.0 - head, head, false),
    ];
    for (along, across, begin) in points {
        let (x, y) = to(along, across);
        if begin { path.move_to(x, y) } else { path.line_to(x, y) }
    }
    let path = path.finish().ok_or_else(|| Error::new("an arrow has no path"))?;
    let mut pixmap = Pixmap::new(side, side).ok_or_else(|| Error::new("no arrow picture"))?;
    let mut paint = Paint::default();
    paint.set_color(Color::BLACK);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: stem.max(1.0),
        line_cap: LineCap::Butt,
        line_join: LineJoin::Miter,
        ..Stroke::default()
    };
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    let alphas: Vec<u8> = pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect();
    let advance = (0.8 * px * 64.0).round() as i64;
    let left = ((advance as f32 / 64.0 - side as f32) / 2.0).round() as i64;
    Ok(GlyphDraft {
        character: arrow,
        advance: u16::try_from(advance).map_err(|_| Error::new("an advance is huge"))?,
        left: i16::try_from(left).map_err(|_| Error::new("a bearing is huge"))?,
        top: i16::try_from(top as i64).map_err(|_| Error::new("a bearing is huge"))?,
        mask: radix_look::encode(side as usize, side as usize, &alphas),
    })
}

/// The screen the boot manager shows an installed system after a start
/// that was not seen through, with its second choice chosen, as `width` by
/// `height` pixels of 0x00RRGGBB: what the boot test expects on the
/// machine's screen, drawn from the same sheets with the program's own
/// code. The test image has one slot and no Rescue, so neither the version
/// before nor Rescue is offered.
///
/// # Errors
///
/// When the sheets are not a sheet file or hold no face for the screen.
pub fn start_trouble(sheets: &[u8], width: usize, height: usize) -> Result<Vec<u32>> {
    let plan = installed(false, false, Some(Slot::A), false, false);
    let mut menu = Menu::open(&plan).0;
    menu.key(Key::Down);
    let sheet = Sheet::parse(sheets).map_err(|why| Error::new(format!("the letters: {why:?}")))?;
    let scene = Scene { menu: &menu, starts: 1, notices: &[], stopped: None };
    let layout = Layout::of(&sheet, &scene, width, height)
        .ok_or_else(|| Error::new("the start-trouble screen is not shown"))?;
    let mut pixels = vec![0; width * height];
    layout.paint(&sheet, &mut pixels);
    Ok(pixels)
}

/// A PNG file of a picture of 0x00RRGGBB pixels, `width` by `height`.
///
/// # Errors
///
/// When the picture is empty or too large to make.
pub fn png(width: usize, height: usize, pixels: &[u32]) -> Result<Vec<u8>> {
    let mut pixmap = width
        .try_into()
        .ok()
        .zip(height.try_into().ok())
        .and_then(|(width, height)| Pixmap::new(width, height))
        .ok_or_else(|| Error::new(format!("no picture {width} by {height}")))?;
    for (out, &pixel) in pixmap.pixels_mut().iter_mut().zip(pixels) {
        let [_, red, green, blue] = pixel.to_be_bytes();
        *out = resvg::tiny_skia::ColorU8::from_rgba(red, green, blue, 255).premultiply();
    }
    pixmap.encode_png().map_err(|why| Error::new(format!("encoding a picture: {why}")))
}

/// The plan of an installed system as the image's test makes it: slot A
/// is the default and slot B the previous version (when `previous`; a fresh
/// image has none), `boot` is the slot a start was not seen through, and
/// Rescue is there when `rescue`.
fn installed(
    shift_held: bool,
    windows: bool,
    boot: Option<Slot>,
    previous: bool,
    rescue: bool,
) -> Plan {
    let state = |generation| State {
        generation,
        default: Slot::A,
        previous: previous.then_some(Slot::B),
        trying: None,
        tries: 0,
        boot,
    };
    let image = |kind, version: &str, date: Option<&str>, flags: &str| Image {
        about: About {
            name: Some(String::from("Dukovo Server")),
            version: Some(String::from(version)),
            date: date.map(String::from),
            kind,
            other: Vec::new(),
        },
        flags: String::from(flags),
    };
    let slot = |version: &str, date: &str| {
        SlotFiles::Whole(SlotImage {
            image: image(ImageKind::Slot, version, Some(date), ""),
            firmware: None,
            microcode: false,
            memtest: true,
        })
    };
    let settings = Settings {
        kind: Kind::Installed,
        root: String::from("0d6b1f1a-8e7c-4a0e-9d59-0f6f2f3b7a11"),
        console: String::from(" console=ttyS0"),
        cmdline: String::new(),
        timeout: 5,
        default: LiveDefault::Install,
        extras: Vec::new(),
        speech: false,
    };
    decide(&Inputs {
        kind: Kind::Installed,
        settings: Some(&settings),
        serial_console: None,
        memtest_console: "console=ttyS0,115200",
        manager_version: "1.2.1",
        copies: [Some(state(1)), Some(state(0))],
        trial: None,
        rescue_starts: Some(0),
        grubenv_exists: true,
        saved_entry: None,
        once: None,
        slots: [
            slot("1.2.1", "2026-12-28"),
            if previous {
                slot("1.2.0", "2026-12-20")
            } else {
                SlotFiles::Unreadable(String::from("not installed"))
            },
        ],
        rescue: rescue.then(|| RescueFiles {
            old: false,
            image: image(ImageKind::Live, "1.2.1", None, "live"),
            memtest: true,
        }),
        image: None,
        windows,
        firmware_settings: true,
        secure_boot: false,
        shift_held,
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::OnceLock;

    use super::*;

    fn top() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().and_then(Path::parent).unwrap()
    }

    fn drawn() -> Vec<u8> {
        let svg = std::fs::read_to_string(top().join(MARK_SVG)).unwrap();
        marks(&svg).unwrap()
    }

    #[test]
    fn the_kernels_marks_are_drawn_from_mark_svg() {
        let kept = std::fs::read(top().join(MARKS_BIN)).unwrap();
        assert!(
            kept == drawn(),
            "{MARKS_BIN} is not what {MARK_SVG} draws: run `cargo test --manifest-path \
             tools/xtask/Cargo.toml draw_the_kernels_marks -- --ignored` to draw it again"
        );
    }

    /// The pinned font's two files, fetched once: none when they cannot
    /// be, which fails a test only on CI.
    fn fonts() -> Option<&'static (Vec<u8>, Vec<u8>)> {
        static FONTS: OnceLock<Option<(Vec<u8>, Vec<u8>)>> = OnceLock::new();
        FONTS
            .get_or_init(|| {
                let read = || -> Result<(Vec<u8>, Vec<u8>)> {
                    let dir = font_dir(&Ctx::load(false)?)?;
                    let read = |name: &str| {
                        std::fs::read(dir.join(name)).context(|| format!("reading {name}"))
                    };
                    Ok((read("NotoSans-Regular.ttf")?, read("NotoSans-Bold.ttf")?))
                };
                match read() {
                    Ok(fonts) => Some(fonts),
                    Err(why) if std::env::var_os("GITHUB_ACTIONS").is_none() => {
                        eprintln!("skipped: the font cannot be fetched here: {why}");
                        None
                    }
                    Err(why) => panic!("the font cannot be fetched: {why}"),
                }
            })
            .as_ref()
    }

    /// The letters, drawn once from the pinned font.
    fn letters() -> Option<&'static [u8]> {
        static LETTERS: OnceLock<Option<Vec<u8>>> = OnceLock::new();
        LETTERS
            .get_or_init(|| fonts().map(|(regular, bold)| draw_sheets(regular, bold).unwrap()))
            .as_deref()
    }

    #[test]
    fn every_face_the_look_asks_for_is_drawn_with_the_arrows_and_kerning() {
        let Some(letters) = letters() else { return };
        let sheet = Sheet::parse(letters).unwrap();
        assert_eq!(sheet.faces().len(), look::wanted().len());
        for wanted in look::wanted() {
            let face =
                sheet.face(usize::from(wanted.size), wanted.weight).expect("a face is missing");
            assert!(face.ascent > 0 && face.line_height > face.ascent);
            if let Some(only) = &wanted.only {
                let held: Vec<char> = face.glyphs().iter().map(|glyph| glyph.character).collect();
                assert_eq!(&held, only, "{}", face.size);
                continue;
            }
            for character in (' '..='~').chain(['\u{2026}', '\u{203a}', '\u{2191}']) {
                assert!(face.glyph(character).is_some(), "{character:?} in {}", face.size);
            }
            let arrow = face.glyph('\u{2192}').unwrap();
            assert!(arrow.mask.width() > 0 && arrow.advance > 0);
        }
        // The name's face holds its letters and no others.
        let name = sheet.face(32, Weight::Bold).unwrap();
        assert!(name.glyph('D').is_some() && name.glyph('x').is_none());
        let face = sheet.face(24, Weight::Regular).unwrap();
        assert!(face.kern('A', 'V') < 0, "A and V are set closer");
        assert_eq!(face.kern('l', 'l'), 0);
        // The letters are hinted: the top of an "x" is on a whole row and
        // its height the font's x-height rounded.
        let x = face.glyph('x').unwrap();
        assert!((10..=14).contains(&x.top), "{}", x.top);
    }

    #[test]
    fn the_letters_are_the_same_bytes_each_time() {
        let (Some(first), Some((regular, bold))) = (letters(), fonts()) else { return };
        assert!(
            first == draw_sheets(regular, bold).unwrap().as_slice(),
            "the letters differ the second time"
        );
    }

    #[test]
    fn a_character_the_font_lacks_is_named_with_its_sentence() {
        let Some((data, _)) = fonts() else { return };
        let font = FontRef::from_index(data, 0).unwrap();
        let why = characters(&[font], vec![String::from("Start \u{65e5}\u{672c}")]).unwrap_err();
        let why = why.to_string();
        assert!(why.contains("U+65E5") && why.contains("Start \u{65e5}\u{672c}"), "{why}");
        assert!(characters(&[font], vec![String::from("Up \u{2191}")]).is_ok(), "arrows are drawn");
    }

    #[test]
    fn the_start_trouble_screen_is_drawn_the_same_each_time() {
        let Some(letters) = letters() else { return };
        let first = start_trouble(letters, 1366, 768).unwrap();
        assert!(
            first == start_trouble(letters, 1366, 768).unwrap(),
            "the screen is drawn differently the second time"
        );
        assert!(first.iter().any(|&pixel| pixel != 0));
    }

    /// Writes a PNG of every screen, and the letters' file, into the
    /// directory named by `DUKOVO_BOOT_LOOK`, for people to look at; does
    /// nothing without it.
    #[test]
    fn every_screen_is_written_as_a_picture_when_asked() {
        let (Some(letters), Some(dir)) = (letters(), std::env::var_os("DUKOVO_BOOT_LOOK")) else {
            return;
        };
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("letters.bin"), letters).unwrap();
        let sheet = Sheet::parse(letters).unwrap();
        let stopped = boot_manager::text::Stopped {
            title: "Dukovo Server 1.2.1",
            reason: "Not Found",
            next: "Dukovo Server 1.2.0",
            previous: true,
        };
        let notices = [String::from(words::Fixed::SettingsMissing.text())];
        for (width, height) in [(1366, 768), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let menu_plan = installed(true, true, None, true, true);
            let trouble_plan = installed(false, false, Some(Slot::A), false, true);
            let mut screens: Vec<(&str, Menu<'_>, bool)> = vec![
                ("menu", Menu::open(&menu_plan).0, false),
                ("trouble", Menu::open(&trouble_plan).0, false),
                (
                    "could-not-start",
                    Menu::failed(
                        &menu_plan,
                        &menu_plan.after_failure(boot_manager::plan::Attempt::Slot(Slot::A)),
                    )
                    .0,
                    true,
                ),
            ];
            let mut more = Menu::open(&menu_plan).0;
            for key in [Key::Down, Key::Down, Key::Down, Key::Down, Key::Enter] {
                more.key(key);
            }
            screens.push(("troubleshooting", more, false));
            let mut edit = Menu::open(&menu_plan).0;
            edit.key(Key::Char('e'));
            screens.push(("edit", edit, false));
            let mut chosen = Menu::open(&trouble_plan).0;
            chosen.key(Key::Down);
            screens.push(("trouble-down", chosen, false));
            for (name, menu, failed) in &screens {
                let scene = Scene {
                    menu,
                    starts: 2,
                    notices: &notices,
                    stopped: failed.then_some(&stopped),
                };
                let mut layout = Layout::of(&sheet, &scene, width, height).unwrap();
                if *name == "menu" {
                    layout
                        .note(&sheet, "/boot/grub/grubenv was not written: the disk is read-only");
                }
                let mut pixels = vec![0; width * height];
                layout.paint(&sheet, &mut pixels);
                let file = dir.join(format!("{name}-{width}x{height}.png"));
                std::fs::write(&file, png(width, height, &pixels).unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn a_drawing_of_another_size_is_refused() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" width="10" height="10"/>"#;
        assert!(marks(svg).unwrap_err().contains("not 144 by 192"));
    }

    /// Writes `marks.bin` from the drawing.
    #[test]
    #[ignore = "writes kernel/lib/look/src/marks.bin; run by hand after the drawing changes"]
    fn draw_the_kernels_marks() {
        std::fs::write(top().join(MARKS_BIN), drawn()).unwrap();
    }
}
