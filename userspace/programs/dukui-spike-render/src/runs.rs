//! The scenes of the renderer spike, each measured with every backend.
//!
//! Display lists are built and laid out before any timing starts, as the
//! UI thread hands the render thread lists it already built; what is
//! timed is what the render thread does with them (section 38.1).

use std::sync::Arc;

use fearless_simd::Level;
use vello_cpu::RenderMode;

use crate::backends::{Backend, Frame, Text, TinySkia, Vello};
use crate::copy::{self, write_rows_non_temporal, write_rows_ordinary};
use crate::font::{Coverage, Font};
use crate::own_f16::OwnF16;
use crate::scene::{self, Scene};
use crate::{Line, Run, Stats};

pub fn run(name: &str, run: &Run) {
    match name {
        "copy" => copy_rows(run),
        "text-window" => text_window(run),
        "scroll-1080" => scroll(run, 1.0, "scroll-1080"),
        "scroll-4k" => scroll(run, 2.0, "scroll-4k"),
        "redraw-4k" => redraw(run),
        "resize-4k" => resize(run),
        "page-push-4k" => page_push(run),
        "glyphs-4k" => glyphs(run),
        "simd-levels" => simd_levels(run),
        "memory-10-windows" => memory(run),
        "samples" => crate::samples::write(run),
        "snapshots" => snapshots(run),
        "color-glyphs" => color_glyphs(run),
        _ => unreachable!("main checks the scene's name"),
    }
}

/// How many backends the window scenes compare.
const WINDOW_BACKENDS: usize = 5;

/// Window-scene backend `n`: vello_cpu's 8-bit pipeline with its glyphs as
/// shipped and with cached masks, its float pipeline with masks,
/// tiny-skia with masks, and the own half-float stage with masks.
fn window_backend(n: usize, font: &Arc<Font>) -> Box<dyn Backend> {
    let level = Level::new();
    let gray = Text::Masks(Coverage::Gray);
    match n {
        0 => Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Outlines, false, level, font.clone())),
        1 => Box::new(Vello::new(RenderMode::OptimizeSpeed, gray, false, level, font.clone())),
        2 => Box::new(Vello::new(RenderMode::OptimizeQuality, gray, false, level, font.clone())),
        3 => Box::new(TinySkia::new(Coverage::Gray, false, font.clone())),
        _ => Box::new(OwnF16::new(Coverage::Gray, false, level, font.clone())),
    }
}

/// A window's pixels, 4 bytes each.
fn pixels(width: usize, height: usize) -> Vec<u8> {
    vec![0u8; width * height * 4]
}

/// Draws `scene` into all of `target`.
fn draw(backend: &mut dyn Backend, scene: &Scene, target: &mut [u8], size: (usize, usize), scale: f64) {
    let frame = Frame { target, width: size.0 as u16, height: size.1 as u16, top: 0.0, scale };
    backend.draw(scene, frame);
}

/// The row where a frame's two bands meet: half way, on a multiple of 16
/// rows, so neither band splits a tile.
fn band_split(height: usize) -> usize {
    height / 2 / 16 * 16
}

/// A scene cut into the two bands of [`band_split`], by logical rows.
fn bands(scene: &Scene, height: usize, scale: f64) -> [Scene; 2] {
    let split = band_split(height) as f64 / scale;
    [scene.within(0.0, split), scene.within(split, height as f64 / scale)]
}

/// Draws a frame at a width of two threads (section 38.2): each band by
/// its own backend, the second on a thread of its own. A pool would keep
/// that thread; spawning it costs some tens of microseconds a frame here.
fn draw_two(pair: &mut [Box<dyn Backend>], bands: &[Scene; 2], target: &mut [u8], size: (usize, usize), scale: f64) {
    let (width, height) = size;
    let split = band_split(height);
    let (upper, lower) = target.split_at_mut(split * width * 4);
    let (first, second) = pair.split_at_mut(1);
    std::thread::scope(|scope| {
        let lower_band = &bands[1];
        let second = &mut second[0];
        scope.spawn(move || {
            let frame = Frame { target: lower, width: width as u16, height: (height - split) as u16, top: split as f64, scale };
            second.draw(lower_band, frame);
        });
        let frame = Frame { target: upper, width: width as u16, height: split as u16, top: 0.0, scale };
        first[0].draw(&bands[0], frame);
    });
}

