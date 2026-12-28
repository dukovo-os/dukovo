// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the sentence that says why the computer is slow, a tile for
//! each part with a line of its last minute, and the programs that use most.
//!
//! A timer asks for one look a second while the window can be seen, and a
//! worker takes it ([`Watch`]). What shows is made once for each look
//! ([`Monitor::take`]) and never in `view`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use dukui::chart::Scale;
use dukui::format::{self, DurationStyle, Unit};
use dukui::icon::decorative;
use dukui::prelude::*;
use dukui::style::{Elevation, NamedColor, Token};
use dukui::{TextAlign, TextStyle, Weight};

use crate::programs::{Program, ProgramId};
use crate::read::Sources;
use crate::second::{Second, Used, middle};
use crate::watch::{Look, Refused, Watch};
use crate::why::{Cause, OVER, Part, What, Why, why};

/// The time between two looks.
const STEP: Duration = Duration::from_secs(1);

/// How long the seconds are kept: the sentence says since when, to this.
const KEPT: Duration = Duration::from_mins(10);

/// What a tile's line shows, and the longest that it crosses.
const MINUTE: Duration = Duration::from_mins(1);
const GAP: Duration = Duration::from_secs(5);

/// The room for half of the dot at a line's end, as the time it takes there.
const DOT: Duration = Duration::from_secs(3);

/// How many programs show, and the seconds that their numbers are the middle
/// of, so that they can be read.
const MOST: usize = 10;
const CALM: usize = 5;

/// The most processes of a program that are asked for their window.
const ASKED_MOST: usize = 8;

/// The least that a network's line runs over, in bytes a second.
const NETWORK_LEAST: f64 = 100e3;

/// How large things are drawn.
const TILE: f64 = 140.0;
const TILE_HIGH: f64 = 122.0;
const LINE_HIGH: f64 = 38.0;
const LARGE_ICON: f64 = 32.0;
const SMALL_ICON: f64 = 16.0;
const ROW: f64 = 29.0;
const BAR: f64 = 230.0;
const OF: f64 = 132.0;
const OF_NARROW: f64 = 104.0;
const SHARE: f64 = 52.0;
const SIZE: f64 = 88.0;

/// The width of the list from which its rows have bars.
const WIDE: f64 = 640.0;

const PARTS: [Part; 5] = [Part::Processor, Part::Memory, Part::Disk, Part::Network, Part::Heat];

impl Part {
    fn name(self) -> Text {
        match self {
            Part::Processor => t!("monitor-processor"),
            Part::Memory => t!("monitor-memory"),
            Part::Disk => t!("monitor-disk"),
            Part::Network => t!("monitor-network"),
            Part::Heat => t!("monitor-heat"),
        }
    }

    /// The place of its line: the parts stand in their order.
    fn place(self) -> usize {
        PARTS.iter().position(|part| *part == self).unwrap_or(0)
    }

    /// What its line shows of `second`.
    fn value(self, second: &Second) -> Option<f64> {
        match self {
            Part::Processor => second.processor,
            Part::Memory => {
                let memory = second.memory?;
                let used = memory.total.saturating_sub(memory.available);
                Some(used as f64 / memory.total as f64)
            }
            Part::Disk => second.disk.as_ref().map(|disk| disk.busy),
            Part::Network => second.network.map(|network| network.down + network.up),
            Part::Heat => second.heat.map(|heat| heat.celsius),
        }
    }
}

/// A point of a tile's line.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point {
    at: Duration,
    value: Option<f64>,
}

/// A row of the list: a program, and the part that it uses most of.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    used: Used,
    part: Part,
    /// Its share of that part, from 0 to 1.
    share: f64,
}

