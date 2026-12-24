// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The screens: where each stands, which is the main one, and for each
//! whether it is used, its scale, its resolution and its turn; then the
//! panel's brightness and the night light.
//!
//! What screens there are and what they can do is asked of `hardware
//! screens` (hardware(8)), when the page first shows, when the window gets
//! the keyboard back and when a settings file changed; never on a timer.
//! What is set is windowd.json(5)'s `screens` and `layouts` and
//! desktop.json(5)'s `main_screen`. windowd tries a change of a mode, a
//! use or a turn for 15 seconds and puts it back in the file unless the
//! person keeps it: the page does nothing for that but show what the file
//! says.

use std::time::Duration;

use dukui::Attributes;
use dukui::Weight;
use dukui::layout::{Point, Rect, Size};
use dukui::prelude::*;
use dukui::time::Time;
use serde_json::{Value, json};
use settings_file::screens::{Area, ModeSet, Turn};

use super::{Group, Page};
use crate::arrange::{self, Placed, SCALES, Side};
use crate::change::Edit;
use crate::host::{self, Screen};
use crate::key::Key::{self, Desktop, Windows};
use crate::look::title;
use crate::rows::{Row, heading, own, slider};
use crate::store::{Changes, Store, StoreCommand};

mod board;

use board::{BOX, Board, Card};

const SCREENS: Key = Windows("screens");
const LAYOUTS: Key = Windows("layouts");
const MAIN: Key = Desktop("main_screen");
const NIGHT: Key = Windows("tint.on");
const FROM: Key = Windows("tint.from");
const TO: Key = Windows("tint.to");

/// The column of the labels, and the room between it and the controls, as
/// the rows have them.
const LABELS: f64 = 190.0;
const BETWEEN: f64 = 12.0;

/// A box that opens a list, and a slider with its field.
const COMBO: f64 = 240.0;
const TRACK: f64 = 404.0;
const NUMBER: f64 = 58.0;

/// How long a scale stays as it is before it is written, so that a slider
/// that is dragged does not rescale the desktop under the pointer.
const REST: Duration = Duration::from_millis(200);

/// What is left free around the pictures in their box, the most a point of
/// the box is of the desktop's, and how near in the box an edge is put in
/// line with another.
const MARGIN: f64 = 7.0;
const CLOSEST: f64 = 0.08;
const NEAR: f64 = 7.0;

/// The hours that a night light that was never set begins with.
const EVENING: &str = "21:30";
const MORNING: &str = "06:00";

pub(super) const PAGE: Page = Page {
    id: "display",
    group: Group::System,
    title: || t!("display"),
    words: || t!("display-words"),
    rows,
    ..Page::PLAIN
};

fn has_backlight(store: &Store) -> bool {
    store.machine().backlight
}

fn night_is_off(store: &Store) -> Option<Text> {
    (!store.is_on(NIGHT)).then(|| t!("night-off"))
}

fn rows() -> Vec<Row> {
    vec![
        heading(t!("your-screens")),
        own("screens", [SCREENS, LAYOUTS, MAIN], Screens::new)
            .words(t!("your-screens"))
            .words(t!("screens-page-words")),
        heading(t!("comfort")),
        own("brightness", [], Brightness::new).label(t!("brightness")).only_with(has_backlight),
        own("night-light", [NIGHT, FROM, TO], Night::new)
            .label(t!("night-light"))
            .words(t!("night-words")),
        slider(Windows("tint.warmth"), t!("warmth"))
            .ends(t!("cool"), t!("warm"))
            .dimmed(night_is_off),
    ]
}

/// The row of a control with `label` before it.
fn labeled<C: Commands>(label: Option<Text>, control: impl IntoElement<C>) -> Element<C> {
    let label = match label {
        Some(label) => text(label).into_element(),
        None => Element::empty(),
    };
    row![label.width(Length::Fixed(LABELS)), col![control.into_element()].width(Length::Fill)]
        .spacing(BETWEEN)
        .align(Align::Center)
}

/// A slider beside the field of its number, which `unit` stands in.
fn with_field<C: Commands>(
    track: Element<C>,
    field: impl IntoElement<C>,
    unit: Text,
) -> Element<C> {
    let side = Element::empty().width(Length::Fixed(8.0));
    let field = field
        .into_element()
        .description(t!("type-number"))
        .overlay(row![text(unit), side].spacing(0.0), Anchor::End);
    row![track.width(Length::Fill), field.width(Length::Fixed(NUMBER))]
        .spacing(10.0)
        .align(Align::Center)
        .max_width(TRACK + 10.0 + NUMBER)
}

