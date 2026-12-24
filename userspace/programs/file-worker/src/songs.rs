// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Songs, by the `lofty` crate: what their tags say, how long they play,
//! and the cover they carry.
//!
//! The crate reads the tags and the headers of the sound, never the sound
//! itself. No item of a tag takes more than [`ITEM_MAX`] bytes.

use std::io::BufReader;
use std::panic::{self, AssertUnwindSafe};

use file_inside::{Look, Pixels, Text};
use file_work::inside::{Fact, Nothing, Preview, WORD_MAX};
use lofty::config::{GlobalOptions, ParseOptions, ParsingMode, apply_global_options};
use lofty::file::{AudioFile, TaggedFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag};

use crate::given::Given;
use crate::pictures;

/// The most bytes of one item of a tag, such as a cover.
const ITEM_MAX: usize = 32 << 20;

/// Whether `given` is a song, though maybe a broken one.
#[must_use]
pub fn is_one(given: &mut Given) -> bool {
    let start = given.start.as_slice();
    let at = |from: usize, bytes: &[u8]| start.get(from..from + bytes.len()) == Some(bytes);
    let holds = |bytes: &[u8]| start.windows(bytes.len()).any(|window| window == bytes);
    let ends = |endings: &[&str]| endings.contains(&given.ending().as_str());
    if [b"ID3".as_slice(), b"fLaC", b"MAC ", b"wvpk", b"MPCK", b"MP+"]
        .iter()
        .any(|signature| at(0, signature))
    {
        true
    } else if at(0, b"OggS") {
        // Ogg holds films too: the first packets say what is inside.
        [b"\x01vorbis".as_slice(), b"OpusHead", b"Speex   ", b"\x7fFLAC"].iter().any(|c| holds(c))
    } else if at(0, b"RIFF") {
        at(8, b"WAVE")
    } else if at(0, b"FORM") {
        at(8, b"AIFF") || at(8, b"AIFC")
    } else if at(4, b"ftyp") {
        // The same box begins films.
        at(8, b"M4A ") || at(8, b"M4B ") || ends(&["m4a", "m4b"])
    } else {
        // Eleven bits set begin a frame of MP3 or AAC, and much else.
        matches!(start, [0xff, second, ..] if second & 0xe0 == 0xe0)
            && ends(&["mp1", "mp2", "mp3", "aac"])
    }
}

/// What the tags and headers of a file say.
fn read(given: &mut Given) -> Result<TaggedFile, Nothing> {
    apply_global_options(GlobalOptions::new().allocation_limit(ITEM_MAX));
    let mut parse = |properties: bool| {
        let file = BufReader::new(given.from_the_start()?);
        let options =
            ParseOptions::new().parsing_mode(ParsingMode::Relaxed).read_properties(properties);
        let parsed = panic::catch_unwind(AssertUnwindSafe(|| {
            let probe = Probe::new(file).options(options).guess_file_type().ok()?;
            probe.file_type()?;
            Some(probe.read().ok())
        }));
        match parsed {
            Ok(Some(Some(tagged))) => Ok(tagged),
            Ok(None) => Err(Nothing::Unknown),
            Ok(Some(None)) | Err(_) => Err(Nothing::Damaged),
        }
    };
    // Where the sound is broken, the tags are still of use.
    parse(true).or_else(|_| parse(false))
}

/// The tags of the file, the one that its kind has first before the rest.
fn tags(file: &TaggedFile) -> impl Iterator<Item = &Tag> {
    let primary = file.primary_tag();
    let others =
        file.tags().iter().filter(move |tag| Some(tag.tag_type()) != primary.map(Tag::tag_type));
    primary.into_iter().chain(others)
}

/// The first value that a tag has for one of `keys`.
fn value<'a>(file: &'a TaggedFile, keys: &[ItemKey]) -> Option<&'a str> {
    let in_tag = |tag: &'a Tag| keys.iter().find_map(|&key| tag.get_string(key));
    tags(file).filter_map(in_tag).find(|value| !value.trim().is_empty())
}

/// `value` as one line that may be shown: what is no letter is a space, and
/// it ends before [`WORD_MAX`] bytes.
pub(crate) fn word(value: &str) -> Option<String> {
    let mut word = String::new();
    for c in value.trim().chars() {
        let c = if c.is_control() { ' ' } else { c };
        if word.len() + c.len_utf8() > WORD_MAX {
            break;
        }
        word.push(c);
    }
    let word = word.trim();
    (!word.is_empty()).then(|| word.to_owned())
}

fn said(file: &TaggedFile, key: ItemKey) -> Option<String> {
    value(file, &[key]).and_then(word)
}

