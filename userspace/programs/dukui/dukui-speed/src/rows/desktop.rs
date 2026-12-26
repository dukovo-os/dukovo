// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows of the desktop: desktopd(8) over a window, for a person with
//! 500 apps ([`Stage::start_shell`]). Their counts have the window server,
//! which moves the panels, and the desktop's own part.
//!
//! By the clock, a panel is complete with the last frame that the desktop
//! draws for the key that opened it: its icons and what it has to ask for
//! may come after its first. What the window server moves, such as the
//! windows on their way into an overview, no program draws: of that it tells
//! how its own frames came (`screen_late` and `screen_longest`).

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use desktopd::taskbar::measure::Measures;
use desktopd::taskbar::pinned_as_built;
use desktopd::taskbar::titles::{BESIDE, GAP};
use dukui::measure::Frame;
use dukui_speed::motion::ANOTHER_KEYS;
use dukui_speed::window::RETITLE_KEYS;
use dukui_speed::{COUNTER, COUNTERS, MOTION, WINDOW};
use sysapi::time::monotonic_ns;

use super::many::open_counter;
use super::{Pace, Play, Row, Step, Way, count, list, rest};
use crate::cost::{self, Reading};
use crate::frames::{Spread, Times};
use crate::machine;
use crate::report::{Amount, Report};
use crate::stage::{Place, Program, Stage};

/// The window that has the keyboard.
const BELOW: Program = Program { file: "speed-window", app_id: WINDOW };

/// The app whose window comes and goes.
const COMES: Program = Program { file: "speed-counter", app_id: COUNTER };

/// The app whose windows change all the time.
const MOVES: Program = Program { file: "speed-motion", app_id: MOTION };

/// What a row of steps is measured by: its frames too.
const STEPS: &[Way] = &[Way::Counted, Way::Timed, Way::Frames];

/// Between two steps of a panel: past its motion and its last icon, and at
/// every moment of a refresh, as [`Pace::slow`].
const PANEL: Duration = Duration::from_millis(503);

/// The steps of a panel's row when it is counted: whole rounds of its keys.
const COUNTED: u32 = 20;

/// The steps before those that are timed.
const FIRST: u32 = 10;

/// The steps that are timed.
const TIMED: u32 = 100;

/// The files on the desktop of a person who keeps all there.
const ON_DESKTOP: u32 = 200;

/// How often what a desktop does once is timed.
const STARTS: usize = 5;

/// From one start of the desktop to the next. The window server starts it
/// three times in a minute at the most, and the time it lets one wait is not
/// the desktop's.
const STARTS_APART: Duration = Duration::from_secs(21);

/// When the desktop starts, for a count: this far into ten minutes. Its
/// clock then goes through the same digits, of which each costs to draw what
/// it costs.
const STARTS_AT: Duration = Duration::from_secs(2);
const DIGITS: Duration = Duration::from_mins(10);

/// How long the machine has been up once its services have done what they do
/// a while after they start: bundled(8) looks for updates after ten minutes.
const SERVICES_DONE: Duration = Duration::from_mins(11);

/// The new titles of a window.
const TITLES: u32 = 50;

/// How often a window comes and goes.
const WINDOWS: u32 = 5;

/// The windows whose previews show, each of which changes all the time.
const PREVIEWED: usize = 5;

/// How long they are measured with the previews and without.
const SPAN: Duration = Duration::from_secs(10);

/// How long they are left before that, past the previews' opening and the
/// buffers that are dropped 2 seconds after a window's last frame.
const SETTLE: Duration = Duration::from_secs(3);

/// What the windows cost in one [`SPAN`] and in another differs by less.
const APART: Duration = Duration::from_millis(10);

/// The least the desktop takes to draw a panel.
const DRAWN: Duration = Duration::from_millis(1);

const MINUTE: Duration = Duration::from_mins(1);

/// When in a minute the row `previews` begins to measure. What the desktop
/// does once a minute, by the clock or by its own start at [`STARTS_AT`], is
/// then not in what is measured.
const MEASURED_AT: Duration = Duration::from_secs(12);

