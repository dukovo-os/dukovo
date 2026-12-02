// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The table: the status strip, the piles, the cursor and what marks the
//! moves, the cards flying and dragged, the kings of a win, and the card
//! over the table at the end of a game.

use std::time::Duration;

use window_frame::canvas::{Line, all_round};
use window_frame::{Colour, Rect};

use crate::cards::Card;
use crate::layout::{
    Frame, Layout, STRIP_HEIGHT, StripButton, card_buttons, card_frame, strip_buttons, table_area,
};
use crate::play::Play;
use crate::play::table::{Board, CardKind, Phase, RISE, SWEEP};
use crate::rules::{Move, PileId, PileKind, Status};
use crate::said;
use crate::session::Kind;

use super::cards::{Key, Sprites};
use super::{Align, Scene, Style};

/// How high a card held by the keyboard is lifted, in units.
const LIFT: f32 = 6.0;

/// Draws the strip and the table of `board`, or the empty table of a deal
/// being found.
pub fn draw(
    scene: &mut Scene<'_>,
    sprites: &mut Sprites,
    play: &Play,
    board: Option<&Board>,
    at: Duration,
) {
    let Some(board) = board else {
        draw_strip_empty(scene, play);
        let area = table_area(play.size());
        let face = scene.face(18.0, 600);
        let colour = scene.look.word;
        scene.write_in(&area, Align::Middle, face, "Dealing", colour);
        return;
    };
    let layout = board.layout(play.size());
    let choices = play.choices();
    let (w, h) = layout.card();
    sprites.prepare(Key {
        w: scene.px(w),
        h: scene.px(h),
        scheme: scene.look.scheme,
        four: choices.four_colour,
        back: choices.back,
    });
    draw_decor(scene, board, &layout);
    draw_piles(scene, sprites, board, &layout, at);
    draw_marks(scene, board, &layout);
    draw_lifted(scene, sprites, board, &layout, at);
    draw_kings(scene, sprites, board, &layout, at);
    draw_strip(scene, board, play.size());
    if let Some(card) = &board.card {
        draw_card(scene, board, card, play.size());
    } else if board.paused {
        draw_paused(scene, play.size());
    }
}

fn draw_strip_empty(scene: &mut Scene<'_>, play: &Play) {
    let size = play.size();
    let strip = Frame::new(0.0, 0.0, size.0, STRIP_HEIGHT);
    fill_strip(scene, &strip);
    let face = scene.face(14.0, 600);
    let colour = scene.look.text;
    scene.write_in(
        &Frame::new(14.0, 0.0, size.0 - 28.0, STRIP_HEIGHT),
        Align::Left,
        face,
        "Suit Yourself",
        colour,
    );
}

fn fill_strip(scene: &mut Scene<'_>, strip: &Frame) {
    let (pane, border) = (scene.look.pane, scene.look.border);
    let rect = scene.rect(strip);
    let mut canvas = scene.canvas();
    canvas.fill(rect, pane);
    canvas.fill(Rect::new(rect.x, rect.bottom() - 1, rect.w, 1), border);
}

fn draw_strip(scene: &mut Scene<'_>, board: &Board, size: (f32, f32)) {
    fill_strip(scene, &Frame::new(0.0, 0.0, size.0, STRIP_HEIGHT));
    let look = scene.look;
    let title = said::game_title(board.session.deal());
    let (name, rest) = title.split_once(", ").map_or((title.as_str(), ""), |(a, b)| (a, b));
    let bold = scene.face(14.0, 600);
    let plain = scene.face(13.0, 400);
    let mut x = 14.0;
    let name_width = scene.width(bold, name);
    scene.write_in(
        &Frame::new(x, 0.0, name_width + 2.0, STRIP_HEIGHT),
        Align::Left,
        bold,
        name,
        look.text,
    );
    x += name_width + 6.0;
    if !rest.is_empty() {
        let words = format!("\u{b7} {rest}");
        let width = scene.width(plain, &words);
        scene.write_in(
            &Frame::new(x, 0.0, width + 2.0, STRIP_HEIGHT),
            Align::Left,
            plain,
            &words,
            look.muted,
        );
        x += width + 20.0;
    }
    let buttons = strip_buttons(board.kind(), size.0);
    let limit = buttons.first().map_or(size.0, |(_, frame)| frame.x) - 10.0;
    let value = scene.face(15.0, 600);
    for (label, number) in board.strip_numbers() {
        let (lw, vw) = (scene.width(plain, label), scene.width(value, &number));
        if x + lw + vw + 12.0 > limit {
            break;
        }
        scene.write_in(
            &Frame::new(x, 0.0, lw + 2.0, STRIP_HEIGHT),
            Align::Left,
            plain,
            label,
            look.muted,
        );
        x += lw + 5.0;
        scene.write_in(
            &Frame::new(x, 0.0, vw + 2.0, STRIP_HEIGHT),
            Align::Left,
            value,
            &number,
            look.text,
        );
        x += vw + 14.0;
    }
    let playing = board.phase == Phase::Playing && board.card.is_none();
    for (button, frame) in buttons {
        let (style, enabled) = match button {
            StripButton::Undo => (Style::Plain, board.can_undo()),
            StripButton::Redo => (Style::Plain, board.can_redo()),
            StripButton::Hint => (Style::Plain, playing && !board.paused),
            StripButton::Auto if board.auto => (Style::Chosen, playing),
            _ => (Style::Plain, playing),
        };
        scene.button(&frame, button.label(), style, enabled);
    }
}

