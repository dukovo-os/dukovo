// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frames of an animated GIF, PNG or WebP, one at a time.
//!
//! Each frame is drawn over the canvas the frames before it left, as the
//! format says, and handed over as a whole picture at the size shown. Only
//! the canvas and the frame being read are held, so a long animation costs
//! no more than a short one; [`Frames::rewind`] reads it again from the
//! start for the next play.

use std::io::Cursor;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use super::decode::{self, Decoded, Format, Limits};
use super::exif;
use super::scale::{Orientation, Pixels};
use super::{Alpha, Image, ImageError, Profile};

/// How many times an animation plays.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Plays {
    /// Until it is stopped.
    Forever,
    /// That many times, then it rests on its last frame.
    Times(NonZeroU32),
}

/// One frame of an animation: the whole picture at that moment.
#[derive(Clone, Debug)]
pub struct Frame {
    image: Image,
    delay: Duration,
}

impl Frame {
    /// The picture, upright, at the size the frames were asked for.
    #[must_use]
    pub fn image(&self) -> &Image {
        &self.image
    }

    /// How long the frame shows before the next.
    #[must_use]
    pub fn delay(&self) -> Duration {
        self.delay
    }
}

/// The frames of an animated picture, read as they are asked for.
///
/// A still picture reads as one frame. After an error no further frame is
/// read.
pub struct Frames {
    bytes: Arc<[u8]>,
    within: Option<(u16, u16)>,
    /// The most pixels the canvas may have.
    pixels: u64,
    source: Source,
    canvas: Canvas,
    orientation: Orientation,
    profile: Profile,
    plays: Plays,
    done: bool,
}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frames").field("plays", &self.plays).finish_non_exhaustive()
    }
}

/// The decoder a file's frames come from.
enum Source {
    Gif(Box<gif::Decoder<Cursor<Arc<[u8]>>>>),
    Png {
        reader: Box<png::Reader<Cursor<Arc<[u8]>>>>,
        buffer: Vec<u8>,
        /// Frames of the animation not yet read.
        left: u32,
    },
    WebP(Box<image_webp::WebPDecoder<Cursor<Arc<[u8]>>>>),
    /// A still picture, which is its only frame.
    Still(Option<Image>),
}

/// What happens to a frame's area once it has been shown.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Dispose {
    /// It stays for the next frame to draw over.
    Keep,
    /// It is cleared to transparent.
    Clear,
    /// It goes back to what it was before the frame.
    Restore,
}

/// How a frame's pixels join the canvas.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Blend {
    /// They replace the canvas's.
    Source,
    /// They are drawn over the canvas's by their alpha.
    Over,
}

/// The area a frame covers, within the canvas.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Area {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

/// The picture so far, straight RGBA, and what to do before the next frame.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<u8>,
    /// The last frame's area and its disposal, done before the next frame.
    pending: Option<(Area, Dispose)>,
    /// The canvas before the last frame, where that frame restores it.
    saved: Option<Vec<u8>>,
}

impl Canvas {
    fn new(width: u16, height: u16) -> Self {
        let (width, height) = (usize::from(width), usize::from(height));
        Self { width, height, pixels: vec![0; width * height * 4], pending: None, saved: None }
    }

    /// The frame `area` clipped to the canvas.
    fn clip(&self, x: usize, y: usize, width: usize, height: usize) -> Area {
        let x = x.min(self.width);
        let y = y.min(self.height);
        Area { x, y, width: width.min(self.width - x), height: height.min(self.height - y) }
    }

