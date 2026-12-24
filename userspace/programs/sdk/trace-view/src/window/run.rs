// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the window does.

use std::path::{Path, PathBuf};

use dkv::trace::EXTENSION;
use dukui::clipboard::ClipboardData;
use dukui::prelude::*;
use trace_model::lanes::{Filter, What};
use trace_model::window::{Asked, Told};
use trace_model::{Thing, Trace};

use super::command::TraceCommand;
use super::load::{self, From, Loaded};
use super::viewing::{Group, ViewingCommand};
use super::{Has, Shows, View, Window, editor, table, words};

/// The page about tasks.
const ABOUT_TASKS: &str = "https://developer.dukovo.org/tasks";
/// How many times as long what shows is after the keyboard's zoom.
const CLOSER: f64 = 0.5;
/// How many names can be left out at the most. Each is a press of the
/// person's.
const WITHOUT_MOST: usize = 100;
/// The ending of a file for Perfetto.
const EXPORT_ENDING: &str = "json";

impl Window {
    pub(super) fn does(&mut self, command: TraceCommand, cx: &mut Cx<Window>) {
        use TraceCommand as Does;
        match command {
            Does::Loaded(loaded) => self.take(loaded.into_inner(), cx),
            Does::Sieved(sieved) => {
                let (filter, rows) = sieved.into_inner();
                if let Some(shows) = self.shows_mut() {
                    shows.look.sieved(&filter, rows);
                }
                self.list(cx);
            }
            Does::Listed(rows) => {
                if let Some(shows) = self.shows_mut() {
                    shows.listing.take(rows.into_inner());
                    shows.listing.select(shows.look.thing());
                }
            }
            Does::ViewingChanged => self.list(cx),
            Does::ShowCommands(shows) => self.show_group(Group::Commands, shows, cx),
            Does::ShowFrames(shows) => self.show_group(Group::Frames, shows, cx),
            Does::ShowThreads(shows) => self.show_group(Group::Threads, shows, cx),
            Does::ShowCalls(shows) => self.show_group(Group::Calls, shows, cx),
            Does::HideLane | Does::LaneUp | Does::LaneDown | Does::LanesAsBuilt => {
                self.arrange(&command, cx);
            }
            Does::OnlyLate(late) => self.sieve(cx, |filter, _| filter.late = late),
            Does::SetSearch(search) => self.sieve(cx, |filter, _| filter.search = search),
            Does::OnlyLikeThis => self.sieve(cx, |filter, name| filter.only = name),
            Does::LeaveOutLikeThis => self.sieve(cx, |filter, name| {
                if filter.without.len() < WITHOUT_MOST && !filter.without.contains(&name) {
                    filter.without.push(name);
                }
                filter.only = 0;
            }),
            Does::Open
            | Does::OpenFrom(_)
            | Does::Save
            | Does::SaveInto(_)
            | Does::Export
            | Does::ExportInto(_)
            | Does::Again
            | Does::Answered(_)
            | Does::ShowLine
            | Does::CopyIt
            | Does::ReadAboutTasks
            | Does::Done(_) => self.outside(command, cx),
            looks => self.look(looks, cx),
        }
    }

    /// Moves what of the trace is looked at.
    fn look(&mut self, command: TraceCommand, cx: &mut Cx<Window>) {
        use TraceCommand as Does;
        let Some(shows) = self.shows_mut() else { return };
        let look = &mut shows.look;
        match command {
            Does::ShowAll => {
                look.show_whole();
                self.sieve(cx, |filter, _| *filter = Filter::default());
                return;
            }
            Does::Closer => look.zoom(CLOSER, 0.5),
            Does::Farther => look.zoom(1.0 / CLOSER, 0.5),
            Does::Zoom(times, place) => look.zoom(times, place),
            Does::Pan(times) => look.pan(times),
            Does::CloseIn => look.close_in_on_it(),
            Does::Pick(thing, lane) => look.pick(thing, Some(lane)),
            Does::PickBelow(thing) => look.pick_below(thing),
            Does::Choose(time) => look.choose(time),
            Does::Enter(lane) => {
                look.enter(lane);
                self.say_lane(lane, cx);
            }
            Does::Go(step) => {
                let to = look.step(step);
                let words = to.map(|thing| words::in_full(look.trace(), thing));
                cx.announce(words.unwrap_or_else(|| t!("lane-nothing-more")));
            }
            Does::GoBelow(step) => {
                let to = look.step_below(step);
                let words = to.map(|thing| words::in_full(look.trace(), thing));
                cx.announce(words.unwrap_or_else(|| t!("lane-nothing-more")));
            }
            Does::Select(change) => {
                look.pick_below(change.keys().iter().next().copied());
                shows.listing.select(shows.look.thing());
                return;
            }
            Does::Sort(sorts) => shows.listing.sort(sorts),
            _ => return,
        }
        self.list(cx);
    }