/// The keys of the row `search`: a word that begins the names of 20 apps,
/// and what takes it back.
const WORD: [&str; 10] =
    ["B", "I", "R", "C", "H", "BackSpace", "BackSpace", "BackSpace", "BackSpace", "BackSpace"];

pub(super) const ROWS: &[Row] = &[
    Row {
        name: "desktop_start",
        about: "the desktop from the start of its program until all of it is drawn",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: start },
    },
    Row {
        name: "desktop_start_files",
        about: "the same with 200 files on the desktop",
        play: Play::Own {
            ways: &[Way::Counted, Way::Timed],
            measure: |stage, way, report| {
                stage.have_on_desktop(ON_DESKTOP);
                start(stage, way, report)
            },
        },
    },
    Row {
        name: "desktop_rest",
        about: "the desktop's memory, before and after the Super menu was open, and a minute in which nothing happens",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: at_rest },
    },
    Row {
        name: "super_menu_first",
        about: "Super opens the Super menu for the first time since the desktop started",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: super_menu_first },
    },
    Row {
        name: "super_menu",
        about: "Super opens the Super menu or closes it",
        play: Play::Own { ways: STEPS, measure: super_menu },
    },
    Row {
        name: "search",
        about: "a letter more or less in the Super menu's search among 500 apps",
        play: Play::Own { ways: STEPS, measure: search },
    },
    Row {
        name: "center",
        about: "Super+N opens the center with 200 notifications or closes it",
        play: Play::Own { ways: STEPS, measure: center },
    },
    Row {
        name: "alt_tab",
        about: "Alt+Tab, let go at once, goes to the window used before",
        play: Play::Own { ways: STEPS, measure: alt_tab },
    },
    Row {
        name: "spread",
        about: "Super+W shows ten windows side by side or puts them back",
        play: Play::Own { ways: STEPS, measure: spread },
    },
    Row {
        name: "previews",
        about: "a second of the previews of an app's five windows, which all change all the time, over what the windows cost without them",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: previews },
    },
    Row {
        name: "desktop_title",
        about: "a window changes its title, which the desktop hears",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: titles },
    },
    Row {
        name: "desktop_window",
        about: "what the desktop does for a window that opens or closes",
        play: Play::Own { ways: &[Way::Counted, Way::Timed], measure: windows },
    },
];

/// Starts the desktop. For a count it starts at the same moment of ten
/// minutes whichever rows came before: what it does each minute is then the
/// same, and falls on the same steps.
fn begin(stage: &mut Stage) -> Result<(), String> {
    if stage.way() == Way::Counted {
        wait_until(STARTS_AT, DIGITS);
        // A row counted alone would have the services' work in its count,
        // and the same row after others not.
        if Duration::from_nanos(monotonic_ns()) < SERVICES_DONE {
            std::thread::sleep(DIGITS);
        }
    }
    stage.start_shell()
}

/// Starts the desktop and opens a window over it that has the keyboard, and
/// waits until the desktop has drawn what it has to. Returns the window.
fn set(stage: &mut Stage) -> Result<u32, String> {
    begin(stage)?;
    let window = stage.open(BELOW, &[])?;
    stage.find(window, "tab", "First")?;
    stage.wait_active(window)?;
    wait_at_rest(stage)?;
    Ok(window)
}

fn wait_at_rest(stage: &Stage) -> Result<(), String> {
    stage.shell().ok_or("the row has started no desktop")?.wait_at_rest()
}

/// A panel opens at `keys` and closes at `keys`, as a row that presses them
/// takes for granted, and `window` has the keyboard again after this.
fn opens_and_closes(stage: &mut Stage, keys: &str, window: u32) -> Result<(), String> {
    stage.press(keys)?;
    stage.wait_for_panel()?;
    wait_at_rest(stage)?;
    stage.press(keys)?;
    stage.wait_active(window)?;
    wait_at_rest(stage)
}

