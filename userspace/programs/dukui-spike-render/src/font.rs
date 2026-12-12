//! One font, laid out without shaping, and its glyphs as outlines and as
//! cached coverage.
//!
//! The spike measures drawing, not shaping, so a run is the characters'
//! glyphs side by side at their advances: what Parley gives for Latin text
//! without kerning. Coverage masks are what section 36.2 caches: a glyph
//! rasterized once for its size, quarter-pixel position and kind of
//! anti-aliasing, then painted a run at a time.

use std::collections::HashMap;
use std::sync::Arc;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, HintingInstance, OutlinePen, SmoothMode, Target};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use vello_cpu::kurbo::{Affine, BezPath};
use vello_cpu::peniko::{Blob, FontData};

/// A font file and what the spike reads from it.
pub struct Font {
    bytes: Arc<Vec<u8>>,
    /// The same bytes as vello_cpu takes them.
    pub data: FontData,
}

/// A glyph of a laid-out run: its id and its pen position along the run,
/// in the run's own units.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub id: u32,
    pub x: f32,
}

/// How a glyph's coverage is anti-aliased (section 36.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Coverage {
    /// One coverage a pixel.
    Gray,
    /// Three coverages a pixel, for the red, green and blue stripes of a
    /// panel whose subpixels run in that order.
    Lcd,
}

/// A glyph's coverage, placed relative to its pen position on the
/// baseline.
pub struct Mask {
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    /// One byte a pixel for gray, three for LCD, row after row.
    pub alpha: Vec<u8>,
}

impl Font {
    pub fn load(bytes: Vec<u8>) -> Result<Font, String> {
        FontRef::new(&bytes).map_err(|error| format!("not a font: {error}"))?;
        let bytes = Arc::new(bytes);
        let data = FontData::new(Blob::new(bytes.clone()), 0);
        Ok(Font { bytes, data })
    }

    fn font_ref(&self) -> FontRef<'_> {
        FontRef::new(&self.bytes).expect("checked when the font was loaded")
    }

    /// The glyphs of `text` at `size` pixels, each at its advance.
    pub fn layout(&self, text: &str, size: f32) -> (Vec<Placed>, f32) {
        let font = self.font_ref();
        let charmap = font.charmap();
        let metrics = font.glyph_metrics(Size::new(size), LocationRef::default());
        let mut pen = 0.0;
        let mut placed = Vec::with_capacity(text.len());
        for ch in text.chars() {
            let id = charmap.map(ch).unwrap_or_default();
            placed.push(Placed { id: id.to_u32(), x: pen });
            pen += metrics.advance_width(id).unwrap_or(0.0);
        }
        (placed, pen)
    }

    /// The outline of glyph `id` at `size` pixels, y downward, with its
    /// pen position at the origin; hinted when `hinter` is given.
    pub fn outline(&self, id: u32, size: f32, hinter: Option<&HintingInstance>) -> BezPath {
        let font = self.font_ref();
        let outlines = font.outline_glyphs();
        let mut pen = PathPen(BezPath::new());
        if let Some(glyph) = outlines.get(GlyphId::new(id)) {
            let settings = match hinter {
                Some(hinter) => DrawSettings::hinted(hinter, false),
                None => DrawSettings::unhinted(Size::new(size), LocationRef::default()),
            };
            // A glyph that fails to draw is drawn as nothing, as a
            // renderer skips a broken glyph rather than the whole run.
            let _ = glyph.draw(settings, &mut pen);
        }
        pen.0.apply_affine(Affine::FLIP_Y);
        pen.0
    }

    /// The hinting instance for `size` pixels, for the kind of coverage
    /// it is drawn with.
    pub fn hinter(&self, size: f32, coverage: Coverage) -> Option<HintingInstance> {
        let font = self.font_ref();
        let mode = match coverage {
            Coverage::Gray => SmoothMode::Normal,
            Coverage::Lcd => SmoothMode::Lcd,
        };
        HintingInstance::new(&font.outline_glyphs(), Size::new(size), LocationRef::default(), Target::from(mode))
            .ok()
    }
}

/// Collects skrifa's outline as a kurbo path.
struct PathPen(BezPath);

impl OutlinePen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to((f64::from(cx0), f64::from(cy0)), (f64::from(x), f64::from(y)));
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(cx1), f64::from(cy1)),
            (f64::from(x), f64::from(y)),
        );
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

/// What a cached mask is for: section 36.2's key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    id: u32,
    /// The size in 1/64 pixels, as FreeType counts it.
    size: u32,
    /// The pen position's fraction, in quarter pixels; 0 when hinted,
    /// since hinting snaps glyphs to whole pixels.
    quarter: u8,
    coverage: Coverage,
    hinted: bool,
}

