// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use std::fmt::Write;

use resvg::tiny_skia::Transform;

use super::super::super::svg_tree;

/// Whether an SVG of 512 by 512 units that holds `content` is affordable
/// drawn at `side` by `side` pixels.
fn affordable_at(side: u16, content: &str) -> bool {
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512">{content}</svg>"#
    );
    let tree = svg_tree(svg.as_bytes()).expect("an SVG");
    let scale = f32::from(side) / 512.0;
    super::affordable(&tree, Transform::from_scale(scale, scale), side, side)
}

fn affordable(content: &str) -> bool {
    affordable_at(512, content)
}

const FULL: &str = r#"<rect width="512" height="512" fill="red"/>"#;

/// `FULL` with `attributes` on a group around it, after `definitions`.
fn with(definitions: &str, attributes: &str) -> String {
    format!("<defs>{definitions}</defs><g {attributes}>{FULL}</g>")
}

#[test]
fn a_drawing_of_ordinary_parts_is_affordable_over_a_4k_screen() {
    let shadow = r#"<filter id="f"><feGaussianBlur in="SourceAlpha" stdDeviation="6"/>
        <feOffset dy="4" result="s"/><feFlood flood-opacity=".4"/><feComposite in2="s" operator="in"/>
        <feMerge><feMergeNode/><feMergeNode in="SourceGraphic"/></feMerge></filter>"#;
    assert!(affordable_at(2880, &with(shadow, r#"filter="url(#f)""#)));
    let noise = r#"<filter id="f"><feTurbulence baseFrequency=".8" numOctaves="4"/></filter>"#;
    assert!(affordable_at(2880, &with(noise, r#"filter="url(#f)""#)));
    let line = r##"<path d="M0 0 L300 200 L40 400 L500 500" fill="none" stroke="#00f" stroke-opacity=".5"
        stroke-dasharray="4 2"/>"##;
    assert!(affordable_at(2880, &line.repeat(500)));
}

#[test]
fn groups_within_groups_are_refused_once_their_layers_hold_too_much() {
    let nested = |depth: usize| {
        let open = r#"<g opacity=".9"><path d="M-2000-2000H3000V3000z"/>"#;
        format!("{}{}", open.repeat(depth), "</g>".repeat(depth))
    };
    assert!(affordable(&nested(10)));
    assert!(!affordable(&nested(100)));
}

#[test]
fn groups_beside_one_another_hold_one_layer_at_a_time() {
    assert!(affordable(&format!(r#"<g opacity=".9">{FULL}</g>"#).repeat(1000)));
    let outside = r#"<g opacity=".9"><path d="M9000 9000h9000v9000z"/>"#;
    assert!(affordable(&format!("{}{}", outside.repeat(100), "</g>".repeat(100))));
}

#[test]
fn a_filter_is_refused_by_the_steps_it_takes_for_each_pixel() {
    let filtered = |primitive: &str| {
        affordable(&with(&format!(r#"<filter id="f">{primitive}</filter>"#), r#"filter="url(#f)""#))
    };
    assert!(filtered(r#"<feTurbulence baseFrequency=".1" numOctaves="10"/>"#));
    assert!(!filtered(r#"<feTurbulence baseFrequency=".1" numOctaves="2000"/>"#));
    assert!(filtered(r#"<feMorphology operator="dilate" radius="4"/>"#));
    assert!(!filtered(r#"<feMorphology operator="dilate" radius="400"/>"#));
    let kernel = |order: usize| {
        let numbers = "1 ".repeat(order * order);
        format!(r#"<feConvolveMatrix order="{order}" kernelMatrix="{numbers}"/>"#)
    };
    assert!(filtered(&kernel(5)));
    assert!(!filtered(&kernel(100)));
    assert!(filtered(&"<feFlood/>".repeat(8)));
    assert!(!filtered(&"<feFlood/>".repeat(1000)), "each holds its result to the end");
}

#[test]
fn a_pattern_s_tile_larger_than_the_picture_is_refused() {
    let filled = |side: u32| {
        format!(
            r#"<defs><pattern id="p" patternUnits="userSpaceOnUse" width="{side}" height="{side}">{FULL}
            </pattern></defs><rect width="512" height="512" fill="url(#p)"/>"#
        )
    };
    assert!(affordable(&filled(2000)));
    assert!(!affordable(&filled(100_000)));
}

#[test]
fn shapes_used_again_and_again_are_refused_by_their_work() {
    let uses = |of: &str, times: usize| format!(r##"<use href="#{of}"/>"##).repeat(times);
    let hundreds = format!(
        r#"<defs><g id="a">{}</g><g id="b">{}</g></defs>"#,
        r#"<rect width="512" height="512" fill="url(#g)"/>"#.repeat(20),
        uses("a", 100),
    );
    let gradient = r#"<linearGradient id="g"><stop offset="0"/><stop offset="1" stop-color="red"/></linearGradient>"#;
    assert!(affordable(&format!("{gradient}{hundreds}{}", uses("a", 1))));
    assert!(!affordable(&format!("{gradient}{hundreds}{}", uses("b", 5))));
}

#[test]
fn a_line_is_counted_with_its_dashes_and_its_corners() {
    let line = |width: &str, more: &str, d: &str| {
        affordable(&format!(
            r#"<path fill="none" stroke="red" stroke-width="{width}" {more} d="{d}"/>"#
        ))
    };
    let across = "M0 0L512 512";
    assert!(line("500", r#"stroke-dasharray="4""#, across));
    assert!(!line("500", r#"stroke-dasharray=".02""#, across));
    let corners = |count| format!("M200 200{}", "h.1v.1h-.1v-.1".repeat(count));
    for join in ["round", "miter"] {
        let join = format!(r#"stroke-linejoin="{join}""#);
        assert!(line("40", &join, &corners(20)));
        assert!(!line("400", &join, &corners(20_000)));
    }
    let ends = "M200 200h.1".repeat(50_000);
    assert!(!line("400", r#"stroke-linecap="round""#, &ends));
}

#[test]
fn a_line_of_no_length_is_counted_by_the_caps_and_corners_around_its_points() {
    let dots = |width: u16, cap: &str, dot: &str| {
        format!(
            r#"<path d="M256 256{dot}" stroke="red" stroke-opacity=".5" stroke-width="{width}"
            stroke-linecap="{cap}"/>"#
        )
        .repeat(10_000)
    };
    for cap in ["round", "square"] {
        assert!(!affordable(&dots(1000, cap, "h0")));
        assert!(affordable(&dots(4, cap, "h0")));
    }
    assert!(!affordable(&dots(1000, "butt", "h1v1")));
}

#[test]
fn a_shape_is_counted_by_the_edges_in_each_row_and_where_they_cross() {
    // Slivers of a quarter of a pixel side by side, over and over.
    let slivers = |step: f64| {
        let each = |at: u32| format!("M{} 0V512h.05V0z", f64::from(at) * step);
        (0..(512.0 / step) as u32).map(each).collect::<Vec<_>>().concat()
    };
    let filled = |d: &str| affordable(&format!(r#"<path fill="red" d="{d}"/>"#));
    assert!(filled(&slivers(4.0)));
    assert!(!filled(&slivers(0.125).repeat(8)));
    let crossing = "L0 512L512 0L0 0L512 512";
    assert!(filled(&format!("M0 0{}", crossing.repeat(100))));
    assert!(!filled(&format!("M0 0{}", crossing.repeat(20_000))));
    // A recording's outline of many points goes by each row a few times.
    let point = |at: u32| format!("L{} {}", f64::from(at) / 40.0, 256 + at * 7919 % 97);
    let chart = (0..20_000).map(point).collect::<Vec<_>>().concat();
    assert!(filled(&format!("M0 512{chart}")));
}

#[test]
fn a_fill_is_counted_by_what_each_of_its_pixels_takes() {
    let filled = |paint: &str, times: usize| {
        let shape = r#"<rect width="512" height="512" fill="url(#p)"/>"#.repeat(times);
        affordable(&format!("<defs>{paint}</defs>{shape}"))
    };
    let turned = r#"<pattern id="p" patternUnits="userSpaceOnUse" width="64" height="64"
        patternTransform="rotate(9)"><path d="M0 0H9V9z"/></pattern>"#;
    assert!(filled(turned, 100));
    assert!(!filled(turned, 1000));
    let gradient = |stops: usize| {
        let stop =
            |at: usize| format!(r##"<stop offset="{at}e-4" stop-color="#{:06x}"/>"##, at * 99);
        let stops = (0..stops).map(stop).collect::<Vec<_>>().concat();
        format!(r#"<linearGradient id="p">{stops}</linearGradient>"#)
    };
    assert!(filled(&gradient(4), 1000));
    assert!(!filled(&gradient(4000), 10));
    let clip = |times: usize| format!(r#"<clipPath id="c">{}</clipPath>"#, FULL.repeat(times));
    assert!(affordable(&with(&clip(1000), r#"clip-path="url(#c)""#)));
    assert!(!affordable(&with(&clip(5000), r#"clip-path="url(#c)""#)));
}

#[test]
fn a_picture_a_filter_draws_beside_its_place_counts_too() {
    let nested = format!(
        "{}{}",
        r#"<g opacity=".9"><rect x="-512" width="511" height="512"/>"#.repeat(100),
        "</g>".repeat(100),
    );
    let drawn = |content: &str| {
        let filter = r##"<filter id="f" filterUnits="userSpaceOnUse" width="512" height="512">
            <feImage href="#i" x="511" width="1" height="512"/></filter>"##;
        let definitions = format!(r#"<g id="i">{content}</g>{filter}"#);
        affordable_at(2880, &with(&definitions, r#"filter="url(#f)""#))
    };
    assert!(drawn(FULL));
    assert!(!drawn(&nested));
}

#[test]
fn a_convolution_that_wraps_around_a_narrow_region_is_refused() {
    let wide = |order: usize, mode: &str| {
        let kernel = "1 ".repeat(order);
        let last = order - 1;
        affordable(&with(
            &format!(
                r#"<filter id="f" x="0" y="0" width="1" height="512" filterUnits="userSpaceOnUse">
                <feConvolveMatrix order="{order} 1" targetX="{last}" kernelMatrix="{kernel}"
                edgeMode="{mode}"/></filter>"#
            ),
            r#"filter="url(#f)""#,
        ))
    };
    assert!(wide(1000, "wrap"));
    assert!(wide(20_000, "duplicate"));
    assert!(!wide(20_000, "wrap"));
}

#[test]
fn a_step_too_small_to_have_many_pixels_still_costs_what_it_is_made_with() {
    let noise = "<feTurbulence/>".repeat(100);
    let small = format!(
        r#"<filter id="f" width="1" height="1" filterUnits="userSpaceOnUse">{noise}</filter>"#
    );
    let used = |count| {
        let used = format!(r#"<g filter="url(#f)">{FULL}</g>"#).repeat(count);
        affordable(&format!("<defs>{small}</defs>{used}"))
    };
    assert!(used(10));
    assert!(!used(1000));
}

#[test]
fn a_thin_line_is_a_hairline_only_where_tiny_skia_draws_it_as_one() {
    // The outline of a circle this large cannot be worked out, and a
    // hairline has none.
    let circle = |turned: &str, attributes: &str| {
        affordable(&format!(
            r#"<circle r="100" transform="{turned} scale(1e5)" stroke="red"
            stroke-width=".96e-5" {attributes}/>"#
        ))
    };
    assert!(circle("", ""));
    assert!(!circle("rotate(45)", ""));
    assert!(!circle("skewX(45)", ""));
    assert!(!circle("", r#"shape-rendering="crispEdges""#));
}

#[test]
fn a_line_chart_of_a_long_recording_is_affordable() {
    let chart = |points: u32, count: usize| {
        let mut at = 7u32;
        let mut high = 256.0;
        let mut drawn = String::from("M0 256");
        for point in 0..points {
            at = at.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            high = (high + f64::from(at >> 16 & 0xff) / 64.0 - 2.0).clamp(0.0, 512.0);
            let across = 512.0 * f64::from(point) / f64::from(points);
            write!(drawn, "L{across:.3} {high:.2}").expect("written to memory");
        }
        format!(r#"<path d="{drawn}" fill="none" stroke="red" stroke-width="1.5"/>"#).repeat(count)
    };
    for side in [512, 2880] {
        assert!(affordable_at(side, &chart(100_000, 1)), "{side}");
        assert!(affordable_at(side, &chart(5_000, 20)), "{side}");
    }
}

#[test]
fn a_curve_enlarged_past_what_its_line_can_be_worked_out_for_is_refused() {
    let circle = |by: &str, line: &str| {
        affordable(&format!(r#"<circle r="100" transform="scale({by})" stroke="red" {line}/>"#))
    };
    for line in [r#"stroke-width="1""#, r#"stroke-width="1e-9" stroke-dasharray="100""#] {
        assert!(circle("100", line), "{line}");
        assert!(!circle("1e5", line), "{line}");
    }
    assert!(circle("1e5", r#"stroke-width="1e-9""#), "a line this thin has no outline");
    let straight =
        r#"<path d="M0 0H9V9" fill="none" transform="scale(1e5)" stroke="red" stroke-width="9"/>"#;
    assert!(affordable(straight));
}