/// What lies on the table apart from the cards: the face of Clock and the
/// counts under Spider's piles.
fn draw_decor(scene: &mut Scene<'_>, board: &Board, layout: &Layout) {
    let look = scene.look;
    let small = scene.face(13.0, 600);
    if let Some((cx, cy, rx, ry)) = layout.dial() {
        let ring: Vec<(f32, f32)> = (0..=72)
            .map(|step| {
                let angle = step as f32 / 72.0 * std::f32::consts::TAU;
                ((cx + angle.cos() * rx) * scene.scale, (cy + angle.sin() * ry) * scene.scale)
            })
            .collect();
        let lines: Vec<Line> =
            ring.windows(2).map(|pair| Line { from: pair[0], to: pair[1] }).collect();
        let colour = look.ring.covering(26);
        let width = (1.5 * scene.scale).max(1.0);
        scene.canvas().stroke(&lines, width, colour);
        let unit = layout.card().0 / 54.0;
        let names = ["A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q"];
        for (at, name) in names.iter().enumerate() {
            let angle =
                (at as f32 + 1.0) / 12.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let (x, y) =
                (cx + angle.cos() * (rx - 98.0 * unit), cy + angle.sin() * (ry - 92.0 * unit));
            scene.write_in(
                &Frame::new(x - 20.0, y - 10.0, 40.0, 20.0),
                Align::Middle,
                small,
                name,
                look.word,
            );
        }
    }
    if board.kind() == Kind::Spider {
        let table = board.session.table();
        let stock = PileId::new(PileKind::Stock, 0);
        if let Some(placed) = layout.pile(stock) {
            let rows = table.get(stock).map_or(0, |pile| pile.len() / 10);
            let words = format!("{rows} {} to deal", if rows == 1 { "row" } else { "rows" });
            let frame =
                Frame::new(placed.place.x, placed.place.bottom() + 3.0, placed.place.w * 3.0, 18.0);
            scene.write_in(&frame, Align::Left, small, &words, look.word);
        }
        if let Some(placed) = layout.pile(PileId::new(PileKind::Foundation, 0)) {
            let runs = board.session.game().runs_made();
            let words = format!("{runs} {} of 8 made", if runs == 1 { "run" } else { "runs" });
            let frame = Frame::new(
                placed.place.right() - placed.place.w * 3.0,
                placed.place.bottom() + 3.0,
                placed.place.w * 3.0,
                18.0,
            );
            scene.write_in(&frame, Align::Right, small, &words, look.word);
        }
    }
}

/// Whether card `index` of `pile` is drawn somewhere else: dragged, held
/// or flying.
fn lifted_away(board: &Board, pile: PileId, index: usize, length: usize, at: Duration) -> bool {
    let tail = |from: PileId, count: usize| from == pile && index + count >= length;
    board.drag.is_some_and(|drag| drag.moved && tail(drag.from, drag.count))
        || board.held.is_some_and(|held| tail(held.from, held.count))
        || board.motion.as_ref().is_some_and(|motion| motion.offset(pile, index, at).is_some())
}