/// What a person can do here.
#[derive(Commands)]
#[commands(prefix = "monitor", component = Monitor)]
pub enum MonitorCommand {
    /// Pauses a program of the person's own: it stands still and keeps all
    /// it has, until it goes on.
    Pause { program: ProgramId },
    /// Has a paused program go on.
    GoOn { program: ProgramId },
    /// Shows the window of a program.
    #[command(not_scriptable)]
    Show { program: ProgramId },
    #[command(internal)]
    Choose(SelectionChange<ProgramId>),
    #[command(internal)]
    Look,
    #[command(internal)]
    Looked(Carried<Look>),
    /// Whether a process of a program has a window.
    #[command(internal)]
    Window(ProgramId, u64, bool),
    /// A program was paused or goes on, or did not.
    #[command(internal)]
    Done(ProgramId, Option<Text>),
}

/// The window of System monitor.
pub struct Monitor {
    watch: Arc<Mutex<Watch>>,
    /// Whether a look is on its way: a slow one is not followed by more.
    looking: bool,
    /// The last [`KEPT`], the oldest first.
    seconds: Vec<Second>,
    programs: HashMap<ProgramId, Program>,
    on: Duration,
    why: Why,
    lines: [Rows<Point>; PARTS.len()],
    rows: HashMap<ProgramId, Row>,
    order: Keys<ProgramId>,
    chosen: Selection<ProgramId>,
    /// The process whose window is the program's, for those that have one.
    windows: HashMap<ProgramId, u64>,
}

impl Monitor {
    pub fn new(from: Sources) -> Monitor {
        Monitor {
            watch: Arc::new(Mutex::new(Watch::new(from))),
            // The one that the window starts with.
            looking: true,
            seconds: Vec::new(),
            programs: HashMap::new(),
            on: Duration::ZERO,
            why: Why::Looking,
            lines: std::array::from_fn(|_| Rows::default()),
            rows: HashMap::new(),
            order: Keys::default(),
            chosen: Selection::default(),
            windows: HashMap::new(),
        }
    }

    fn look(&self, cx: &mut Cx<Monitor>) {
        let watch = Arc::clone(&self.watch);
        cx.spawn_blocking(move || locked(&watch).look(), MonitorCommand::Looked);
    }

    /// Takes another look, if none is on its way.
    fn look_again(&mut self, cx: &mut Cx<Monitor>) {
        if !self.looking {
            self.looking = true;
            self.look(cx);
        }
    }

    /// Takes what a look found.
    fn take(&mut self, look: Look, cx: &mut Cx<Monitor>) {
        self.looking = false;
        self.on = look.on;
        self.programs = look.programs.into_iter().map(|program| (program.id, program)).collect();
        if let Some(second) = look.second {
            for (part, line) in PARTS.iter().zip(&mut self.lines) {
                let line = line.make_mut();
                line.push(Point { at: second.at, value: part.value(&second) });
                line.retain(|point| second.at.saturating_sub(point.at) <= MINUTE);
            }
            self.seconds.retain(|old| second.at.saturating_sub(old.at) <= KEPT);
            let old = |old: &&mut Second| second.at.saturating_sub(old.at) > OVER;
            self.seconds.iter_mut().take_while(old).for_each(Second::grows_old);
            self.seconds.push(second);
            self.why = why(&self.seconds, &self.why);
        } else if look.on.is_zero() {
            // Not even the clock is there, so no second will come of it.
            self.why = Why::Unknown;
        }
        self.rank();
        self.ask_for_windows(cx);
    }