/// The frames the desktop told since the last time.
fn told(stage: &Stage) -> Result<Vec<Frame>, String> {
    let shell = stage.shell().ok_or("the row has started no desktop")?;
    shell.frames.as_ref().ok_or("the desktop tells no frames")?.take()
}

/// From `began` until the last of `frames` that was drawn after it, if one
/// was.
fn complete(frames: &[Frame], began: u64) -> Option<Duration> {
    let last = frames.iter().map(|frame| frame.record.commit).max()?;
    last.checked_sub(began).map(Duration::from_nanos)
}

/// Measures `step`, done over and over and [`PANEL`] apart. By the clock,
/// each step's name in `answers` is that of the time until what it asked for
/// is complete, round after round; a step without one asks for nothing.
fn steps(
    stage: &mut Stage,
    way: Way,
    report: &mut Report,
    answers: &[Option<&str>],
    mut step: Step,
) -> Result<(), String> {
    let pace = Pace::new(COUNTED, PANEL);
    match way {
        Way::Counted => return count(stage, pace, step, report),
        Way::Frames => return list(stage, pace, step, report),
        Way::Timed => {}
        Way::Wire => return Err("the desktop comes through no relay".to_owned()),
    }
    cost::pace(FIRST, PANEL, |number| step(stage, number))?;
    told(stage)?;
    stage.screen_frames()?;
    let mut frames = Vec::new();
    let mut times: Vec<Vec<Duration>> = vec![Vec::new(); answers.len()];
    for number in FIRST..FIRST + TIMED {
        let began = monotonic_ns();
        step(stage, number)?;
        std::thread::sleep(PANEL);
        let drawn = told(stage)?;
        let place = number as usize % answers.len();
        if answers[place].is_some() {
            let time = complete(&drawn, began).ok_or("the desktop drew nothing for a key")?;
            times[place].push(time);
        }
        frames.extend(drawn);
    }
    report.say_screen_frames(stage.screen_frames()?);
    report.say_times(&Times::of(&frames));
    for (name, times) in answers.iter().zip(times) {
        if let Some(name) = name {
            report.say_spread(name, Spread::of(times));
        }
    }
    Ok(())
}

fn super_menu(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = set(stage)?;
    panel(stage, way, report, "Super", window)
}

/// Measures the panel that `keys` open and close over `window`.
fn panel(
    stage: &mut Stage,
    way: Way,
    report: &mut Report,
    keys: &'static str,
    window: u32,
) -> Result<(), String> {
    opens_and_closes(stage, keys, window)?;
    let step: Step = Box::new(move |stage, _| stage.press(keys));
    steps(stage, way, report, &[Some("complete"), None], step)
}

fn center(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = set(stage)?;
    panel(stage, way, report, "Super+N", window)
}

fn spread(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    begin(stage)?;
    let mut window = 0;
    for number in 0..COUNTERS.len() {
        window = open_counter(stage, number)?;
        stage.bring_forward(window)?;
    }
    wait_at_rest(stage)?;
    panel(stage, way, report, "Super+W", window)
}

fn alt_tab(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let first = set(stage)?;
    let second = stage.open(COMES, &[])?;
    stage.bring_forward(second)?;
    wait_at_rest(stage)?;
    let windows = [first, second];
    if way != Way::Timed {
        let step: Step = Box::new(|stage, _| stage.press("Alt+Tab"));
        return steps(stage, way, report, &[None], step);
    }
    let mut switched = Vec::with_capacity(TIMED as usize);
    stage.screen_frames()?;
    cost::pace(TIMED, PANEL, |number| {
        let began = Instant::now();
        stage.press("Alt+Tab")?;
        stage.wait_active(windows[number as usize % windows.len()])?;
        switched.push(began.elapsed());
        Ok(())
    })?;
    report.say_screen_frames(stage.screen_frames()?);
    report.say_spread("switched", Spread::of(switched));
    Ok(())
}

