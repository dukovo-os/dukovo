// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A frame and the counters as one line of text:
//!
//! ```text
//! frame window=1 number=7 input=123 configured=- built=100,140 render=150 commit=190 ...
//! ```
//!
//! A time that is not there is `-`. `lost=N` ends a line that follows `N`
//! lines which did not fit into the socket.

use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

use crate::render::Record;

/// The counters, each a total since the program started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Components' views called.
    pub views: u64,
    /// Elements the reconciler compared with the last view's.
    pub elements: u64,
    /// Nodes laid out anew.
    pub nodes: u64,
    /// Paragraphs shaped.
    pub shaped: u64,
    /// Glyphs rasterized.
    pub glyphs: u64,
    /// Pixels the renderer drew.
    pub pixels: u64,
    /// Bytes copied into window buffers and between them.
    pub copied: u64,
    /// Allocations, 0 where the program does not count them
    /// (`sysapi::alloc_count`).
    pub allocations: u64,
    /// The bytes the allocations asked for.
    pub allocated: u64,
    /// Nanoseconds threads waited for the pools' queue locks.
    pub lock_ns: u64,
    /// The most CPU pool jobs of `UserInitiated` and above that ran at once.
    pub urgent: u64,
    /// The most CPU pool jobs of `Utility` and below that ran at once.
    pub patient: u64,
    /// As [`Counts::urgent`], of the blocking pool.
    pub blocking_urgent: u64,
    /// As [`Counts::patient`], of the blocking pool.
    pub blocking_patient: u64,
    /// CPU pool jobs of `UserInitiated` and above that started.
    pub urgent_jobs: u64,
    /// CPU pool jobs of `Utility` and below that started.
    pub patient_jobs: u64,
    /// As [`Counts::urgent_jobs`], of the blocking pool.
    pub blocking_urgent_jobs: u64,
    /// As [`Counts::patient_jobs`], of the blocking pool.
    pub blocking_patient_jobs: u64,
    /// Pictures that came to a widget on screen: those decoded that it
    /// waited for, and those that the app holds.
    pub pictures: u64,
}

/// One frame of a window, as a measuring build tells it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    /// The window's number.
    pub window: u32,
    /// The frame's times, damage and buffers.
    pub record: Record,
    /// The counters when the frame was committed.
    pub counts: Counts,
    /// The lines before this one that were not sent.
    pub lost: u64,
}

impl fmt::Display for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Frame { window, record, counts, lost } = self;
        let time = |time: Option<u64>| time.map_or_else(|| "-".into(), |time| time.to_string());
        let built = record.build.map_or_else(|| "-".into(), |(from, to)| format!("{from},{to}"));
        write!(
            f,
            "frame window={window} number={} input={} configured={} built={built} render={} \
             commit={} predicted={} presented={} discarded={} damage={} made={} layers={}",
            record.number,
            time(record.input),
            time(record.configured),
            record.render,
            record.commit,
            record.predicted,
            time(record.presented),
            u8::from(record.discarded),
            record.damage,
            record.made,
            record.layers,
        )?;
        let Counts {
            views,
            elements,
            nodes,
            shaped,
            glyphs,
            pixels,
            copied,
            allocations,
            allocated,
            lock_ns,
            urgent,
            patient,
            blocking_urgent,
            blocking_patient,
            urgent_jobs,
            patient_jobs,
            blocking_urgent_jobs,
            blocking_patient_jobs,
            pictures,
        } = counts;
        write!(
            f,
            " views={views} elements={elements} nodes={nodes} shaped={shaped} glyphs={glyphs} \
             pixels={pixels} copied={copied} allocations={allocations} allocated={allocated} \
             lock_ns={lock_ns} urgent={urgent} patient={patient} \
             blocking_urgent={blocking_urgent} blocking_patient={blocking_patient} \
             urgent_jobs={urgent_jobs} patient_jobs={patient_jobs} \
             blocking_urgent_jobs={blocking_urgent_jobs} \
             blocking_patient_jobs={blocking_patient_jobs} pictures={pictures}"
        )?;
        if *lost > 0 {
            write!(f, " lost={lost}")?;
        }
        Ok(())
    }
}

/// Why a line is not a frame's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a frame's line: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

/// The values of a line's `key=value` words, taken one by one.
struct Words<'a>(HashMap<&'a str, &'a str>);

impl<'a> Words<'a> {
    fn take(&mut self, key: &str) -> Result<&'a str, ParseError> {
        self.0.remove(key).ok_or_else(|| ParseError(format!("it has no {key}")))
    }

    fn number<T: FromStr>(&mut self, key: &str) -> Result<T, ParseError> {
        number(key, self.take(key)?)
    }

    fn time(&mut self, key: &str) -> Result<Option<u64>, ParseError> {
        match self.take(key)? {
            "-" => Ok(None),
            value => number(key, value).map(Some),
        }
    }
}

fn number<T: FromStr>(key: &str, value: &str) -> Result<T, ParseError> {
    value.parse().map_err(|_| ParseError(format!("{key} is {value:?}")))
}

impl FromStr for Frame {
    type Err = ParseError;

    fn from_str(line: &str) -> Result<Frame, ParseError> {
        let mut words = line.split_ascii_whitespace();
        if words.next() != Some("frame") {
            return Err(ParseError("it does not begin with `frame`".into()));
        }
        let mut found = Words(HashMap::new());
        for word in words {
            let (key, value) =
                word.split_once('=').ok_or_else(|| ParseError(format!("{word:?} has no value")))?;
            if found.0.insert(key, value).is_some() {
                return Err(ParseError(format!("it says {key} twice")));
            }
        }
        let window = found.number("window")?;
        let build = match found.take("built")? {
            "-" => None,
            value => {
                let (from, to) = value
                    .split_once(',')
                    .ok_or_else(|| ParseError(format!("built is {value:?}")))?;
                Some((number("built", from)?, number("built", to)?))
            }
        };
        let record = Record {
            number: found.number("number")?,
            input: found.time("input")?,
            configured: found.time("configured")?,
            build,
            marks: false,
            render: found.number("render")?,
            commit: found.number("commit")?,
            predicted: found.number("predicted")?,
            presented: found.time("presented")?,
            discarded: found.number::<u8>("discarded")? != 0,
            damage: found.number("damage")?,
            made: found.number("made")?,
            layers: found.number("layers")?,
        };
        let counts = Counts {
            views: found.number("views")?,
            elements: found.number("elements")?,
            nodes: found.number("nodes")?,
            shaped: found.number("shaped")?,
            glyphs: found.number("glyphs")?,
            pixels: found.number("pixels")?,
            copied: found.number("copied")?,
            allocations: found.number("allocations")?,
            allocated: found.number("allocated")?,
            lock_ns: found.number("lock_ns")?,
            urgent: found.number("urgent")?,
            patient: found.number("patient")?,
            blocking_urgent: found.number("blocking_urgent")?,
            blocking_patient: found.number("blocking_patient")?,
            urgent_jobs: found.number("urgent_jobs")?,
            patient_jobs: found.number("patient_jobs")?,
            blocking_urgent_jobs: found.number("blocking_urgent_jobs")?,
            blocking_patient_jobs: found.number("blocking_patient_jobs")?,
            pictures: found.number("pictures")?,
        };
        let lost = if found.0.contains_key("lost") { found.number("lost")? } else { 0 };
        if let Some(key) = found.0.keys().next() {
            return Err(ParseError(format!("it says {key}, which no frame has")));
        }
        Ok(Frame { window, record, counts, lost })
    }
}
