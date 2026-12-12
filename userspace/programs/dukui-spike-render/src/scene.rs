//! The scenes the spike draws, as display lists in logical units.
//!
//! A scene is what DukUI's UI thread would record for a window: fills,
//! rounded rectangles, a gradient and runs of text, already laid out.
//! Every backend draws the same list, at a scale and from a row, so
//! their times and pixels compare.

use vello_cpu::kurbo::Rect;

use crate::font::{Font, Placed};

/// A color in sRGB values, straight alpha, as design tokens are.
#[derive(Clone, Copy, Debug)]
pub struct Rgba(pub [u8; 4]);

impl Rgba {
    pub const fn opaque(r: u8, g: u8, b: u8) -> Rgba {
        Rgba([r, g, b, 255])
    }
    pub const fn with_alpha(self, a: u8) -> Rgba {
        Rgba([self.0[0], self.0[1], self.0[2], a])
    }
}

#[derive(Clone, Debug)]
pub enum Paint {
    Solid(Rgba),
    /// A linear gradient from `from` to `to`, its ramp already built as
    /// sRGB stops (section 36.3: DukUI builds Oklab ramps itself and hands
    /// the renderer sRGB stops).
    Linear { from: (f64, f64), to: (f64, f64), stops: Vec<(f32, Rgba)> },
}

#[derive(Clone, Debug)]
pub enum Item {
    Fill { rect: Rect, radius: f64, paint: Paint },
    Text { x: f64, baseline: f64, size: f32, color: Rgba, glyphs: Vec<Placed> },
}