/// How two pictures of the same size differ: in how many bytes, by how
/// much at most, and over which rows.
struct Difference {
    bytes: usize,
    largest: u8,
    first_row: usize,
    last_row: usize,
}

impl Difference {
    fn of(a: &[u8], b: &[u8], width: usize) -> Difference {
        let mut difference = Difference { bytes: 0, largest: 0, first_row: usize::MAX, last_row: 0 };
        for (i, (x, y)) in a.iter().zip(b).enumerate() {
            if x != y {
                let row = i / (width * 4);
                difference.bytes += 1;
                difference.largest = difference.largest.max(x.abs_diff(*y));
                difference.first_row = difference.first_row.min(row);
                difference.last_row = row;
            }
        }
        difference
    }

    fn rows(&self) -> String {
        if self.bytes == 0 { "none".into() } else { format!("{}..={}", self.first_row, self.last_row) }
    }
}

fn size_text(size: (usize, usize)) -> String {
    format!("{}x{}", size.0, size.1)
}

/// A window of text at 1920 by 1080: drawn whole, and with one line
/// damaged, as a key typed in it redraws.
fn text_window(run: &Run) {
    let size = (1920, 1080);
    let scene = scene::text_window(&run.font, 1920.0, 1080.0);
    let baseline = scene::text_line_baseline(20);
    let top = ((baseline - 16.0) / 4.0).floor() as usize * 4;
    let rows = 24;
    let line = scene.within(top as f64, (top + rows) as f64);
    let mut target = pixels(size.0, size.1);
    for n in 0..WINDOW_BACKENDS {
        let mut backend = window_backend(n, &run.font);
        let full = run.budget.measure(|| draw(backend.as_mut(), &scene, &mut target, size, 1.0));
        Line::new("text-window")
            .text("backend", &backend.name())
            .text("what", "full redraw")
            .whole("threads", 1)
            .text("size", &size_text(size))
            .number("scale", 1.0)
            .whole("glyphs", scene.glyph_count() as u64)
            .stats(&full)
            .print();
        let band = &mut target[top * size.0 * 4..(top + rows) * size.0 * 4];
        let typing = run.budget.measure(|| {
            let frame = Frame { target: &mut *band, width: size.0 as u16, height: rows as u16, top: top as f64, scale: 1.0 };
            backend.draw(&line, frame);
        });
        Line::new("text-window")
            .text("backend", &backend.name())
            .text("what", "one line damaged (typing)")
            .whole("threads", 1)
            .text("size", &format!("{}x{rows}", size.0))
            .number("scale", 1.0)
            .stats(&typing)
            .print();
    }
}

/// A full-window scroll of a list (section 35.4): the list is a ring of
/// rows holding the view and a screen's height on each side; each frame
/// draws only the rows that came in, then composites the view from the
/// ring into the buffer in one or two pieces.
fn scroll(run: &Run, scale: f64, name: &str) {
    let width = (1920.0 * scale) as usize;
    let view = (1080.0 * scale) as usize;
    let step = (30.0 * scale) as usize;
    let ring_rows = view * 3;
    let frames = run.budget.most + run.budget.warmup + 4;
    // Each frame's new rows as their own display list: the list's rows
    // that reach content rows `top..top + step`, `top` in device pixels.
    let new_rows: Vec<(usize, Scene)> = (0..frames)
        .map(|frame| {
            let top = frame * step + 2 * view;
            let first = (top as f64 / scale / scene::ROW) as usize;
            let rows = scene::list_rows(&run.font, 1920.0, first, step as f64 / scale + scene::ROW);
            (top, rows.within(top as f64 / scale, (top + step) as f64 / scale))
        })
        .collect();
    let mut ring = pixels(width, ring_rows);
    let mut buffer = pixels(width, view);
    let row_bytes = width * 4;
    // Composites the view whose first content row is `offset` from the
    // ring into the buffer, with `write`.
    let composite = |ring: &[u8], buffer: &mut [u8], offset: usize, write: fn(&mut [u8], &[u8])| {
        let start = offset % ring_rows;
        let first = view.min(ring_rows - start);
        write(&mut buffer[..first * row_bytes], &ring[start * row_bytes..(start + first) * row_bytes]);
        if first < view {
            write(&mut buffer[first * row_bytes..], &ring[..(view - first) * row_bytes]);
        }
    };
    let size = (width, view);
    for n in 0..WINDOW_BACKENDS {
        let mut backend = window_backend(n, &run.font);
        let mut frame = 0;
        let stats = run.budget.measure(|| {
            let (top, rows) = &new_rows[frame % new_rows.len()];
            draw_into_ring(backend.as_mut(), rows, &mut ring, ring_rows, width, *top, step, scale);
            composite(&ring, &mut buffer, frame * step + view, write_rows_ordinary);
            frame += 1;
        });
        Line::new(name)
            .text("backend", &backend.name())
            .text("what", "frame: new rows drawn, view composited with ordinary stores")
            .whole("threads", 1)
            .text("size", &size_text(size))
            .number("scale", scale)
            .whole("rows_drawn", step as u64)
            .stats(&stats)
            .print();
    }
    for (label, write) in [
        ("ordinary", write_rows_ordinary as fn(&mut [u8], &[u8])),
        ("non-temporal", write_rows_non_temporal),
    ] {
        let mut frame = 0;
        let stats = run.budget.measure(|| {
            composite(&ring, &mut buffer, frame * step + view, write);
            frame += 1;
        });
        Line::new(name)
            .text("backend", "composite only")
            .text("what", &format!("view composited from the ring, {label} stores"))
            .text("size", &size_text(size))
            .number("scale", scale)
            .number("mb_moved_per_frame", (2 * view * row_bytes) as f64 / 1e6)
            .stats(&stats)
            .print();
    }
}