    /// Draws `frame`, RGBA rows `frame_width` pixels long, into `area`.
    fn draw(
        &mut self,
        frame: &[u8],
        frame_width: usize,
        area: Area,
        blend: Blend,
        dispose: Dispose,
    ) {
        if let Some((last, disposal)) = self.pending.take() {
            match disposal {
                Dispose::Keep => {}
                Dispose::Clear => self.each_row(last, |row| row.fill(0)),
                Dispose::Restore => {
                    if let Some(saved) = self.saved.take() {
                        self.pixels = saved;
                    }
                }
            }
        }
        self.saved = (dispose == Dispose::Restore).then(|| self.pixels.clone());
        for row in 0..area.height {
            let from = row * frame_width * 4;
            let Some(source) = frame.get(from..from + area.width * 4) else { break };
            let at = ((area.y + row) * self.width + area.x) * 4;
            let target = &mut self.pixels[at..at + area.width * 4];
            for (pixel, new) in
                target.as_chunks_mut::<4>().0.iter_mut().zip(source.as_chunks::<4>().0)
            {
                match blend {
                    Blend::Source => pixel.copy_from_slice(new),
                    Blend::Over => over(pixel, *new),
                }
            }
        }
        self.pending = Some((area, dispose));
    }

    fn each_row(&mut self, area: Area, mut change: impl FnMut(&mut [u8])) {
        for row in area.y..area.y + area.height {
            let at = (row * self.width + area.x) * 4;
            change(&mut self.pixels[at..at + area.width * 4]);
        }
    }

    fn pixels(&self) -> Pixels {
        Pixels { width: self.width, height: self.height, bytes: self.pixels.clone() }
    }
}

/// Straight RGBA `new` drawn over `pixel` by its alpha.
fn over(pixel: &mut [u8; 4], new: [u8; 4]) {
    let (alpha, under) = (u32::from(new[3]), u32::from(pixel[3]));
    if alpha == 255 || under == 0 {
        *pixel = new;
        return;
    }
    // Both alphas in 255ths, so the sum is 255 times the alpha drawn.
    let total = alpha * 255 + under * (255 - alpha);
    if total == 0 {
        return;
    }
    for channel in 0..3 {
        let mixed = u32::from(new[channel]) * alpha * 255
            + u32::from(pixel[channel]) * under * (255 - alpha);
        pixel[channel] = u8::try_from((mixed + total / 2) / total).unwrap_or(u8::MAX);
    }
    pixel[3] = u8::try_from((total + 127) / 255).unwrap_or(u8::MAX);
}

/// How long a frame of `milliseconds` shows: a delay of 10 ms or less plays
/// at 100 ms, as browsers play such files.
fn delay(milliseconds: u64) -> Duration {
    Duration::from_millis(if milliseconds <= 10 { 100 } else { milliseconds })
}

impl Frames {
    /// The frames of the picture file `bytes`, each within `within` as
    /// [`Image::decode_within`] says, or at the picture's own size.
    ///
    /// # Errors
    ///
    /// As [`decode::probe`], and [`ImageError::Unknown`] for SVG and JPEG,
    /// which have no frames. An animation's canvas is held to
    /// [`Limits::ANIMATION_PIXELS`].
    pub fn new(bytes: Arc<[u8]>, within: Option<(u16, u16)>) -> Result<Self, ImageError> {
        Self::within_limit(bytes, within, Limits::ANIMATION_PIXELS)
    }

    /// The frames of `bytes` as [`Frames::new`] reads them, on a canvas of
    /// at most `pixels`.
    pub(super) fn within_limit(
        bytes: Arc<[u8]>,
        within: Option<(u16, u16)>,
        pixels: u64,
    ) -> Result<Self, ImageError> {
        let (source, canvas, orientation, profile, plays) = open(&bytes, within, pixels)?;
        let done = false;
        Ok(Self { bytes, within, pixels, source, canvas, orientation, profile, plays, done })
    }

    /// How many times the animation plays.
    #[must_use]
    pub fn plays(&self) -> Plays {
        self.plays
    }