/// The cover: the front one, or else the first that is there.
fn cover(file: &TaggedFile, side: u32) -> Result<Pixels, Nothing> {
    let mut covers: Vec<_> = tags(file).flat_map(Tag::pictures).collect();
    covers.sort_by_key(|cover| cover.pic_type() != PictureType::CoverFront);
    // One that cannot be read leaves the next.
    let mut why = Nothing::Unknown;
    for cover in covers {
        match pictures::of(cover.data(), side) {
            Ok(pixels) => return Ok(pixels),
            Err(error) => why = error,
        }
    }
    Err(why)
}

/// The song's cover.
///
/// # Errors
///
/// Why there is none.
pub fn picture(mut given: Given, side: u32) -> Result<Pixels, Nothing> {
    cover(&read(&mut given)?, side)
}

/// The cover and what is known of the song.
///
/// # Errors
///
/// Why there is nothing.
pub fn preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    let file = read(&mut given)?;
    let plays = u64::try_from(file.properties().duration().as_millis()).ok();
    let facts = [
        said(&file, ItemKey::TrackTitle).map(Fact::Title),
        said(&file, ItemKey::TrackArtist).map(Fact::Artist),
        said(&file, ItemKey::AlbumTitle).map(Fact::Album),
        plays.filter(|&plays| plays > 0).map(Fact::Plays),
    ];
    let facts = facts.into_iter().flatten().collect();
    let (picture, pixels) = match cover(&file, side) {
        Ok(Pixels { picture, bytes }) => (Some(picture), bytes),
        Err(_) => (None, Vec::new()),
    };
    let preview = Preview { facts, picture, ..Preview::default() };
    Ok(Look { preview, pixels, names: Vec::new() })
}

/// What the tags say, to find the song by: `most` bytes at the most.
///
/// # Errors
///
/// Why there are none.
pub fn words(mut given: Given, most: usize) -> Result<Text, Nothing> {
    let file = read(&mut given)?;
    let keys: [&[ItemKey]; 9] = [
        &[ItemKey::TrackTitle],
        &[ItemKey::TrackArtist],
        &[ItemKey::AlbumTitle],
        &[ItemKey::AlbumArtist],
        &[ItemKey::Composer],
        &[ItemKey::Genre],
        &[ItemKey::RecordingDate, ItemKey::Year],
        &[ItemKey::Comment],
        &[ItemKey::Lyrics, ItemKey::UnsyncLyrics],
    ];
    let mut text = String::new();
    let mut more = false;
    for value in keys.iter().filter_map(|keys| value(&file, keys)) {
        // Lyrics and comments keep their lines.
        let lines = value.lines().map(|line| line.replace(char::is_control, " "));
        for line in lines.filter(|line| !line.trim().is_empty()) {
            let room = most - text.len();
            if line.len() >= room {
                more = true;
                text.push_str(&line[..line.floor_char_boundary(room)]);
                break;
            }
            text.push_str(&line);
            text.push('\n');
        }
        if more {
            break;
        }
    }
    Ok(Text { text, title: said(&file, ItemKey::TrackTitle), more })
}

#[cfg(test)]
mod tests {
    use file_work::inside::{Fact, Nothing};

    use super::{is_one, picture, preview, word, words};
    use crate::given::tests::given;
    use crate::pictures::tests::png;