/// Draws the content rows `top..top + step` into the ring, where content
/// row `y` is ring row `y % ring_rows`: one band, or two where it wraps.
#[allow(clippy::too_many_arguments)]
fn draw_into_ring(
    backend: &mut dyn Backend,
    rows: &Scene,
    ring: &mut [u8],
    ring_rows: usize,
    width: usize,
    top: usize,
    step: usize,
    scale: f64,
) {
    let start = top % ring_rows;
    let first = step.min(ring_rows - start);
    let row_bytes = width * 4;
    let mut pieces = vec![(start, top, first)];
    if first < step {
        pieces.push((0, top + first, step - first));
    }
    for (at, content, count) in pieces {
        let target = &mut ring[at * row_bytes..(at + count) * row_bytes];
        let frame = Frame { target, width: width as u16, height: count as u16, top: content as f64, scale };
        backend.draw(rows, frame);
    }
}

/// A full redraw of a Mail-like window at 3840 by 2160 and scale 2, on
/// one thread and at a frame's width of two.
fn redraw(run: &Run) {
    let size = (3840, 2160);
    let scene = scene::mail(&run.font, 1920.0, 1080.0);
    let halves = bands(&scene, size.1, 2.0);
    let mut target = pixels(size.0, size.1);
    for n in 0..WINDOW_BACKENDS {
        let mut backend = window_backend(n, &run.font);
        let one = run.budget.measure(|| draw(backend.as_mut(), &scene, &mut target, size, 2.0));
        backend.set_compare_pixels(true);
        draw(backend.as_mut(), &scene, &mut target, size, 2.0);
        let alone = target.clone();
        let mut pair = vec![window_backend(n, &run.font), window_backend(n, &run.font)];
        let two = run.budget.measure(|| draw_two(&mut pair, &halves, &mut target, size, 2.0));
        for backend in &mut pair {
            backend.set_compare_pixels(true);
        }
        draw_two(&mut pair, &halves, &mut target, size, 2.0);
        let difference = Difference::of(&alone, &target, size.0);
        for (threads, stats) in [(1, &one), (2, &two)] {
            Line::new("redraw-4k")
                .text("backend", &backend.name())
                .text("what", "full redraw")
                .whole("threads", threads)
                .text("size", &size_text(size))
                .number("scale", 2.0)
                .whole("glyphs", scene.glyph_count() as u64)
                .flag("same_pixels_as_one_thread", difference.bytes == 0)
                .whole("bytes_differing", difference.bytes as u64)
                .whole("largest_difference", u64::from(difference.largest))
                .text("rows_differing", &difference.rows())
                .stats(stats)
                .print();
        }
    }
}