/// Where the pictures of `placed` stand in their box: a point of the
/// desktop is `scale` of one of the box's, and its 0, 0 is at `origin`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    scale: f64,
    origin: (f64, f64),
}

impl View {
    /// All of them as large as the box has room for, in its middle.
    fn of(placed: &[Placed]) -> View {
        let areas = || placed.iter().map(|placed| placed.area);
        let left = areas().map(|area| area.x).min().unwrap_or(0);
        let top = areas().map(|area| area.y).min().unwrap_or(0);
        let right = areas().map(Area::right).max().unwrap_or(1);
        let bottom = areas().map(Area::bottom).max().unwrap_or(1);
        let (wide, high) = (f64::from(right - left).max(1.0), f64::from(bottom - top).max(1.0));
        let scale = ((BOX.width - 2.0 * MARGIN) / wide)
            .min((BOX.height - 2.0 * MARGIN) / high)
            .min(CLOSEST);
        let origin = (
            (BOX.width - wide * scale) / 2.0 - f64::from(left) * scale,
            (BOX.height - high * scale) / 2.0 - f64::from(top) * scale,
        );
        View { scale, origin }
    }

    fn rect(self, area: Area) -> Rect {
        let at = Point::new(
            self.origin.0 + f64::from(area.x) * self.scale,
            self.origin.1 + f64::from(area.y) * self.scale,
        );
        let size =
            Size::new(f64::from(area.width) * self.scale, f64::from(area.height) * self.scale);
        Rect::new(at, size)
    }

    /// How many points of the desktop `length` of the box's are.
    fn desktop(self, length: f64) -> i32 {
        // A float past the range saturates, and no screen is near it.
        (length / self.scale).round() as i32
    }
}

/// A picture that is held by the pointer.
#[derive(Clone, Debug)]
struct Dragged {
    key: String,
    /// Where the pointer took it, in the box.
    grabbed: (f64, f64),
    /// Where it was then, and where it would stand if it were let go.
    was: Area,
    now: Area,
    /// The box as it was then: the pictures do not move under the pointer.
    view: View,
}

/// What is done with the screens.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScreensCommand {
    Found(Vec<Screen>),
    /// The settings changed.
    Looked,
    Heard(SystemEvent),
    Pick(String),
    Grab(String, (f64, f64)),
    Drag((f64, f64)),
    Drop,
    Cancel,
    Toward(String, Side),
    Use(bool),
    Main(bool),
    /// The scale of the chosen screen, in percent.
    Scale(u32),
    Rested,
    Mode(String),
    Turn(String),
}

impl Commands for ScreensCommand {
    fn id(&self) -> &'static str {
        match self {
            ScreensCommand::Found(_) => "display.found",
            ScreensCommand::Looked => "display.looked",
            ScreensCommand::Heard(_) => "display.heard",
            ScreensCommand::Pick(_) => "display.pick",
            ScreensCommand::Grab(..) => "display.grab",
            ScreensCommand::Drag(_) => "display.drag",
            ScreensCommand::Drop => "display.drop",
            ScreensCommand::Cancel => "display.cancel",
            ScreensCommand::Toward(..) => "display.toward",
            ScreensCommand::Use(_) => "display.use",
            ScreensCommand::Main(_) => "display.main",
            ScreensCommand::Scale(_) => "display.scale",
            ScreensCommand::Rested => "display.rested",
            ScreensCommand::Mode(_) => "display.mode",
            ScreensCommand::Turn(_) => "display.turn",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            ScreensCommand::Use(_)
            | ScreensCommand::Main(_)
            | ScreensCommand::Scale(_)
            | ScreensCommand::Mode(_)
            | ScreensCommand::Turn(_) => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        match self {
            ScreensCommand::Use(_) => Some(t!("use-screen")),
            ScreensCommand::Main(_) => Some(t!("main-screen")),
            ScreensCommand::Scale(_) => Some(t!("size-of-everything")),
            ScreensCommand::Mode(_) => Some(t!("resolution")),
            ScreensCommand::Turn(_) => Some(t!("turned")),
            _ => None,
        }
    }
}

impl SetsValue<bool> for ScreensCommand {
    fn with_value(self, value: bool) -> ScreensCommand {
        match self {
            ScreensCommand::Use(_) => ScreensCommand::Use(value),
            ScreensCommand::Main(_) => ScreensCommand::Main(value),
            other => other,
        }
    }
}

