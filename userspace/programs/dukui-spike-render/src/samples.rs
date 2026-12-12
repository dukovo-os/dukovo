//! Text samples for the mockup canvas (section 36.2): one paragraph of UI
//! text at 13 px and scale 1, gray and LCD, each with and without
//! hinting, on the light and the dark surface, so the canvas can choose
//! whether LCD text and hinting are on by default.

use std::path::Path;

use crate::backends::{Backend, Frame, TinySkia};
use crate::font::Coverage;
use crate::scene::{Item, Rgba, Scene};
use crate::{Line, Run};

const LINES: &[&str] = &[
    "Quarterly review notes and the spring plan",
    "The budget figures are attached; please see the summary below.",
    "Meeting moved to room four on Tuesday at 9:41. Lunch is on us.",
    "Settings  Display  Sound  Network  Accounts  Privacy  Updates",
    "0123456789  Illegal 1l|I  rn m  The quick brown fox jumps over",
];

const WIDTH: usize = 520;
const HEIGHT: usize = 112;

pub fn write(run: &Run) {
    let looks = [
        ("gray", Coverage::Gray, false),
        ("gray-hinted", Coverage::Gray, true),
        ("lcd-rgb", Coverage::Lcd, false),
        ("lcd-rgb-hinted", Coverage::Lcd, true),
    ];
    let surfaces = [
        ("light", Rgba::opaque(255, 255, 255), Rgba::opaque(28, 30, 36)),
        ("dark", Rgba::opaque(30, 32, 38), Rgba::opaque(232, 234, 240)),
    ];
    if let Err(error) = std::fs::create_dir_all(&run.samples) {
        Line::new("samples").text("result", &format!("cannot make {}: {error}", run.samples.display())).print();
        return;
    }
    let label_height = 20;
    let (sheet_w, sheet_h) = (WIDTH * 2, (HEIGHT + label_height) * looks.len());
    let mut sheet = vec![255u8; sheet_w * sheet_h * 4];
    for (row, (look, coverage, hinted)) in looks.iter().enumerate() {
        for (column, (surface, background, ink)) in surfaces.iter().enumerate() {
            let mut scene = Scene::default();
            scene.items.push(Item::Fill {
                rect: vello_cpu::kurbo::Rect::new(0.0, 0.0, WIDTH as f64, HEIGHT as f64),
                radius: 0.0,
                paint: crate::scene::Paint::Solid(*background),
            });
            for (n, text) in LINES.iter().enumerate() {
                let (glyphs, _) = run.font.layout(text, 13.0);
                let baseline = 24.0 + n as f64 * 19.0;
                scene.items.push(Item::Text { x: 12.0, baseline, size: 13.0, color: *ink, glyphs });
            }
            let mut panel = vec![0u8; WIDTH * HEIGHT * 4];
            let mut backend = TinySkia::new(*coverage, *hinted, run.font.clone());
            backend.draw(&scene, Frame { target: &mut panel, width: WIDTH as u16, height: HEIGHT as u16, top: 0.0, scale: 1.0 });
            let name = format!("{look}-{surface}.png");
            save(&run.samples.join(&name), &panel, WIDTH, HEIGHT);
            let label = format!("{look} on {surface}");
            let mut label_scene = Scene::default();
            let (glyphs, _) = run.font.layout(&label, 11.0);
            label_scene.items.push(Item::Fill {
                rect: vello_cpu::kurbo::Rect::new(0.0, 0.0, WIDTH as f64, label_height as f64),
                radius: 0.0,
                paint: crate::scene::Paint::Solid(Rgba::opaque(236, 238, 242)),
            });
            label_scene.items.push(Item::Text { x: 8.0, baseline: 14.0, size: 11.0, color: Rgba::opaque(90, 96, 110), glyphs });
            let mut label_pixels = vec![0u8; WIDTH * label_height * 4];
            TinySkia::new(Coverage::Gray, false, run.font.clone()).draw(
                &label_scene,
                Frame { target: &mut label_pixels, width: WIDTH as u16, height: label_height as u16, top: 0.0, scale: 1.0 },
            );
            let top = row * (HEIGHT + label_height);
            paste(&mut sheet, sheet_w, &label_pixels, WIDTH, label_height, column * WIDTH, top);
            paste(&mut sheet, sheet_w, &panel, WIDTH, HEIGHT, column * WIDTH, top + label_height);
        }
    }
    let path = run.samples.join("text-samples-sheet.png");
    save(&path, &sheet, sheet_w, sheet_h);
    Line::new("samples").text("result", &format!("wrote 8 panels and {}", path.display())).print();
}

fn paste(sheet: &mut [u8], sheet_w: usize, panel: &[u8], w: usize, h: usize, x: usize, y: usize) {
    for row in 0..h {
        let at = ((y + row) * sheet_w + x) * 4;
        sheet[at..at + w * 4].copy_from_slice(&panel[row * w * 4..(row + 1) * w * 4]);
    }
}

fn save(path: &Path, pixels: &[u8], width: usize, height: usize) {
    let saved = tiny_skia::PixmapRef::from_bytes(pixels, width as u32, height as u32)
        .ok_or_else(|| "the pixels are not their size".to_string())
        .and_then(|pixmap| pixmap.save_png(path).map_err(|error| error.to_string()));
    if let Err(error) = saved {
        Line::new("samples").text("result", &format!("cannot save {}: {error}", path.display())).print();
    }
}