/// The window sizes of a drag from 1920 by 1080 to 3840 by 2160.
fn drag_sizes(steps: usize) -> Vec<(usize, usize)> {
    (0..steps)
        .map(|k| {
            let w = 1920 + 1920 * k / (steps - 1);
            let h = 1080 + 1080 * k / (steps - 1);
            (w / 2 * 2, h / 2 * 2)
        })
        .collect()
}

/// A resize by dragging an edge at scale 2: each step a new buffer of the
/// new size, a new context for it, and a full redraw (section 35.5),
/// counted with the buffer's allocation and the page faults of its
/// first touch.
fn resize(run: &Run) {
    let steps = if run.quick { 10 } else { 30 };
    let passes = if run.quick { 1 } else { 3 };
    let grow = drag_sizes(steps);
    let scenes: Vec<(Scene, [Scene; 2])> = grow
        .iter()
        .map(|&(w, h)| {
            let scene = scene::mail(&run.font, w as f64 / 2.0, h as f64 / 2.0);
            let halves = bands(&scene, h, 2.0);
            (scene, halves)
        })
        .collect();
    for (direction, order) in [("grow", (0..steps).collect::<Vec<_>>()), ("shrink", (0..steps).rev().collect())] {
        for threads in [1usize, 2] {
            for n in 0..WINDOW_BACKENDS {
                let mut backends: Vec<Box<dyn Backend>> = (0..threads).map(|_| window_backend(n, &run.font)).collect();
                let mut ms = Vec::new();
                let mut faults = Vec::new();
                let mut buffer = Vec::new();
                for pass in 0..=passes {
                    for &k in &order {
                        let size = grow[k];
                        let before = copy::faults();
                        let start = std::time::Instant::now();
                        buffer = pixels(size.0, size.1);
                        if threads == 1 {
                            draw(backends[0].as_mut(), &scenes[k].0, &mut buffer, size, 2.0);
                        } else {
                            draw_two(&mut backends, &scenes[k].1, &mut buffer, size, 2.0);
                        }
                        let elapsed = start.elapsed().as_secs_f64() * 1e3;
                        if pass > 0 {
                            ms.push(elapsed);
                            if let (Some(before), Some(after)) = (before, copy::faults()) {
                                faults.push(after - before);
                            }
                        }
                    }
                }
                drop(buffer);
                faults.sort_unstable();
                let mut line = Line::new("resize-4k")
                    .text("backend", &backends[0].name())
                    .text("what", &format!("{direction} drag, each step a new buffer and a full redraw"))
                    .whole("threads", threads as u64)
                    .text("size", "1920x1080..3840x2160")
                    .number("scale", 2.0)
                    .whole("steps", steps as u64);
                if let Some(median) = faults.get(faults.len() / 2) {
                    line = line.whole("page_faults_per_step_median", *median);
                }
                line.stats(&Stats::of(ms)).print();
            }
        }
    }
}

/// A page push at 3840 by 2160 and scale 2 (section 35.4): the first
/// frame draws the new page into a layer from the pool and composites the
/// slide's first frame; the slide's other frames only composite.
fn page_push(run: &Run) {
    let size = (3840, 2160);
    let row_bytes = size.0 * 4;
    let old_page = scene::mail(&run.font, 1920.0, 1080.0);
    let new_page = scene::list_page(&run.font, 1920.0, 1080.0);
    let mut old_layer = pixels(size.0, size.1);
    let mut new_layer = pixels(size.0, size.1);
    let mut buffer = pixels(size.0, size.1);
    window_backend(0, &run.font).draw(&old_page, Frame { target: &mut old_layer, width: 3840, height: 2160, top: 0.0, scale: 2.0 });
    // The slide: 18 frames (300 ms at 60 Hz) easing the new page in from
    // the right while the old one moves left at a third of its speed.
    let offsets: Vec<usize> = (1..=18)
        .map(|f| {
            let t = f as f64 / 18.0;
            let eased = 1.0 - (1.0 - t).powi(3);
            ((1.0 - eased) * size.0 as f64) as usize
        })
        .collect();
    let composite = |buffer: &mut [u8], old: &[u8], new: &[u8], offset: usize, write: fn(&mut [u8], &[u8])| {
        let shift = (size.0 - offset) / 3;
        for y in 0..size.1 {
            let row = &mut buffer[y * row_bytes..(y + 1) * row_bytes];
            let (left, right) = row.split_at_mut(offset * 4);
            write(left, &old[y * row_bytes + shift * 4..y * row_bytes + (shift + offset) * 4]);
            write(right, &new[y * row_bytes..y * row_bytes + (size.0 - offset) * 4]);
        }
    };
    for n in 0..WINDOW_BACKENDS {
        let mut backend = window_backend(n, &run.font);
        let first = run.budget.measure(|| {
            draw(backend.as_mut(), &new_page, &mut new_layer, size, 2.0);
            composite(&mut buffer, &old_layer, &new_layer, offsets[0], write_rows_non_temporal);
        });
        Line::new("page-push-4k")
            .text("backend", &backend.name())
            .text("what", "first frame: new page drawn into a pooled layer, slide composited")
            .whole("threads", 1)
            .text("size", &size_text(size))
            .number("scale", 2.0)
            .stats(&first)
            .print();
    }
    for (label, write) in [
        ("ordinary", write_rows_ordinary as fn(&mut [u8], &[u8])),
        ("non-temporal", write_rows_non_temporal),
    ] {
        let mut frame = 0;
        let slide = run.budget.measure(|| {
            composite(&mut buffer, &old_layer, &new_layer, offsets[frame % offsets.len()], write);
            frame += 1;
        });
        Line::new("page-push-4k")
            .text("backend", "composite only")
            .text("what", &format!("slide frame: two layers composited, {label} stores"))
            .text("size", &size_text(size))
            .number("scale", 2.0)
            .stats(&slide)
            .print();
    }
}