impl SetsValue<u32> for ScreensCommand {
    fn with_value(self, value: u32) -> ScreensCommand {
        match self {
            ScreensCommand::Scale(_) => ScreensCommand::Scale(value),
            other => other,
        }
    }
}

impl SetsValue<f64> for ScreensCommand {
    fn with_value(self, value: f64) -> ScreensCommand {
        match self {
            // The field has a share of a whole, and the screen quarters.
            ScreensCommand::Scale(_) => {
                let (least, most, step) = SCALES;
                let steps = (value * 100.0 / f64::from(step)).round() as u32;
                ScreensCommand::Scale((steps.saturating_mul(step)).clamp(least, most))
            }
            other => other,
        }
    }
}

impl SetsValue<String> for ScreensCommand {
    fn with_value(self, value: String) -> ScreensCommand {
        match self {
            ScreensCommand::Mode(_) => ScreensCommand::Mode(value),
            ScreensCommand::Turn(_) => ScreensCommand::Turn(value),
            other => other,
        }
    }
}

/// The screens' pictures, and what is set of the one that is picked.
struct Screens {
    store: Shared<Store>,
    found: Vec<Screen>,
    /// The settings that the screens were last asked with.
    asked: Option<settings_file::windows::Windows>,
    picked: Option<String>,
    dragged: Option<Dragged>,
    /// A scale that is not written yet: of which screen, in percent, and
    /// when it is.
    scaling: Option<(String, u32, DateTime)>,
}

/// How many inches a screen is across, as `15.6` or `27`.
fn inches(screen: &Screen) -> Option<String> {
    let (width, height) = screen.millimeters?;
    let inches = f64::from(width).hypot(f64::from(height)) / 25.4;
    let words = format!("{inches:.1}");
    Some(words.strip_suffix(".0").map(str::to_owned).unwrap_or(words))
}

/// What a screen's monitor is called, and how large it is.
fn monitor(screen: &Screen) -> Text {
    let name = screen.monitor.as_deref().map_or_else(|| t!("monitor"), Text::data);
    match inches(screen) {
        Some(inches) => t!("monitor-inches", monitor = name, inches = inches),
        None => name,
    }
}

/// Where the screen `at` stands, in words.
fn place(placed: &[Placed], at: usize) -> Text {
    if !placed[at].used {
        return t!("screen-not-used");
    }
    match arrange::beside(placed, at) {
        Some((Side::Left, other)) => t!("left-of", number = other + 1),
        Some((Side::Right, other)) => t!("right-of", number = other + 1),
        Some((Side::Above, other)) => t!("above", number = other + 1),
        Some((Side::Below, other)) => t!("below", number = other + 1),
        None => Text::verbatim(""),
    }
}

fn turn_words(word: &str) -> Text {
    match word {
        "90" => t!("turn-right"),
        "180" => t!("turn-over"),
        "270" => t!("turn-left"),
        _ => t!("turn-none"),
    }
}

/// A mode as the file names it, with its rate.
fn mode_word(mode: host::Mode) -> String {
    let hz = Some(mode.refresh_mhz.saturating_add(500) / 1000).filter(|hz| *hz > 0);
    ModeSet { size: (mode.width, mode.height), hz }.to_string()
}

/// What a mode of the word `word` is called, the monitor's `best` marked.
fn mode_words(word: &str, best: bool) -> Text {
    let Some(mode) = ModeSet::of(word) else { return Text::data(word) };
    // Numbers of pixels and of hertz are written without a separator of
    // thousands.
    let size = format!("{} × {}", mode.size.0, mode.size.1);
    let hz = mode.hz.unwrap_or_default().to_string();
    if best { t!("mode-best", size = size, hz = hz) } else { t!("mode", size = size, hz = hz) }
}

impl Screens {
    fn new(store: Shared<Store>) -> Screens {
        Screens {
            store,
            found: Vec::new(),
            asked: None,
            picked: None,
            dragged: None,
            scaling: None,
        }
    }

    /// The screens as the settings have them.
    fn placed(&self) -> Vec<Placed> {
        let store = self.store.get();
        let layouts = arrange::layouts_of([&store.built(LAYOUTS), &store.value(LAYOUTS)]);
        arrange::placed(&self.found, &store.value(SCREENS), &layouts)
    }

    /// The place in `placed` of the picked screen: the one picked, else
    /// the main one.
    fn picked(&self, placed: &[Placed], main: Option<usize>) -> usize {
        let picked = placed.iter().position(|one| Some(&one.screen.key) == self.picked.as_ref());
        picked.or(main).unwrap_or(0)
    }