    /// Finds the programs that use most.
    fn rank(&mut self) {
        let lately = &self.seconds[self.seconds.len().saturating_sub(CALM)..];
        let all: f64 = middle(lately).iter().map(|used| used.disk).sum();
        let disk = crate::second::mean(
            lately.iter().filter_map(|second| Some(second.disk.as_ref()?.busy)),
        );
        let total = self.seconds.last().and_then(|second| second.memory).map(|m| m.total);
        let row = |used: Used| {
            let of_disk = if all > 0.0 { used.disk / all * disk.unwrap_or(0.0) } else { 0.0 };
            let of_memory = total.map_or(0.0, |total| used.memory as f64 / total as f64);
            let shares = [
                (Part::Memory, of_memory.min(1.0)),
                (Part::Disk, of_disk),
                (Part::Processor, used.processor),
            ];
            let most = shares.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
            let (part, share) = most.unwrap_or((Part::Processor, 0.0));
            Row { used, part, share }
        };
        let mut rows: Vec<Row> = middle(lately)
            .into_iter()
            .filter(|used| self.programs.contains_key(&used.program))
            .map(row)
            .collect();
        // What is paused uses nothing, and stays to be told to go on.
        let paused = |row: &Row| self.programs[&row.used.program].is_paused();
        rows.sort_by(|a, b| {
            let more = b.share.total_cmp(&a.share);
            more.then_with(|| a.used.program.cmp(&b.used.program))
        });
        rows.sort_by_key(|row| !paused(row));
        let still = rows.iter().take_while(|row| paused(row)).count().min(MOST);
        rows.truncate(MOST);
        rows.rotate_left(still);
        self.order = rows.iter().map(|row| row.used.program).collect();
        self.rows = rows.into_iter().map(|row| (row.used.program, row)).collect();
    }

    /// Asks which of the programs that a person can act on have a window.
    fn ask_for_windows(&mut self, cx: &mut Cx<Monitor>) {
        self.windows.retain(|id, _| self.programs.contains_key(id));
        let of_sentence = self.named().map(|program| program.id);
        let ids: Vec<ProgramId> =
            of_sentence.into_iter().chain(self.chosen.only().copied()).collect();
        for id in ids {
            let Some(program) = self.programs.get(&id).filter(|program| program.own) else {
                continue;
            };
            // The one that had it is asked again, as windows close.
            let had = self.windows.get(&id).filter(|had| program.processes.contains(had));
            if had.is_none() {
                self.windows.remove(&id);
            }
            let had = self.windows.get(&id).copied();
            let asked = if had.is_some() { 1 } else { ASKED_MOST };
            for process in had.into_iter().chain(program.processes.iter().copied()).take(asked) {
                cx.find_window_of(process, move |has| MonitorCommand::Window(id, process, has));
            }
        }
    }

    fn cause(&self) -> Option<&Cause> {
        match &self.why {
            Why::Because(cause) => Some(cause),
            _ => None,
        }
    }

    /// The program that the sentence names: the cause, or one that is paused
    /// where there is no cause, so that it is not forgotten.
    fn named(&self) -> Option<&Program> {
        if let Some(cause) = self.cause() {
            return self.programs.get(&cause.by?);
        }
        let mut shown = self.order.iter().filter_map(|id| self.programs.get(id));
        shown.find(|program| program.is_paused()).filter(|_| self.why == Why::Fine)
    }

    fn ids(&self) -> Keys<ProgramId> {
        self.order.clone()
    }

    /// Whether the program can be acted on, and why not.
    fn allowed(&self, id: ProgramId) -> CommandState {
        match self.programs.get(&id) {
            None => CommandState::gone(t!("monitor-gone")),
            Some(program) if !program.own => CommandState::unavailable(t!("monitor-not-own")),
            Some(_) => CommandState::available(),
        }
    }
}

fn locked(watch: &Mutex<Watch>) -> MutexGuard<'_, Watch> {
    watch.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `length` as people say it: whole minutes, or tens of seconds.
fn roughly(length: Duration) -> Text {
    let seconds = length.as_secs();
    let whole = if seconds >= 60 { seconds / 60 * 60 } else { seconds / 10 * 10 };
    format::duration(Duration::from_secs(whole), DurationStyle::Spoken)
}

/// Bytes a second as an amount of data.
fn amount(rate: f64) -> Text {
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a rate over zero")]
    format::file_size(rate.max(0.0) as u64)
}

fn degrees(celsius: f64) -> Text {
    format::measure(celsius, Unit::Celsius).places(0).into()
}