/// 20,000 glyphs at 3840 by 2160 and scale 2, gray and LCD, by every way
/// each backend has of drawing text (section 36.2, fact 2).
fn glyphs(run: &Run) {
    let size = (3840, 2160);
    let scene = scene::glyph_wall(&run.font, 1920.0, 20_000);
    let glyph_count = scene.glyph_count();
    let level = Level::new();
    let font = &run.font;
    let gray = Coverage::Gray;
    let lcd = Coverage::Lcd;
    let makers: Vec<Box<dyn Fn() -> Box<dyn Backend>>> = vec![
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Outlines, false, level, font.clone()))),
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Outlines, true, level, font.clone()))),
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Atlas, false, level, font.clone()))),
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Masks(gray), false, level, font.clone()))),
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Masks(lcd), false, level, font.clone()))),
        Box::new(|| Box::new(Vello::new(RenderMode::OptimizeQuality, Text::Outlines, false, level, font.clone()))),
        Box::new(|| Box::new(TinySkia::new(gray, false, font.clone()))),
        Box::new(|| Box::new(TinySkia::new(lcd, false, font.clone()))),
        Box::new(|| Box::new(OwnF16::new(gray, false, level, font.clone()))),
        Box::new(|| Box::new(OwnF16::new(lcd, false, level, font.clone()))),
    ];
    let mut target = pixels(size.0, size.1);
    for make in &makers {
        let mut backend = make();
        let cold = std::time::Instant::now();
        draw(backend.as_mut(), &scene, &mut target, size, 2.0);
        let cold_ms = cold.elapsed().as_secs_f64() * 1e3;
        let stats = run.budget.measure(|| draw(backend.as_mut(), &scene, &mut target, size, 2.0));
        let (masks, bytes) = backend.cache();
        Line::new("glyphs-4k")
            .text("backend", &backend.name())
            .text("what", "a window of 20,000 glyphs, drawn whole")
            .whole("threads", 1)
            .text("size", &size_text(size))
            .number("scale", 2.0)
            .whole("glyphs", glyph_count as u64)
            .number("ns_per_glyph", stats.median * 1e6 / glyph_count as f64)
            .number("first_frame_ms", cold_ms)
            .whole("cached_masks", masks as u64)
            .whole("cached_bytes", bytes as u64)
            .stats(&stats)
            .print();
    }
}