    /// A frame of an ID3v2.3 tag.
    fn frame(id: [u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        out.extend([0, 0]);
        out.extend(body);
        out
    }

    /// An APIC frame of a PNG of the kind `kind`.
    fn cover(kind: u8, picture: &[u8]) -> Vec<u8> {
        let mut body = b"\0image/png\0".to_vec();
        body.extend([kind, 0]);
        body.extend(picture);
        frame(*b"APIC", &body)
    }

    /// An MP3 file: the tag of `frames`, then ten frames of silence, each of
    /// 26 milliseconds.
    fn mp3(frames: &[Vec<u8>]) -> Vec<u8> {
        let frames = frames.concat();
        let length = u32::try_from(frames.len()).unwrap();
        let mut out = b"ID3\x03\0\0".to_vec();
        out.extend([21, 14, 7, 0].map(|shift| (length >> shift) as u8 & 0x7f));
        out.extend(frames);
        let mut silence = vec![0xff, 0xfb, 0x90, 0x00];
        silence.resize(417, 0);
        out.extend(silence.repeat(10));
        out
    }

    fn song() -> Vec<u8> {
        let back = png(8, 4, [1, 1, 1]);
        let front = png(4, 8, [2, 2, 2]);
        mp3(&[
            frame(*b"TIT2", b"\0Night Train"),
            frame(*b"TPE1", b"\0The Signals"),
            frame(*b"TALB", b"\0Lines"),
            frame(*b"TCON", b"\0Jazz"),
            frame(*b"TYER", b"\x002026"),
            frame(*b"USLT", b"\0eng\0Over the points\nand past the box"),
            cover(4, &back),
            cover(3, &front),
        ])
    }

    #[test]
    fn a_song_shows_its_tags_and_its_front_cover() {
        let look = preview(given("a.mp3", &song()), 64).unwrap();
        let facts = &look.preview.facts;
        assert_eq!(
            facts[..3],
            [
                Fact::Title("Night Train".into()),
                Fact::Artist("The Signals".into()),
                Fact::Album("Lines".into()),
            ]
        );
        assert!(matches!(facts[3], Fact::Plays(200..=300)), "{facts:?}");
        let shown = look.preview.picture.unwrap();
        assert_eq!((shown.width, shown.height), (4, 8));
        assert_eq!(picture(given("a.mp3", &song()), 4).unwrap().picture.height, 4);
    }

    #[test]
    fn a_song_is_found_by_its_words() {
        let all = words(given("a.mp3", &song()), 1000).unwrap();
        let lines =
            "Night Train\nThe Signals\nLines\nJazz\n2026\nOver the points\nand past the box\n";
        assert_eq!((all.text.as_str(), all.more), (lines, false));
        assert_eq!(all.title.as_deref(), Some("Night Train"));
        let some = words(given("a.mp3", &song()), 8).unwrap();
        assert_eq!((some.text.as_str(), some.more), ("Night Tr", true));
        assert_eq!(words(given("a.mp3", &song()), 0).unwrap().text, "");
    }

    #[test]
    fn a_song_without_a_cover_or_with_a_broken_one_says_the_rest() {
        let bare = mp3(&[frame(*b"TIT2", b"\0T")]);
        assert_eq!(picture(given("a.mp3", &bare), 64), Err(Nothing::Unknown));
        let broken = mp3(&[frame(*b"TIT2", b"\0T"), cover(3, b"\x89PNG\r\n\x1a\nno")]);
        assert_eq!(picture(given("a.mp3", &broken), 64), Err(Nothing::Damaged));
        let look = preview(given("a.mp3", &broken), 64).unwrap();
        assert_eq!(look.preview.facts[0], Fact::Title("T".into()));
        assert!(look.preview.picture.is_none());
    }

    #[test]
    fn a_wave_file_and_a_flac_file_say_how_long_they_play() {
        // One second of 8,000 samples of a byte each.
        let mut wave = b"RIFF\x64\x1f\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wave.extend([8000u32, 8000].map(u32::to_le_bytes).concat());
        wave.extend(b"\x01\0\x08\0data\x40\x1f\0\0");
        wave.extend([0; 8000]);
        // 8,000 samples a second, one channel of 16 bits, 16,000 samples.
        let mut flac = b"fLaC\x80\0\0\x22\x10\0\x10\0\0\0\0\0\0\0".to_vec();
        flac.extend((8000u64 << 44 | 15 << 36 | 0x3e80).to_be_bytes());
        flac.extend([0; 16]);
        for (name, file, length) in [("a.wav", wave, 1000), ("a.flac", flac, 2000)] {
            let look = preview(given(name, &file), 64).unwrap();
            assert_eq!(look.preview.facts, [Fact::Plays(length)], "{name}");
        }
    }

    #[test]
    fn a_song_is_known_by_its_first_bytes_and_a_weak_sign_needs_the_name() {
        let is = |name: &str, start: &[u8]| is_one(&mut given(name, start));
        for start in [
            &b"ID3\x04"[..],
            b"fLaC",
            b"OggS\0\x02 \x01vorbis",
            b"OggS\0\x02 OpusHead",
            b"RIFF\0\0\0\0WAVE",
            b"FORM\0\0\0\0AIFF",
            b"wvpk",
            b"MPCK",
            b"MAC \x96\x0f",
            b"\0\0\0\x20ftypM4A ",
        ] {
            assert!(is("a", start), "{start:?}");
        }
        assert!(is("a.MP3", b"\xff\xfb\x90\0") && is("a.aac", b"\xff\xf1\x50"));
        assert!(is("a.m4a", b"\0\0\0\x20ftypisom"));
        for start in [&b"\xff\xfb\x90\0"[..], b"\0\0\0\x20ftypisom", b"OggS\0\x80theora", b""] {
            assert!(!is("a.mp4", start), "{start:?}");
        }
    }

    #[test]
    fn a_word_is_one_short_line() {
        assert_eq!(word(" a\n\u{1b}b "), Some("a  b".into()));
        assert_eq!(word("\n"), None);
        assert_eq!(word(&"ä".repeat(2000)).unwrap().len(), 1024);
    }

    #[test]
    fn a_broken_file_never_panics() {
        let file = mp3(&[frame(*b"TIT2", b"\0T"), cover(3, &png(2, 2, [0; 3]))]);
        // The tag and the first frame of sound.
        let file = &file[..file.len() - 9 * 417];
        let read = |bytes: &[u8]| {
            let _ = preview(given("a.mp3", bytes), 8);
        };
        for cut in 0..file.len() {
            read(&file[..cut]);
        }
        let mut broken = file.to_vec();
        for at in 0..file.len() {
            for byte in [0, 1, 0x7f, 0xff] {
                broken[at] = byte;
                read(&broken);
            }
            broken[at] = file[at];
        }
    }
}
