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

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{ImageHrefResolver, Options, Tree};

use crate::process::step;
use crate::{Ctx, Error, Result};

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

#[cfg(test)]
mod tests {
    use std::path::Path;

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