    fn main(&self, placed: &[Placed]) -> Option<usize> {
        arrange::main_screen(placed, &self.store.get().value(MAIN))
    }

    /// The chosen screen and its place, with what is known of all.
    fn chosen(&self) -> Option<(Vec<Placed>, usize)> {
        let placed = self.placed();
        let at = self.picked(&placed, self.main(&placed));
        (at < placed.len()).then_some((placed, at))
    }

    fn pictures(&self, placed: &[Placed]) -> Element<ScreensCommand> {
        let main = self.main(placed);
        let chosen = self.picked(placed, main);
        let mut shown = placed.to_vec();
        let view = match &self.dragged {
            Some(dragged) => {
                if let Some(one) = shown.iter_mut().find(|one| one.screen.key == dragged.key) {
                    one.area = dragged.now;
                }
                dragged.view
            }
            None => View::of(placed),
        };
        let cards = shown.iter().enumerate().map(|(at, one)| {
            let words = monitor(&one.screen);
            let number = at + 1;
            let said = if main == Some(at) && shown.len() > 1 {
                t!("screen-said-main", number = number, monitor = words.clone())
            } else {
                t!("screen-named", number = number, monitor = words.clone())
            };
            Card {
                key: one.screen.key.clone(),
                at: view.rect(one.area),
                number,
                words,
                said,
                place: place(&shown, at),
                main: main == Some(at) && shown.len() > 1,
                chosen: at == chosen,
                used: one.used,
            }
        });
        Board { cards: cards.collect() }.element()
    }

    /// What is set of the screen `at`.
    fn settings(&self, placed: &[Placed], at: usize) -> Vec<Element<ScreensCommand>> {
        let one = &placed[at];
        let number = at + 1;
        let heading = match inches(&one.screen) {
            Some(inches) => t!("screen-inches", number = number, inches = inches),
            None => t!("screen-number", number = number),
        };
        let heading = title(heading, TextStyle::body().weight(Weight::Semibold), 2);
        let mut rows = vec![heading.into_element()];
        if placed.len() > 1 {
            let used = toggle(one.used, ScreensCommand::Use).id("use");
            let main = one
                .used
                .then(|| toggle(self.main(placed) == Some(at), ScreensCommand::Main).id("main"));
            let ticks = wrap([Some(used), main].into_iter().flatten()).spacing(Space::Unrelated);
            rows.push(labeled(None, ticks));
        }
        if !one.used {
            return rows;
        }
        rows.push(labeled(Some(t!("size-of-everything")), self.scale(one)));
        if let Some(mode) = one.mode {
            rows.push(labeled(Some(t!("resolution")), Screens::modes(one, mode)));
        }
        let turn = one.turn.degrees().to_string();
        let turn = dukui::choice(turn, ScreensCommand::Turn)
            .of(Turn::ALL.map(|turn| turn.degrees().to_string()))
            .label(|word: &String| turn_words(word))
            .combo()
            .id("turn")
            .width(Length::Fixed(COMBO));
        rows.push(labeled(Some(t!("turned")), turn));
        rows.push(labeled(None, text(t!("screen-tried")).caption()));
        rows
    }

    fn scale(&self, one: &Placed) -> Element<ScreensCommand> {
        let (least, most, step) = SCALES;
        let resting = self.scaling.as_ref().filter(|(key, ..)| *key == one.screen.key);
        // A scale is one to four, in quarters.
        let set = (one.scale * 100.0).round() as u32;
        let percent = resting.map_or(set, |(_, percent, _)| *percent);
        let share = |percent: u32| f64::from(percent) / 100.0;
        let said = move |percent: u32| t!("percent", value = share(percent));
        let track = dukui::slider(percent, ScreensCommand::Scale)
            .range(least..=most)
            .step(step)
            .page(4 * step)
            .mark(100)
            .ends(said(least), said(most))
            .said(said)
            .id("scale");
        let field =
            number_field(share(percent), |value: f64| ScreensCommand::Scale(0).with_value(value))
                .format(
                    NumberFormat::percent().range(share(least)..=share(most)).step(share(step)),
                );
        with_field(track.into_element(), field, t!("unit-percent"))
    }

