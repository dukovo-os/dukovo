// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A writer of baseline JPEG (ITU-T T.81) with color at half the size, as
//! cameras write it. Its Huffman tables give every symbol a code of the
//! same length, which the format allows: the files are a little larger than
//! a camera's and are read by the same steps.

use std::f32::consts::PI;

/// The symbols of a DC table: the bits a difference takes.
const DC_SYMBOLS: u8 = 12;

/// The length of a DC code, and of an AC code.
const DC_BITS: u8 = 4;
const AC_BITS: u8 = 8;

/// The AC symbol that ends a block, and the one for 16 zeros.
const END: u8 = 0x00;
const SIXTEEN_ZEROS: u8 = 0xf0;

/// The file of the picture of `width` by `height` pixels whose pixel at
/// `(x, y)` is `pixel(x, y)` in red, green and blue.
pub(super) fn encode(width: u16, height: u16, pixel: impl Fn(u16, u16) -> [u8; 3]) -> Vec<u8> {
    let mut writer = Writer::new();
    writer.headers(width, height);
    // A unit is 16 pixels square: four blocks of light, one of each color.
    for top in (0..height).step_by(16) {
        for left in (0..width).step_by(16) {
            let mut light = [[0.0; 64]; 4];
            let mut colors = [[0.0; 64]; 2];
            for y in 0..16u16 {
                for x in 0..16u16 {
                    // The last pixels are repeated past the edge.
                    let [r, g, b] =
                        pixel((left + x).min(width - 1), (top + y).min(height - 1)).map(f32::from);
                    let block = usize::from(y / 8 * 2 + x / 8);
                    light[block][usize::from(y % 8 * 8 + x % 8)] =
                        0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    let at = usize::from(y / 2 * 8 + x / 2);
                    colors[0][at] += (-0.1687 * r - 0.3313 * g + 0.5 * b) / 4.0;
                    colors[1][at] += (0.5 * r - 0.4187 * g - 0.0813 * b) / 4.0;
                }
            }
            for block in &light {
                writer.block(block, 0);
            }
            for (component, block) in (1..).zip(&colors) {
                writer.block(block, component);
            }
        }
    }
    writer.finish()
}

/// The place in a block of each coefficient, in the order they are written:
/// along the diagonals, up and down by turns.
fn zigzag() -> [usize; 64] {
    let mut places: [usize; 64] = std::array::from_fn(|place| place);
    places.sort_by_key(|&place| {
        let (row, column) = (place / 8, place % 8);
        let diagonal = row + column;
        (diagonal, if diagonal % 2 == 0 { column } else { row })
    });
    places
}

/// What the coefficient at `place` is divided by: more the finer the
/// detail, which the eye misses first.
fn step(place: usize) -> u8 {
    u8::try_from(2 + place / 8 + place % 8).unwrap_or(u8::MAX)
}

struct Writer {
    file: Vec<u8>,
    /// Bits not yet in a whole byte, the first highest.
    bits: u32,
    held: u8,
    /// The DC value of the last block of each component.
    last: [i32; 3],
    zigzag: [usize; 64],
    /// `cosine[x][u]`: the weight of pixel `x` in frequency `u`.
    cosine: [[f32; 8]; 8],
}

impl Writer {
    fn new() -> Writer {
        let cosine = std::array::from_fn(|x: usize| {
            std::array::from_fn(|u: usize| {
                let scale = if u == 0 { 0.5_f32.sqrt() / 2.0 } else { 0.5 };
                // Both are under 16.
                scale * ((2 * x + 1) as f32 * u as f32 * PI / 16.0).cos()
            })
        });
        Writer { file: Vec::new(), bits: 0, held: 0, last: [0; 3], zigzag: zigzag(), cosine }
    }

    fn segment(&mut self, marker: u8, body: &[u8]) {
        let length = u16::try_from(body.len() + 2).unwrap_or(u16::MAX);
        self.file.extend([0xff, marker]);
        self.file.extend(length.to_be_bytes());
        self.file.extend(body);
    }