/// The glyph cache of section 36.2: coverage rasterized once and kept.
pub struct GlyphCache {
    masks: HashMap<Key, Arc<Mask>>,
    hinters: HashMap<(u32, Coverage), Option<HintingInstance>>,
    pub hinted: bool,
}

impl GlyphCache {
    pub fn new(hinted: bool) -> GlyphCache {
        GlyphCache { masks: HashMap::new(), hinters: HashMap::new(), hinted }
    }

    pub fn len(&self) -> usize {
        self.masks.len()
    }

    pub fn bytes(&self) -> usize {
        self.masks.values().map(|mask| mask.alpha.len()).sum()
    }

    /// The mask of glyph `id` at `size` pixels drawn at pen position `x`,
    /// and the whole pixel its left edge is counted from.
    pub fn mask(&mut self, font: &Font, id: u32, size: f32, x: f32, coverage: Coverage) -> (Arc<Mask>, i32) {
        let (whole, quarter) = if self.hinted {
            (x.round() as i32, 0)
        } else {
            let quarters = (x * 4.0).round() as i32;
            (quarters.div_euclid(4), quarters.rem_euclid(4) as u8)
        };
        let key = Key { id, size: (size * 64.0).round() as u32, quarter, coverage, hinted: self.hinted };
        if !self.masks.contains_key(&key) {
            let hinter = if self.hinted {
                self.hinters
                    .entry((key.size, coverage))
                    .or_insert_with(|| font.hinter(size, coverage))
                    .as_ref()
            } else {
                None
            };
            let mut outline = font.outline(id, size, hinter);
            outline.apply_affine(Affine::translate((f64::from(quarter) / 4.0, 0.0)));
            let mask = rasterize(&outline, coverage);
            self.masks.insert(key, Arc::new(mask));
        }
        (self.masks[&key].clone(), whole)
    }
}

/// FreeType's default LCD filter (FT_LCD_FILTER_DEFAULT): a five-tap FIR
/// over the subpixels that keeps color fringes faint, in 1/256ths.
const LCD_FILTER: [u32; 5] = [0x08, 0x4D, 0x56, 0x4D, 0x08];

/// Rasterizes a glyph's outline as coverage. LCD coverage is the outline
/// drawn at three times the width, filtered, then read three subpixels a
/// pixel, as ClearType and FreeType's LCD rendering do.
fn rasterize(outline: &BezPath, coverage: Coverage) -> Mask {
    use vello_cpu::kurbo::Shape;
    let bounds = outline.bounding_box();
    if bounds.is_zero_area() {
        return Mask { left: 0, top: 0, width: 0, height: 0, alpha: Vec::new() };
    }
    let left = bounds.x0.floor() as i32 - 1;
    let top = bounds.y0.floor() as i32;
    let width = (bounds.x1.ceil() as i32 + 1 - left) as usize;
    let height = (bounds.y1.ceil() as i32 - top) as usize;
    let across = match coverage {
        Coverage::Gray => 1,
        Coverage::Lcd => 3,
    };
    let Some(mut mask) = tiny_skia::Mask::new((width * across) as u32, height as u32) else {
        return Mask { left: 0, top: 0, width: 0, height: 0, alpha: Vec::new() };
    };
    let transform = tiny_skia::Transform::from_row(
        across as f32,
        0.0,
        0.0,
        1.0,
        -(left as f32) * across as f32,
        -(top as f32),
    );
    if let Some(path) = crate::backends::to_skia_path(outline) {
        mask.fill_path(&path, tiny_skia::FillRule::Winding, true, transform);
    }
    let alpha = match coverage {
        Coverage::Gray => mask.data().to_vec(),
        Coverage::Lcd => lcd_filter(mask.data(), width, height),
    };
    Mask { left, top, width, height, alpha }
}

/// Filters each row of subpixel coverage with [`LCD_FILTER`].
fn lcd_filter(subpixels: &[u8], width: usize, height: usize) -> Vec<u8> {
    let row_len = width * 3;
    let mut out = vec![0u8; row_len * height];
    for y in 0..height {
        let row = &subpixels[y * row_len..(y + 1) * row_len];
        for x in 0..row_len {
            let mut sum = 0;
            for (tap, weight) in LCD_FILTER.iter().enumerate() {
                let at = x as i64 + tap as i64 - 2;
                if (0..row_len as i64).contains(&at) {
                    sum += u32::from(row[at as usize]) * weight;
                }
            }
            out[y * row_len + x] = (sum / 256).min(255) as u8;
        }
    }
    out
}