/// The sentence, and the numbers that it rests on. A sentence for a client
/// that may not read names is given none.
fn sentence(why: &Why, program: Option<Text>) -> (Text, Option<Text>) {
    let cause = match why {
        Why::Looking => return (t!("monitor-looking"), None),
        Why::Unknown => return (t!("monitor-unknown"), Some(t!("monitor-unknown-more"))),
        Why::Fine => return (t!("monitor-fine"), None),
        Why::Because(cause) => cause,
    };
    let lasts = roughly(cause.lasts);
    let long = cause.lasts >= Duration::from_secs(10);
    let named = |with: fn(Text) -> Text, alone: fn() -> Text| match program {
        Some(program) => with(program),
        None => alone(),
    };
    match &cause.what {
        What::Disk { rate, waits } => {
            let title =
                named(|name| t!("monitor-disk-by", name = name), || t!("monitor-disk-busy"));
            let rate = amount(*rate);
            let more = match (long, waits) {
                (true, true) => t!("monitor-disk-waits", rate = rate, time = lasts),
                (true, false) => t!("monitor-disk-for", rate = rate, time = lasts),
                (false, _) => t!("monitor-disk-now", rate = rate),
            };
            (title, Some(more))
        }
        What::Processor { share } => {
            let title = named(
                |name| t!("monitor-processor-by", name = name),
                || t!("monitor-processor-busy"),
            );
            let share = format::percent(*share);
            let more = if long {
                t!("monitor-processor-for", share = share, time = lasts)
            } else {
                t!("monitor-processor-now", share = share)
            };
            (title, Some(more))
        }
        What::Core { cores } => {
            let title =
                named(|name| t!("monitor-core-by", name = name), || t!("monitor-core-busy"));
            let count = cores.round().max(1.0);
            let more = if long {
                t!("monitor-core-more", count = count, time = lasts)
            } else {
                t!("monitor-core-now", count = count)
            };
            (title, Some(more))
        }
        What::Memory { left } => {
            let title =
                named(|name| t!("monitor-memory-by", name = name), || t!("monitor-memory-short"));
            (title, Some(t!("monitor-memory-more", left = format::file_size(*left))))
        }
        What::Network { rate } => {
            (t!("monitor-network-busy"), Some(t!("monitor-network-more", rate = amount(*rate))))
        }
        What::Heat { celsius, limit } => {
            let title = named(|name| t!("monitor-heat-by", name = name), || t!("monitor-hot"));
            let more = t!("monitor-heat-more", now = degrees(*celsius), limit = degrees(*limit));
            (title, Some(more))
        }
        What::Full { place, left } => {
            let place = match place.as_str() {
                "/" | "/system" => t!("monitor-main-drive"),
                place => {
                    let name = place.rsplit('/').next().unwrap_or(place);
                    Text::data(&format::file_name(name))
                }
            };
            let more = t!("monitor-full-more", left = format::file_size(*left));
            (t!("monitor-full", drive = place), Some(more))
        }
    }
}

/// What a tile says: its number, and the words beneath.
fn said(part: Part, second: Option<&Second>) -> Option<(Text, Option<Text>)> {
    let second = second?;
    Some(match part {
        Part::Processor => {
            let cores = second.cores;
            let under = match second.hertz {
                Some(hertz) => {
                    t!("monitor-cores-at", count = cores, speed = (hertz / 1e8).round() / 10.0)
                }
                None => t!("monitor-cores", count = cores),
            };
            (format::percent(second.processor?), Some(under))
        }
        Part::Memory => {
            let memory = second.memory?;
            let used = memory.total.saturating_sub(memory.available);
            let total = format::bytes(memory.total);
            let under = if memory.swap_used > 0 {
                t!(
                    "monitor-of-swapped",
                    total = total,
                    swapped = format::file_size(memory.swap_used)
                )
            } else {
                t!("monitor-of", total = total)
            };
            (format::file_size(used), Some(under))
        }
        Part::Disk => {
            let disk = second.disk.as_ref()?;
            (format::percent(disk.busy), Some(t!("monitor-rate", size = amount(disk.rate))))
        }
        Part::Network => {
            let network = second.network?;
            let up = t!("monitor-up", size = amount(network.up));
            (t!("monitor-rate", size = amount(network.down)), Some(up))
        }
        Part::Heat => {
            let fan = second.fan.map(|turns| match turns {
                0 => t!("monitor-fan-still"),
                turns => t!("monitor-fan", turns = turns),
            });
            let watts =
                second.watts.map(|watts| format::measure(watts, Unit::Watt).places(0).into());
            let under = match (fan, watts) {
                (Some(fan), Some(watts)) => Some(t!("monitor-both", one = fan, two = watts)),
                (fan, watts) => fan.or(watts),
            };
            (degrees(second.heat?.celsius), under)
        }
    })
}

