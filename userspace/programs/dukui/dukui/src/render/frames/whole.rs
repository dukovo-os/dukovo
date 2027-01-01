// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whatever a window went through, the frame that shows is the one that a
//! drawing of all of it gives: nothing of an older frame is left in the
//! buffer it is in.

use dukui_render::compose::{Composer, Mode};
use dukui_render::tiles::{CallingThread, Order, PixelRect, Pixels};

use super::loops::View;
use super::*;
use crate::TrimLevel;

/// The window as the frames so far say it is.
struct World {
    size: (u16, u16),
    base: Arc<Scene>,
    /// The cards' layers, each with its color and place.
    cards: Vec<(LayerId, Color, (f64, f64))>,
}

const CARD_SIZE: (u16, u16) = (40, 24);

impl World {
    /// The scene with a view of a game on squares of `colors`.
    fn scene(&mut self, view: &View, colors: [Color; 3]) {
        let mut scene = Scene::new(1.0);
        let all = Rect::new(Point::new(0.0, 0.0), Area::new(500.0, 500.0));
        let mut painter = Painter::new(&mut scene, all);
        painter.fill(&all, colors[0]);
        painter.fill(&Rect::new(Point::new(7.0, 120.0), Area::new(90.0, 11.0)), colors[1]);
        painter.fill(&Rect::new(Point::new(150.0, 3.0), Area::new(9.0, 180.0)), colors[2]);
        view.paint(&mut painter);
        self.base = Arc::new(scene);
    }

    fn changes(&self) -> Vec<Change> {
        let set = |&(layer, color, _): &(LayerId, Color, (f64, f64))| Change::Set {
            layer,
            spec: spec(CARD_SIZE, filled(color, CARD_SIZE)),
            changed: None,
        };
        self.cards.iter().map(set).chain(self.cards.iter().flat_map(placed)).collect()
    }

    /// Its pixels, all drawn at once.
    fn whole(&self) -> Vec<u32> {
        let (width, height) = self.size;
        let mut composer = Composer::new(width, height, Arc::clone(&self.base), height.into());
        for change in self.changes() {
            composer.apply(change, 0);
        }
        composer.sample(0);
        let mut bytes = vec![0; usize::from(width) * usize::from(height) * 4];
        let pixels = Pixels::new(&mut bytes, width, height, usize::from(width) * 4).unwrap();
        let all = [PixelRect::sized(width, height)];
        let pixels = &mut pixels.with_order(Order::Bgra);
        composer.draw(&Renderer::new(), pixels, &all, Mode::Flat, &CallingThread);
        bytes.as_chunks::<4>().0.iter().map(|pixel| u32::from_ne_bytes(*pixel)).collect()
    }
}

fn placed(&(layer, _, (x, y)): &(LayerId, Color, (f64, f64))) -> [Change; 2] {
    [(Property::X, x), (Property::Y, y)].map(|(property, value)| Change::Jump {
        layer,
        property,
        value,
    })
}

#[test]
fn whatever_a_window_goes_through_it_shows_what_a_drawing_of_all_of_it_gives() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |most: u32| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % u64::from(most)) as u32
    };
    let some_color = |at: u32| Color::rgb8((at % 251) as u8, (at % 83 * 3) as u8, (at % 7) as u8);
    let view = View::new(true, None);
    let mut world = World { size: (320, 200), base: Arc::new(Scene::new(1.0)), cards: Vec::new() };
    world.scene(&view, [1, 2, 3].map(some_color));
    world.cards =
        [CARD, LIST, THUMB].map(|layer| (layer, some_color(below(9999)), (0.0, 0.0))).to_vec();
    let mut rig = Rig::new();
    let mut frame = Frame::new(world.size, 1.0, (0, 0));
    frame.base = Some((Arc::clone(&world.base), None));
    frame.changes = world.changes();
    rig.window.frame(frame);
    let (mut now, mut state) = (0, WindowState { active: true, ..WindowState::default() });
    let mut held_three = false;
    for round in 0..400 {
        rig.draw(now);
        // Now and then the screen misses frames, and holds more buffers.
        let shows = below(4) > 0;
        if shows {
            rig.refresh(now);
        }
        held_three |= rig.buffers() == 3;
        // With every buffer held, or while it is hidden, a frame waits.
        let drawn = rig.window.due(now).is_none_or(|due| due > now);
        if shows && drawn && !state.suspended {
            let shown = rig.shown();
            let whole = world.whole();
            let wrong = shown.iter().zip(&whole).position(|(shown, whole)| shown != whole);
            let place =
                wrong.map(|at| (at % usize::from(world.size.0), at / usize::from(world.size.0)));
            assert_eq!((shown.len(), place), (whole.len(), None), "after {round} rounds");
        }
        now += REFRESH;
        let mut frame = Frame::new(world.size, 1.0, (now, now));
        match below(12) {
            0..5 => {
                let place = (f64::from(below(300)), f64::from(below(200)));
                let card = &mut world.cards[below(3) as usize];
                card.2 = place;
                frame.changes = placed(card).to_vec();
            }
            5 | 6 => {
                world.scene(&view, [below(9999), below(9999), below(9999)].map(some_color));
                frame.base = Some((Arc::clone(&world.base), None));
            }
            7 => {
                world.size = [(320, 200), (333, 187), (400, 260), (256, 64)][below(4) as usize];
                frame.size = world.size;
            }
            8 => {
                state.resizing = !state.resizing;
                rig.state(state, now);
            }
            9 => {
                state.suspended = !state.suspended;
                rig.state(state, now);
                if state.suspended {
                    // Some hide long enough for their memory to go.
                    now += u64::from(below(3)) * 16_000 * MS;
                    rig.draw(now);
                    if below(2) == 0 {
                        rig.about_to_show(now);
                    }
                }
            }
            10 => rig.window.trim(TrimLevel::Low, &mut *rig.presenter),
            // The game moves by itself.
            _ => continue,
        }
        rig.window.frame(frame);
    }
    assert!(held_three, "the screen held every buffer at least once");
}