    /// Everything before the coded blocks: one table of steps and one pair
    /// of Huffman tables for all three components.
    fn headers(&mut self, width: u16, height: u16) {
        self.file.extend([0xff, 0xd8]);
        let mut steps = vec![0];
        steps.extend(self.zigzag.map(step));
        self.segment(0xdb, &steps);
        let ([high, low], [wide, narrow]) = (height.to_be_bytes(), width.to_be_bytes());
        // 8 bits, three components: the light twice as fine each way.
        let frame = [8, high, low, wide, narrow, 3, 1, 0x22, 0, 2, 0x11, 0, 3, 0x11, 0];
        self.segment(0xc0, &frame);
        let dc: Vec<u8> = (0..DC_SYMBOLS).collect();
        self.table(0x00, DC_BITS, &dc);
        self.table(0x10, AC_BITS, &ac_symbols());
        self.segment(0xda, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]);
    }

    /// A Huffman table of `symbols`, each with a code of `length` bits.
    fn table(&mut self, class: u8, length: u8, symbols: &[u8]) {
        let mut body = vec![class];
        let count = u8::try_from(symbols.len()).unwrap_or(u8::MAX);
        body.extend((1..=16).map(|bits| if bits == length { count } else { 0 }));
        body.extend(symbols);
        self.segment(0xc4, &body);
    }

    fn put(&mut self, value: u32, length: u8) {
        for bit in (0..length).rev() {
            self.bits = self.bits << 1 | (value >> bit & 1);
            self.held += 1;
            if self.held == 8 {
                let byte = self.bits.to_le_bytes()[0];
                self.file.push(byte);
                // A 0 after 0xff tells it from a marker.
                if byte == 0xff {
                    self.file.push(0);
                }
                (self.bits, self.held) = (0, 0);
            }
        }
    }

    /// A symbol's code and the `size` bits of `value` after it; a negative
    /// value is written as one less, without its sign.
    fn value(&mut self, code: usize, length: u8, value: i32, size: u8) {
        self.put(u32::try_from(code).unwrap_or_default(), length);
        let bits = if value < 0 { value - 1 } else { value };
        self.put(bits.cast_unsigned(), size);
    }

    /// The frequencies of `pixels`, divided by their steps.
    fn coefficients(&self, pixels: &[f32; 64]) -> [i32; 64] {
        let mut rows = [0.0; 64];
        for (place, sum) in rows.iter_mut().enumerate() {
            let (y, u) = (place / 8, place % 8);
            *sum = (0..8).map(|x| pixels[y * 8 + x] * self.cosine[x][u]).sum();
        }
        std::array::from_fn(|place| {
            let (v, u) = (place / 8, place % 8);
            let sum: f32 = (0..8).map(|y| rows[y * 8 + u] * self.cosine[y][v]).sum();
            // A coefficient of 8-bit pixels is far within an `i32`.
            (sum / f32::from(step(place))).round() as i32
        })
    }

    fn block(&mut self, pixels: &[f32; 64], component: usize) {
        let coefficients = self.coefficients(pixels);
        let difference = coefficients[0] - self.last[component];
        self.last[component] = coefficients[0];
        let size = bits(difference);
        self.value(usize::from(size), DC_BITS, difference, size);
        let ac = ac_symbols();
        let code = |symbol: u8| ac.iter().position(|&had| had == symbol).unwrap_or_default();
        let mut zeros = 0u8;
        for at in 1..64 {
            let value = coefficients[self.zigzag[at]];
            if value == 0 {
                zeros += 1;
                continue;
            }
            while zeros > 15 {
                self.value(code(SIXTEEN_ZEROS), AC_BITS, 0, 0);
                zeros -= 16;
            }
            let size = bits(value);
            self.value(code(zeros << 4 | size), AC_BITS, value, size);
            zeros = 0;
        }
        if zeros > 0 {
            self.value(code(END), AC_BITS, 0, 0);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        // The last byte is filled up with ones.
        if self.held > 0 {
            self.put(0x7f, 8 - self.held);
        }
        self.file.extend([0xff, 0xd9]);
        self.file
    }
}

/// The AC symbols: a run of zeros and the bits of the value after it.
fn ac_symbols() -> [u8; 162] {
    let mut symbols = [END; 162];
    symbols[1] = SIXTEEN_ZEROS;
    let runs = (0..16u8).flat_map(|run| (1..=10u8).map(move |size| run << 4 | size));
    for (place, symbol) in symbols[2..].iter_mut().zip(runs) {
        *place = symbol;
    }
    symbols
}

/// The bits `value` takes without its sign.
fn bits(value: i32) -> u8 {
    u8::try_from(u32::BITS - value.unsigned_abs().leading_zeros()).unwrap_or(u8::MAX)
}
