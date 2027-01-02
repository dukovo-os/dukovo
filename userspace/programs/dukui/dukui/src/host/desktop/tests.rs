// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use dukui_platform::Around;
use dukui_platform::shell::{Backdrop, Layer, PanelKeyboard};

use super::*;

const LONG: u32 = 1280;
const THICK: u32 = 40;

/// How large the menu is that the tests open.
const MENU: Size = Size { width: 190, height: 110 };

fn panel(edges: u32, reserve: u32) -> Placed {
    Placed::opening(Panel {
        screen: ScreenId(1),
        layer: Layer::Panel,
        name: "taskbar",
        place: PanelPlace { size: (THICK, THICK), edges, margin: [0; 4], reserve },
        keyboard: PanelKeyboard::OnDemand,
        backdrop: Backdrop::Glass,
        dismiss: false,
        lent: false,
        unshared: false,
    })
}

/// A menu asked for below and after `anchor`, as a right press asks.
fn asked(anchor: Area) -> Placement {
    Placement {
        anchor,
        size: MENU,
        anchor_edge: Edge::BottomLeft,
        gravity: Edge::BottomRight,
        offset: (3, 4),
        flip: true,
        slide: true,
        around: Around::default(),
    }
}

fn pressed(x: i32, y: i32) -> Area {
    Area { x, y, width: 1, height: 1 }
}

/// Where a menu lies whose opener is `opener` and which was asked for at
/// `at`, on the bar that lies along `edges`.
fn lies(edges: u32, opener: Area, at: Area) -> (i32, i32) {
    let level = edges & (edge::LEFT | edge::RIGHT) == edge::LEFT | edge::RIGHT;
    let bar = if level {
        Size { width: LONG, height: THICK }
    } else {
        Size { width: THICK, height: LONG }
    };
    let place = panel(edges, THICK).beside(bar, opener, asked(at)).unconstrained();
    assert_eq!((place.width, place.height), (MENU.width, MENU.height));
    (place.x, place.y)
}

#[test]
fn what_a_bar_opens_lies_beside_it_at_the_opener() {
    const ACROSS: u32 = edge::LEFT | edge::RIGHT;
    const DOWN: u32 = edge::TOP | edge::BOTTOM;
    let (width, height) = (MENU.width.cast_signed(), MENU.height.cast_signed());
    let thick = THICK.cast_signed();
    let button = Area { x: 300, y: 3, width: 34, height: 34 };
    let at = pressed(310, 20);
    // The offset asked for along the bar stays.
    assert_eq!(lies(ACROSS | edge::BOTTOM, button, at), (303, -2 - height));
    assert_eq!(lies(ACROSS | edge::TOP, button, at), (303, thick + 2));
    let button = Area { x: 3, y: 300, width: 34, height: 34 };
    let at = pressed(20, 310);
    assert_eq!(lies(DOWN | edge::LEFT, button, at), (thick + 2, 338));
    assert_eq!(lies(DOWN | edge::RIGHT, button, at), (-2 - width, 338));
}

#[test]
fn what_the_bar_itself_opens_lies_at_the_point_that_was_pressed() {
    const BOTTOM: u32 = edge::LEFT | edge::RIGHT | edge::BOTTOM;
    let bar = Area { x: 0, y: 0, width: LONG, height: THICK };
    let up = -2 - MENU.height.cast_signed();
    assert_eq!(lies(BOTTOM, bar, pressed(700, 20)), (703, up));
    // Within the ends of the bar.
    assert_eq!(lies(BOTTOM, bar, pressed(1270, 20)), (1280 - 190 - 2, up));
    assert_eq!(lies(BOTTOM, bar, pressed(-9, 20)), (2, up));
    let bar = Area { x: 0, y: 0, width: THICK, height: LONG };
    let right = lies(edge::TOP | edge::BOTTOM | edge::LEFT, bar, pressed(20, 1270));
    assert_eq!(right, (THICK.cast_signed() + 2, 1280 - 110 - 2));
}

#[test]
fn what_another_panel_opens_lies_where_it_was_asked_for() {
    let (opener, asked) = (pressed(5, 5), asked(pressed(5, 5)));
    let bar = Size { width: LONG, height: THICK };
    for (edges, reserve) in [
        // It keeps nothing from the windows.
        (edge::LEFT | edge::RIGHT | edge::BOTTOM, 0),
        // It lies in a corner, along no side, or over the whole screen.
        (edge::LEFT | edge::BOTTOM, THICK),
        (0, THICK),
        (edge::LEFT | edge::RIGHT | edge::TOP | edge::BOTTOM, THICK),
    ] {
        assert_eq!(panel(edges, reserve).beside(bar, opener, asked), asked, "{edges:b}");
    }
}
