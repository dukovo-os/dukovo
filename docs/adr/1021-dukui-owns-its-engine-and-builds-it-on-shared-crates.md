<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1021. DukUI owns its engine and builds it on shared crates

- Status: Accepted
- Date: 2026-12-12

## Context

Dukovo's apps need a UI kit: windows, controls, text, drawing, input,
accessibility, translation, and an API that stays stable for years in
Rust and in the other languages apps are written in. The roadmap first
planned it on Iced. Three ways were weighed: wrap Iced; build on
Masonry and Xilem; or write the runtime, layout, widgets and Wayland
layer, and use proven crates for the hard, separable parts.

Iced has no accessibility tree upstream, reaches Wayland through winit,
and changes its API in each minor release; the most complete desktop
built on it, COSMIC's libcosmic, keeps its own Wayland path, its own
accessibility work and a long-lived fork. Masonry and Xilem have an
accessibility tree, but describe themselves as experimental and open
windows through winit. In both, views are Rust generics that no other
language can call.

## Decision

- **DukUI owns its engine**: the runtime, the element and widget trees,
  layout, the widgets, the renderer's scene and the Wayland layer
  (`dukui-platform`), which speaks every Dukovo protocol directly on
  `wayland-client`, with no winit.
- **It builds on shared crates** for the parts that are hard and
  separable: AccessKit for the accessibility schema, Parley for text
  layout, a CPU renderer chosen by a spike (vello_cpu or tiny-skia),
  xkbcommon for keyboards, Fluent for translation. Each sits behind a
  type of DukUI's own, so none appears in the public API.
- **Every widget writes its accessibility node in the pass that lays
  it out**, so a widget without a node does not build.
- **One small boundary for every language**, described once and
  projected into each, in place of Rust generics.

## Alternatives

- **Wrap Iced.** Closest to the command model, but accessibility, the
  Wayland path and the API's stability would each be a fork to keep.
- **Build on Masonry and Xilem.** Accessibility is designed in, but the
  crates are a moving target with no stability promise, and a second
  model would sit beside DukUI's commands.

## Consequences

- DukUI writes and maintains more code than a wrapper would, and owns
  no fork.
- The crates underneath can change or be replaced without an app
  noticing, which is what makes the stability of ADR 1027 possible.
- The roadmap's Phase 23 row describes DukUI as Dukovo's own UI kit.