impl Item {
    /// The logical rows the item may touch.
    pub fn rows(&self) -> (f64, f64) {
        match self {
            Item::Fill { rect, .. } => (rect.y0, rect.y1),
            Item::Text { baseline, size, .. } => {
                (baseline - f64::from(*size) * 1.1, baseline + f64::from(*size) * 0.35)
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub items: Vec<Item>,
}

impl Scene {
    fn fill(&mut self, x: f64, y: f64, w: f64, h: f64, radius: f64, color: Rgba) {
        let rect = Rect::new(x, y, x + w, y + h);
        self.items.push(Item::Fill { rect, radius, paint: Paint::Solid(color) });
    }

    fn text(&mut self, font: &Font, x: f64, baseline: f64, size: f32, color: Rgba, text: &str) {
        let (glyphs, _) = font.layout(text, size);
        self.items.push(Item::Text { x, baseline, size, color, glyphs });
    }

    /// The items that touch logical rows `top..bottom`, in order.
    pub fn within(&self, top: f64, bottom: f64) -> Scene {
        let items = self
            .items
            .iter()
            .filter(|item| {
                let (y0, y1) = item.rows();
                y1 > top && y0 < bottom
            })
            .cloned()
            .collect();
        Scene { items }
    }

    pub fn glyph_count(&self) -> usize {
        self.items
            .iter()
            .map(|item| match item {
                Item::Text { glyphs, .. } => glyphs.len(),
                Item::Fill { .. } => 0,
            })
            .sum()
    }
}

const SURFACE: Rgba = Rgba::opaque(250, 250, 252);
const SIDEBAR: Rgba = Rgba::opaque(238, 240, 244);
const INK: Rgba = Rgba::opaque(28, 30, 36);
const MUTED: Rgba = Rgba::opaque(98, 104, 118);
const ACCENT: Rgba = Rgba::opaque(46, 108, 230);
const LINE: Rgba = Rgba::opaque(222, 225, 232);

/// Words for text that looks like mail and notes without meaning anything.
const WORDS: &[&str] = &[
    "the", "quarterly", "review", "notes", "from", "Tuesday", "and", "a", "draft", "of",
    "plan", "for", "spring", "with", "budget", "figures", "attached", "please", "see",
    "summary", "below", "meeting", "moved", "to", "room", "four", "lunch", "is", "on",
    "us", "thanks", "everyone", "photos", "trip", "garden", "invoice", "number",
];

/// Deterministic text of `count` words starting at word `seed`.
pub fn words(seed: usize, count: usize) -> String {
    let mut text = String::new();
    for n in 0..count {
        if n > 0 {
            text.push(' ');
        }
        text.push_str(WORDS[(seed * 7 + n * 13 + n * n) % WORDS.len()]);
    }
    text
}

/// A window of UI text: a title bar and about 60 lines of 13 px text,
/// the window `w` by `h` logical pixels. Line `n` is at the baseline
/// `text_line_baseline(n)`.
pub fn text_window(font: &Font, w: f64, h: f64) -> Scene {
    let mut scene = Scene::default();
    scene.fill(0.0, 0.0, w, h, 0.0, SURFACE);
    scene.fill(0.0, 0.0, w, 36.0, 0.0, SIDEBAR);
    scene.text(font, 16.0, 23.0, 13.0, INK, "Notes - quarterly review.txt");
    let mut line = 0;
    while text_line_baseline(line) < h - 8.0 {
        let count = 14 + (line * 5) % 11;
        scene.text(font, 24.0, text_line_baseline(line), 13.0, INK, &words(line, count));
        line += 1;
    }
    scene
}

pub fn text_line_baseline(line: usize) -> f64 {
    60.0 + line as f64 * 17.0
}

/// The height of a list row, logical pixels.
pub const ROW: f64 = 64.0;

/// List row `n` of a mail list, at logical `y`, `w` wide from `x`: an
/// avatar, a sender, a subject and a separator.
fn list_row(scene: &mut Scene, font: &Font, x: f64, y: f64, w: f64, n: usize) {
    if n % 9 == 3 {
        scene.fill(x, y, w, ROW, 0.0, ACCENT.with_alpha(28));
    }
    scene.fill(x + 12.0, y + 14.0, 36.0, 36.0, 18.0, Rgba::opaque(120 + (n * 37 % 120) as u8, 140, 200));
    scene.text(font, x + 60.0, y + 26.0, 13.0, INK, &format!("Sender {n}"));
    scene.text(font, x + 60.0, y + 46.0, 12.0, MUTED, &words(n, 7));
    scene.fill(x + 60.0, y + ROW - 1.0, w - 60.0, 1.0, 0.0, LINE);
}

/// The rows of a list that scrolls in a window `w` wide: rows `first..`
/// placed from logical y = `first * ROW`, as many as fill `height`.
pub fn list_rows(font: &Font, w: f64, first: usize, height: f64) -> Scene {
    let mut scene = Scene::default();
    let rows = (height / ROW).ceil() as usize + 1;
    for n in first..first + rows {
        let y = n as f64 * ROW;
        scene.fill(0.0, y, w, ROW, 0.0, SURFACE);
        list_row(&mut scene, font, 0.0, y, w, n);
    }
    scene
}

/// A Mail-like window `w` by `h` logical pixels: a sidebar, a gradient
/// header, a list, a reading pane, buttons, and a translucent menu with
/// its shadow over them.
pub fn mail(font: &Font, w: f64, h: f64) -> Scene {
    let mut scene = Scene::default();
    scene.fill(0.0, 0.0, w, h, 0.0, SURFACE);
    let header = Paint::Linear {
        from: (0.0, 0.0),
        to: (w, 0.0),
        stops: vec![
            (0.0, Rgba::opaque(64, 92, 214)),
            (0.5, Rgba::opaque(118, 86, 208)),
            (1.0, Rgba::opaque(190, 92, 170)),
        ],
    };
    scene.items.push(Item::Fill { rect: Rect::new(0.0, 0.0, w, 52.0), radius: 0.0, paint: header });
    scene.text(font, 20.0, 32.0, 15.0, Rgba::opaque(255, 255, 255), "Mail");
    for (n, label) in ["Reply", "Forward", "Archive", "Delete"].iter().enumerate() {
        let x = w - 420.0 + n as f64 * 100.0;
        scene.fill(x, 10.0, 88.0, 32.0, 8.0, Rgba::opaque(255, 255, 255).with_alpha(56));
        scene.text(font, x + 18.0, 31.0, 13.0, Rgba::opaque(255, 255, 255), label);
    }
    let sidebar = 220.0;
    scene.fill(0.0, 52.0, sidebar, h - 52.0, 0.0, SIDEBAR);
    for (n, folder) in ["Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash", "Family", "Work"]
        .iter()
        .enumerate()
    {
        let y = 72.0 + n as f64 * 32.0;
        if n == 0 {
            scene.fill(8.0, y - 4.0, sidebar - 16.0, 30.0, 6.0, ACCENT.with_alpha(40));
        }
        scene.text(font, 24.0, y + 16.0, 13.0, INK, folder);
    }
    let list_w = 400.0;
    let mut y = 52.0;
    let mut n = 0;
    while y < h {
        list_row(&mut scene, font, sidebar, y, list_w, n);
        y += ROW;
        n += 1;
    }
    let pane = sidebar + list_w + 1.0;
    scene.fill(pane - 1.0, 52.0, 1.0, h - 52.0, 0.0, LINE);
    scene.text(font, pane + 32.0, 100.0, 20.0, INK, "Quarterly review notes and the spring plan");
    scene.text(font, pane + 32.0, 126.0, 13.0, MUTED, "From Sender 3 to everyone, Tuesday 9:41");
    let mut line = 0;
    let mut baseline = 170.0;
    while baseline < h - 120.0 {
        let count = 12 + (line * 3) % 9;
        scene.text(font, pane + 32.0, baseline, 14.0, INK, &words(line + 40, count));
        baseline += if line % 6 == 5 { 34.0 } else { 21.0 };
        line += 1;
    }
    // A menu open over the list, with a soft shadow of stacked
    // translucent fills: the translucent tokens section 36.3 blends.
    let (mx, my) = (sidebar + 180.0, 200.0);
    for spread in (1..=6).rev() {
        let s = f64::from(spread) * 2.0;
        scene.fill(mx - s, my - s + 4.0, 220.0 + 2.0 * s, 260.0 + 2.0 * s, 10.0 + s, Rgba([0, 0, 0, 10]));
    }
    scene.fill(mx, my, 220.0, 260.0, 10.0, Rgba::opaque(255, 255, 255).with_alpha(236));
    for (n, item) in ["Open", "Reply all", "Mark as read", "Move to", "Print", "Delete"].iter().enumerate()
    {
        let row = my + 12.0 + n as f64 * 40.0;
        if n == 2 {
            scene.fill(mx + 6.0, row, 208.0, 36.0, 6.0, ACCENT.with_alpha(220));
        }
        let color = if n == 2 { Rgba::opaque(255, 255, 255) } else { INK };
        scene.text(font, mx + 20.0, row + 23.0, 13.0, color, item);
    }
    scene
}

/// A page of a navigation stack holding a list, `w` by `h`.
pub fn list_page(font: &Font, w: f64, h: f64) -> Scene {
    let mut scene = Scene::default();
    scene.fill(0.0, 0.0, w, h, 0.0, SURFACE);
    scene.fill(0.0, 0.0, w, 52.0, 0.0, SIDEBAR);
    scene.text(font, 56.0, 32.0, 15.0, INK, "Archive");
    scene.fill(12.0, 12.0, 28.0, 28.0, 14.0, ACCENT.with_alpha(60));
    let mut y = 52.0;
    let mut n = 100;
    while y < h {
        list_row(&mut scene, font, 0.0, y, w, n);
        y += ROW;
        n += 1;
    }
    scene
}

/// 20,000 glyphs of 13 px text filling a window `w` logical pixels wide,
/// line after line (section 36.2's measure, at 3840 by 2160 and scale 2).
pub fn glyph_wall(font: &Font, w: f64, glyphs: usize) -> Scene {
    let mut scene = Scene::default();
    scene.fill(0.0, 0.0, w, 4096.0, 0.0, SURFACE);
    let mut left = glyphs;
    let mut line = 0;
    while left > 0 {
        let mut text = String::new();
        let mut seed = line;
        loop {
            let next = words(seed, 1);
            if text.len() + next.len() + 1 > left {
                break;
            }
            let (_, width) = font.layout(&format!("{text} {next}"), 13.0);
            if f64::from(width) > w - 8.0 {
                break;
            }
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&next);
            seed += 1;
        }
        if text.is_empty() {
            text = "a".repeat(left.min(10));
        }
        left -= text.chars().count();
        scene.text(font, 4.0, 12.0 + line as f64 * 14.4, 13.0, INK, &text);
        line += 1;
    }
    scene
}
