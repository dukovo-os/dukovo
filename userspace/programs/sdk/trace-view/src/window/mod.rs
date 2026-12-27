// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The window: the lanes over their time, below them what is chosen, as a
//! flame graph or as a table, and beside both what one thing was.
//!
//! [`Window`] has the trace as a [`Look`], which knows what of it shows. A
//! trace is read, sieved and listed beside the window's own work, so that
//! one of an hour does not hold it up.

mod bar;
mod command;
mod editor;
mod flame;
mod lanes;
mod load;
mod paint;
mod panel;
mod ruler;
mod run;
mod table;
mod viewing;
mod words;

use std::io;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};

use dukui::Choices;
use dukui::layout::Edge;
use dukui::prelude::*;
use dukui::progress::busy;
use trace_model::chosen::{Block, Chosen};
use trace_model::lanes::Lane;
use trace_model::window::{Asked, Opening, Told};
use trace_model::{Thing, Trace};
use window_parts::ground::{ground, lined};

use crate::look::Look;
use command::TraceCommand;
use lanes::Shown;
use load::TraceFile;
use table::Listing;
use viewing::{View, Viewing, ViewingCommand};

/// The app's ID.
const ID: &str = "org.dukovo.trace";

/// The icon of the window, where the system shows one of its own.
#[cfg(not(target_os = "radix"))]
const ICON: &[u8] = include_bytes!("../../icon.svg");

/// The size the window has at first, in points.
const FIRST_SIZE: Size = Size { width: 1230.0, height: 690.0 };
/// The least it has: a few lanes, and what is chosen below them.
const LEAST_SIZE: Size = Size { width: 360.0, height: 320.0 };
/// Below this width, in points, what one thing was is below the lanes.
const WIDE: f64 = 860.0;
/// Below this one it is not said beside the chosen stretch that frames were
/// lost there. The panel says it too.
const LOST: f64 = 700.0;
/// Below this one the search is below the command bar too.
const MIDDLE: f64 = 600.0;
/// How wide the panel with what one thing was is.
const PANEL: f64 = 268.0;
/// How high all is but the lanes and what is below them, in points: the
/// bars, the ruler and the line of what is chosen. The second is for a narrow
/// window, where more is below each other.
const OTHERS: f64 = 120.0;
const OTHERS_NARROW: f64 = 180.0;
/// How much of the height that is left the lanes have at the most, before
/// they scroll.
const LANES_PART: f64 = 0.6;
/// How wide the bar is that moves while a trace is read.
const READS: f64 = 220.0;
/// How many lanes are shown at the most: each costs a picture of its own.
const LANES_MOST: usize = 60;

/// The way to the `dukovo trace` that started the window, for as long as it
/// waits there.
#[derive(Clone)]
pub struct Link(Arc<Mutex<Ends>>);

struct Ends {
    asks: Box<dyn FnMut(Asked) -> io::Result<()> + Send>,
    told: Receiver<Told>,
}

impl Link {
    /// One that asks with `asks`, and is answered on `told`.
    pub fn new(
        asks: impl FnMut(Asked) -> io::Result<()> + Send + 'static,
        told: Receiver<Told>,
    ) -> Link {
        Link(Arc::new(Mutex::new(Ends { asks: Box::new(asks), told })))
    }

    /// Asks, and waits for the answer.
    fn ask(&self, asked: Asked) -> io::Result<Told> {
        let mut ends = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        (ends.asks)(asked)?;
        ends.told.recv().map_err(io::Error::other)
    }
}

/// The app of the window that shows `opening`. `link` is there if `dukovo`
/// can trace the app again.
pub fn app(opening: Opening, link: Option<Link>) -> App {
    let app = App::new(ID).stored::<Viewing>();
    with_window(app, FIRST_SIZE, move || Window::new(&opening, link.clone()))
}

/// `app` with the window that `open` makes, as large as `size` at first.
fn with_window(app: App, size: Size, open: impl Fn() -> Window + 'static) -> App {
    let window = move || {
        dukui::Window::new(open())
            .size(size.width, size.height)
            .min_size(LEAST_SIZE.width, LEAST_SIZE.height)
    };
    app.single_window().window(window)
}

/// Shows the window of `opening` until it is closed.
///
/// # Errors
///
/// When there is no desktop to show it on.
pub fn show(opening: Opening, link: Option<Link>) -> dukui::Result {
    #[cfg(target_os = "radix")]
    return app(opening, link).launch();
    #[cfg(not(target_os = "radix"))]
    {
        let data = opening.data.clone();
        dukui::native::launch(ID, ICON, data, move || app(opening.clone(), link.clone()))
    }
}

/// Ends the program, whose `dukovo` ended.
pub fn close() -> ! {
    std::process::exit(0)
}

/// How much room the window has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Width {
    /// The search is below the command bar.
    Narrow,
    /// What one thing was is below the lanes.
    Middle,
    /// It is beside them.
    Wide,
}

