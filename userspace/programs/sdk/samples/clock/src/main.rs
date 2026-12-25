//! A clock and a kitchen timer: the time and what is left of the timer on a
//! canvas (`face.rs`) and in words, which tick once a second.

#![forbid(unsafe_code)]

mod face;
#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::format::DurationStyle;
use dukui::prelude::*;
use dukui::system;

use face::Face;

/// What the timer is set to in steps of.
const STEP: Duration = Duration::from_secs(60);

/// The most the timer holds: an hour, which is once around the face.
const MOST: Duration = Duration::from_secs(60 * 60);

/// What a person can do with the timer.
#[derive(Commands)]
#[commands(prefix = "clock")]
enum ClockCommand {
    /// Puts a minute more on the timer.
    AddMinute,
    /// Starts the timer.
    Start,
    /// Stops the timer where it is.
    Pause,
    /// Sets the timer back to nothing.
    Reset,
    /// The time, on each new second.
    #[command(internal)]
    Tick(DateTime),
}

/// The timer: how much is on it, or when it ends.
#[derive(Clone, Copy)]
enum Timer {
    Stopped { left: Duration },
    Running { ends: DateTime },
}

struct Clock {
    timer: Timer,
    /// Whether the timer has run out and nothing was done with it since.
    rang: bool,
}

impl Default for Clock {
    fn default() -> Clock {
        Clock {
            timer: Timer::Stopped {
                left: Duration::ZERO,
            },
            rang: false,
        }
    }
}

impl Clock {
    fn left(&self, now: DateTime) -> Duration {
        match self.timer {
            Timer::Stopped { left } => left,
            Timer::Running { ends } => ends.since(now),
        }
    }

    fn running(&self) -> bool {
        matches!(self.timer, Timer::Running { .. })
    }
}

/// `left` to the whole second above it, so that a timer just started reads
/// its whole length and one about to ring does not read nothing.
fn whole_seconds(left: Duration) -> Duration {
    Duration::from_secs(left.as_secs() + u64::from(left.subsec_nanos() > 0))
}

impl Component for Clock {
    type Command = ClockCommand;

    fn view(&self) -> Element<ClockCommand> {
        let now = system::now();
        let time = now.time();
        let left = whole_seconds(self.left(now));
        let face = Face {
            time,
            minutes_left: left.as_secs().div_ceil(60),
        };
        col![
            canvas(move |painter, canvas| face::draw(face, painter, canvas))
                .redraw_when(&face)
                .describe(t!("clock-face", time = format::time(time)))
                .height(Length::Fixed(240.0))
                .width(Length::Fixed(240.0))
                .center(),
            text(format::time(time)).heading().center(),
            text(t!(
                "clock-timer",
                left = format::duration(left, DurationStyle::Clock)
            ))
            .center(),
            self.rang
                .then(|| info_bar(InfoKind::Success, t!("clock-time-up"))),
            row![
                button(ClockCommand::AddMinute),
                button(ClockCommand::Start),
                button(ClockCommand::Pause),
                button(ClockCommand::Reset),
            ]
            .center(),
        ]
        .padding(Space::Margin)
    }

    fn run(&mut self, command: ClockCommand, cx: &mut Cx<Clock>) {
        let now = cx.now();
        match command {
            ClockCommand::AddMinute => {
                let left = (self.left(now) + STEP).min(MOST);
                self.timer = if self.running() {
                    Timer::Running {
                        ends: now.plus(left),
                    }
                } else {
                    Timer::Stopped { left }
                };
                self.rang = false;
            }
            ClockCommand::Start => {
                self.timer = Timer::Running {
                    ends: now.plus(self.left(now)),
                };
                self.rang = false;
            }
            ClockCommand::Pause => {
                self.timer = Timer::Stopped {
                    left: self.left(now),
                }
            }
            ClockCommand::Reset => {
                self.timer = Timer::Stopped {
                    left: Duration::ZERO,
                };
                self.rang = false;
            }
            ClockCommand::Tick(now) => {
                if self.running() && self.left(now).is_zero() {
                    self.timer = Timer::Stopped {
                        left: Duration::ZERO,
                    };
                    self.rang = true;
                    cx.announce(t!("clock-time-up"));
                }
            }
        }
    }

    fn command_state(&self, command: &ClockCommand) -> CommandState {
        let now = system::now();
        let empty = self.left(now).is_zero();
        match command {
            ClockCommand::AddMinute if self.left(now) >= MOST => {
                CommandState::unavailable(t!("clock-full"))
            }
            ClockCommand::Start if self.running() => CommandState::unavailable(t!("clock-running")),
            ClockCommand::Start if empty => CommandState::unavailable(t!("clock-nothing")),
            ClockCommand::Pause if !self.running() => {
                CommandState::unavailable(t!("clock-not-running"))
            }
            ClockCommand::Reset if empty && !self.rang => {
                CommandState::unavailable(t!("clock-nothing"))
            }
            _ => CommandState::available(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<ClockCommand> {
        subscriptions![every(Duration::from_secs(1), ClockCommand::Tick)]
    }
}

fn main() -> dukui::Result {
    App::new("org.example.clock")
        // One clock is enough: New Window opens no other.
        .window(Clock::default)
        .single_window()
        .launch()
}
