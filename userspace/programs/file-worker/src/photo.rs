// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a camera wrote into a photo: Exif, which is a TIFF file of its own
//! inside a JPEG, PNG, WebP or JPEG XL file (CIPA DC-008). In JPEG XL one
//! that is packed (a `brob` box) is not read.

use file_work::inside::{Fact, Taken, WORD_MAX};

// The tags that are read, by the directory they are in.
const MAKE: u16 = 0x010f;
const MODEL: u16 = 0x0110;
const ORIENTATION: u16 = 0x0112;
const CHANGED: u16 = 0x0132;
const PICTURE_AT: u16 = 0x0201;
const PICTURE_LENGTH: u16 = 0x0202;
const PHOTO: u16 = 0x8769;
const PLACE: u16 = 0x8825;
const TAKEN: u16 = 0x9003;
const LENS: u16 = 0xa434;
const NORTH_OR_SOUTH: u16 = 1;
const LATITUDE: u16 = 2;
const EAST_OR_WEST: u16 = 3;
const LONGITUDE: u16 = 4;

/// TIFF's types, by their numbers.
const ASCII: u16 = 2;
const SHORT: u16 = 3;
const LONG: u16 = 4;
const RATIONAL: u16 = 5;

/// An Exif block.
#[derive(Clone, Copy, Debug)]
pub struct Exif<'a> {
    tiff: &'a [u8],
    little: bool,
}

/// One of its directories.
#[derive(Clone, Copy)]
struct Directory<'a> {
    exif: Exif<'a>,
    /// Where its first entry is, and how many there are.
    at: usize,
    count: usize,
}

/// A value of an entry: its type, how many there are, and all their bytes.
struct Value<'a> {
    kind: u16,
    count: usize,
    bytes: &'a [u8],
}

impl<'a> Exif<'a> {
    /// The block in the picture file `file`; none in one without.
    #[must_use]
    pub fn find(file: &'a [u8]) -> Option<Exif<'a>> {
        let block = if file.starts_with(&[0xff, 0xd8]) {
            in_jpeg(file)
        } else if file.starts_with(b"\x89PNG\r\n\x1a\n") {
            in_png(file)
        } else if file.starts_with(b"RIFF") {
            in_webp(file)
        } else if file.starts_with(b"\0\0\0\x0cJXL ") {
            in_jpeg_xl(file)
        } else {
            Some(file)
        }?;
        let tiff = block.strip_prefix(b"Exif\0\0").unwrap_or(block);
        let little = match tiff.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Exif { tiff, little })
    }

    fn number(&self, at: usize) -> Option<u16> {
        let bytes = self.tiff.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    }

    fn long(&self, at: usize) -> Option<u32> {
        let bytes = self.tiff.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(if self.little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    }

    fn place(&self, at: usize) -> Option<usize> {
        usize::try_from(self.long(at)?).ok()
    }

    /// The directory that begins at `at`, and where the next one does.
    fn directory(&self, at: usize) -> Option<(Directory<'a>, Option<usize>)> {
        let count = usize::from(self.number(at)?);
        let first = at.checked_add(2)?;
        let next = first.checked_add(count * 12).and_then(|end| self.place(end));
        Some((Directory { exif: *self, at: first, count }, next.filter(|&next| next != 0)))
    }

    fn main(&self) -> Option<(Directory<'a>, Option<usize>)> {
        self.directory(self.place(4)?)
    }

    /// The number of the way the photo is turned, 1 where it stands
    /// upright.
    #[must_use]
    pub fn orientation(&self) -> u16 {
        let turned = self.main().and_then(|(main, _)| main.number(ORIENTATION));
        turned.filter(|turned| (1..=8).contains(turned)).unwrap_or(1)
    }

    /// The small picture that the camera put beside the large one, a JPEG
    /// file.
    #[must_use]
    pub fn small_picture(&self) -> Option<&'a [u8]> {
        let (small, _) = self.directory(self.main()?.1?)?;
        let at = usize::try_from(small.long(PICTURE_AT)?).ok()?;
        let length = usize::try_from(small.long(PICTURE_LENGTH)?).ok()?;
        self.tiff.get(at..at.checked_add(length)?)
    }