impl Width {
    fn of(room: Room) -> Width {
        match room.width() {
            width if width < MIDDLE => Width::Narrow,
            width if width < WIDE => Width::Middle,
            _ => Width::Wide,
        }
    }
}

/// A trace that shows.
struct Shows {
    look: Look,
    file: TraceFile,
    /// The folder of the app's project.
    project: Option<std::path::PathBuf>,
    listing: Listing,
}

/// What the window has.
enum Has {
    /// The trace is read.
    Reads,
    /// It cannot be shown, and why.
    Failed(Text),
    /// It shows.
    Trace(Box<Shows>),
}

/// The window's one component.
struct Window {
    has: Has,
    /// The first trace: its file and the app's project.
    first: load::From,
    link: Option<Link>,
    /// Whether the app runs to be traced again.
    runs: bool,
    /// Why it was not, the last time.
    not_again: Option<Text>,
    viewing: Shared<Viewing>,
    /// The day on which the window was opened, for the title.
    today: Option<Date>,
}

impl Window {
    fn new(opening: &Opening, link: Option<Link>) -> Window {
        Window {
            has: Has::Reads,
            first: load::From { file: opening.trace.clone(), project: opening.project.clone() },
            link: link.filter(|_| opening.again),
            runs: false,
            not_again: None,
            viewing: Shared::of_app(),
            today: None,
        }
    }

    /// What shows, if a trace does.
    fn shows(&self) -> Option<&Shows> {
        match &self.has {
            Has::Trace(shows) => Some(shows),
            Has::Reads | Has::Failed(_) => None,
        }
    }

    fn shows_mut(&mut self) -> Option<&mut Shows> {
        match &mut self.has {
            Has::Trace(shows) => Some(shows),
            Has::Reads | Has::Failed(_) => None,
        }
    }

    /// The trace that shows.
    fn trace(&self) -> Option<&Trace> {
        self.shows().map(|shows| shows.look.trace())
    }

    /// The parts of the window, as there is `room` for them.
    fn parts(&self, room: Room) -> Element<TraceCommand> {
        let width = Width::of(room);
        let status = self.shows().map(|shows| Self::status(shows, width));
        let middle = match &self.has {
            Has::Reads => {
                let words = text(t!("trace-reads"));
                col![busy().width(Length::Fixed(READS)), words].spacing(Space::Related).center()
            }
            Has::Failed(why) => {
                let page = status_page("dialog-error", t!("trace-not-read"));
                page.description(why.clone()).command(TraceCommand::Open).into_element()
            }
            Has::Trace(shows) if shows.look.trace().is_empty() => {
                let page = status_page("dialog-information", t!("trace-nothing"));
                let page = page.description(t!("trace-nothing-words"));
                let again = self.link.is_some();
                if again { page.command(TraceCommand::Again) } else { page }.into_element()
            }
            Has::Trace(shows) => self.trace_parts(shows, room, width),
        };
        let news = self.news();
        col![self.bar(width), news, middle.height(Length::Fill), status].spacing(0.0)
    }

    /// What is said above the lanes of the app that is traced again.
    fn news(&self) -> Option<Element<TraceCommand>> {
        if self.runs {
            let name = self.trace().map_or("", |trace| &trace.about.name);
            let words = t!("again-runs", name = words::clean(name));
            return Some(info_bar(InfoKind::Info, words).into_element());
        }
        let why = self.not_again.clone()?;
        Some(info_bar(InfoKind::Error, why).command(TraceCommand::Again).into_element())
    }

    fn trace_parts(&self, shows: &Shows, room: Room, width: Width) -> Element<TraceCommand> {
        let (lanes, left_out) = self.lanes(shows);
        let others = if width == Width::Narrow { OTHERS_NARROW } else { OTHERS };
        let most = ((room.height() - others) * LANES_PART).max(lanes::LANE);
        let high = (lanes.len() as f64 * lanes::LANE).min(most);
        let more = (left_out > 0).then(|| {
            lined(text(t!("lanes-more", count = left_out)).caption().padding(Space::Related))
        });
        let none = lanes.is_empty().then(|| {
            lined(text(t!("lanes-none")).caption().padding(Space::Related).width(Length::Fill))
        });
        let look = &shows.look;
        let all = lanes::Lanes {
            rows: look.rows().clone(),
            late: Arc::clone(look.late()),
            shown: lanes,
            time: look.time().clone(),
            chosen: look.chosen().cloned(),
            at: look.at(),
            lane: look.lane(),
            thing: look.thing(),
        };
        let all = all.into_element().context_menu(Self::lane_menu).id("lanes");
        let below = match self.viewing.get().view {
            View::Table => Self::table(shows, width == Width::Wide),
            View::Details if width != Width::Wide => Self::panel(shows, false),
            View::Flame | View::Details => Self::flame(shows),
        };
        let main = col![
            ruler::Ruler { time: look.time().clone() }.into_element(),
            scroll(all).height(Length::Fixed(high)),
            none,
            more,
            self.chosen(shows, room, width),
            below.height(Length::Fill),
        ];
        let main = main.spacing(0.0).width(Length::Fill).height(Length::Fill);
        let panel = (width == Width::Wide).then(|| {
            let pane = ground(Token::Pane, Some(Edge::Start), Self::panel(shows, true));
            pane.width(Length::Fixed(PANEL)).height(Length::Fill)
        });
        row![main, panel].spacing(0.0).height(Length::Fill)
    }