impl Monitor {
    /// The sentence with the program that it is about, and what can be done.
    fn sentence(&self) -> Element<MonitorCommand> {
        let program = self.named();
        let paused = program.filter(|program| program.is_paused());
        let (title, more) = match paused {
            Some(program) => (
                t!("monitor-is-paused", name = program.called.words()),
                Some(t!("monitor-is-paused-more")),
            ),
            None => sentence(&self.why, program.map(|program| program.called.words())),
        };
        let picture = match (&self.why, program) {
            (_, Some(program)) => picture(program, LARGE_ICON),
            (Why::Because(_), None) => sized(decorative("dialog-warning"), LARGE_ICON),
            (Why::Fine, _) => sized(decorative("dialog-success"), LARGE_ICON),
            _ => sized(decorative("dialog-information"), LARGE_ICON),
        };
        let title = text(title).style(TextStyle::body().size(17.0).on_lines(23.0));
        let words = col![title.into_element().heading_level(1), more.map(text)].spacing(2.0);
        let own = program.filter(|program| program.own).map(|program| program.id);
        let buttons = own.map(|program| {
            let show = self.windows.contains_key(&program);
            let show = show.then(|| button(MonitorCommand::Show { program }));
            let still = paused.is_some();
            let act = if still {
                button(MonitorCommand::GoOn { program })
            } else {
                button(MonitorCommand::Pause { program })
            };
            row![show, act].spacing(Space::Related)
        });
        let start = row![picture, words].spacing(14.0).align(Align::Center);
        let line = match buttons {
            Some(buttons) => row_ends(start, buttons),
            None => start,
        };
        let card = card(line.padding(Inset::vertical(2.0).horizontal(4.0)));
        let card = if self.cause().is_some() { card.warns() } else { card };
        card.shadow(Elevation::Flat).width(Length::Fill).id("sentence")
    }

    fn tile(&self, part: Part) -> Element<MonitorCommand> {
        let warns = self.cause().is_some_and(|cause| cause.part() == part);
        let said = said(part, self.seconds.last());
        let known = said.is_some();
        let (number, under) = said.unwrap_or_else(|| {
            (
                Text::data("\u{2013}"),
                Some(match part {
                    _ if self.seconds.is_empty() => t!("monitor-looking-short"),
                    Part::Heat => t!("monitor-no-sensor"),
                    Part::Disk => t!("monitor-no-disk"),
                    Part::Network => t!("monitor-no-network"),
                    _ => t!("monitor-no-number"),
                }),
            )
        });
        let style = TextStyle::body().size(15.0).weight(Weight::Semibold);
        let head = row![
            text(part.name()).muted().single_line(),
            spacer(),
            text(number).style(style).single_line(),
        ]
        .spacing(2.0)
        .align(Align::Baseline);
        let line =
            if known { self.line(part, warns) } else { spacer().height(Length::Fixed(LINE_HIGH)) };
        let content = col![head, line, under.map(|under| text(under).muted())].spacing(6.0);
        let card = card(content);
        let card = if warns { card.warns() } else { card };
        card.shadow(Elevation::Flat).min_height(TILE_HIGH).key(part.place())
    }

