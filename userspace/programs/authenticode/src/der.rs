// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! DER, the encoding of X.509 certificates and of PKCS #7's signed data
//! (ITU-T X.690). The writer functions make an element from the encodings
//! of its parts; [`Reader`] reads the elements of an encoding one at a
//! time, in the strict form alone: one length for each length, never the
//! indefinite form, and no bytes after the last element. What this crate
//! reads it reads by its fixed shape, a known element at each place, so
//! nothing here walks an encoding of unknown depth.

use crate::Error;

pub(crate) const BOOLEAN: u8 = 0x01;
pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
pub(crate) const OCTET_STRING: u8 = 0x04;
pub(crate) const NULL: u8 = 0x05;
pub(crate) const OBJECT_IDENTIFIER: u8 = 0x06;
pub(crate) const UTF8_STRING: u8 = 0x0c;
pub(crate) const PRINTABLE_STRING: u8 = 0x13;
pub(crate) const IA5_STRING: u8 = 0x16;
pub(crate) const BMP_STRING: u8 = 0x1e;
pub(crate) const SEQUENCE: u8 = 0x30;
pub(crate) const SET: u8 = 0x31;

/// The tag of a constructed element of the context-specific class: the
/// `[n]` of an `EXPLICIT` tag, or of an `IMPLICIT` one over a sequence or a
/// set.
pub(crate) const fn context(n: u8) -> u8 {
    0xa0 | n
}

/// The tag of a primitive element of the context-specific class: the
/// `[n]` of an `IMPLICIT` tag over a string.
pub(crate) const fn context_primitive(n: u8) -> u8 {
    0x80 | n
}

/// An element: its tag, its content, and all of its bytes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Element<'a> {
    pub(crate) tag: u8,
    /// The bytes after the tag and the length.
    pub(crate) content: &'a [u8],
    /// The tag, the length and the content, as they were read.
    pub(crate) whole: &'a [u8],
}

/// The elements of an encoding, read in order. Every refusal is
/// [`Error::Der`] with `what`, the name of the structure being read.
#[derive(Clone, Debug)]
pub(crate) struct Reader<'a> {
    rest: &'a [u8],
    what: &'static str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8], what: &'static str) -> Reader<'a> {
        Reader { rest: bytes, what }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// The next element's tag, if there is one.
    pub(crate) fn peek(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    /// The next element, whatever its tag.
    pub(crate) fn any(&mut self) -> Result<Element<'a>, Error> {
        let (element, rest) = split(self.rest).ok_or(Error::Der(self.what))?;
        self.rest = rest;
        Ok(element)
    }

    /// The next element, which must be tagged `tag`.
    pub(crate) fn read(&mut self, tag: u8) -> Result<Element<'a>, Error> {
        match self.peek() {
            Some(next) if next == tag => self.any(),
            _ => Err(Error::Der(self.what)),
        }
    }

    /// The next element if it is tagged `tag`, for an `OPTIONAL` part.
    pub(crate) fn optional(&mut self, tag: u8) -> Result<Option<Element<'a>>, Error> {
        if self.peek() == Some(tag) { self.read(tag).map(Some) } else { Ok(None) }
    }

    /// A reader of the content of the next element, which must be tagged
    /// `tag`: a sequence's or a set's parts, or what an `EXPLICIT` tag
    /// holds.
    pub(crate) fn inside(&mut self, tag: u8) -> Result<Reader<'a>, Error> {
        let element = self.read(tag)?;
        Ok(Reader { rest: element.content, what: self.what })
    }

    /// The content of the next element, which must be an `OBJECT
    /// IDENTIFIER`.
    pub(crate) fn oid(&mut self) -> Result<&'a [u8], Error> {
        Ok(self.read(OBJECT_IDENTIFIER)?.content)
    }

    /// The next element, which must be an `INTEGER`: its content, the
    /// number's bytes from the most significant, a leading zero byte
    /// included where the number would read as negative without it.
    pub(crate) fn integer(&mut self) -> Result<&'a [u8], Error> {
        let content = self.read(INTEGER)?.content;
        match content {
            [] => Err(Error::Der(self.what)),
            // A leading byte that only repeats the next one's sign bit is
            // not the shortest form.
            [0x00, next, ..] if next & 0x80 == 0 => Err(Error::Der(self.what)),
            [0xff, next, ..] if next & 0x80 != 0 => Err(Error::Der(self.what)),
            _ => Ok(content),
        }
    }

    /// Ends the reading: refuses bytes after the last element read.
    pub(crate) fn finish(&self) -> Result<(), Error> {
        if self.rest.is_empty() { Ok(()) } else { Err(Error::Der(self.what)) }
    }
}

