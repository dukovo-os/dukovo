// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What windowd's copy of Smithay draws of a frame (ADR 0714): an element
//! that comes, goes or stays in the stack of a screen, and a picture some
//! of which is said to be opaque.

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::{SolidColorBuffer, SolidColorRenderElement};
use smithay::backend::renderer::element::{Element, Kind, RenderElement};
use smithay::backend::renderer::pixman::PixmanRenderer;
use smithay::backend::renderer::{Bind, ExportMem, Frame, Offscreen, Renderer};
use smithay::utils::{Buffer, Physical, Rectangle, Scale, Size, Transform};

/// The size of the screen.
const SCREEN: (i32, i32) = (64, 48);

/// A rectangle of the screen's pixels.
fn area(x: i32, y: i32, width: i32, height: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (width, height).into())
}

/// The pixels a frame of `stack` over the last one of `tracker` draws,
/// each element a box of one color, from the front.
fn drawn(
    tracker: &mut OutputDamageTracker,
    stack: &[(&SolidColorBuffer, (i32, i32))],
) -> Vec<Rectangle<i32, Physical>> {
    let elements: Vec<_> = stack
        .iter()
        .map(|(buffer, at)| {
            SolidColorRenderElement::from_buffer(buffer, *at, 1.0, 1.0, Kind::Unspecified)
        })
        .collect();
    let (damage, _) = tracker.damage_output(1, &elements).unwrap();
    damage.cloned().unwrap_or_default()
}

#[test]
fn a_box_that_comes_or_goes_in_front_has_its_own_pixels_drawn_and_not_those_behind_it() {
    let solid = |size: (i32, i32)| SolidColorBuffer::new(size, [0.2, 0.4, 0.6, 1.0]);
    let (low, high, tip, menu) = (solid((40, 30)), solid((40, 30)), solid((8, 4)), solid((6, 6)));
    let (low, high) = ((&low, (0, 0)), (&high, (20, 10)));
    let (tip, menu) = ((&tip, (30, 20)), (&menu, (2, 2)));
    let mut tracker = OutputDamageTracker::new(SCREEN, 1.0, Transform::Normal);
    assert_eq!(drawn(&mut tracker, &[high, low]), [area(0, 0, 64, 48)]);
    assert_eq!(drawn(&mut tracker, &[high, low]), []);
    assert_eq!(drawn(&mut tracker, &[tip, high, low]), [area(30, 20, 8, 4)]);
    // One takes the other's place in the stack.
    let mut both = drawn(&mut tracker, &[menu, high, low]);
    both.sort_by_key(|area| area.loc.x);
    assert_eq!(both, [area(2, 2, 6, 6), area(30, 20, 8, 4)]);
    assert_eq!(drawn(&mut tracker, &[high, menu, low]).len(), 2, "one behind the other now");
    assert_eq!(drawn(&mut tracker, &[high, low]), [area(2, 2, 6, 6)]);
    // The two that stay change places: what shows changes where both are.
    let turned = drawn(&mut tracker, &[low, high]);
    let covered = |x: i32, y: i32| turned.iter().any(|area| area.contains((x, y)));
    assert!(covered(20, 10) && covered(39, 29), "{turned:?}");
}

/// The first screen's pixels with a picture whose every pixel is half see-
/// through and whose `opaque` is said to be opaque, drawn `size` large at
/// `alpha` over white: how much white shows at each of `places`.
fn over_white(
    opaque: Rectangle<i32, Buffer>,
    size: (i32, i32),
    alpha: f32,
    places: [(i32, i32); 2],
) -> [u8; 2] {
    let mut renderer = PixmanRenderer::new().unwrap();
    let half = [0, 0, 0, 128].repeat(16 * 16);
    let regions = Some(vec![opaque]);
    let picture = MemoryRenderBuffer::from_slice(
        &half,
        Fourcc::Argb8888,
        (16, 16),
        1,
        Transform::Normal,
        regions,
    );
    let size = Some(Size::from(size));
    let element = MemoryRenderBufferRenderElement::from_buffer(
        &mut renderer,
        (4.0, 4.0),
        &picture,
        Some(alpha),
        Some(Rectangle::from_size((16.0, 16.0).into())),
        size,
        Kind::Unspecified,
    )
    .unwrap();
    let mut target = renderer.create_buffer(Fourcc::Argb8888, SCREEN.into()).unwrap();
    let mut target = renderer.bind(&mut target).unwrap();
    let whole = area(0, 0, SCREEN.0, SCREEN.1);
    let mut frame = renderer.render(&mut target, SCREEN.into(), Transform::Normal).unwrap();
    frame.clear([1.0, 1.0, 1.0, 1.0].into(), &[whole]).unwrap();
    let scale = Scale::from(1.0);
    let (from, onto) = (element.src(), element.geometry(scale));
    let damage = [Rectangle::from_size(onto.size)];
    element.draw(&mut frame, from, onto, &damage, &element.opaque_regions(scale)).unwrap();
    let _ = frame.finish().unwrap();
    let region = Rectangle::from_size(SCREEN.into());
    let copy = renderer.copy_framebuffer(&target, region, Fourcc::Argb8888).unwrap();
    let pixels = renderer.map_texture(&copy).unwrap();
    places.map(|(x, y)| pixels[((y * SCREEN.0 + x) * 4) as usize])
}

#[test]
fn what_of_a_picture_is_said_to_be_opaque_is_copied_and_the_rest_blended() {
    let opaque = Rectangle::new((0, 0).into(), (8, 16).into());
    let (within, beside) = ((6, 10), (15, 10));
    // Copied, the white under it is gone; blended, half of it shows.
    assert_eq!(over_white(opaque, (16, 16), 1.0, [within, beside]), [0, 127]);
    // A faded picture lets what is under it show everywhere, and one shown
    // at another size mixes its edges with what is beside them.
    let faded = over_white(opaque, (16, 16), 0.5, [within, beside]);
    assert_eq!(faded[0], faded[1]);
    assert_eq!(over_white(opaque, (32, 32), 1.0, [within, (26, 10)]), [127, 127]);
}
