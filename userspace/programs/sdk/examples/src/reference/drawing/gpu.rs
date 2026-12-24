// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Vulkan handles of a canvas that an app draws with the GPU. They are
//! numbers, which the app hands to the Vulkan library it uses.

use dukui::gpu::vk::{
    Device, Format, FrameImage, Image, ImageLayout, Instance, PhysicalDevice, Queue, QueueFamily,
    Semaphore, Vulkan,
};

// ANCHOR: Vulkan
// ANCHOR: Instance
// ANCHOR: PhysicalDevice
// ANCHOR: Device
// ANCHOR: Queue
// ANCHOR: QueueFamily
/// What a renderer keeps of the device that the app's views share.
#[expect(dead_code, reason = "a renderer reads these in its calls to Vulkan")]
struct Renderer {
    instance: Instance,
    gpu: PhysicalDevice,
    device: Device,
    family: QueueFamily,
    queue: Queue,
}

fn renderer(vulkan: Vulkan) -> Option<Renderer> {
    let Vulkan { instance, physical_device, device, queue_family, queue } = vulkan;
    (!device.is_null()).then_some(Renderer {
        instance,
        gpu: physical_device,
        device,
        family: queue_family,
        queue,
    })
}
// ANCHOR_END: QueueFamily
// ANCHOR_END: Queue
// ANCHOR_END: Device
// ANCHOR_END: PhysicalDevice
// ANCHOR_END: Instance
// ANCHOR_END: Vulkan

// ANCHOR: FrameImage
// ANCHOR: vk-Image
// ANCHOR: Format
// ANCHOR: ImageLayout
// ANCHOR: Semaphore
/// The image to draw into, when the renderer can: its format is one it
/// knows, and the semaphore to wait on before the first write.
fn target(frame: &FrameImage<'_>) -> Option<(Image, ImageLayout, Option<Semaphore>)> {
    let known = [Format::B8G8R8A8_UNORM, Format::B8G8R8A8_SRGB].contains(&frame.format);
    known.then(|| (frame.image, frame.layout, frame.wait.first().copied()))
}
// ANCHOR_END: Semaphore
// ANCHOR_END: ImageLayout
// ANCHOR_END: Format
// ANCHOR_END: vk-Image
// ANCHOR_END: FrameImage

/// The handles come from a GPU, which a test has none of: this only builds.
#[test]
fn a_renderer_builds() {
    let _ = (renderer, target);
}