/// How far each SIMD level's pixels differ from the scalar level's, for
/// the Mail window at 3840 by 2160 (fact 2), and what each level costs.
fn simd_levels(run: &Run) {
    let size = (3840, 2160);
    let scene = scene::mail(&run.font, 1920.0, 1080.0);
    let levels = [("detected", Level::new()), ("baseline", Level::baseline()), ("scalar", Level::fallback())];
    let quick = crate::Budget { warmup: 1, time: std::time::Duration::from_millis(800), least: 3, most: 40 };
    for kind in 0..3 {
        let mut reference = None;
        for (label, level) in levels.iter().rev() {
            let mut backend: Box<dyn Backend> = match kind {
                0 => Box::new(Vello::new(RenderMode::OptimizeSpeed, Text::Outlines, false, *level, run.font.clone())),
                1 => Box::new(Vello::new(RenderMode::OptimizeQuality, Text::Outlines, false, *level, run.font.clone())),
                _ => Box::new(OwnF16::new(Coverage::Gray, false, *level, run.font.clone())),
            };
            let mut target = pixels(size.0, size.1);
            // Timed as the other scenes time it; own-f16 then writes its
            // half-float picture out as sRGB bytes once, untimed, to compare.
            let stats = quick.measure(|| draw(backend.as_mut(), &scene, &mut target, size, 2.0));
            backend.set_compare_pixels(true);
            draw(backend.as_mut(), &scene, &mut target, size, 2.0);
            let reference = reference.get_or_insert_with(|| target.clone());
            let difference = Difference::of(&target, reference, size.0);
            let (differing, most) = (difference.bytes, difference.largest);
            Line::new("simd-levels")
                .text("backend", &backend.name())
                .text("what", "Mail window, pixels against the scalar level's")
                .text("level", label)
                .text("level_detail", format!("{level:?}").split('(').next().unwrap_or(""))
                .text("size", &size_text(size))
                .whole("bytes_differing", differing as u64)
                .whole("largest_difference", u64::from(most))
                .stats(&stats)
                .print();
        }
    }
}

/// Ten windows at 3840 by 2160 and scale 2, three visible and seven
/// hidden (section 44.1's "Ten apps at 4K" row): what sections 35.3 and
/// 35.4 say each keeps, allocated and touched, and what the system then
/// counts for the process.
fn memory(_run: &Run) {
    let buffer = 3840 * 2160 * 4;
    // A visible window keeps two buffers, its list's scroll layer (the
    // list's 800 device pixels by the view and a screen on each side),
    // and the layer pool's first window size, made at its first idle
    // moment. A hidden one keeps only the buffer windowd shows.
    let list_layer = 800 * 2160 * 3 * 4;
    let visible = 2 * buffer + list_layer + buffer;
    let hidden = buffer;
    let expected = 3 * visible + 7 * hidden;
    let before = resident_bytes();
    let mut kept: Vec<Vec<u8>> = Vec::new();
    for _ in 0..3 {
        kept.extend([vec![1u8; buffer], vec![1u8; buffer], vec![1u8; list_layer], vec![1u8; buffer]]);
    }
    for _ in 0..7 {
        kept.push(vec![1u8; buffer]);
    }
    let after = resident_bytes();
    let mut line = Line::new("memory-10-windows")
        .text("what", "3 visible windows (2 buffers, list layer with bands, pooled layer), 7 hidden (1 buffer)")
        .text("size", "3840x2160")
        .number("scale", 2.0)
        .number("visible_window_mb", visible as f64 / 1e6)
        .number("hidden_window_mb", hidden as f64 / 1e6)
        .number("computed_mb", expected as f64 / 1e6);
    line = match (before, after) {
        (Some(before), Some(after)) => line.number("resident_growth_mb", after.saturating_sub(before) as f64 / 1e6),
        _ => line.text("resident_growth_mb", "not measured: the system gives no resident count here"),
    };
    line.print();
    drop(kept);
}

/// The process's resident memory: Linux's VmRSS, or on Radix the pages
/// of anonymous memory its status file counts.
fn resident_bytes() -> Option<u64> {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
        let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        return Some(kib * 1024);
    }
    let status = std::fs::read_to_string(format!("/processes/{}/status", std::process::id())).ok()?;
    let line = status.lines().find(|line| line.trim_start().starts_with("anonymous_memory"))?;
    let pages: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}