/// The one element `bytes` holds, which must be tagged `tag`, with nothing
/// after it.
pub(crate) fn one<'a>(bytes: &'a [u8], tag: u8, what: &'static str) -> Result<Element<'a>, Error> {
    let mut reader = Reader::new(bytes, what);
    let element = reader.read(tag)?;
    reader.finish()?;
    Ok(element)
}

/// The first element of `bytes` and what follows it, or `None` when the
/// bytes do not start an element in the strict form.
fn split(bytes: &[u8]) -> Option<(Element<'_>, &[u8])> {
    let (&tag, rest) = bytes.split_first()?;
    // A tag number of 31 or more takes more bytes; nothing this crate
    // reads has one.
    if tag & 0x1f == 0x1f {
        return None;
    }
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = match first {
        0x00..=0x7f => (usize::from(first), rest),
        // The long form, in 1 to 4 bytes: no element here is larger.
        0x81..=0x84 => {
            let (digits, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
            let length =
                digits.iter().fold(0usize, |length, &digit| (length << 8) | usize::from(digit));
            // A leading zero byte, or a length the short form holds, is
            // not the shortest form.
            if digits[0] == 0 || length < 0x80 {
                return None;
            }
            (length, rest)
        }
        // 0x80 is the indefinite form, which BER has and DER has not.
        _ => return None,
    };
    let (content, after) = rest.split_at_checked(length)?;
    let whole = &bytes[..bytes.len() - after.len()];
    Some((Element { tag, content, whole }, after))
}

/// The element tagged `tag` that holds `content`.
pub(crate) fn element(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    if let Ok(short) = u8::try_from(content.len())
        && short < 0x80
    {
        out.push(short);
    } else {
        let digits = content.len().to_be_bytes();
        let zeros = digits.iter().take_while(|&&digit| digit == 0).count();
        // At most 8 digits of a usize.
        out.push(0x80 | (digits.len() - zeros) as u8);
        out.extend_from_slice(&digits[zeros..]);
    }
    out.extend_from_slice(content);
    out
}

/// A `SEQUENCE` of the elements `parts`, in their order.
pub(crate) fn sequence(parts: &[&[u8]]) -> Vec<u8> {
    element(SEQUENCE, &parts.concat())
}

/// A `SET OF` the elements `parts`, tagged `tag` (`SET`, or an `IMPLICIT`
/// tag over it), in the order DER gives a set's elements: ascending, as
/// byte strings with the shorter padded with zeros at its end.
pub(crate) fn set_of(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
    let mut sorted = parts.to_vec();
    sorted.sort_by(|a, b| {
        let padded = |bytes: &[u8], at: usize| bytes.get(at).copied().unwrap_or(0);
        (0..a.len().max(b.len()))
            .map(|at| padded(a, at).cmp(&padded(b, at)))
            .find(|order| order.is_ne())
            .unwrap_or_else(|| a.len().cmp(&b.len()))
    });
    element(tag, &sorted.concat())
}

/// The `INTEGER` of the non-negative number whose bytes, from the most
/// significant, are `number`.
pub(crate) fn unsigned(number: &[u8]) -> Vec<u8> {
    let start = number.iter().position(|&byte| byte != 0).unwrap_or(number.len());
    let digits = &number[start..];
    match digits.first() {
        None => element(INTEGER, &[0]),
        Some(first) if first & 0x80 != 0 => element(INTEGER, &[&[0], digits].concat()),
        Some(_) => element(INTEGER, digits),
    }
}

pub(crate) fn octet_string(bytes: &[u8]) -> Vec<u8> {
    element(OCTET_STRING, bytes)
}

pub(crate) fn oid(content: &[u8]) -> Vec<u8> {
    element(OBJECT_IDENTIFIER, content)
}

/// An `AlgorithmIdentifier` of `algorithm` with `NULL` parameters, as
/// SHA-256 and RSA name themselves in PKCS #7.
pub(crate) fn algorithm(algorithm: &[u8]) -> Vec<u8> {
    sequence(&[&oid(algorithm), &[NULL, 0]])
}

#[cfg(test)]
mod tests;