    /// The part's last minute.
    fn line(&self, part: Part, warns: bool) -> Element<MonitorCommand> {
        let points = &self.lines[part.place()];
        let end = points.last().map_or(MINUTE, |last| last.at.max(MINUTE));
        let values = points.iter().filter_map(|point| point.value);
        let high = match part {
            Part::Network => values.fold(NETWORK_LEAST, f64::max) * 1.1,
            Part::Heat => 110.0,
            _ => 1.05,
        };
        let color = if warns { Token::Warn } else { Token::Accent };
        chart![
            area_mark(points, |point| (point.at, point.value))
                .series(part.name())
                .gap_after(GAP)
                .color(color),
            point_mark(&points[points.len().saturating_sub(1)..], |p| (p.at, p.value))
                .series(part.name())
                .color(color),
        ]
        .compact()
        .sunken()
        // The dot at its end lies within the field.
        .x_scale(Scale::linear(end.saturating_sub(MINUTE)..=end + DOT))
        .y_scale(Scale::linear(0.0..=high))
        .describe(t!("monitor-line", part = part.name()))
        .height(Length::Fixed(LINE_HIGH))
    }

    fn row(&self, id: ProgramId, wide: bool) -> Element<MonitorCommand> {
        let (Some(row), Some(program)) = (self.rows.get(&id), self.programs.get(&id)) else {
            return Element::empty();
        };
        let hot = self.cause().is_some_and(|cause| cause.part() == row.part);
        let color = if hot { NamedColor::Orange } else { NamedColor::Blue };
        let paused = program.is_paused();
        let bar = wide.then(|| {
            let share = if paused { 0.0 } else { row.share };
            meter(share, 0.0..=1.0).fill_color(color).slim().width(Length::Fixed(BAR))
        });
        let of = if paused {
            row![text(t!("monitor-paused")), link(MonitorCommand::GoOn { program: id })]
                .spacing(Space::Related)
        } else {
            text(of(row.part)).muted().single_line().into_element()
        };
        let end = |words: Text, width: f64| {
            text(words).single_line().text_align(TextAlign::End).width(Length::Fixed(width))
        };
        row![
            picture(program, SMALL_ICON),
            text(program.called.words()).single_line().width(Length::Fill),
            bar,
            of.width(Length::Fixed(if wide { OF } else { OF_NARROW })),
            end(format::percent(row.used.processor), SHARE),
            end(format::file_size(row.used.memory), SIZE),
        ]
        .spacing(10.0)
        .align(Align::Center)
        .min_height(ROW)
        .padding(Inset::vertical(0.0).horizontal(10.0))
    }

    /// A row in words: the bar and the columns have no titles.
    fn row_words(&self, id: ProgramId) -> Text {
        let (Some(row), Some(program)) = (self.rows.get(&id), self.programs.get(&id)) else {
            return Text::data("");
        };
        let name = program.called.words();
        if program.is_paused() {
            let memory = format::file_size(row.used.memory);
            return t!("monitor-row-paused", name = name, memory = memory);
        }
        t!(
            "monitor-row",
            name = name,
            share = format::percent(row.share),
            of = of(row.part),
            processor = format::percent(row.used.processor),
            memory = format::file_size(row.used.memory),
        )
    }

    fn menu(&self) -> ContextMenu<MonitorCommand> {
        let program = self.chosen.only().and_then(|id| self.programs.get(id));
        let own = program.filter(|program| program.own).map(|program| program.id);
        let paused = program.is_some_and(Program::is_paused);
        let goes_on = program.is_some_and(Program::may_go_on);
        context_menu![
            own.filter(|id| self.windows.contains_key(id))
                .map(|program| item(MonitorCommand::Show { program })),
            own.filter(|_| !paused).map(|program| item(MonitorCommand::Pause { program })),
            own.filter(|_| goes_on).map(|program| item(MonitorCommand::GoOn { program })),
        ]
    }