    /// Has the screen reader say the lane the keyboard came into.
    fn say_lane(&self, what: What, cx: &mut Cx<Window>) {
        let Some(shows) = self.shows() else { return };
        let (lanes, _) = self.lanes(shows);
        if let Some(lane) = lanes.iter().find(|lane| lane.what == what) {
            cx.announce(lane.in_full());
        }
    }

    /// Shows the trace that was read, or why it was not.
    fn take(&mut self, loaded: Result<Loaded, Text>, cx: &mut Cx<Window>) {
        self.today = Some(cx.today());
        match loaded {
            Ok(Loaded { look, file, project }) => {
                let listing = table::Listing::default();
                self.has = Has::Trace(Box::new(Shows { look, file, project, listing }));
                self.list(cx);
                if self.trace().is_some_and(|trace| !trace.is_empty()) {
                    cx.focus("lanes");
                }
            }
            // A trace that shows is of more use than the words that another
            // one does not.
            Err(why) if self.shows().is_some() => _ = cx.show_note(why),
            Err(why) => self.has = Has::Failed(why),
        }
    }

    /// Lists what the table shows, if it does: beside the window's own work,
    /// as that may be much.
    fn list(&mut self, cx: &mut Cx<Window>) {
        if self.viewing.get().view != View::Table {
            return;
        }
        let Some(shows) = self.shows() else { return };
        let (rows, chosen) = (shows.look.rows().clone(), shows.look.below());
        let sorts = shows.listing.sorts();
        let work = move || Carried::new(table::listed(&rows, &chosen, sorts));
        cx.spawn_compute(work, TraceCommand::Listed).latest("list");
    }

    /// Changes what is looked for with `change`, which is given the name of
    /// the chosen call, and has the lanes sieved beside the window's own
    /// work.
    fn sieve(&mut self, cx: &mut Cx<Window>, change: impl FnOnce(&mut Filter, u32)) {
        let name = self.call().map_or(0, |call| call.name);
        let Some(shows) = self.shows_mut() else { return };
        let mut filter = shows.look.filter().clone();
        change(&mut filter, name);
        if !shows.look.sieve(filter.clone()) {
            self.list(cx);
            return;
        }
        let rows = shows.look.rows().clone();
        let work = move || {
            let rows = rows.filtered(&filter);
            Carried::new((filter, rows))
        };
        cx.spawn_compute(work, TraceCommand::Sieved).latest("sieve");
    }

    /// The chosen call.
    fn call(&self) -> Option<&trace_model::Call> {
        self.trace()?.call(self.thing()?)
    }

    fn show_group(&self, group: Group, shows: bool, cx: &mut Cx<Window>) {
        if let Some(trace) = self.trace() {
            let hidden = self.viewing.get().hiding_group(trace, group, shows);
            cx.send(&self.viewing, ViewingCommand::Hidden(hidden));
        }
    }

    /// Hides or moves the lane the keyboard is in.
    fn arrange(&mut self, command: &TraceCommand, cx: &mut Cx<Window>) {
        use TraceCommand as Does;
        if *command == Does::LanesAsBuilt {
            cx.send(&self.viewing, ViewingCommand::Hidden(Vec::new()));
            cx.send(&self.viewing, ViewingCommand::Order(Vec::new()));
            return;
        }
        let Some((shows, lane)) = self.shows().and_then(|shows| Some((shows, shows.look.lane()?)))
        else {
            return;
        };
        let trace = shows.look.trace();
        let viewing = self.viewing.get();
        if *command == Does::HideLane {
            let lanes = viewing.lanes(trace);
            let hidden = viewing.hiding(trace, |what| what == lane, false);
            drop(viewing);
            cx.send(&self.viewing, ViewingCommand::Hidden(hidden));
            // The keyboard goes to the next one that shows.
            let place = lanes.iter().position(|&what| what == lane);
            let next =
                place.and_then(|at| lanes.get(at + 1).or_else(|| lanes.get(at.checked_sub(1)?)));
            if let (Some(&next), Some(shows)) = (next, self.shows_mut()) {
                shows.look.enter(next);
            }
            return;
        }
        let order = viewing.moving(trace, lane, *command == Does::LaneUp);
        drop(viewing);
        if let Some(order) = order {
            cx.send(&self.viewing, ViewingCommand::Order(order));
        }
    }