    /// The bytes held between frames: the canvas, its saved copy, and the
    /// decoder's own buffer, which for a WebP is a second canvas.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let canvas = self.canvas.pixels.len();
        let saved = self.canvas.saved.as_ref().map_or(0, Vec::len);
        let source = match &self.source {
            Source::Png { buffer, .. } => buffer.len(),
            Source::Gif(_) | Source::WebP(_) => canvas,
            Source::Still(image) => image.as_ref().map_or(0, Image::bytes),
        };
        canvas + saved + source
    }

    /// Starts again at the first frame, for the next play.
    ///
    /// # Errors
    ///
    /// As [`Frames::new`], which cannot fail for a file it read before.
    pub fn rewind(&mut self) -> Result<(), ImageError> {
        let (source, canvas, ..) = open(&self.bytes, self.within, self.pixels)?;
        self.source = source;
        self.canvas = canvas;
        self.done = false;
        Ok(())
    }

    fn read(&mut self) -> Result<Option<Duration>, ImageError> {
        match &mut self.source {
            Source::Gif(decoder) => {
                let Some(frame) =
                    decoder.read_next_frame().map_err(|error| decode::gif_error(&error))?
                else {
                    return Ok(None);
                };
                let area = self.canvas.clip(
                    usize::from(frame.left),
                    usize::from(frame.top),
                    usize::from(frame.width),
                    usize::from(frame.height),
                );
                let dispose = match frame.dispose {
                    gif::DisposalMethod::Background => Dispose::Clear,
                    gif::DisposalMethod::Previous => Dispose::Restore,
                    _ => Dispose::Keep,
                };
                let wait = delay(u64::from(frame.delay) * 10);
                // GIF's pixels are opaque or clear, so drawing over is a copy
                // of the opaque ones.
                self.canvas.draw(
                    &frame.buffer,
                    usize::from(frame.width),
                    area,
                    Blend::Over,
                    dispose,
                );
                Ok(Some(wait))
            }
            Source::Png { reader, buffer, left } => loop {
                if *left == 0 {
                    return Ok(None);
                }
                let output =
                    reader.next_frame(buffer).map_err(|error| decode::png_error(&error))?;
                // The default image is shown by readers without APNG; it is
                // a frame only where a frame control comes before it.
                let Some(control) = reader.info().frame_control else { continue };
                *left -= 1;
                let (width, height) = (output.width as usize, output.height as usize);
                let rgba =
                    decode::png_rgba(buffer, output.color_type, width, height, output.line_size);
                let area = self.canvas.clip(
                    control.x_offset as usize,
                    control.y_offset as usize,
                    width,
                    height,
                );
                let blend = match control.blend_op {
                    png::BlendOp::Source => Blend::Source,
                    png::BlendOp::Over => Blend::Over,
                };
                let dispose = match control.dispose_op {
                    png::DisposeOp::Background => Dispose::Clear,
                    // The first frame has nothing to go back to.
                    png::DisposeOp::Previous if control.sequence_number == 0 => Dispose::Clear,
                    png::DisposeOp::Previous => Dispose::Restore,
                    png::DisposeOp::None => Dispose::Keep,
                };
                let denominator = if control.delay_den == 0 { 100 } else { control.delay_den };
                let wait = delay(u64::from(control.delay_num) * 1000 / u64::from(denominator));
                self.canvas.draw(&rgba, width, area, blend, dispose);
                return Ok(Some(wait));
            },
            Source::WebP(decoder) => {
                let size = decoder.output_buffer_size().ok_or(ImageError::TooLarge)?;
                let mut buffer = vec![0; size];
                let wait = match decoder.read_frame(&mut buffer) {
                    Ok(milliseconds) => delay(u64::from(milliseconds)),
                    Err(image_webp::DecodingError::NoMoreFrames) => return Ok(None),
                    Err(error) => return Err(decode::webp_error(&error)),
                };
                let rgba = decode::webp_rgba(buffer, decoder.has_alpha());
                let area = self.canvas.clip(0, 0, self.canvas.width, self.canvas.height);
                self.canvas.draw(&rgba, self.canvas.width, area, Blend::Source, Dispose::Keep);
                Ok(Some(wait))
            }
            Source::Still(_) => Ok(None),
        }
    }
}