fn draw_card_at(
    scene: &mut Scene<'_>,
    sprites: &mut Sprites,
    card: Card,
    up: bool,
    at: (f32, f32),
    lifted: Option<bool>,
) {
    let (x, y) = (scene.px(at.0), scene.px(at.1));
    let look = scene.look;
    if let Some(high) = lifted
        && let Some((shadow, left, top)) = sprites.shadow(high, scene.scale, &look)
    {
        scene.blit(shadow, x - left, y - top);
    }
    let sprite = if up { sprites.face(card, &look, scene.letters) } else { sprites.back() };
    scene.blit(sprite, x, y);
}

fn draw_piles(
    scene: &mut Scene<'_>,
    sprites: &mut Sprites,
    board: &Board,
    layout: &Layout,
    at: Duration,
) {
    let table = board.session.table();
    let look = scene.look;
    for placed in layout.placed() {
        let Some(pile) = table.get(placed.id) else { continue };
        if pile.is_empty() {
            if layout.marked().contains(&placed.id) {
                let (x, y) = (scene.px(placed.place.x), scene.px(placed.place.y));
                scene.blit(sprites.place(&look), x, y);
            }
            continue;
        }
        let first = if placed.fanned { 0 } else { pile.len().saturating_sub(3) };
        for index in first..pile.len() {
            if lifted_away(board, placed.id, index, pile.len(), at) {
                continue;
            }
            let slot = pile.cards()[index];
            let frame = placed.cards[index];
            draw_card_at(
                scene,
                sprites,
                slot.card,
                slot.up,
                (frame.x, frame.y),
                look.shadow.is_some().then_some(false),
            );
        }
    }
}

fn ring_round(scene: &mut Scene<'_>, frame: &Frame, colour: Colour, layout: &Layout) {
    let rect = scene.rect(&frame.grown(4.0));
    let radius = scene.px(layout.card().0 * 0.07 + 4.0);
    let width =
        if scene.look.scheme == crate::Scheme::HighContrast { 3 } else { scene.px(2.5).max(2) };
    scene.canvas().ring(rect, radius, width, colour);
}

fn top_frame(board: &Board, layout: &Layout, id: PileId) -> Option<Frame> {
    let length = board.session.table().get(id).map_or(0, super::super::rules::Pile::len);
    layout.card_frame(id, length.saturating_sub(1))
}

fn draw_marks(scene: &mut Scene<'_>, board: &Board, layout: &Layout) {
    let look = scene.look;
    let held = board.held.or_else(|| {
        board
            .drag
            .filter(|drag| drag.moved)
            .map(|drag| crate::play::table::Held { from: drag.from, count: drag.count })
    });
    if let Some(held) = held {
        for target in board.targets(held) {
            if let Some(frame) = top_frame(board, layout, target) {
                let strong = target == board.cursor && board.drag.is_none();
                let cover =
                    if strong || look.scheme == crate::Scheme::HighContrast { 255 } else { 140 };
                ring_round(scene, &frame, look.target.covering(cover), layout);
            }
        }
    }
    if let Some(mv) = board.hint
        && let Move::Carry { from, to, count } = mv
    {
        let first = board
            .session
            .table()
            .get(from)
            .map_or(0, |pile| pile.len().saturating_sub(usize::from(count)));
        if let Some(frame) = layout.span(from, first) {
            ring_round(scene, &frame, look.ring, layout);
        }
        if let Some(frame) = top_frame(board, layout, to) {
            ring_round(scene, &frame, look.target.covering(140), layout);
        }
    }
    if board.phase == Phase::Playing
        && board.card.is_none()
        && let Some(clock) = board.session.game().clock()
        && board.session.game().status() == Status::Playing
        && let Some(frame) = top_frame(board, layout, clock.next_pile())
    {
        ring_round(scene, &frame.grown(3.0), look.ring.covering(90), layout);
        ring_round(scene, &frame, look.ring, layout);
    }
    let mouse = board.drag.is_some_and(|drag| drag.moved);
    if board.phase == Phase::Playing && board.card.is_none() && !mouse {
        let length =
            board.session.table().get(board.cursor).map_or(0, super::super::rules::Pile::len);
        let from = length.saturating_sub(board.depth.max(1));
        let held_here = board.held.is_some_and(|held| held.from == board.cursor);
        let span = if held_here {
            top_frame(board, layout, board.cursor)
        } else {
            layout.span(board.cursor, from)
        };
        if let Some(frame) = span {
            let frame = if held_here { frame.moved(0.0, -LIFT) } else { frame };
            ring_round(scene, &frame, look.ring, layout);
        }
    }
}