    fn modes(one: &Placed, mode: host::Mode) -> Element<ScreensCommand> {
        let mut words: Vec<(String, bool)> = Vec::new();
        for mode in &one.screen.modes {
            let word = mode_word(*mode);
            match words.iter_mut().find(|(its, _)| *its == word) {
                Some((_, best)) => *best |= mode.preferred,
                None => words.push((word, mode.preferred)),
            }
        }
        let of: Vec<String> = words.iter().map(|(word, _)| word.clone()).collect();
        dukui::choice(mode_word(mode), ScreensCommand::Mode)
            .of(of)
            .label(move |word: &String| {
                let best = words.iter().any(|(its, best)| its == word && *best);
                mode_words(word, best)
            })
            .combo()
            .id("resolution")
            .width(Length::Fixed(COMBO))
            .into_element()
    }

    /// Asks which screens there are.
    fn ask(&mut self, cx: &mut Cx<Screens>) {
        self.asked = Some(self.store.get().windows().clone());
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(move || host::screens(&computer), ScreensCommand::Found);
    }

    /// Writes `value` for `key` of the screen `name`.
    fn entry(&self, name: &str, key: &'static str, value: Value, cx: &mut Cx<Screens>) {
        let placed = self.placed();
        let Some(at) = placed.iter().position(|one| one.screen.key == name) else { return };
        let edit = Edit::new(move |entries| arrange::with_entry(entries, &placed, at, key, &value));
        cx.send(&self.store, StoreCommand::Edit(SCREENS, edit));
    }

    /// Writes the scale that rests, if one does.
    fn end_rest(&mut self, cx: &mut Cx<Screens>) {
        if let Some((name, percent, _)) = self.scaling.take() {
            self.entry(&name, "scale", json!(f64::from(percent) / 100.0), cx);
        }
    }

    /// Writes the layout with the screen `name` at `to`, and says where it
    /// stands then.
    fn stand(&self, name: &str, to: Area, cx: &mut Cx<Screens>) {
        let mut placed = self.placed();
        let Some(at) = placed.iter().position(|one| one.screen.key == name) else { return };
        if placed[at].area == to {
            return;
        }
        placed[at].area = to;
        cx.announce(self::place(&placed, at));
        let areas: Vec<Area> = placed.iter().filter(|one| one.used).map(|one| one.area).collect();
        let built = self.store.get().built(LAYOUTS);
        let edit =
            Edit::new(move |layouts| arrange::with_layout(&layouts, &built, &placed, &areas));
        cx.send(&self.store, StoreCommand::Edit(LAYOUTS, edit));
    }

    /// The places of the screens in use but `name`'s, if `name` is one of
    /// them and can be moved.
    fn others(&self, name: &str) -> Option<(Area, Vec<Area>)> {
        if self.store.get().is_fixed(LAYOUTS) {
            return None;
        }
        let placed = self.placed();
        let its = placed.iter().find(|one| one.screen.key == name && one.used)?.area;
        let others = placed.iter().filter(|one| one.used && one.screen.key != name);
        let others: Vec<Area> = others.map(|one| one.area).collect();
        (!others.is_empty()).then_some((its, others))
    }

    fn grab(&mut self, name: String, at: (f64, f64)) {
        self.picked = Some(name.clone());
        let placed = self.placed();
        self.dragged = self.others(&name).map(|(area, _)| Dragged {
            key: name,
            grabbed: at,
            was: area,
            now: area,
            view: View::of(&placed),
        });
    }

    fn drag(&mut self, to: (f64, f64)) {
        let Some(dragged) = &self.dragged else { return };
        let Some((_, others)) = self.others(&dragged.key) else { return };
        let view = dragged.view;
        let mut wanted = dragged.was;
        wanted.x = wanted.x.saturating_add(view.desktop(to.0 - dragged.grabbed.0));
        wanted.y = wanted.y.saturating_add(view.desktop(to.1 - dragged.grabbed.1));
        let now = if wanted == dragged.was {
            dragged.was
        } else {
            arrange::snapped(&others, wanted, view.desktop(NEAR)).unwrap_or(dragged.was)
        };
        if let Some(dragged) = &mut self.dragged {
            dragged.now = now;
        }
    }
}

impl Component for Screens {
    type Command = ScreensCommand;

    fn view(&self) -> Element<ScreensCommand> {
        let placed = self.placed();
        let Some((_, at)) = self.chosen() else { return Element::empty() };
        let pictures = self.pictures(&placed);
        // With one screen there is nothing to drag.
        let how = (placed.len() > 1)
            .then(|| text(t!("drag-screens")).caption().width(Length::Fixed(200.0)).into_element());
        let top = wrap(std::iter::once(pictures).chain(how)).spacing(16.0);
        col(std::iter::once(top).chain(self.settings(&placed, at))).spacing(10.0)
    }