/// The copy rows of fact 48: the fallback's `write_at`, the plan's
/// mapped buffer with ordinary and non-temporal stores, the first touch
/// of a buffer's pages, the machine's copy bandwidth, and a hole punch.
fn copy_rows(run: &Run) {
    let quick = crate::Budget { warmup: 1, time: std::time::Duration::from_millis(1500), least: 5, most: 200 };
    let budget = if run.quick { run.budget } else { quick };
    for (label, width, height) in [("1080", 1920usize, 1080usize), ("4k", 3840, 2160)] {
        let len = width * height * 4;
        let row = width * 4;
        let picture = vec![0x5au8; len];
        let size = format!("{width}x{height}");
        let file = copy::memory_file(len)
            .and_then(|memory| memory.into_fd())
            .map(std::fs::File::from)
            .expect("a memory file for the buffer");
        copy::write_at(&file, &picture);
        let stats = budget.measure(|| copy::write_at(&file, &picture));
        Line::new("copy")
            .text("what", &format!("write_at of a whole {label} picture into its memory file (the fallback)"))
            .text("size", &size)
            .number("gb_per_s", len as f64 / stats.median / 1e6)
            .stats(&stats)
            .print();
        let mut memory = copy::memory_file(len).expect("a memory file for the buffer");
        let before = copy::faults();
        let touch = std::time::Instant::now();
        let mut mapping = memory.map(len).expect("a mapping of the buffer");
        for page in mapping.bytes_mut().chunks_mut(4096) {
            page[0] = 1;
        }
        let touch_ms = touch.elapsed().as_secs_f64() * 1e3;
        let faults = copy::faults().zip(before).map(|(after, before)| after - before);
        let mut line = Line::new("copy")
            .text("what", &format!("first touch of a fresh {label} buffer's mapped pages"))
            .text("size", &size)
            .number("ms", touch_ms)
            .number("us_per_mib", touch_ms * 1e3 / (len as f64 / (1 << 20) as f64));
        if let Some(faults) = faults {
            line = line.whole("page_faults", faults);
        }
        line.print();
        for (stores, write) in [
            ("ordinary", write_rows_ordinary as fn(&mut [u8], &[u8])),
            ("non-temporal", write_rows_non_temporal),
        ] {
            let stats = budget.measure(|| {
                for (out, input) in mapping.bytes_mut().chunks_mut(row).zip(picture.chunks(row)) {
                    write(out, input);
                }
            });
            Line::new("copy")
                .text("what", &format!("every row of a {label} frame into the mapped buffer, {stores} stores"))
                .text("size", &size)
                .number("gb_per_s", len as f64 / stats.median / 1e6)
                .stats(&stats)
                .print();
        }
    }
    let total = 256 << 20;
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    fn ordinary_rows(out: &mut [u8], input: &[u8]) {
        for (out, input) in out.chunks_mut(15360).zip(input.chunks(15360)) {
            out.copy_from_slice(input);
        }
    }
    for (threads, stores, write) in [
        (cpus, "non-temporal", write_rows_non_temporal as fn(&mut [u8], &[u8])),
        (2, "non-temporal", write_rows_non_temporal),
        (1, "non-temporal", write_rows_non_temporal),
        (cpus, "ordinary (copy_from_slice by 15 KiB rows)", ordinary_rows),
        (2, "ordinary (copy_from_slice by 15 KiB rows)", ordinary_rows),
    ] {
        let bandwidth = copy::copy_bandwidth(total, threads, write);
        Line::new("copy")
            .text("what", &format!("copy bandwidth, 256 MB, {stores} stores (read + written)"))
            .whole("threads", threads as u64)
            .number("gb_per_s", bandwidth)
            .flag("meets_20_gb_per_s", bandwidth >= 20.0)
            .print();
    }
    Line::new("copy").text("what", "hole punch in a memory file").text("result", &copy::punch_hole()).print();
}

/// Each window backend's Mail window at 3840 by 2160, its text window and
/// a frame of its scroll, saved as pictures to look at beside the
/// numbers (not in `all`).
fn snapshots(run: &Run) {
    let folder = snapshot_folder(run);
    let _ = std::fs::create_dir_all(&folder);
    let mail = scene::mail(&run.font, 1920.0, 1080.0);
    let text = scene::text_window(&run.font, 1920.0, 1080.0);
    for n in 0..WINDOW_BACKENDS {
        let mut backend = window_backend(n, &run.font);
        backend.set_compare_pixels(true);
        let name = backend.name().replace('/', "_");
        for (label, scene, size, scale) in [("mail-4k", &mail, (3840, 2160), 2.0), ("text-1080", &text, (1920, 1080), 1.0)] {
            let mut target = pixels(size.0, size.1);
            draw(backend.as_mut(), scene, &mut target, size, scale);
            let path = folder.join(format!("{label}-{name}.png"));
            if let Some(pixmap) = tiny_skia::PixmapRef::from_bytes(&target, size.0 as u32, size.1 as u32) {
                let _ = pixmap.save_png(&path);
            }
        }
    }
    Line::new("snapshots").text("result", &format!("wrote {}", folder.display())).print();
}