fn draw_lifted(
    scene: &mut Scene<'_>,
    sprites: &mut Sprites,
    board: &Board,
    layout: &Layout,
    at: Duration,
) {
    let table = board.session.table();
    let high = scene.look.shadow.is_some();
    let lift = |on: bool| (on && high).then_some(true);
    if let Some(motion) = &board.motion {
        for flight in &motion.flights {
            let Some((dx, dy, height)) = motion.offset(flight.pile, flight.index, at) else {
                continue;
            };
            let Some(pile) = table.get(flight.pile) else { continue };
            let Some(slot) = pile.cards().get(flight.index) else { continue };
            let Some(frame) = layout.card_frame(flight.pile, flight.index) else { continue };
            // A card of a deal still in the stock shows its back.
            let face_up = slot.up && !motion.waiting(flight.pile, flight.index, at);
            draw_card_at(
                scene,
                sprites,
                slot.card,
                face_up,
                (frame.x + dx, frame.y + dy),
                lift(height > 0.1),
            );
        }
    }
    if let Some(held) = board.held {
        let length = table.get(held.from).map_or(0, super::super::rules::Pile::len);
        for index in length.saturating_sub(held.count)..length {
            if let (Some(slot), Some(frame)) = (
                table.get(held.from).and_then(|pile| pile.cards().get(index)),
                layout.card_frame(held.from, index),
            ) {
                draw_card_at(
                    scene,
                    sprites,
                    slot.card,
                    slot.up,
                    (frame.x, frame.y - LIFT),
                    lift(true),
                );
            }
        }
    }
    if let Some(drag) = board.drag.filter(|drag| drag.moved) {
        let length = table.get(drag.from).map_or(0, super::super::rules::Pile::len);
        let first = length.saturating_sub(drag.count);
        let home = layout.card_frame(drag.from, first).unwrap_or_default();
        for index in first..length {
            if let (Some(slot), Some(frame)) = (
                table.get(drag.from).and_then(|pile| pile.cards().get(index)),
                layout.card_frame(drag.from, index),
            ) {
                let x = drag.at.0 - drag.grab.0 + (frame.x - home.x);
                let y = drag.at.1 - drag.grab.1 + (frame.y - home.y);
                draw_card_at(scene, sprites, slot.card, slot.up, (x, y), lift(true));
            }
        }
    }
}

/// How far the kings have risen, 0 to 1, and how far the light has swept.
fn win_progress(board: &Board, at: Duration) -> (f32, f32) {
    match board.phase {
        Phase::Winning => {
            let since = at.saturating_sub(board.since);
            let rise = (since.as_secs_f32() / RISE.as_secs_f32()).clamp(0.0, 1.0);
            let sweep =
                (since.saturating_sub(RISE).as_secs_f32() / SWEEP.as_secs_f32()).clamp(0.0, 1.0);
            (1.0 - (1.0 - rise).powi(3), sweep)
        }
        Phase::Over if board.card.as_ref().is_some_and(|card| card.kind == CardKind::Won) => {
            (1.0, 1.0)
        }
        _ => (0.0, 0.0),
    }
}

fn draw_kings(
    scene: &mut Scene<'_>,
    sprites: &mut Sprites,
    board: &Board,
    layout: &Layout,
    at: Duration,
) {
    let (rise, sweep) = win_progress(board, at);
    if rise <= 0.0 {
        return;
    }
    let kings = board.kings();
    let table = board.session.table();
    let (w, h) = layout.card();
    let area = table_area(scene_size(scene));
    let gap = w * 0.3;
    let row = kings.len() as f32 * w + (kings.len().saturating_sub(1)) as f32 * gap;
    let left = area.x + (area.w - row) / 2.0;
    let top = area.y + area.h * 0.12;
    let band = w * 1.2;
    let reach = row + 2.0 * band;
    let sweep_x = left - band + sweep * reach;
    for (number, king) in kings.iter().enumerate() {
        let from = (0..table.piles().len())
            .filter_map(|index| table.piles().get(index))
            .find_map(|pile| {
                let at = pile.cards().iter().position(|slot| slot.card == *king)?;
                layout.card_frame(pile.id(), at)
            })
            .unwrap_or(Frame::new(left, top, w, h));
        let to = Frame::new(left + number as f32 * (w + gap), top, w, h);
        let (x, y) = (from.x + (to.x - from.x) * rise, from.y + (to.y - from.y) * rise);
        let look = scene.look;
        let (px, py) = (scene.px(x), scene.px(y));
        if let Some((shadow, left_by, top_by)) = sprites.shadow(true, scene.scale, &look) {
            scene.blit(shadow, px - left_by, py - top_by);
        }
        let sprite = sprites.face(*king, &look, scene.letters);
        let (sx, centre) = (scene.px(sweep_x), scene.px(top + h / 2.0));
        let half = scene.px(band / 2.0).max(1);
        let active = sweep > 0.0 && sweep < 1.0 && scene.look.scheme != crate::Scheme::HighContrast;
        scene.blit_lit(sprite, px, py, |ax, ay| {
            if !active {
                return 0;
            }
            let along = (ax - sx) + (ay - centre) * 2 / 5;
            let distance = along.abs();
            if distance >= half { 0 } else { (90 * (half - distance) / half) as u32 }
        });
    }
}