    fn start(&self, cx: &mut Cx<Screens>) {
        // Nothing was asked yet, so this asks.
        cx.run_next(ScreensCommand::Looked);
    }

    fn subscriptions(&self) -> Subscriptions<ScreensCommand> {
        let rests = self.scaling.as_ref();
        subscriptions![
            system::events(ScreensCommand::Heard),
            changes(&self.store, ScreensCommand::Looked),
            rests.map(|(.., until)| subscription::at(*until, |_| ScreensCommand::Rested)),
        ]
    }

    fn command_state(&self, command: &ScreensCommand) -> CommandState {
        let key = match command {
            ScreensCommand::Main(_) => MAIN,
            ScreensCommand::Use(_)
            | ScreensCommand::Scale(_)
            | ScreensCommand::Mode(_)
            | ScreensCommand::Turn(_) => SCREENS,
            _ => return CommandState::available(),
        };
        if self.store.get().is_fixed(key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        let Some((placed, at)) = self.chosen() else { return CommandState::available() };
        match command {
            ScreensCommand::Use(_)
                if placed[at].used && placed.iter().filter(|one| one.used).count() == 1 =>
            {
                CommandState::unavailable(t!("use-only"))
            }
            // It is left by ticking the box of another screen.
            ScreensCommand::Main(_) if self.main(&placed) == Some(at) => {
                CommandState::unavailable(t!("main-already"))
            }
            _ => CommandState::available(),
        }
    }

    fn run(&mut self, command: ScreensCommand, cx: &mut Cx<Screens>) {
        let name = self.chosen().map(|(placed, at)| placed[at].screen.key.clone());
        match command {
            ScreensCommand::Found(found) => self.found = found,
            ScreensCommand::Heard(SystemEvent::Returned) => self.ask(cx),
            ScreensCommand::Heard(_) => {}
            ScreensCommand::Looked => {
                if self.asked.as_ref() != Some(self.store.get().windows()) {
                    self.ask(cx);
                }
            }
            ScreensCommand::Pick(picked) => {
                if self.picked.as_ref() != Some(&picked) {
                    self.end_rest(cx);
                    self.picked = Some(picked);
                }
            }
            ScreensCommand::Grab(picked, at) => {
                self.end_rest(cx);
                self.grab(picked, at);
            }
            ScreensCommand::Drag(to) => self.drag(to),
            ScreensCommand::Drop => {
                if let Some(dragged) = self.dragged.take()
                    && dragged.now != dragged.was
                {
                    self.stand(&dragged.key, dragged.now, cx);
                }
            }
            ScreensCommand::Cancel => self.dragged = None,
            ScreensCommand::Toward(picked, way) => {
                if let Some((area, others)) = self.others(&picked)
                    && let Some(to) = arrange::moved(&others, area, way)
                {
                    self.stand(&picked, to, cx);
                }
                self.picked = Some(picked);
            }
            ScreensCommand::Use(used) => {
                if let Some(name) = name {
                    self.entry(&name, "use", json!(used), cx);
                }
            }
            ScreensCommand::Main(main) => {
                if let Some(name) = name.filter(|_| main) {
                    let edit = Edit::new(move |_| json!(name));
                    cx.send(&self.store, StoreCommand::Edit(MAIN, edit));
                }
            }
            ScreensCommand::Scale(percent) => {
                if let Some(name) = name {
                    self.scaling = Some((name, percent, cx.now().plus(REST)));
                }
            }
            ScreensCommand::Rested => {
                if self.scaling.as_ref().is_some_and(|(.., until)| *until <= cx.now()) {
                    self.end_rest(cx);
                }
            }
            ScreensCommand::Mode(word) => {
                if let Some(name) = name {
                    self.entry(&name, "mode", json!(word), cx);
                }
            }
            ScreensCommand::Turn(word) => {
                if let Some((name, degrees)) = name.zip(word.parse::<u32>().ok()) {
                    self.entry(&name, "turn", json!(degrees), cx);
                }
            }
        }
    }
}

/// What is done with the brightness.
#[derive(Clone, Debug, PartialEq)]
enum LightCommand {
    Heard(SystemEvent),
    Read(Option<u32>),
    Set(u32),
    Was(Result<(), Text>),
}

impl Commands for LightCommand {
    fn id(&self) -> &'static str {
        match self {
            LightCommand::Heard(_) => "brightness.heard",
            LightCommand::Read(_) => "brightness.read",
            LightCommand::Set(_) => "brightness.set",
            LightCommand::Was(_) => "brightness.was",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            LightCommand::Set(_) => Attributes::new(),
            _ => Attributes::new().internal(),
        }
    }