    /// What reaches out of the window: files, the clipboard, other programs.
    fn outside(&mut self, command: TraceCommand, cx: &mut Cx<Window>) {
        use TraceCommand as Does;
        match command {
            Does::Open => {
                let request = FileRequest::open().title(t!("files-open-title"));
                cx.choose_file(request, Does::OpenFrom);
            }
            Does::OpenFrom(Some(file)) => From { file: file.path(), project: None }.read(cx),
            Does::Save => {
                if let Some(trace) = self.trace() {
                    let request = FileRequest::save(load::file_name(trace, EXTENSION));
                    cx.save_file(request, Does::SaveInto);
                }
            }
            Does::SaveInto(Some(to)) => {
                let Some(file) = self.shows().map(|shows| shows.file.clone()) else { return };
                let write = move || match file.copy(&to.path()) {
                    Ok(()) => Ok(t!("files-written", name = to.name())),
                    Err(error) => Err(not_written(&to, &error)),
                };
                cx.spawn_blocking(write, Does::Done);
            }
            Does::Export => {
                if let Some(trace) = self.trace() {
                    let request = FileRequest::save(load::file_name(trace, EXPORT_ENDING));
                    cx.save_file(request, Does::ExportInto);
                }
            }
            Does::ExportInto(Some(to)) => {
                let Some(rows) = self.shows().map(|shows| shows.look.rows().clone()) else {
                    return;
                };
                let write = move || match load::export(rows.trace(), &to.path()) {
                    Ok(()) => Ok(t!("files-written-for-perfetto", name = to.name())),
                    Err(error) => Err(not_written(&to, &error)),
                };
                cx.spawn_blocking(write, Does::Done);
            }
            Does::Done(done) => _ = cx.show_note(done.unwrap_or_else(|reason| reason)),
            Does::Again => self.trace_again(cx),
            Does::Answered(answer) => {
                self.runs = false;
                match answer.into_inner() {
                    Ok(Told::Traced(file)) => {
                        let project = self.first.project.clone();
                        From { file, project }.read(cx);
                    }
                    Ok(Told::Failed(why)) => {
                        let why = words::clean(&why);
                        self.not_again = Some(t!("again-failed", reason = why));
                    }
                    Err(_) => {
                        self.link = None;
                        self.not_again = Some(t!("again-over"));
                    }
                }
            }
            Does::ShowLine => {
                let sender = cx.sender();
                let failed = move |why| _ = sender.send(Does::Done(Err(why)));
                if let Err(why) = self.show_line(failed) {
                    cx.show_note(why);
                }
            }
            Does::CopyIt => {
                if let (Some(trace), Some(thing)) = (self.trace(), self.thing()) {
                    cx.copy(ClipboardData::text(in_lines(trace, thing)));
                    cx.show_note(t!("copied"));
                }
            }
            Does::ReadAboutTasks => {
                if let Ok(url) = Url::parse(ABOUT_TASKS) {
                    cx.open_url(&url);
                }
            }
            _ => {}
        }
    }

    /// Has `dukovo trace` run the app again, and waits for its trace beside
    /// the window's own work.
    fn trace_again(&mut self, cx: &mut Cx<Window>) {
        let Some(link) = self.link.clone() else { return };
        self.runs = true;
        self.not_again = None;
        let asks = move || Carried::new(link.ask(Asked::Again));
        cx.spawn_blocking(asks, TraceCommand::Answered);
    }

    /// The line of the chosen thing: the app's project, the file and the
    /// line.
    fn line(&self) -> Result<(PathBuf, String, u32), Text> {
        let nothing = || t!("why-nothing-chosen");
        let shows = self.shows().ok_or_else(nothing)?;
        let thing = shows.look.thing().ok_or_else(nothing)?;
        let place = words::place_of(shows.look.trace(), thing);
        let place = place.ok_or_else(|| t!("why-no-line"))?;
        let project = shows.project.clone().ok_or_else(|| t!("why-no-code"))?;
        Ok((project, place.file.to_owned(), place.line))
    }

