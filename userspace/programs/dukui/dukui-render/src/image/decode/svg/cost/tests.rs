// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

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
    assert!(affordable_at(2880, &line.repeat(2000)));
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
    let dashed = r#"<path d="M0 10H500" stroke="red" stroke-dasharray=".001"/>"#;
    assert!(affordable(dashed));
    assert!(!affordable(&dashed.repeat(500)));
}