    /// When, where and with what the photo was taken.
    #[must_use]
    pub fn facts(&self) -> Vec<Fact> {
        let Some((main, _)) = self.main() else { return Vec::new() };
        let beneath = |tag| {
            let at = usize::try_from(main.long(tag)?).ok()?;
            Some(self.directory(at)?.0)
        };
        let photo = beneath(PHOTO);
        let taken = photo.and_then(|photo| photo.words(TAKEN));
        let taken = taken.or_else(|| main.words(CHANGED)).and_then(|taken| time(&taken));
        // The model alone says it: "Pixel 9", "Canon EOS R5".
        let camera = main.words(MODEL).or_else(|| main.words(MAKE));
        let lens = photo.and_then(|photo| photo.words(LENS));
        let facts = [
            taken.map(Fact::Taken),
            camera.map(Fact::Camera),
            lens.map(Fact::Lens),
            beneath(PLACE).and_then(|place| place.place()),
        ];
        facts.into_iter().flatten().collect()
    }
}

impl<'a> Directory<'a> {
    fn value(&self, tag: u16) -> Option<Value<'a>> {
        let Directory { exif, at, count } = *self;
        // The directory lies in the block, or its entries end with it.
        let entry = (0..count).map(|index| at + index * 12);
        let entry = entry.take_while(|&at| at < exif.tiff.len());
        let entry = entry.into_iter().find(|&at| exif.number(at) == Some(tag))?;
        let kind = exif.number(entry + 2)?;
        let count = exif.place(entry + 4)?;
        let size = match kind {
            ASCII => 1,
            SHORT => 2,
            LONG => 4,
            RATIONAL => 8,
            _ => return None,
        };
        let length = count.checked_mul(size)?;
        // What fits four bytes is where the place of the rest would be.
        let start = if length <= 4 { entry + 8 } else { exif.place(entry + 8)? };
        let bytes = exif.tiff.get(start..start.checked_add(length)?)?;
        Some(Value { kind, count, bytes })
    }

    fn number(&self, tag: u16) -> Option<u16> {
        let value = self.value(tag).filter(|value| value.kind == SHORT && value.count == 1)?;
        let bytes = value.bytes.try_into().ok()?;
        Some(if self.exif.little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
    }

    fn long(&self, tag: u16) -> Option<u32> {
        let value = self.value(tag).filter(|value| value.kind == LONG && value.count == 1)?;
        let bytes = value.bytes.try_into().ok()?;
        Some(if self.exif.little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
    }

    /// A text without what is no letter, if there is any.
    fn words(&self, tag: u16) -> Option<String> {
        let value = self.value(tag).filter(|value| value.kind == ASCII)?;
        let end = value.bytes.iter().position(|&byte| byte == 0).unwrap_or(value.bytes.len());
        let end = end.min(WORD_MAX);
        // Letters beyond ASCII are in no agreed code, and a broken one is
        // three bytes long.
        let text = str::from_utf8(&value.bytes[..end]).ok()?.trim();
        (!text.is_empty() && !text.contains(char::is_control)).then(|| text.to_owned())
    }

    /// Degrees, minutes and seconds as millionths of a degree.
    fn degrees(&self, tag: u16) -> Option<i64> {
        let value = self.value(tag).filter(|value| value.kind == RATIONAL && value.count == 3)?;
        let mut sum = 0;
        for (part, unit) in value.bytes.as_chunks::<8>().0.iter().zip([1, 60, 3600]) {
            let (above, below) = part.split_at(4);
            let long = |bytes: &[u8]| {
                let bytes = bytes.try_into().ok()?;
                let long = if self.exif.little {
                    u32::from_le_bytes(bytes)
                } else {
                    u32::from_be_bytes(bytes)
                };
                Some(i64::from(long))
            };
            // Some write 0 / 0 for what they do not know.
            let below = long(below)?.max(1);
            sum += long(above)? * 1_000_000 / (below * unit);
        }
        Some(sum)
    }

    fn place(&self) -> Option<Fact> {
        let side = |tag, below: &str| {
            let is_below = self.words(tag)?.eq_ignore_ascii_case(below);
            Some(if is_below { -1 } else { 1 })
        };
        let latitude = side(NORTH_OR_SOUTH, "S")? * self.degrees(LATITUDE)?;
        let longitude = side(EAST_OR_WEST, "W")? * self.degrees(LONGITUDE)?;
        let is_on_earth = latitude.abs() <= 90_000_000 && longitude.abs() <= 180_000_000;
        // A camera that never knew writes the sea off Africa.
        let is_known = latitude != 0 || longitude != 0;
        (is_on_earth && is_known).then_some(())?;
        let (latitude, longitude) = (latitude.try_into().ok()?, longitude.try_into().ok()?);
        Some(Fact::Place { latitude, longitude })
    }
}

/// "2026:08:03 19:41:00" as a time.
fn time(words: &str) -> Option<Taken> {
    let mut numbers = words.split([':', ' ', '-', 'T']).map(str::parse::<u16>);
    let mut next = || numbers.next()?.ok();
    let (year, month, day) = (next()?, next()?, next()?);
    let (hour, minute, second) = (next()?, next()?, next()?);
    let small = |number: u16| u8::try_from(number).ok();
    let taken = Taken {
        year,
        month: small(month)?,
        day: small(day)?,
        hour: small(hour)?,
        minute: small(minute)?,
        second: small(second)?,
    };
    // A clock that was never set is at the start of its count, or at zeros.
    file_inside::check::is_a_time(taken).then_some(taken)
}

/// The Exif segment of a JPEG file: it comes before the picture.
fn in_jpeg(file: &[u8]) -> Option<&[u8]> {
    let mut at = 2;
    loop {
        let [0xff, marker] = *file.get(at..at + 2)? else { return None };
        // The picture's bytes begin.
        if marker == 0xda {
            return None;
        }
        let length = usize::from(u16::from_be_bytes(file.get(at + 2..at + 4)?.try_into().ok()?));
        let segment = file.get(at + 4..at + 2 + length)?;
        if marker == 0xe1 && segment.starts_with(b"Exif\0\0") {
            return Some(segment);
        }
        at += 2 + length;
    }
}

/// The Exif box of a JPEG XL file's container (ISO/IEC 18181-2), which
/// begins with where in the rest of it the TIFF header is.
fn in_jpeg_xl(file: &[u8]) -> Option<&[u8]> {
    let mut rest = file;
    loop {
        let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?);
        let (length, head) = match length {
            // To the end of the file.
            0 => (rest.len(), 8),
            // The length follows the type, in 8 bytes.
            1 => (usize::try_from(u64::from_be_bytes(rest.get(8..16)?.try_into().ok()?)).ok()?, 16),
            length => (usize::try_from(length).ok()?, 8),
        };
        let body = rest.get(head..length)?;
        if rest.get(4..8)? == b"Exif" {
            let at = u32::from_be_bytes(body.get(..4)?.try_into().ok()?);
            return body.get(4..)?.get(usize::try_from(at).ok()?..);
        }
        rest = rest.get(length..)?;
    }
}

