// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! CBOR as CTAP2 uses it (CTAP 2.1, section 8): integers, byte and text
//! strings, arrays, maps and booleans, in the canonical form only. A
//! length or number written longer than it needs, a length left open, map
//! keys out of order or twice, and nesting deeper than four are refused.

/// The deepest that arrays and maps nest in a CTAP2 message.
const DEPTH_MAX: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Integer(i64),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Value>),
    /// The pairs of a map; [`encode`] puts them in order.
    Map(Vec<(Value, Value)>),
    Bool(bool),
}

impl Value {
    pub fn text(text: &str) -> Value {
        Value::Text(text.to_string())
    }

    pub fn bytes(bytes: &[u8]) -> Value {
        Value::Bytes(bytes.to_vec())
    }

    /// The value under `key`, when this is a map that has it.
    pub fn get(&self, key: &Value) -> Option<&Value> {
        let Value::Map(pairs) = self else { return None };
        pairs.iter().find(|pair| pair.0 == *key).map(|pair| &pair.1)
    }
}

/// A map with integers as its keys, as CTAP2's messages are.
pub fn numbered(pairs: impl IntoIterator<Item = (i64, Value)>) -> Value {
    Value::Map(pairs.into_iter().map(|(key, value)| (Value::Integer(key), value)).collect())
}

/// A map with text as its keys.
pub fn named<'a>(pairs: impl IntoIterator<Item = (&'a str, Value)>) -> Value {
    Value::Map(pairs.into_iter().map(|(key, value)| (Value::text(key), value)).collect())
}

pub fn encode(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    write(value, &mut out);
    out
}

fn head(major: u8, argument: u64, out: &mut Vec<u8>) {
    let bytes = argument.to_be_bytes();
    let (info, width) = match argument {
        0..=23 => (argument as u8, 0),
        24..=0xff => (24, 1),
        0x100..=0xffff => (25, 2),
        0x1_0000..=0xffff_ffff => (26, 4),
        _ => (27, 8),
    };
    out.push(major << 5 | info);
    out.extend(&bytes[8 - width..]);
}

fn write(value: &Value, out: &mut Vec<u8>) {
    match value {
        Value::Integer(n) if *n >= 0 => head(0, n.unsigned_abs(), out),
        Value::Integer(n) => head(1, n.unsigned_abs() - 1, out),
        Value::Bytes(bytes) => {
            head(2, bytes.len() as u64, out);
            out.extend(bytes);
        }
        Value::Text(text) => {
            head(3, text.len() as u64, out);
            out.extend(text.as_bytes());
        }
        Value::Array(items) => {
            head(4, items.len() as u64, out);
            for item in items {
                write(item, out);
            }
        }
        Value::Map(pairs) => {
            // The canonical order, by major type, then length, then bytes, is
            // the order of the encoded keys.
            let mut encoded: Vec<_> = pairs.iter().map(|(k, v)| (encode(k), v)).collect();
            encoded.sort_by(|left, right| left.0.cmp(&right.0));
            head(5, encoded.len() as u64, out);
            for (key, value) in encoded {
                out.extend(key);
                write(value, out);
            }
        }
        Value::Bool(value) => out.push(0xf4 + u8::from(*value)),
    }
}

/// Decodes `input` as exactly one canonical item.
pub fn decode(input: &[u8]) -> Option<Value> {
    let mut rest = input;
    let value = read(&mut rest, 0)?;
    rest.is_empty().then_some(value)
}

fn take<'a>(rest: &mut &'a [u8], count: u64) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(usize::try_from(count).ok()?)?;
    *rest = after;
    Some(taken)
}

fn read(rest: &mut &[u8], depth: usize) -> Option<Value> {
    let first = take(rest, 1)?[0];
    let (major, info) = (first >> 5, first & 0x1f);
    let argument = match info {
        0..=23 => u64::from(info),
        24..=27 => {
            let width = 1 << (info - 24);
            let bytes = take(rest, width)?;
            let value = bytes.iter().fold(0, |value, &byte| value << 8 | u64::from(byte));
            // Each width starts where the one below it ends.
            let least = if width == 1 { 24 } else { 1 << (width * 4) };
            (value >= least).then_some(value)?
        }
        _ => return None,
    };
    let deeper = (depth < DEPTH_MAX).then_some(depth + 1);
    Some(match major {
        0 => Value::Integer(i64::try_from(argument).ok()?),
        1 => Value::Integer(-1 - i64::try_from(argument).ok()?),
        2 => Value::bytes(take(rest, argument)?),
        3 => Value::text(core::str::from_utf8(take(rest, argument)?).ok()?),
        4 => {
            // The vector grows as items are read, never from the length said.
            let mut items = Vec::new();
            for _ in 0..argument {
                items.push(read(rest, deeper?)?);
            }
            Value::Array(items)
        }
        5 => read_map(rest, argument, deeper?)?,
        7 if info == 20 || info == 21 => Value::Bool(info == 21),
        _ => return None,
    })
}

fn read_map(rest: &mut &[u8], count: u64, depth: usize) -> Option<Value> {
    let mut pairs = Vec::new();
    let mut last: &[u8] = &[];
    for _ in 0..count {
        let start = *rest;
        let key = read(rest, depth)?;
        let written = &start[..start.len() - rest.len()];
        if written <= last {
            return None;
        }
        last = written;
        pairs.push((key, read(rest, depth)?));
    }
    Some(Value::Map(pairs))
}