    /// Shows that line in the person's editor. `failed` is told why the
    /// editor did not open it, if it started and says so.
    fn show_line(&self, failed: impl FnOnce(Text) + Send + 'static) -> Result<(), Text> {
        let (project, file, line) = self.line()?;
        editor::show(&project, &file, line, failed)
    }

    /// Whether `command` can be used now, and if not, why.
    pub(super) fn state_of(&self, command: &TraceCommand) -> CommandState {
        use TraceCommand as Does;
        let needs = |is_so: bool, why: Text| {
            if is_so { CommandState::available() } else { CommandState::unavailable(why) }
        };
        match command {
            Does::Again if self.runs => return CommandState::unavailable(t!("why-runs")),
            Does::Again => return needs(self.link.is_some(), t!("why-from-a-file")),
            Does::Open
            | Does::OpenFrom(_)
            | Does::Loaded(_)
            | Does::Answered(_)
            | Does::Done(_) => {
                return CommandState::available();
            }
            _ => {}
        }
        let Some(shows) = self.shows() else {
            return CommandState::unavailable(t!("why-no-trace"));
        };
        let look = &shows.look;
        let trace = look.trace();
        let viewing = self.viewing.get();
        let has = |group| needs(viewing.shows(trace, group).is_some(), t!("why-no-such-lane"));
        match command {
            Does::ShowCommands(_) => has(Group::Commands),
            Does::ShowFrames(_) => has(Group::Frames),
            Does::ShowThreads(_) => has(Group::Threads),
            Does::ShowCalls(_) => has(Group::Calls),
            Does::ShowAll => needs(!look.shows_all(), t!("why-shows-all")),
            Does::Closer => needs(!look.is_near(), t!("why-is-near")),
            Does::Farther => needs(!look.is_far(), t!("why-shows-all")),
            Does::OnlyLate(_) => needs(!look.late().is_empty(), t!("why-none-late")),
            Does::ShowLine => match self.line() {
                Ok(_) => CommandState::available(),
                Err(why) => CommandState::unavailable(why),
            },
            Does::CopyIt => needs(look.thing().is_some(), t!("why-nothing-chosen")),
            Does::CloseIn => needs(look.time_of_it().is_some(), t!("why-nothing-chosen")),
            Does::OnlyLikeThis | Does::LeaveOutLikeThis => {
                needs(self.call().is_some(), t!("why-no-call"))
            }
            Does::HideLane | Does::LaneUp | Does::LaneDown => {
                let lanes = viewing.lanes(trace);
                let at = lanes.iter().position(|&what| Some(what) == look.lane());
                let Some(at) = at else { return CommandState::unavailable(t!("why-no-lane")) };
                match command {
                    Does::HideLane => needs(lanes.len() > 1, t!("why-last-lane")),
                    Does::LaneUp => needs(at > 0, t!("why-is-first")),
                    _ => needs(at + 1 < lanes.len(), t!("why-is-last")),
                }
            }
            Does::LanesAsBuilt => needs(!viewing.has_lanes_as_built(), t!("why-as-built")),
            _ => CommandState::available(),
        }
    }
}

fn not_written(to: &FileRef, error: &std::io::Error) -> Text {
    t!("files-not-written", name = to.name(), reason = error.to_string())
}

/// What is known of `thing`, in lines to be pasted elsewhere. The names are
/// those of the trace, in no language.
fn in_lines(trace: &Trace, thing: Thing) -> String {
    let time = trace.time(thing);
    let seconds = |ns: u64| ns as f64 / 1e9;
    let mut lines = vec![format!("at {:.6} s", seconds(time.start))];
    if let Some(call) = trace.call(thing) {
        lines.insert(0, words::data(trace, call.name));
        let subject = words::data(trace, call.subject);
        lines.extend((!subject.is_empty()).then(|| format!("to {subject}")));
        lines.extend((call.amount > 0).then(|| format!("{} bytes", call.amount)));
        lines.extend(
            (call.waited_ns > 0).then(|| format!("waited {:.6} s", seconds(call.waited_ns))),
        );
        let error = words::data(trace, call.error);
        lines.extend((!error.is_empty()).then(|| format!("failed: {error}")));
    } else if let Some(span) = trace.span(thing) {
        lines.insert(0, words::data(trace, span.name));
    }
    lines.push(format!("took {:.6} s", seconds(time.end - time.start)));
    if let Some(place) = words::place_of(trace, thing) {
        lines.push(format!("from {}:{}", words::clean(place.file), place.line));
    }
    lines.retain(|line| !line.is_empty());
    lines.join("\n") + "\n"
}