fn scene_size(scene: &Scene<'_>) -> (f32, f32) {
    (scene.w as f32 / scene.scale, scene.h as f32 / scene.scale)
}

fn draw_paused(scene: &mut Scene<'_>, size: (f32, f32)) {
    let look = scene.look;
    let area = table_area(size);
    let rect = scene.rect(&area);
    scene.canvas().fill(rect, look.scrim);
    let big = scene.face(26.0, 600);
    let small = scene.face(13.0, 400);
    scene.write_in(
        &Frame::new(area.x, area.y + area.h / 2.0 - 30.0, area.w, 34.0),
        Align::Middle,
        big,
        "Paused",
        look.text,
    );
    scene.write_in(
        &Frame::new(area.x, area.y + area.h / 2.0 + 8.0, area.w, 20.0),
        Align::Middle,
        small,
        "Press P to go on",
        look.muted,
    );
}

fn draw_card(
    scene: &mut Scene<'_>,
    board: &Board,
    card: &crate::play::table::EndCard,
    size: (f32, f32),
) {
    let look = scene.look;
    let area = table_area(size);
    let rect = scene.rect(&area);
    scene.canvas().fill(rect, look.scrim);
    let frame = card_frame(area, card.rows());
    let panel = scene.rect(&frame);
    let radius = scene.px(8.0);
    let high = look.scheme == crate::Scheme::HighContrast;
    {
        let mut canvas = scene.canvas();
        canvas.round(panel, all_round(radius), |_| look.pane);
        canvas.ring(panel, radius, if high { 2 } else { 1 }, look.border);
    }
    let (title, sub, label, value) = (
        scene.face(20.0, 600),
        scene.face(13.0, 400),
        scene.face(12.0, 400),
        scene.face(21.0, 600),
    );
    let mut y = frame.y + 14.0;
    scene.write_in(
        &Frame::new(frame.x + 16.0, y, frame.w - 32.0, 26.0),
        Align::Left,
        title,
        &card.title,
        look.title,
    );
    y += 26.0;
    scene.write_in(
        &Frame::new(frame.x + 16.0, y, frame.w - 32.0, 18.0),
        Align::Left,
        sub,
        &card.subtitle,
        look.muted,
    );
    y += 26.0;
    if !card.lines.is_empty() {
        let each = (frame.w - 32.0) / card.lines.len() as f32;
        for (at, (name, number)) in card.lines.iter().enumerate() {
            let x = frame.x + 16.0 + at as f32 * each;
            scene.write_in(&Frame::new(x, y, each, 16.0), Align::Left, label, name, look.muted);
            scene.write_in(
                &Frame::new(x, y + 16.0, each, 28.0),
                Align::Left,
                value,
                number,
                look.text,
            );
        }
        y += 48.0;
    }
    if let Some(badge) = &card.badge {
        scene.write_in(
            &Frame::new(frame.x + 16.0, y, frame.w - 32.0, 20.0),
            Align::Left,
            label,
            badge,
            look.badge,
        );
    }
    for (at, (button, words)) in
        card_buttons(&frame, card.buttons.len()).iter().zip(&card.buttons).enumerate()
    {
        let style = if at == 0 { Style::Primary } else { Style::Plain };
        scene.button(button, words, style, true);
        if at == card.focus {
            let ring = scene.rect(&button.grown(3.0));
            let radius = scene.px(6.0);
            scene.outline(ring, radius, 2.0, look.ring);
        }
    }
    let _ = board;
}
