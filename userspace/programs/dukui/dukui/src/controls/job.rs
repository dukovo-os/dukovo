// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `job_view(job)` and `job_list(jobs)`: work that goes on, such as a copy
//! or a backup, with how far it is and what can be said to it. [`Pace`]
//! (`pace.rs`) does the arithmetic of its speed and its time left.
//!
//! A job is put together of the kit's own parts: an icon, a sentence whose
//! names are bold, a bar, a line of figures, and buttons. A job that is over
//! is one line with what was done. What is not given is not shown. Work that
//! is not done never shows 100 percent: its bar stops short of the end. The
//! keyboard goes through the jobs of a list by `rows.rs`.
//!
//! The screen reader hears the start of a job, each quarter of it at the
//! most, its end, and at once its failure; `Herald`, which takes no room,
//! says them. When the reader is silent, the view may give each update a new
//! job: a list's jobs are told apart by their keys.

mod pace;
mod rows;

use std::any::Any;
use std::fmt;
use std::hash::Hash;
use std::rc::Rc;
use std::time::Duration;

use dukui_render::geometry::Size;

pub use pace::Pace;

use crate::access::{self, Politeness};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::format::{self, DurationStyle};
use crate::layout::{Align, Inset, Length, Space};
use crate::render::Painter;
use crate::style::Token;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};
use crate::window_tree::env::Env;
use crate::{Commands, Uses};
use rows::Keys;

/// How large the icon of a job under way is.
const MARK: f64 = 32.0;

/// How large the app's own words for a job's state are, in points.
const STATUS: f32 = 13.5;

/// The most a bar shows of work that is not done: it is full only at the end.
const MOST: f64 = 0.99;

/// How a job is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum JobState {
    /// It has not begun, as when another goes first.
    Waiting,
    /// It goes on.
    #[default]
    Running,
    /// The person paused it.
    Paused,
    /// It waits for the person to say something.
    Asking,
    /// It is done.
    Done,
    /// It is done but for a part that it left out, as a copy does with a
    /// file it may not read.
    Partly,
    /// It ended without being done.
    Failed,
    /// The person stopped it.
    Stopped,
}

/// What an amount counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Bytes,
    Things,
}

impl JobState {
    /// Whether the work has come to its end, whichever that is.
    fn is_over(self) -> bool {
        matches!(self, JobState::Done | JobState::Partly | JobState::Failed | JobState::Stopped)
    }
}

/// One piece of work, as [`job_view`] shows it.
pub struct Job<C> {
    icon: Option<String>,
    what: Text,
    state: JobState,
    fraction: Option<f64>,
    amount: Option<(u64, u64, Unit)>,
    speed: Option<u64>,
    left: Option<Duration>,
    summary: Option<Text>,
    status: Option<Text>,
    pause: Option<Button<C>>,
    go_on: Option<Button<C>>,
    stop: Option<Button<C>>,
    show: Option<Button<C>>,
    retry: Option<Button<C>>,
    more: Vec<Element<C>>,
    delete: Option<Act>,
    arrows: Option<Act>,
    below: Option<Element<C>>,
}

/// A button of a job, and what it sends, for the key that does the same.
struct Button<C> {
    shown: Element<C>,
    act: Act,
}