    fn page(&self, room: Room) -> Element<MonitorCommand> {
        let tiles =
            grid_auto(TILE, PARTS.map(|part| self.tile(part))).spacing(10.0).line_spacing(10.0);
        let wide = room.width() >= WIDE;
        let rows = list(Self::ids, move |monitor: &Monitor, id: &ProgramId| monitor.row(*id, wide))
            .row_name(|monitor: &Monitor, id: &ProgramId| monitor.row_words(*id))
            .selection(&self.chosen, MonitorCommand::Choose)
            .single()
            .steady()
            .ruled()
            .empty(text(t!("monitor-looking-short")).muted())
            .accessible_name(t!("monitor-most"))
            .id("programs")
            .context_menu(Self::menu);
        let foot = row![
            text(t!("monitor-each-second")).muted(),
            text(t!("monitor-on", time = self.on_for())).muted(),
        ]
        .spacing(Space::Margin);
        let most = text(t!("monitor-most")).subheading().color(Token::Instruction);
        let rows = card(rows).flush().shadow(Elevation::Flat).width(Length::Fill);
        let parts = col![self.sentence(), tiles, most, rows, foot];
        scroll(parts.spacing(10.0)).around(Inset::page()).into_element()
    }

    /// How long the computer has been on, in its largest unit.
    fn on_for(&self) -> Text {
        let minutes = self.on.as_secs() / 60;
        match (minutes / 60 / 24, minutes / 60) {
            (0, 0) => t!("monitor-minutes", count = minutes),
            (0, hours) => t!("monitor-hours", count = hours),
            (days, _) => t!("monitor-days", count = days),
        }
    }
}

/// What a bar is a share of.
fn of(part: Part) -> Text {
    match part {
        Part::Memory => t!("monitor-of-memory"),
        Part::Disk => t!("monitor-of-disk"),
        _ => t!("monitor-of-processor"),
    }
}

fn sized(picture: Element<MonitorCommand>, points: f64) -> Element<MonitorCommand> {
    picture.width(Length::Fixed(points)).height(Length::Fixed(points))
}

/// The program's icon, or a plain program's.
fn picture(program: &Program, points: f64) -> Element<MonitorCommand> {
    match &program.icon {
        Some(icon) => sized(dukui::image::decorative(icon.clone()).into_element(), points),
        None => sized(decorative("application-x-executable"), points),
    }
}

impl Names<ProgramId> for Monitor {
    fn name(&self, id: &ProgramId) -> Option<Text> {
        self.programs.get(id).map(|program| program.called.words())
    }
}

impl Component for Monitor {
    type Command = MonitorCommand;

    fn declare(d: &mut Declare<Monitor>) {
        d.queries();
        d.names::<ProgramId>();
    }

    fn start(&self, cx: &mut Cx<Monitor>) {
        self.look(cx);
    }

    fn subscriptions(&self) -> Subscriptions<MonitorCommand> {
        subscriptions![every(STEP, |_| MonitorCommand::Look)]
    }

    fn view(&self) -> Element<MonitorCommand> {
        responsive(Monitor::page)
            .height(Length::Fill)
            .window_title(t!("app-name"))
            .help("monitor(1)")
    }

    fn run(&mut self, command: MonitorCommand, cx: &mut Cx<Monitor>) {
        match command {
            MonitorCommand::Look => self.look_again(cx),
            MonitorCommand::Looked(look) => self.take(look.into_inner(), cx),
            MonitorCommand::Choose(change) => {
                self.chosen.apply(change);
                self.ask_for_windows(cx);
            }
            MonitorCommand::Window(program, process, has) => {
                if has {
                    self.windows.insert(program, process);
                } else if self.windows.get(&program) == Some(&process) {
                    self.windows.remove(&program);
                }
            }
            MonitorCommand::Show { program } => {
                if let Some(&process) = self.windows.get(&program) {
                    cx.show_window_of(process);
                }
            }
            MonitorCommand::Pause { program } => {
                cx.undo(MonitorCommand::GoOn { program });
                self.signal(program, Watch::pause, cx);
            }
            MonitorCommand::GoOn { program } => {
                cx.undo(MonitorCommand::Pause { program });
                self.signal(program, Watch::go_on, cx);
            }
            MonitorCommand::Done(_, why) => {
                if let Some(why) = why {
                    cx.fail(why);
                }
                self.look_again(cx);
            }
        }
    }

