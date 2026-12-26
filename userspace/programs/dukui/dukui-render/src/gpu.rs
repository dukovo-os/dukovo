// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The GPU seam's types: what a `gpu_view` and a game loop are handed
//! of Vulkan, in DukUI's own small types (section 22.4).
//!
//! Vulkan's handles and calls are a C interface that does not change,
//! so these types hold the handles' bits and no Vulkan crate's type
//! appears in DukUI's API. An adapter crate over a graphics library
//! (`dukui-wgpu-27`) turns them into that library's own device, queue
//! and textures.

/// Vulkan's handles, formats and layouts as plain values.
pub mod vk {
    /// A Vulkan handle, a pointer or a 64-bit number there, held as its bits so
    /// that the type is the same on every target.
    macro_rules! handle {
        ($(#[$meta:meta])* $name:ident) => {
            $(#[$meta])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
            #[repr(transparent)]
            pub struct $name(pub u64);

            impl $name {
                /// The handle that names nothing, `VK_NULL_HANDLE`.
                pub const NULL: $name = $name(0);

                /// Whether the handle names nothing.
                pub const fn is_null(self) -> bool {
                    self.0 == 0
                }
            }
        };
    }

    handle! {
        /// A `VkInstance`.
        Instance
    }
    handle! {
        /// A `VkPhysicalDevice`.
        PhysicalDevice
    }
    handle! {
        /// A `VkDevice`.
        Device
    }
    handle! {
        /// A `VkQueue`.
        Queue
    }
    handle! {
        /// A `VkImage`, a non-dispatchable handle that is always 64 bits.
        Image
    }
    handle! {
        /// A `VkSemaphore`, a non-dispatchable handle that is always 64 bits.
        Semaphore
    }

    /// Holds the index of a queue family of a physical device.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct QueueFamily(pub u32);

    /// Holds a `VkFormat`, as the number Vulkan gives it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct Format(pub u32);

    impl Format {
        /// `VK_FORMAT_R8G8B8A8_UNORM`.
        pub const R8G8B8A8_UNORM: Format = Format(37);
        /// `VK_FORMAT_R8G8B8A8_SRGB`.
        pub const R8G8B8A8_SRGB: Format = Format(43);
        /// `VK_FORMAT_B8G8R8A8_UNORM`.
        pub const B8G8R8A8_UNORM: Format = Format(44);
        /// `VK_FORMAT_B8G8R8A8_SRGB`.
        pub const B8G8R8A8_SRGB: Format = Format(50);
        /// `VK_FORMAT_A2B10G10R10_UNORM_PACK32`.
        pub const A2B10G10R10_UNORM: Format = Format(64);
        /// `VK_FORMAT_R16G16B16A16_SFLOAT`.
        pub const R16G16B16A16_SFLOAT: Format = Format(97);
    }

    /// Holds a `VkImageLayout`, as the number Vulkan gives it.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    #[repr(transparent)]
    pub struct ImageLayout(pub u32);

    impl ImageLayout {
        /// `VK_IMAGE_LAYOUT_UNDEFINED`.
        pub const UNDEFINED: ImageLayout = ImageLayout(0);
        /// `VK_IMAGE_LAYOUT_GENERAL`.
        pub const GENERAL: ImageLayout = ImageLayout(1);
        /// `VK_IMAGE_LAYOUT_COLOR_ATTACHMENT_OPTIMAL`.
        pub const COLOR_ATTACHMENT_OPTIMAL: ImageLayout = ImageLayout(2);
        /// `VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL`.
        pub const SHADER_READ_ONLY_OPTIMAL: ImageLayout = ImageLayout(5);
        /// `VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL`.
        pub const TRANSFER_SRC_OPTIMAL: ImageLayout = ImageLayout(6);
        /// `VK_IMAGE_LAYOUT_TRANSFER_DST_OPTIMAL`.
        pub const TRANSFER_DST_OPTIMAL: ImageLayout = ImageLayout(7);
    }

    /// Holds the handles of the Vulkan device that an app's drawing with
    /// the GPU and its compute tasks share.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Vulkan {
        /// The instance the device was made from.
        pub instance: Instance,
        /// The GPU the device is on.
        pub physical_device: PhysicalDevice,
        /// The device.
        pub device: Device,
        /// The family of the queue that submits a frame's work.
        pub queue_family: QueueFamily,
        /// The queue that submits a frame's work.
        pub queue: Queue,
    }

    /// Holds what an app draws one frame into: the image, and the
    /// semaphores that order the work against the frame's commit.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct FrameImage<'a> {
        /// The image to draw into.
        pub image: Image,
        /// Its format.
        pub format: Format,
        /// The layout the image is in when the frame is handed over,
        /// and the one it is left in when the work is submitted.
        pub layout: ImageLayout,
        /// The semaphores the submit waits on.
        pub wait: &'a [Semaphore],
        /// The semaphores the submit signals, which the frame's commit
        /// waits on.
        pub signal: &'a [Semaphore],
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_handle_is_its_bits_and_the_null_handle_is_zero() {
            assert_eq!(size_of::<Device>(), size_of::<u64>());
            assert!(Queue::NULL.is_null());
            assert!(!Queue(0x5581_dead_beef).is_null());
        }

        #[test]
        fn a_frame_names_its_image_format_layout_and_semaphores() {
            let wait = [Semaphore(7)];
            let frame = FrameImage {
                image: Image(1),
                format: Format::B8G8R8A8_UNORM,
                layout: ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                wait: &wait,
                signal: &[],
            };
            assert_eq!(frame.wait[0], Semaphore(7));
            assert_ne!(frame.format, Format::B8G8R8A8_SRGB);
        }
    }
}