/// Gives [`Job`] a method that takes the command of one of its buttons.
macro_rules! commands_of_a_job {
    ($($(#[$doc:meta])* $name:ident => $make:path;)*) => {
        impl<C> Job<C> {
            $(
                $(#[$doc])*
                #[must_use]
                pub fn $name<G: Commands>(mut self, command: G) -> Job<C>
                where
                    C: Uses<G>,
                {
                    let act = Act::new(Rc::new(command.clone()), C::route());
                    self.$name = Some(Button { shown: $make(command).into_element(), act });
                    self
                }
            )*
        }
    };
}

commands_of_a_job! {
    /// The command that pauses it, shown while it runs or waits. Space on the
    /// job in a [`job_list`] sends it too.
    pause => crate::controls::button;
    /// The command that has it go on, shown while it is paused or asks. Space
    /// on the job in a [`job_list`] sends it too.
    go_on => crate::controls::button;
    /// The command that stops it, shown until it is over.
    stop => crate::controls::button;
    /// The command that shows what it made or what it is at.
    show => crate::controls::link;
    /// The command that tries it again, shown when it is over without all of
    /// it being done.
    retry => crate::controls::button;
}

impl<C> Job<C> {
    /// The work `what` says, such as "Writing lake.iso to SANDISK", with the
    /// icon called `icon`. The names a message is filled in with are bold.
    pub fn new(icon: impl Into<String>, what: impl Into<Text>) -> Job<C> {
        Job { icon: Some(icon.into()), ..Job::plain(what) }
    }

    /// The work `what` says with no icon, for a list where all work is of one
    /// kind. How it came out still has its mark.
    pub fn plain(what: impl Into<Text>) -> Job<C> {
        Job {
            icon: None,
            what: what.into(),
            state: JobState::default(),
            fraction: None,
            amount: None,
            speed: None,
            left: None,
            summary: None,
            status: None,
            pause: None,
            go_on: None,
            stop: None,
            show: None,
            retry: None,
            more: Vec::new(),
            delete: None,
            arrows: None,
            below: None,
        }
    }

    /// How it is: running unless said.
    #[must_use]
    pub fn state(mut self, state: JobState) -> Job<C> {
        self.state = state;
        self
    }

    /// How far it is, from 0 to 1, where no amount says it. A job with
    /// neither has a bar that sweeps.
    #[must_use]
    pub fn fraction(mut self, fraction: f64) -> Job<C> {
        self.fraction = Some(fraction);
        self
    }

    /// The bytes done of all of them. Where all of them is 0, how many there
    /// are is not known, and what is done shows alone.
    #[must_use]
    pub fn bytes(mut self, done: u64, of: u64) -> Job<C> {
        self.amount = Some((done, of, Unit::Bytes));
        self
    }

    /// The things done of all of them, such as files. Where all of them is
    /// 0, how many there are is not known, and what is done shows alone.
    #[must_use]
    pub fn things(mut self, done: u64, of: u64) -> Job<C> {
        self.amount = Some((done, of, Unit::Things));
        self
    }

    /// The speed and the time left that `pace` tells. The speed is one of
    /// bytes, and shows with [`Job::bytes`] alone.
    #[must_use]
    pub fn pace(mut self, pace: &Pace) -> Job<C> {
        self.speed = pace.speed();
        self.left = pace.left();
        self
    }

    /// What was done or why it failed, which a job that is over shows after
    /// its sentence, such as "1.2 GB, 212 files, 40 seconds".
    #[must_use]
    pub fn summary(mut self, summary: impl Into<Text>) -> Job<C> {
        self.summary = Some(summary.into());
        self
    }

    /// How it is in the app's own words, such as "The drive is full. Make
    /// room and go on", which stand over the bar in place of the kit's word
    /// for its state.
    #[must_use]
    pub fn status(mut self, words: impl Into<Text>) -> Job<C> {
        self.status = Some(words.into());
        self
    }

    /// One more button, for what those of its state do not say, such as "Do
    /// this first". The one that stops the job stays the last.
    #[must_use]
    pub fn button<G: Commands>(mut self, command: G) -> Job<C>
    where
        C: Uses<G>,
    {
        self.more.push(crate::controls::button(command).into_element());
        self
    }

    /// The command that Delete on the job in a [`job_list`] sends. It stops
    /// nothing by itself: a key is hit by accident, so the command asks
    /// before it throws work away.
    #[must_use]
    pub fn on_delete<G: Commands>(mut self, command: G) -> Job<C>
    where
        C: Uses<G>,
    {
        self.delete = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// The command that an arrow key on the job in a [`job_list`] sends, beside
    /// going on to the next job: for a window that closes itself with the
    /// last of its work, and stays for a person who reads in it.
    #[must_use]
    pub fn on_arrows<G: Commands>(mut self, command: G) -> Job<C>
    where
        C: Uses<G>,
    {
        self.arrows = Some(Act::new(Rc::new(command), C::route()));
        self
    }

    /// What shows under the job, such as a [`disclosure`](crate::disclosure)
    /// with its speed over time, or with the files it left out.
    #[must_use]
    pub fn below(mut self, content: impl IntoElement<C>) -> Job<C> {
        self.below = Some(content.into_element());
        self
    }

    /// How far the bar is, if that is known.
    fn far(&self) -> Option<f64> {
        let amount = self.amount.filter(|(_, of, _)| *of > 0);
        let fraction = self.fraction.filter(|fraction| !fraction.is_nan());
        let far = amount.map(|(done, of, _)| done as f64 / of as f64).or(fraction)?;
        Some(if self.state == JobState::Done { 1.0 } else { far.clamp(0.0, MOST) })
    }

    /// The figures under the bar, in order.
    fn figures(&self) -> Vec<Text> {
        let mut figures = Vec::new();
        let state = match self.state {
            JobState::Waiting => Some("dukui-job-waiting"),
            JobState::Paused => Some("dukui-job-paused"),
            JobState::Asking => Some("dukui-job-asking"),
            JobState::Failed => Some("dukui-job-failed"),
            JobState::Stopped => Some("dukui-job-stopped"),
            JobState::Running | JobState::Done | JobState::Partly => None,
        };
        figures.extend(state.filter(|_| self.status.is_none()).map(Text::message));
        if self.state.is_over() {
            figures.extend(self.summary.clone());
            return figures;
        }
        if let Some((done, of, unit)) = self.amount {
            let told = |amount: u64| match unit {
                Unit::Bytes => format::bytes(amount),
                Unit::Things => format::number(amount),
            };
            figures.push(if of > 0 {
                Text::message("dukui-job-of").arg("done", told(done)).arg("all", told(of))
            } else {
                told(done)
            });
        }
        if self.state == JobState::Running {
            if let (Some(speed), Some((.., Unit::Bytes))) = (self.speed, self.amount) {
                let speed = Text::message("dukui-job-speed").arg("size", format::bytes(speed));
                figures.push(speed);
            }
            if let Some(left) = self.left {
                let left = format::duration(left, DurationStyle::Spoken);
                figures.push(Text::message("dukui-job-left").arg("time", left));
            }
        }
        figures
    }

    /// The buttons of its state, in order.
    fn buttons(&mut self) -> Vec<Element<C>> {
        let buttons = match self.state {
            JobState::Waiting | JobState::Running => [self.pause.take(), self.stop.take()],
            JobState::Paused | JobState::Asking => [self.go_on.take(), self.stop.take()],
            JobState::Done => [None, None],
            JobState::Partly | JobState::Failed | JobState::Stopped => [self.retry.take(), None],
        };
        let [first, stop] = buttons.map(|button| button.map(|button| button.shown));
        first.into_iter().chain(std::mem::take(&mut self.more)).chain(stop).collect()
    }

    /// The keys that do what its buttons do.
    fn keys(&self) -> Keys {
        let space = match self.state {
            JobState::Waiting | JobState::Running => &self.pause,
            JobState::Paused | JobState::Asking => &self.go_on,
            _ => &None,
        };
        let space = space.as_ref().map(|button| button.act.clone());
        Keys { space, delete: self.delete.clone(), arrows: self.arrows.clone() }
    }
}

impl<C> fmt::Debug for Job<C> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Job")
            .field("what", &self.what)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Shows one job: its icon, its sentence, how far it is, and its buttons.
/// One that is done is a line with what was done.
#[track_caller]
pub fn job_view<C: 'static>(job: Job<C>) -> Element<C> {
    let name = job.what.clone();
    unnamed(job).accessible_name(name)
}

/// The parts of `job`, for what has its name for the screen reader.
#[track_caller]
fn unnamed<C: 'static>(mut job: Job<C>) -> Element<C> {
    let far = job.far();
    let herald = Herald {
        state: job.state,
        quarter: far.map_or(0, |far| (far * 4.0) as u8),
        what: job.what.clone(),
        summary: job.summary.clone(),
    };
    let herald = Element::new(Kind::Widget(Rc::new(herald)), Vec::new(), false);
    let over = job.state.is_over();
    let mark = match job.state {
        JobState::Done => Some("dialog-success"),
        JobState::Partly => Some("dialog-warning"),
        JobState::Failed => Some("dialog-error"),
        _ => job.icon.as_deref(),
    };
    let side = Length::Fixed(if over { 16.0 } else { MARK });
    let mark = mark.map(|mark| crate::icon::decorative(mark).width(side).height(side));
    let mut sentence = Some(crate::text(job.what.clone()).filled_in_strong().into_element());
    // With no icon beside it, the sentence has the whole width: the names of
    // folders are long, and the buttons are about what is under it.
    let head = sentence.take_if(|_| job.icon.is_none() && !over);
    let figures = job.figures();
    let figures = (!figures.is_empty()).then(|| {
        let joined = figures.into_iter().rev().reduce(|rest, first| {
            Text::message("dukui-job-join").arg("first", first).arg("rest", rest)
        });
        let joined = joined.unwrap_or_else(|| Text::verbatim(""));
        crate::text(joined).color(Token::Muted).into_element()
    });
    let status = job.status.take().map(|words| {
        let body = crate::TextStyle::body();
        let style = if over { body } else { body.size(STATUS) };
        crate::text(words).style(style).color(Token::Instruction)
    });
    let show = job.show.take().map(|show| show.shown);
    let below = job.below.take();
    let buttons = job.buttons().into_iter().enumerate().map(|(at, button)| button.key(at));
    let buttons = crate::row(buttons).spacing(Space::Related);
    let body: Element<C> = if over {
        let status = status.map(IntoElement::into_element);
        let line = [sentence, status, figures].into_iter().flatten();
        let line = line.enumerate().map(|(at, words)| words.key(at));
        crate::wrap(line).spacing(Space::Related).width(Length::Fill)
    } else {
        let bar = match (far, job.state) {
            (Some(far), state) => {
                let bar = crate::controls::progress(far).paused(state != JobState::Running);
                Some(bar.into_element().width(Length::Fill))
            }
            (None, JobState::Running) => {
                Some(crate::controls::progress::busy().into_element().width(Length::Fill))
            }
            (None, _) => None,
        };
        let body = crate::col![sentence, status, bar, figures].spacing(Space::Tight);
        body.width(Length::Fill)
    };
    let row = crate::row![mark, body, buttons, show, herald].spacing(12.0).align(Align::Center);
    let job = crate::col![head, row].spacing(Space::Tight);
    let whole = crate::col![job, below].spacing(Space::Related);
    whole.padding(Inset::vertical(8.0).horizontal(14.0))
}

/// Shows jobs one under another, a line between them. Each has a key that no
/// other has, by which it keeps its place and what was said of it.
///
/// Tab goes to a job and on to its buttons, the arrows go from job to job,
/// and Space pauses the job or has it go on. `cx.focus` of the list's id goes
/// to its first job.
#[track_caller]
pub fn job_list<C: 'static, K>(jobs: impl IntoIterator<Item = (K, Job<C>)>) -> Element<C>
where
    K: Hash + Eq + Clone + fmt::Debug + 'static,
{
    let rows = jobs.into_iter().enumerate().map(|(at, (key, job))| {
        let line = (at > 0).then(crate::controls::divider);
        let (name, keys) = (job.what.clone(), job.keys());
        crate::col![line, rows::item(name, keys, unnamed(job))].spacing(0.0).key(key)
    });
    rows::group(crate::col(rows).spacing(0.0))
}

/// What has the reader say how a job goes. It takes no room.
#[derive(Clone)]
struct Herald {
    state: JobState,
    /// How many quarters of the work are done.
    quarter: u8,
    what: Text,
    summary: Option<Text>,
}

impl Herald {
    /// The job's sentence with how it came out.
    fn told(&self, env: &Env, end: &'static str) -> Text {
        let what = env.text(&self.what);
        let told = match &self.summary {
            Some(summary) => {
                Text::message("dukui-job-join").arg("first", what).arg("rest", env.text(summary))
            }
            None => Text::data(&what),
        };
        let told = env.text(&told);
        Text::data(&env.text(&Text::message(end).arg("job", told)))
    }
}

impl ElementKind for Herald {
    fn name(&self) -> &'static str {
        "job"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        // A job that is over as it first shows is history.
        if self.state == JobState::Running {
            cx.announce_as(self.what.clone(), Politeness::Polite);
        }
        Box::new(HeraldWidget(self.clone()))
    }
}

struct HeraldWidget(Herald);

impl AnyWidget for HeraldWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(new) = element.downcast_ref::<Herald>() else { return };
        let mut new = new.clone();
        let before = &self.0;
        // One that is tried again begins anew.
        let over = matches!(before.state, JobState::Partly | JobState::Failed | JobState::Stopped);
        if new.state != before.state {
            match new.state {
                JobState::Done => cx.announce(new.told(cx.env, "dukui-job-told-done")),
                JobState::Partly => cx.announce(new.told(cx.env, "dukui-job-told-partly")),
                JobState::Failed => {
                    let words = new.told(cx.env, "dukui-job-told-failed");
                    cx.announce_as(words, Politeness::Assertive);
                }
                JobState::Running if over || before.state == JobState::Waiting => {
                    cx.announce(new.what.clone());
                }
                _ => {}
            }
        } else if new.state == JobState::Running && new.quarter > before.quarter {
            let percent = format::percent(f64::from(new.quarter) / 4.0);
            let words = Text::message("dukui-job-join")
                .arg("first", cx.env.text(&new.what))
                .arg("rest", percent);
            cx.announce(words);
        }
        if !over {
            // Work that went back does not have its quarters said again.
            new.quarter = new.quarter.max(before.quarter);
        }
        self.0 = new;
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::default())
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut access::Node) {}
}

#[cfg(all(test, feature = "testing"))]
mod tests;