fn previews(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    wait_until(STARTS_AT, MINUTE);
    stage.start_shell()?;
    wait_at_rest(stage)?;
    let mut window = stage.open(MOVES, &[])?;
    for _ in 1..PREVIEWED {
        let before = stage.windows(MOVES);
        stage.press(ANOTHER_KEYS)?;
        window = stage.new_window(MOVES, &before)?;
        stage.bring_forward(window)?;
    }
    let button = own_button(stage, window)?;
    stage.put_pointer_away()?;
    std::thread::sleep(SETTLE);
    wait_until(MEASURED_AT, MINUTE);
    let without = rest(stage, SPAN)?;
    stage.screen_frames()?;
    // It rests there, and the desktop, which has nothing else to do, draws
    // the previews.
    stage.point(button)?;
    let opening = rest(stage, SETTLE)?;
    if opening.desktop.unwrap_or_default() < DRAWN {
        return Err(format!("no previews opened for a pointer that rests at {button:?}"));
    }
    let with = rest(stage, SPAN)?;
    let previews = with.beyond(&without);
    if previews.window < APART {
        let costs = [&with, &without].map(|cost| (cost.window, cost.desktop, cost.machine));
        return Err(format!("the previews cost nothing: {costs:?} with them and without"));
    }
    report.say_cost(&previews, SPAN.as_secs() as u32);
    if way == Way::Timed {
        report.say_screen_frames(stage.screen_frames()?);
    }
    Ok(())
}

/// The middle of the button of the first app on the taskbar that is not
/// pinned, which begins where `window` ends while it is as large as it can be.
/// The person of the rows has every app that is pinned as it is built.
fn own_button(stage: &mut Stage, window: u32) -> Result<Place, String> {
    stage.press("Super+Up")?;
    std::thread::sleep(SETTLE);
    let area = stage.area(window)?;
    stage.press("Super+Down")?;
    let bar = Measures::default();
    let [size, _] = bar.buttons().map(f64::from);
    let before = pinned_as_built() as f64 * (size + f64::from(GAP));
    let along = f64::from(bar.orb_place()) + BESIDE + before + size / 2.0;
    let y = area.corner.y + area.height + f64::from(bar.thick()) / 2.0;
    Ok(Place { x: area.corner.x + along, y })
}

/// Waits until the clock is `at` into a time that comes again `every` so
/// often, counted from midnight.
fn wait_until(at: Duration, every: Duration) {
    let every = every.as_nanos();
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos() % every;
    // It is less than `every`.
    std::thread::sleep(Duration::from_nanos(((at.as_nanos() + every - now) % every) as u64));
}

fn search(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = set(stage)?;
    opens_and_closes(stage, "Super", window)?;
    stage.press("Super")?;
    stage.wait_for_panel()?;
    wait_at_rest(stage)?;
    let step: Step = Box::new(|stage, number| stage.press(WORD[number as usize % WORD.len()]));
    steps(stage, way, report, &[Some("complete")], step)
}

fn super_menu_first(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    if way == Way::Counted {
        set(stage)?;
        let before = cost::settled(stage)?;
        stage.press("Super")?;
        stage.wait_for_panel()?;
        report.say_cost(&cost::settled_since(stage, &before)?.since(&before), 1);
        return Ok(());
    }
    let mut times = Vec::with_capacity(STARTS);
    for _ in 0..STARTS {
        set(stage)?;
        told(stage)?;
        let began = monotonic_ns();
        stage.press("Super")?;
        stage.wait_for_panel()?;
        wait_at_rest(stage)?;
        times.push(complete(&told(stage)?, began).ok_or("the desktop drew no Super menu")?);
        stage.close()?;
    }
    report.say_spread("complete", Spread::of(times));
    Ok(())
}