    fn command_state(&self, command: &MonitorCommand) -> CommandState {
        match command {
            MonitorCommand::Pause { program }
            | MonitorCommand::GoOn { program }
            | MonitorCommand::Show { program } => self.allowed(*program),
            _ => CommandState::available(),
        }
    }
}

impl Monitor {
    /// Has the watch pause `id` or let it go on.
    fn signal(
        &mut self,
        id: ProgramId,
        act: fn(&mut Watch, ProgramId) -> Result<(), Refused>,
        cx: &mut Cx<Monitor>,
    ) {
        let watch = Arc::clone(&self.watch);
        let work = move || act(&mut locked(&watch), id);
        cx.spawn_blocking(work, move |done: Result<(), Refused>| {
            let why = done.err().map(|refused| match refused {
                Refused::Gone => t!("monitor-gone"),
                Refused::NotOwn => t!("monitor-not-own"),
                Refused::ByKernel => t!("monitor-refused"),
            });
            MonitorCommand::Done(id, why)
        });
    }
}

/// A tile, as a client is told it.
#[derive(QueryValue)]
pub struct ToldPart {
    /// `Processor`, `Memory`, `Disk`, `Network` or `Heat`.
    pub part: String,
    /// Its number, empty where there is none.
    pub value: String,
    pub more: String,
}

/// What the window says at its top and in its tiles.
#[derive(QueryValue)]
pub struct Summary {
    /// What slows this computer, without the name of a program.
    pub sentence: String,
    pub more: String,
    pub parts: Vec<ToldPart>,
}

/// A program, as a client is told it.
#[derive(QueryValue)]
pub struct Told {
    /// Its number for `monitor.pause`.
    pub program: u32,
    /// Its name, which its maker wrote.
    pub name: Quoted,
    /// Whether the sentence of the summary is about it.
    pub is_the_cause: bool,
    /// What it uses most of, and how much of all there is.
    pub uses: String,
    pub processor: String,
    pub memory: String,
    pub paused: bool,
    /// Whether it is the person's own, which can be paused.
    pub can_be_paused: bool,
}

#[queries]
impl Monitor {
    /// What slows this computer, in a sentence, and what its processor,
    /// memory, disk, network and sensors do now. It names no program.
    #[query(local)]
    fn summary(&self) -> Summary {
        let written = |text: Option<Text>| text.as_ref().map_or_default(format::in_words);
        let (title, more) = sentence(&self.why, None);
        let part = |part: Part| {
            let (value, under) = match said(part, self.seconds.last()) {
                Some((value, under)) => (Some(value), under),
                None => (None, None),
            };
            ToldPart {
                part: written(Some(part.name())),
                value: written(value),
                more: written(under),
            }
        };
        Summary {
            sentence: written(Some(title)),
            more: written(more),
            parts: PARTS.map(part).into(),
        }
    }

    /// The ten programs that use most, the first the most, with the number
    /// that pauses each. Programs of other people are one.
    #[query(sensitive, local)]
    fn programs(&self) -> Vec<Told> {
        let cause = self.cause().and_then(|cause| cause.by);
        let told = |id: &ProgramId| {
            let (row, program) = (self.rows.get(id)?, self.programs.get(id)?);
            let share = format::in_words(&format::percent(row.share));
            Some(Told {
                program: id.0,
                name: Quoted::new(format::in_words(&program.called.words())),
                is_the_cause: cause == Some(*id),
                uses: format!("{share} {}", format::in_words(&of(row.part))),
                processor: format::in_words(&format::percent(row.used.processor)),
                memory: format::in_words(&format::file_size(row.used.memory)),
                paused: program.is_paused(),
                can_be_paused: program.own,
            })
        };
        self.order.iter().filter_map(told).collect()
    }
}