    fn message(&self) -> Option<Text> {
        matches!(self, LightCommand::Set(_)).then(|| t!("brightness"))
    }
}

impl SetsValue<u32> for LightCommand {
    fn with_value(self, value: u32) -> LightCommand {
        match self {
            LightCommand::Set(_) => LightCommand::Set(value),
            other => other,
        }
    }
}

/// The panel's brightness, which brightness(1) says and sets. It is no
/// setting of a file, and one program at a time sets it.
struct Brightness {
    percent: Option<u32>,
    /// Whether the program runs, and what it is to be run with after.
    setting: bool,
    wanted: Option<u32>,
    trouble: Option<Text>,
    store: Shared<Store>,
}

impl Brightness {
    fn new(store: Shared<Store>) -> Brightness {
        Brightness { percent: None, setting: false, wanted: None, trouble: None, store }
    }

    fn read(&self, cx: &mut Cx<Brightness>) {
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(move || host::brightness(&computer), LightCommand::Read);
    }

    fn set(&mut self, percent: u32, cx: &mut Cx<Brightness>) {
        self.setting = true;
        let computer = self.store.get().computer().clone();
        cx.spawn_blocking(move || host::set_brightness(&computer, percent), LightCommand::Was);
    }
}

impl Component for Brightness {
    type Command = LightCommand;

    fn view(&self) -> Element<LightCommand> {
        let trouble = self.trouble.clone().map(|why| text(why).caption().into_element());
        let Some(percent) = self.percent else {
            return trouble.unwrap_or_else(Element::empty);
        };
        let said = |percent: u32| t!("percent", value = f64::from(percent) / 100.0);
        let track = dukui::slider(percent, LightCommand::Set)
            .range(1..=100)
            .step(1)
            .page(10)
            .ends(t!("dim"), t!("bright"))
            .said(said)
            .id("brightness");
        let field = number_field(percent, LightCommand::Set)
            .format(NumberFormat::integer().range(1..=100).step(1));
        let row = with_field(track.into_element(), field, t!("unit-percent"));
        match trouble {
            Some(trouble) => col![row, trouble].spacing(Space::Tight),
            None => row,
        }
    }

    fn start(&self, cx: &mut Cx<Brightness>) {
        self.read(cx);
    }

    fn subscriptions(&self) -> Subscriptions<LightCommand> {
        subscriptions![system::events(LightCommand::Heard)]
    }

    fn run(&mut self, command: LightCommand, cx: &mut Cx<Brightness>) {
        match command {
            // The keys of the brightness may have been pressed meanwhile.
            LightCommand::Heard(SystemEvent::Returned) if !self.setting => self.read(cx),
            LightCommand::Heard(_) => {}
            LightCommand::Read(percent) => {
                if !self.setting {
                    self.percent = percent;
                }
            }
            LightCommand::Set(percent) => {
                self.percent = Some(percent);
                self.trouble = None;
                if self.setting {
                    self.wanted = Some(percent);
                } else {
                    self.set(percent, cx);
                }
            }
            LightCommand::Was(done) => {
                self.setting = false;
                self.trouble = done.err();
                match self.wanted.take() {
                    Some(percent) => self.set(percent, cx),
                    // The backlight has only its own levels.
                    None => self.read(cx),
                }
            }
        }
    }
}

/// What is done with the night light and its hours.
#[derive(Clone, Debug, PartialEq)]
enum NightCommand {
    On(bool),
    From(String),
    To(String),
}

impl Commands for NightCommand {
    fn id(&self) -> &'static str {
        match self {
            NightCommand::On(_) => "night.on",
            NightCommand::From(_) => "night.from",
            NightCommand::To(_) => "night.to",
        }
    }

    fn attributes(&self) -> Attributes {
        Attributes::new()
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            NightCommand::On(_) => t!("warmer-from"),
            NightCommand::From(_) => t!("warmer-start"),
            NightCommand::To(_) => t!("warmer-end"),
        })
    }
}

impl SetsValue<bool> for NightCommand {
    fn with_value(self, value: bool) -> NightCommand {
        match self {
            NightCommand::On(_) => NightCommand::On(value),
            other => other,
        }
    }
}

impl SetsValue<String> for NightCommand {
    fn with_value(self, value: String) -> NightCommand {
        match self {
            NightCommand::From(_) => NightCommand::From(value),
            NightCommand::To(_) => NightCommand::To(value),
            other => other,
        }
    }
}

/// Whether the night light is on, and in which hours.
struct Night {
    store: Shared<Store>,
}