    /// The lanes that are shown, and how many are not as there are too
    /// many.
    fn lanes(&self, shows: &Shows) -> (Vec<Shown>, usize) {
        let trace = shows.look.trace();
        let rows = shows.look.rows();
        let whats = self.viewing.get().lanes(trace);
        let left_out = whats.len().saturating_sub(LANES_MOST);
        let shown = whats.into_iter().take(LANES_MOST).filter_map(|what| {
            let lane: &Lane = trace.lanes().lanes.iter().find(|lane| lane.what == what)?;
            let (name, more) = words::of_lane(trace, lane);
            let count = rows.of_lane(what).map_or(0, trace_model::rows::Row::len);
            Some(Shown { what, name, more, count })
        });
        (shown.collect(), left_out)
    }

    /// What is chosen, and how it is shown below.
    fn chosen(&self, shows: &Shows, room: Room, width: Width) -> Element<TraceCommand> {
        let look = &shows.look;
        let trace = look.trace();
        let below = look.below();
        let (time, sum) = (below.time(trace), below.sum(trace));
        let took = time.end - time.start;
        let words = match look.chosen() {
            Some(Chosen::Frame(_)) => t!("chosen-frame", time = words::time_of_frame(took)),
            Some(Chosen::Time(_)) => {
                t!("chosen-time", time = words::time(took), frames = sum.frames)
            }
            None => t!("chosen-none", time = words::time(took), frames = sum.frames),
        };
        let title = text(words).group_header().single_line();
        let lost = (sum.missed > 0 && room.width() >= LOST)
            .then(|| text(t!("chosen-lost", count = sum.missed)).caption().single_line());
        let mut views = vec![View::Flame, View::Table];
        let mut view = self.viewing.get().view;
        if width == Width::Wide {
            view = if view == View::Details { View::Flame } else { view };
        } else {
            views.push(View::Details);
        }
        let views = choice(view, ViewingCommand::View).of(views).label(View::label).segmented();
        let content = if width == Width::Narrow {
            col![title, views].spacing(Space::Tight).into_element()
        } else {
            row![title, views, spacer(), lost].spacing(Space::Unrelated).align(Align::Center)
        };
        lined(content.padding(Space::Related).width(Length::Fill))
    }

    fn flame(shows: &Shows) -> Element<TraceCommand> {
        let look = &shows.look;
        let chosen = look.below();
        // A frame has the command that it is for in any case.
        let is_left_out = |thing| look.rows().lanes().all.position(look.trace(), thing).is_none();
        let blocks = chosen.flame(look.trace(), look.rows().lanes());
        let is_empty = |block: &Block| block.depth == 1 && block.root.is_some_and(is_left_out);
        if blocks.iter().all(is_empty) {
            let words = if look.filter() == &trace_model::lanes::Filter::default() {
                t!("flame-nothing")
            } else {
                t!("flame-nothing-found")
            };
            let words = text(words).caption().padding(Space::Margin).width(Length::Fill);
            return ground(Token::Sunken, None, words.height(Length::Fill));
        }
        let graph = flame::Flame { rows: look.rows().clone(), chosen, thing: look.thing() };
        let graph = graph.into_element().context_menu(|_: &Window| Self::call_menu()).id("flame");
        ground(Token::Sunken, None, scroll(graph).height(Length::Fill))
    }

    /// The thing of which the menus and the panel are.
    fn thing(&self) -> Option<Thing> {
        self.shows()?.look.thing()
    }
}

impl Component for Window {
    type Command = TraceCommand;

    fn view(&self) -> Element<TraceCommand> {
        let title = self.trace().map(|trace| load::title(trace, self.today));
        responsive(Self::parts).window_title(title.unwrap_or_else(|| t!("trace-window-title")))
    }

    fn run(&mut self, command: TraceCommand, cx: &mut Cx<Window>) {
        self.does(command, cx);
    }

    fn command_state(&self, command: &TraceCommand) -> CommandState {
        self.state_of(command)
    }

    fn start(&self, cx: &mut Cx<Window>) {
        if !self.ready() {
            self.first.clone().read(cx);
        }
    }

    fn subscriptions(&self) -> Subscriptions<TraceCommand> {
        subscriptions![changes(&self.viewing, TraceCommand::ViewingChanged)]
    }

    fn ready(&self) -> bool {
        !matches!(self.has, Has::Reads)
    }
}

#[cfg(test)]
mod previews;
#[cfg(test)]
mod stand;
#[cfg(test)]
mod tests;