fn start(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    // The first start reads the program and its pictures from a disk.
    begin(stage)?;
    wait_at_rest(stage)?;
    stage.end_shell()?;
    if way == Way::Counted {
        let before = cost::settled(stage)?;
        stage.start_shell()?;
        let passed = cost::settled(stage)?.since(&before);
        report.say_cost(&passed, 1);
        let shell = stage.shell().ok_or("the desktop is gone")?;
        let status = machine::status(shell.process)?;
        report.say("desktop", Amount::Time(status.cpu));
        report.say("read", Amount::Bytes(status.read));
        return Ok(());
    }
    let (mut first, mut whole) = (Vec::new(), Vec::new());
    for _ in 0..STARTS {
        std::thread::sleep(STARTS_APART);
        stage.start_shell()?;
        wait_at_rest(stage)?;
        let began = stage.shell().ok_or("the desktop is gone")?.began;
        let frames = told(stage)?;
        let begins = frames.iter().map(|frame| frame.record.commit).min();
        let begins = begins.ok_or("the desktop drew nothing")?;
        first.push(Duration::from_nanos(begins.saturating_sub(began)));
        whole.extend(complete(&frames, began));
        stage.end_shell()?;
    }
    report.say_spread("first_frame", Spread::of(first));
    report.say_spread("complete", Spread::of(whole));
    Ok(())
}

fn at_rest(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    let window = set(stage)?;
    let before = cost::settled(stage)?;
    say_memory(stage, report, "")?;
    // Nothing is asked of it for the minute until the second reading.
    let passed = cost::settled_since(stage, &before)?.since(&before);
    // Which of the render pool's threads take part in a frame is chance: a
    // count of them is not one to hold.
    if way == Way::Timed {
        report.say("wakes", Amount::Times(passed.wakes));
    }
    report.say_cost(&passed, 1);
    opens_and_closes(stage, "Super", window)?;
    cost::settled(stage)?;
    say_memory(stage, report, "_used")
}

/// The desktop's memory now, each number's name ended with `when`: the
/// pages only it holds, those of its program, and those it shares otherwise,
/// which are its panels' pictures and the wallpaper.
fn say_memory(stage: &Stage, report: &mut Report, when: &str) -> Result<(), String> {
    let shell = stage.shell().ok_or("the row has started no desktop")?;
    let memory = machine::memory(shell.process)?;
    if memory.program == 0 {
        return Err("the desktop's program is not shared: its file must have no write bits".into());
    }
    report.say(&format!("private{when}"), Amount::Kib(memory.private + memory.swapped));
    report.say(&format!("program{when}"), Amount::Kib(memory.program));
    report.say(&format!("windows{when}"), Amount::Kib(memory.shared));
    Ok(())
}

fn titles(stage: &mut Stage, way: Way, report: &mut Report) -> Result<(), String> {
    set(stage)?;
    let pace = Pace::slow(TITLES);
    if way == Way::Counted {
        return count(stage, pace, Box::new(|stage, _| stage.press(RETITLE_KEYS)), report);
    }
    let before = Reading::take(stage)?;
    cost::pace(pace.steps, pace.every, |_| stage.press(RETITLE_KEYS))?;
    wait_at_rest(stage)?;
    say_part(report, &Reading::take(stage)?.since(&before), TITLES)
}

/// The desktop's part of `passed` for each of `steps` steps. The rest is
/// the apps', which other rows are for.
fn say_part(report: &mut Report, passed: &cost::Passed, steps: u32) -> Result<(), String> {
    let desktop = passed.desktop.ok_or("the desktop did not run all the time")?;
    report.say("desktop", Amount::Time(desktop / steps));
    Ok(())
}

fn windows(stage: &mut Stage, _way: Way, report: &mut Report) -> Result<(), String> {
    set(stage)?;
    let comes_or_goes = |stage: &mut Stage| {
        cost::pace(2 * WINDOWS, PANEL, |number| match number % 2 {
            0 => stage.open(COMES, &[]).map(drop),
            _ => stage.close_last(),
        })
    };
    // What only the first makes, such as the app's icon, is not of each.
    comes_or_goes(stage)?;
    let before = cost::settled(stage)?;
    comes_or_goes(stage)?;
    let passed = cost::settled_since(stage, &before)?.since(&before);
    say_part(report, &passed, 2 * WINDOWS)
}