/// Color fonts to try: on Radix the first emoji font among the system's,
/// elsewhere the two the spike fetched (a COLR font and a bitmap one).
fn color_fonts() -> Vec<std::path::PathBuf> {
    if cfg!(target_os = "radix") {
        return crate::first_ttf("/system/resources/fonts/noto-color-emoji").into_iter().collect();
    }
    ["Twemoji-COLR.ttf", "NotoColorEmoji.ttf"]
        .iter()
        .map(|name| std::path::Path::new("/home/user/spikes/fonts").join(name))
        .filter(|path| path.exists())
        .collect()
}

/// Whether vello_cpu draws color glyphs (fact 2): a run of emoji from a
/// COLR font and from a bitmap (CBDT) font, through both pipelines, its
/// pixels counted for color, and a picture of each kept.
fn color_glyphs(run: &Run) {
    let folder = snapshot_folder(run);
    let _ = std::fs::create_dir_all(&folder);
    let fonts = color_fonts();
    if fonts.is_empty() {
        Line::new("color-glyphs").text("result", "no color font found").print();
    }
    for path in fonts {
        let Some(font) = std::fs::read(&path).ok().and_then(|bytes| Font::load(bytes).ok()) else {
            Line::new("color-glyphs").text("font", &path.display().to_string()).text("result", "cannot load").print();
            continue;
        };
        let font = Arc::new(font);
        let size = 64.0;
        let (glyphs, width) = font.layout("\u{1F600}\u{1F389}\u{1F44D}\u{1F680}\u{1F30D}\u{1F431}\u{1F355}\u{1F3A8}", size);
        let missing = glyphs.iter().filter(|g| g.id == 0).count();
        let (w, h) = (width.ceil() as usize + 32, 112);
        let mut scene = Scene::default();
        scene.items.push(scene::Item::Fill {
            rect: vello_cpu::kurbo::Rect::new(0.0, 0.0, w as f64, h as f64),
            radius: 0.0,
            paint: scene::Paint::Solid(scene::Rgba::opaque(255, 255, 255)),
        });
        scene.items.push(scene::Item::Text {
            x: 16.0,
            baseline: 80.0,
            size,
            color: scene::Rgba::opaque(0, 0, 0),
            glyphs,
        });
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        for mode in [RenderMode::OptimizeSpeed, RenderMode::OptimizeQuality] {
            let mut backend = Vello::new(mode, Text::Outlines, false, Level::new(), font.clone());
            let mut target = pixels(w, h);
            let started = std::time::Instant::now();
            draw(&mut backend, &scene, &mut target, (w, h), 1.0);
            let first_ms = started.elapsed().as_secs_f64() * 1000.0;
            // A pixel counts as colored when its channels spread by more
            // than a gray anti-aliased edge's ever do.
            let colored = target
                .chunks_exact(4)
                .filter(|p| p[0].max(p[1]).max(p[2]) - p[0].min(p[1]).min(p[2]) > 40)
                .count();
            let label = backend.name().replace('/', "_");
            let picture = folder.join(format!("color-glyphs-{name}-{label}.png"));
            if let Some(pixmap) = tiny_skia::PixmapRef::from_bytes(&target, w as u32, h as u32) {
                let _ = pixmap.save_png(&picture);
            }
            Line::new("color-glyphs")
                .text("backend", &backend.name())
                .text("font", &name)
                .whole("glyphs", 8)
                .whole("glyphs_missing", missing as u64)
                .whole("colored_pixels", colored as u64)
                .flag("draws_color", colored > 1000)
                .number("first_frame_ms", first_ms)
                .text("picture", &picture.display().to_string())
                .print();
        }
    }
}

/// Where pictures of the renderers' output go: beside the text samples,
/// in the renderer spike's own folder, so the mockup canvas's folder
/// holds only the samples.
fn snapshot_folder(run: &Run) -> std::path::PathBuf {
    run.samples.parent().unwrap_or(&run.samples).join("render").join("snapshots")
}
