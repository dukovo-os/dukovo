<!--
SPDX-FileCopyrightText: 2026 The Dukovo contributors
SPDX-License-Identifier: Apache-2.0 OR MIT
-->

# 1052. Apps reach the GPU through `gpu_view`, a subsurface kept in step with DukUI's frames whose seam is Vulkan's handles in DukUI's own types, with wgpu through adapter crates versioned with it; a lost device keeps the renderer, which `restore` gives the new device; and shader effects drawn only on the GPU, an element drawn without its effect where there is none

- Status: Accepted
- Date: 2026-12-12

## Context

Most apps never need the GPU: DukUI draws everything on the CPU within its
budgets until the GPU drivers of Phase 29. Some apps need it for content
of their own, such as a 3D viewer, a map or a game. Their API shapes apps
written before Phase 29, so it is fixed now (sections 22.4 and 36.5), and
it has to survive three things: a graphics library's API changes faster
than DukUI's promise of stability (section 40.1), a driver reset loses the
device and everything built on it, and a machine may have no usable GPU.

## Decision

- **A `gpu_view` element is a subsurface.** It is a `wl_subsurface` of its
  window, placed and clipped where layout puts the element, and
  synchronized with its parent, so the view's buffer and DukUI's pixels
  appear in the same commit. Buffers are allocated by DukUI through Vulkan
  and attached through `linux-dmabuf-v1`, so the CPU copies no pixel.
- **The seam is Vulkan's.** `gpu.vulkan()` and `frame.vulkan()` give
  Vulkan's own handles in DukUI's own small types (`dukui::gpu::vk`):
  the instance, physical device, device, queue family and queue, and for
  each frame the image, its format and layout, and the semaphores to wait
  on and to signal. Vulkan's handles are a C interface that does not
  change, so DukUI's stability promise covers them. No other library's
  type is in DukUI's API.
- **wgpu and other libraries sit over the seam** in crates of their own,
  versioned with the library: `dukui-wgpu-27` turns the handles into
  wgpu 27's device, queue and textures, and `dukui-wgpu-28` follows with
  wgpu 28. An adapter crate stays building as long as the old-apps suite
  holds an app that uses it.
- **A renderer is a `GpuContent`** with an input, a plain value the view
  gives it, and `new`, `update`, `render`, `lost` and `restore`. It runs on
  a task of its own at `UserInitiated` priority, or on the render thread
  on request, and never sees the component. Its commands are typed, so a
  command of another group is a compile error.
- **A lost device keeps the renderer.** DukUI calls `lost` so the renderer
  drops what lived on the old device, shows the view's last picture
  meanwhile, and calls `restore` on the same renderer when a device is
  back. The world, the camera and the score survive a driver reset.
- **A late frame never holds the window.** The render thread watches the
  frame's fence until the latch deadline and attaches the view's previous
  buffer when it has not signaled, so the view lags by a frame and the
  window does not.
- **Shader effects run only on the GPU.** `.effect(..)` runs a WGSL
  fragment function over an element's pixels. Where there is no GPU, the
  element is drawn without its effect, so an effect is decorative by
  rule.
- **Without a GPU.** `system::supports(Feature::Gpu)` is false, and a
  `gpu_view` shows its `.fallback(method)` content.

## Alternatives

- **wgpu in DukUI's API.** Every wgpu release that changes its types would
  change DukUI's, against the stability promise.
- **A wrapper over Vulkan's calls.** DukUI would own a graphics API; the
  handles are enough for an adapter to build on, and compute is left to
  the app's library.
- **A new renderer for each lost device.** A game would lose its world on
  a driver reset.
- **An effect with a CPU path.** Two implementations of every shader that
  would differ in their pixels.

## Consequences

- Phase 2b lands the seam's types only: `dukui-render`'s `gpu::vk`,
  re-exported as `dukui::gpu`. They hold the handles' bits and the
  formats and layouts a frame uses, and no Vulkan crate. `gpu_view`,
  `GpuContent`, shader effects and the adapter crates come in Phase 29,
  with the GPU drivers.
- Golden images of GPU views and effects are taken through lavapipe on the
  Linux host and compared within a tolerance, because GPU drivers do not
  promise identical pixels.
- Apps written before Phase 29 need no change after it, and each wgpu
  release gets an adapter crate of its own.