impl Iterator for Frames {
    type Item = Result<Frame, ImageError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if let Source::Still(image) = &mut self.source {
            self.done = true;
            return image.take().map(|image| Ok(Frame { image, delay: Duration::ZERO }));
        }
        let delay = match self.read() {
            Ok(Some(delay)) => delay,
            Ok(None) => {
                self.done = true;
                return None;
            }
            Err(error) => {
                self.done = true;
                return Some(Err(error));
            }
        };
        let decoded = Decoded {
            pixels: self.canvas.pixels(),
            alpha: Alpha::Straight,
            orientation: self.orientation,
            profile: self.profile.clone(),
        };
        Some(decoded.into_image(self.within).map(|image| Frame { image, delay }))
    }
}

type Opened = (Source, Canvas, Orientation, Profile, Plays);

/// Opens the frames of `bytes` on a canvas of at most `pixels`.
fn open(bytes: &Arc<[u8]>, within: Option<(u16, u16)>, pixels: u64) -> Result<Opened, ImageError> {
    match decode::sniff(bytes)? {
        Format::Gif => {
            let (mut options, (width, height)) = decode::gif_options(bytes, pixels)?;
            options.set_color_output(gif::ColorOutput::RGBA);
            let decoder = options
                .read_info(Cursor::new(Arc::clone(bytes)))
                .map_err(|error| decode::gif_error(&error))?;
            let plays = match decoder.repeat() {
                gif::Repeat::Infinite => Plays::Forever,
                // The count is of plays after the first.
                gif::Repeat::Finite(again) => {
                    Plays::Times(NonZeroU32::MIN.saturating_add(u32::from(again)))
                }
            };
            let profile = decode::icc(decoder.icc_profile());
            let canvas = Canvas::new(width, height);
            Ok((Source::Gif(Box::new(decoder)), canvas, Orientation::Upright, profile, plays))
        }
        Format::Png => {
            let reader = decode::png_reader(Cursor::new(Arc::clone(bytes)))?;
            let info = reader.info();
            let Some(animation) = info.animation_control else {
                return still(bytes, within);
            };
            let (width, height) = decode::checked(info.width, info.height, pixels)?;
            let orientation =
                info.exif_metadata.as_deref().map_or(Orientation::Upright, exif::orientation);
            let profile = decode::png_profile(bytes, info);
            let plays = NonZeroU32::new(animation.num_plays).map_or(Plays::Forever, Plays::Times);
            let size = reader.output_buffer_size().ok_or(ImageError::TooLarge)?;
            let left = animation.num_frames;
            let source = Source::Png { reader: Box::new(reader), buffer: vec![0; size], left };
            Ok((source, Canvas::new(width, height), orientation, profile, plays))
        }
        Format::WebP => {
            let mut decoder = decode::webp_decoder(Cursor::new(Arc::clone(bytes)))?;
            if !decoder.is_animated() {
                return still(bytes, within);
            }
            let (width, height) = decoder.dimensions();
            let (width, height) = decode::checked(width, height, pixels)?;
            let orientation = decode::webp_orientation(&mut decoder, bytes.len());
            let profile = decode::webp_profile(&mut decoder, bytes.len());
            let plays = match decoder.loop_count() {
                image_webp::LoopCount::Forever => Plays::Forever,
                image_webp::LoopCount::Times(times) => Plays::Times(times.into()),
            };
            let source = Source::WebP(Box::new(decoder));
            Ok((source, Canvas::new(width, height), orientation, profile, plays))
        }
        Format::Jpeg | Format::Svg | Format::Tiff | Format::Bmp | Format::Ico | Format::Qoi => {
            Err(ImageError::Unknown)
        }
    }
}

/// A still picture as an animation of one frame.
fn still(bytes: &[u8], within: Option<(u16, u16)>) -> Result<Opened, ImageError> {
    let image = decode::decode(bytes, within)?;
    let source = Source::Still(Some(image));
    let canvas = Canvas::new(0, 0);
    Ok((source, canvas, Orientation::Upright, Profile::Srgb, Plays::Times(NonZeroU32::MIN)))
}