/// What a time of the file, `HH:MM`, reads as; an empty word is all day.
fn hour(word: &str) -> Text {
    if word.is_empty() {
        return t!("all-day");
    }
    word.parse::<Time>().map_or_else(|_| Text::data(word), dukui::format::time)
}

/// A box of the half hours of a day, with `now` among them.
fn hours(now: String, make: fn(String) -> NightCommand, name: Text) -> Element<NightCommand> {
    let mut of: Vec<String> =
        (0..48).map(|at| format!("{:02}:{:02}", at / 2, at % 2 * 30)).collect();
    if !of.contains(&now) {
        of.push(now.clone());
        of.sort_unstable();
    }
    dukui::choice(now, make)
        .of(of)
        .label(|word: &String| hour(word))
        .combo()
        .accessible_name(name)
        .width(Length::Fixed(108.0))
        .into_element()
}

impl Night {
    fn new(store: Shared<Store>) -> Night {
        Night { store }
    }

    /// The hour that `key` has, if it has one.
    fn time(&self, key: Key) -> Option<String> {
        let value = self.store.get().value(key);
        value.as_str().filter(|word| word.parse::<Time>().is_ok()).map(str::to_owned)
    }

    /// Both hours, if both are set: without that the light has none.
    fn both(&self) -> Option<(String, String)> {
        self.time(FROM).zip(self.time(TO))
    }

    fn put(&self, key: Key, value: Value, cx: &mut Cx<Night>) {
        let changes = Changes {
            key,
            label: t!("night-light"),
            dimmed: None,
            value,
            percent: false,
            mirror: None,
        };
        cx.send(&self.store, StoreCommand::Set(changes));
    }
}

impl Component for Night {
    type Command = NightCommand;

    fn view(&self) -> Element<NightCommand> {
        let on = self.store.get().is_on(NIGHT);
        let both = self.both();
        if on && both.is_none() {
            // It is on all day, which is what shows.
            let tick = toggle(on, NightCommand::On).id(NIGHT.name());
            let from = hours(String::new(), NightCommand::From, t!("warmer-start"));
            return row![tick, from].spacing(12.0).align(Align::Center);
        }
        let (from, to) = both.unwrap_or_else(|| (EVENING.into(), MORNING.into()));
        let tick = toggle(on, NightCommand::On).id(NIGHT.name());
        row![
            tick,
            hours(from, NightCommand::From, t!("warmer-start")),
            text(t!("hours-to")),
            hours(to, NightCommand::To, t!("warmer-end")),
        ]
        .spacing(12.0)
        .align(Align::Center)
    }

    fn command_state(&self, command: &NightCommand) -> CommandState {
        let key = match command {
            NightCommand::On(_) => NIGHT,
            NightCommand::From(_) => FROM,
            NightCommand::To(_) => TO,
        };
        if self.store.get().is_fixed(key) {
            return CommandState::unavailable(t!("fixed")).managed();
        }
        CommandState::available()
    }

    fn run(&mut self, command: NightCommand, cx: &mut Cx<Night>) {
        match command {
            NightCommand::On(on) => {
                // The hours that show beside the box are the ones it is
                // turned on for.
                if on && self.both().is_none() {
                    self.put(FROM, json!(EVENING), cx);
                    self.put(TO, json!(MORNING), cx);
                }
                self.put(NIGHT, json!(on), cx);
            }
            NightCommand::From(from) => {
                if self.time(TO).is_none() {
                    self.put(TO, json!(MORNING), cx);
                }
                self.put(FROM, json!(from), cx);
            }
            NightCommand::To(to) => {
                if self.time(FROM).is_none() {
                    self.put(FROM, json!(EVENING), cx);
                }
                self.put(TO, json!(to), cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_s_size_is_said_in_inches_of_its_diagonal() {
        let screen =
            |width, height| Screen { millimeters: Some((width, height)), ..Screen::default() };
        assert_eq!(inches(&screen(597, 336)).as_deref(), Some("27"));
        assert_eq!(inches(&screen(345, 194)).as_deref(), Some("15.6"));
        assert_eq!(inches(&Screen::default()), None);
    }

    #[test]
    fn a_mode_is_written_with_its_rate_to_the_nearest_whole() {
        let mode =
            |refresh_mhz| host::Mode { width: 800, height: 600, refresh_mhz, preferred: false };
        assert_eq!(mode_word(mode(59_940)), "800x600@60");
        assert_eq!(mode_word(mode(0)), "800x600");
    }
}