fn in_png(file: &[u8]) -> Option<&[u8]> {
    let mut at = 8;
    loop {
        let length = u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?);
        let length = usize::try_from(length).ok()?;
        let end = at.checked_add(8)?.checked_add(length)?;
        if file.get(at + 4..at + 8)? == b"eXIf" {
            return file.get(at + 8..end);
        }
        // A checksum follows.
        at = end.checked_add(4)?;
    }
}

fn in_webp(file: &[u8]) -> Option<&[u8]> {
    let mut at = 12;
    loop {
        let length = u32::from_le_bytes(file.get(at + 4..at + 8)?.try_into().ok()?);
        let length = usize::try_from(length).ok()?;
        let end = at.checked_add(8)?.checked_add(length)?;
        if file.get(at..at + 4)? == b"EXIF" {
            return file.get(at + 8..end);
        }
        at = end.checked_add(length % 2)?;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use file_work::inside::{Fact, Taken};

    use super::{ASCII, Exif, LONG, RATIONAL, SHORT};

    /// The entries of a directory: tag, type, count and bytes.
    type Entries<'a> = &'a [(u16, u16, u32, &'a [u8])];

    /// An Exif block, in the byte order of small numbers first: the main
    /// directory, those that its tags name, and the one after it.
    pub(crate) fn block(
        main: Entries,
        beneath: &[(u16, Entries)],
        after: Entries,
        small: &[u8],
    ) -> Vec<u8> {
        let mut out = b"Exif\0\0II*\0\x08\0\0\0".to_vec();
        let mut late: Vec<(usize, Vec<u8>)> = Vec::new();
        let mut write = |out: &mut Vec<u8>, entries: Entries, extra: &[u16]| {
            out.extend(u16::try_from(entries.len() + extra.len()).unwrap().to_le_bytes());
            for (tag, kind, count, bytes) in entries {
                out.extend(tag.to_le_bytes());
                out.extend(kind.to_le_bytes());
                out.extend(count.to_le_bytes());
                if bytes.len() <= 4 {
                    let mut short = bytes.to_vec();
                    short.resize(4, 0);
                    out.extend(short);
                } else {
                    late.push((out.len(), bytes.to_vec()));
                    out.extend([0; 4]);
                }
            }
            let mut places = Vec::new();
            for tag in extra {
                out.extend(tag.to_le_bytes());
                out.extend(LONG.to_le_bytes());
                out.extend(1u32.to_le_bytes());
                places.push(out.len());
                out.extend([0; 4]);
            }
            places.push(out.len());
            out.extend([0; 4]);
            places
        };
        let here = |out: &Vec<u8>| u32::try_from(out.len() - 6).unwrap().to_le_bytes();
        let tags: Vec<u16> = beneath.iter().map(|(tag, _)| *tag).collect();
        let places = write(&mut out, main, &tags);
        for ((_, entries), &place) in beneath.iter().zip(&places) {
            let at = here(&out);
            out[place..place + 4].copy_from_slice(&at);
            write(&mut out, entries, &[]);
        }
        if !after.is_empty() {
            let place = places[places.len() - 1];
            let at = here(&out);
            out[place..place + 4].copy_from_slice(&at);
            write(&mut out, after, &[super::PICTURE_AT]);
            // The last one's place, before the end of the directory.
            let place = out.len() - 8;
            let at = here(&out);
            out[place..place + 4].copy_from_slice(&at);
            out.extend(small);
        }
        for (place, bytes) in late {
            let at = here(&out);
            out[place..place + 4].copy_from_slice(&at);
            out.extend(bytes);
        }
        out
    }

    fn rationals(numbers: &[u32]) -> Vec<u8> {
        numbers.iter().flat_map(|number| number.to_le_bytes()).collect()
    }

    fn photo() -> Vec<u8> {
        let south = rationals(&[33, 1, 51, 1, 3540, 100]);
        let east = rationals(&[151, 1, 12, 1, 0, 0]);
        block(
            &[
                (super::MAKE, ASCII, 7, b"Google\0"),
                (super::MODEL, ASCII, 8, b"Pixel 9\0"),
                (super::ORIENTATION, SHORT, 1, &[6, 0]),
                (super::CHANGED, ASCII, 20, b"2030:01:01 00:00:00\0"),
            ],
            &[
                (
                    super::PHOTO,
                    &[
                        (super::TAKEN, ASCII, 20, b"2026:08:03 19:41:07\0"),
                        (super::LENS, ASCII, 10, b"Wide 24mm\0"),
                    ],
                ),
                (
                    super::PLACE,
                    &[
                        (1, ASCII, 2, b"S\0"),
                        (2, RATIONAL, 3, &south),
                        (3, ASCII, 2, b"E\0"),
                        (4, RATIONAL, 3, &east),
                    ],
                ),
            ],
            &[(super::PICTURE_LENGTH, LONG, 1, &[5, 0, 0, 0])],
            b"small",
        )
    }

    #[test]
    fn a_photo_says_when_where_and_with_what_it_was_taken() {
        let block = photo();
        let exif = Exif::find(&block).unwrap();
        let taken = Taken { year: 2026, month: 8, day: 3, hour: 19, minute: 41, second: 7 };
        assert_eq!(
            exif.facts(),
            [
                Fact::Taken(taken),
                Fact::Camera("Pixel 9".into()),
                Fact::Lens("Wide 24mm".into()),
                Fact::Place { latitude: -33_859_833, longitude: 151_200_000 },
            ]
        );
        assert_eq!(exif.orientation(), 6);
        assert_eq!(exif.small_picture(), Some(&b"small"[..]));
    }

    #[test]
    fn the_block_is_found_in_each_kind_of_file() {
        let block = photo();
        let mut jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xe1".to_vec();
        jpeg.extend(u16::try_from(block.len() + 2).unwrap().to_be_bytes());
        jpeg.extend(&block);
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x01abcdx1234".to_vec();
        png.extend(u32::try_from(block.len() - 6).unwrap().to_be_bytes());
        png.extend(b"eXIf");
        png.extend(&block[6..]);
        let mut webp = b"RIFF\0\0\0\0WEBPVP8 \x03\0\0\0abc\0EXIF".to_vec();
        webp.extend(u32::try_from(block.len()).unwrap().to_le_bytes());
        webp.extend(&block);
        for file in [&jpeg, &png, &webp] {
            assert_eq!(Exif::find(file).unwrap().facts().len(), 4);
        }
        assert!(Exif::find(b"\xff\xd8\xff\xda\0\0").is_none());
        assert!(Exif::find(b"").is_none());
    }

    /// Reads all that there is.
    fn read(block: &[u8]) {
        if let Some(exif) = Exif::find(block) {
            let _ = exif.facts();
            let _ = exif.orientation();
            let _ = exif.small_picture();
        }
    }

    #[test]
    fn a_broken_block_says_less_and_never_panics() {
        let block = photo();
        for cut in 0..block.len() {
            read(&block[..cut]);
        }
        for at in 0..block.len() {
            for byte in [0, 1, 0x7f, 0xff] {
                let mut broken = block.clone();
                broken[at] = byte;
                read(&broken);
            }
        }
    }

    #[test]
    fn a_clock_that_was_never_set_is_no_time() {
        for bad in ["0000:00:00 00:00:00", "2026:13:01 00:00:00", "2026:08:03", "", "a b"] {
            assert_eq!(super::time(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_exif_box_of_jpeg_xl_is_found() {
        let block = block(&[(0x0110, 2, 8, b"Pixel 9\0")], &[], &[], b"");
        let tiff = block.strip_prefix(b"Exif\0\0").unwrap_or(&block);
        let mut file = b"\0\0\0\x0cJXL \r\n\x87\n".to_vec();
        file.extend(u32::try_from(tiff.len() + 12).unwrap().to_be_bytes());
        file.extend(b"Exif\0\0\0\0");
        file.extend(tiff);
        let facts = Exif::find(&file).unwrap().facts();
        assert_eq!(facts, [Fact::Camera("Pixel 9".into())]);
        for cut in 0..file.len() {
            let _ = Exif::find(&file[..cut]).map(|exif| exif.facts());
        }
        let mut broken = file.clone();
        for at in 0..file.len() {
            for byte in [0, 1, 0x7f, 0x80, 0xff] {
                broken[at] = byte;
                let _ = Exif::find(&broken).map(|exif| exif.facts());
            }
            broken[at] = file[at];
        }
    }
}
