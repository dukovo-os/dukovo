// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Run box: a small window's frame over the Super button, with a field
//! for one command and what is offered for it under it.
//!
//! It closes once the command started. One that is not there, or that was
//! refused, is said under the field, and the box stays with what was typed.

use std::sync::Arc;

use dukui::menu::Menu;
use dukui::prelude::*;
use dukui::shell::{How, PanelPlace, ScreenId};
use dukui::widget::KeyCode;
use dukui::{Attributes, Commands, icon};

use super::dialog::{framed, title_bar};
use super::lay::{self, Over};
use super::{acts, app_icon, beside, lines, over, points};
use crate::desk::{Desk, DeskCommand, OwnCommand, from_seconds};
use crate::icons::Side;
use crate::look::{Face, Ground, Stroke, ground, link, plate, strokes, words};
use crate::menus::{self, Action, Line, OWN_PAGE};
use crate::run::{Asked, Asker, Field, Folder, LINE_MOST, Offer, Wanted};
use crate::super_menu::MARGIN;

/// How wide the box is where the screen has the room, and how high its
/// title is.
const WIDE: f64 = 362.0;
const TITLE: f64 = 30.0;

/// The room around the field and the rows, and between the two.
const AROUND: (f64, f64) = (14.0, 12.0);
const BETWEEN: f64 = 7.0;

/// How high a row is, how large its icon, and how many show at once.
const ROW: f64 = 22.0;
const ICON: f64 = 18.0;
const ROWS: usize = 8;

/// How a command is started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum As {
    /// In a window, or in a terminal if it only prints.
    Itself,
    /// In a terminal that stays.
    InTerminal,
    /// As the administrator.
    Administrator,
}

/// What a line of a row's menu does with the row's command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Run(As),
    Add,
    Forget,
    Clear,
}

/// What reaches the box.
#[derive(Clone, Debug, PartialEq)]
enum RunCommand {
    /// The field holds this.
    Typed(String),
    /// An arrow was pressed, down or up.
    Step(bool),
    /// Complete what is typed.
    Complete,
    /// Start what is chosen, or what is typed.
    Go(As),
    /// Start what is offered at this place.
    Pick(usize, As),
    /// Open the menu of what is chosen.
    MenuKey,
    /// A line of the menu of a command was chosen.
    Do(Deed, String),
    /// A line of the menu of an app was chosen.
    Act(Line),
    /// Put this line's command in the Super menu.
    Add(String),
    /// Open the page of Settings with the launchers of the person's own.
    Change,
    /// What is in the folder that the line ends in.
    Paths(Folder, Vec<String>),
    /// The desktop's state changed.
    Look,
    /// It is to close.
    Close,
}

impl Commands for RunCommand {
    fn id(&self) -> &'static str {
        match self {
            RunCommand::Typed(_) => "run.typed",
            RunCommand::Step(_) => "run.step",
            RunCommand::Complete => "run.complete",
            RunCommand::Go(_) => "run.go",
            RunCommand::Pick(..) => "run.pick",
            RunCommand::MenuKey => "run.menu-key",
            RunCommand::Do(..) => "run.do",
            RunCommand::Act(_) => "run.act",
            RunCommand::Add(_) => "run.add",
            RunCommand::Change => "run.change",
            RunCommand::Paths(..) => "run.paths",
            RunCommand::Look => "run.look",
            RunCommand::Close => "run.close",
        }
    }

    fn attributes(&self) -> Attributes {
        match self {
            RunCommand::Act(line) => lines::attributes(line),
            RunCommand::Do(deed, _) => match deed {
                Deed::Run(As::Itself) | Deed::Clear => Attributes::new(),
                Deed::Run(As::InTerminal) => Attributes::new().icon("terminal"),
                Deed::Run(As::Administrator) => Attributes::new().icon("shield"),
                Deed::Add => Attributes::new().icon("list-add"),
                Deed::Forget => Attributes::new().icon("list-remove"),
            },
            _ => Attributes::new(),
        }
    }

    fn message(&self) -> Option<Text> {
        Some(match self {
            RunCommand::Typed(_) => t!("run-field"),
            RunCommand::Go(_) | RunCommand::Do(Deed::Run(As::Itself), _) => t!("run"),
            RunCommand::Do(Deed::Run(As::InTerminal), _) => t!("run-in-terminal"),
            RunCommand::Do(Deed::Run(As::Administrator), _) => t!("run-as-administrator"),
            RunCommand::Do(Deed::Add, _) => t!("add-to-menu"),
            RunCommand::Do(Deed::Forget, _) => t!("forget"),
            RunCommand::Do(Deed::Clear, _) => t!("clear-list"),
            RunCommand::Act(line) => return lines::message(line),
            RunCommand::Close => t!("cancel"),
            _ => return None,
        })
    }
}

impl SetsValue<String> for RunCommand {
    fn with_value(self, value: String) -> RunCommand {
        RunCommand::Typed(value)
    }
}

/// What in the box has a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    /// The field.
    Field,
    /// The row at this place.
    Row(usize),
}

/// The box while it is open.
struct Run {
    desk: Shared<Desk>,
    screen: ScreenId,
    field: Field,
    /// The folder that the line ends in, with what is in it once it is read.
    folder: Option<Folder>,
    paths: Vec<String>,
    /// The number of the command that is being started.
    waits: Option<u64>,
    /// How the line is to be started once the programs are listed, without
    /// which nobody knows what it asks for.
    held: Option<As>,
    /// Goes with the box, so that a command that is refused after it closed
    /// is said elsewhere.
    open: Arc<()>,
    /// How many rows there is room for: as many as there ever were, so that
    /// the field stays where it is while a person types.
    rows: usize,
    now: DateTime,
}

/// Opens the box on `screen`. One that is open comes forward.
pub(super) fn open<T: Component>(screen: ScreenId, desk: &Shared<Desk>, cx: &mut Cx<T>) {
    show(Field::default(), None, screen, desk, cx);
}

/// Opens the box on `screen` with `line`, which starts as one does that is
/// entered there: in a terminal that stays if `terminal`.
pub(super) fn start<T: Component>(
    line: &str,
    terminal: bool,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let mut field = Field::default();
    field.typed(line, &desk.get().known(&[]));
    let how = if terminal { As::InTerminal } else { As::Itself };
    show(field, Some(how), screen, desk, cx);
}

fn show<T: Component>(
    field: Field,
    held: Option<As>,
    screen: ScreenId,
    desk: &Shared<Desk>,
    cx: &mut Cx<T>,
) {
    let panel = over(screen, "run", place(&desk.get(), screen));
    let mut run = Run {
        desk: desk.clone(),
        screen,
        field,
        folder: None,
        paths: Vec::new(),
        waits: None,
        held,
        open: Arc::default(),
        rows: 0,
        now: cx.now(),
    };
    run.refresh();
    cx.send(desk, DeskCommand::Own(OwnCommand::Opened));
    cx.open_window(Window::new(run).panel(panel).unique(()));
}

/// Beside the Super button, wherever the taskbar is, as high as its view.
fn place(desk: &Desk, screen: ScreenId) -> PanelPlace {
    let widest = desk.screen(screen).map_or(u32::MAX, |screen| screen.size.width);
    let margin = points(f64::from(MARGIN));
    let width = points(WIDE).min(widest.saturating_sub(2 * margin)).max(1);
    lay::place(desk, screen, Over::Orb, (width, 0), margin)
}

impl Run {
    /// Offers what there is for what is typed.
    fn refresh(&mut self) {
        self.field.refresh(&self.desk.get().known(&self.paths));
        self.rows = self.rows.max(self.field.offers().len().min(ROWS));
    }

    /// Has the field hold `line`, and the folder read that it ends in.
    fn hold(&mut self, line: &str, cx: &mut Cx<Run>) {
        self.now = cx.now();
        self.held = None;
        let folder = {
            let desk = self.desk.get();
            self.field.typed(line, &desk.known(&self.paths));
            Folder::of(line, &desk.places().home).map(|(folder, _)| folder)
        };
        self.rows = self.rows.max(self.field.offers().len().min(ROWS));
        if folder != self.folder {
            self.folder.clone_from(&folder);
            self.paths.clear();
            if let Some(folder) = folder {
                let read = folder.clone();
                cx.spawn_blocking(move || read.read(), |lines| RunCommand::Paths(folder, lines))
                    .latest("paths");
            }
        }
    }

    /// Starts what `offer` is.
    fn pick(&mut self, offer: &Offer, how: As, cx: &mut Cx<Run>) {
        match offer {
            Offer::App { id, .. } => self.start_app(id, how, cx),
            // A folder is on the way to what is in it.
            Offer::Line(line) if line.ends_with('/') => {
                let line = line.clone();
                self.hold(&line, cx);
            }
            Offer::Ran(_) | Offer::Line(_) => {
                let line = offer.words().to_owned();
                self.start_line(&line, how, cx);
            }
        }
    }

    /// Starts `app` as `how` says, or says why it cannot be started so.
    fn start_app(&mut self, app: &str, how: As, cx: &mut Cx<Run>) {
        let cannot = {
            let desk = self.desk.get();
            desk.apps().get(app).and_then(|app| {
                let name = Text::data(&app.launcher.name);
                match how {
                    As::Administrator if !app.elevates() => {
                        Some(t!("run-not-elevated", app = name))
                    }
                    As::InTerminal if !app.launcher.terminal => {
                        Some(t!("run-own-window", app = name))
                    }
                    _ => None,
                }
            })
        };
        if cannot.is_some() {
            self.field.wrong = cannot;
            return;
        }
        let elevated = how == As::Administrator;
        let how = if elevated { How::Administrator } else { How::Person };
        let open = DeskCommand::Open {
            app: app.to_owned(),
            task: None,
            folder: None,
            how,
            typed: String::new(),
        };
        cx.send(&self.desk, open);
        cx.close_window();
    }

    /// Starts the command `line`, and has the field hold it.
    fn start_line(&mut self, line: &str, how: As, cx: &mut Cx<Run>) {
        // One request is good for one press, and one command starts at once.
        if self.waits.is_some() {
            return;
        }
        if self.field.line() != line {
            self.hold(line, cx);
        }
        let wanted = self.desk.get().wanted(line);
        match wanted {
            Wanted::Nothing => {}
            Wanted::App(app) => self.start_app(&app, how, cx),
            Wanted::Wrong(why) => self.field.wrong = Some(why),
            Wanted::Unlisted => self.held = Some(how),
            Wanted::Command(command, prints) => {
                self.field.wrong = None;
                let number = self.desk.get().runs().asked + 1;
                let elevated = how == As::Administrator;
                let asked = Asked {
                    number,
                    line: line.to_owned(),
                    command,
                    terminal: prints || how == As::InTerminal,
                    how: if elevated { How::Administrator } else { How::Person },
                    asker: Asker::of(&self.open),
                };
                self.waits = Some(number);
                cx.send(&self.desk, DeskCommand::Own(OwnCommand::Run(asked)));
            }
        }
    }

    /// Starts the line that waited for the programs, once they are listed,
    /// and looks at what came of the command that is being started.
    fn follow(&mut self, cx: &mut Cx<Run>) {
        if self.desk.get().runs().programs.is_some()
            && let Some(how) = self.held.take()
        {
            let line = self.field.line().to_owned();
            self.start_line(&line, how, cx);
        }
        let Some(number) = self.waits else { return };
        let came = {
            let desk = self.desk.get();
            desk.runs().came.clone().filter(|_| desk.runs().asked == number)
        };
        match came {
            None => {}
            Some(Ok(())) => cx.close_window(),
            Some(Err(why)) => (self.waits, self.field.wrong) = (None, Some(why)),
        }
    }

    /// Puts the command of `line` in the Super menu.
    fn add(&self, line: &str, cx: &mut Cx<Run>) {
        let addable = self.desk.get().addable(line);
        if let Some((command, terminal, false)) = addable {
            cx.send(&self.desk, DeskCommand::Own(OwnCommand::Add(command, terminal)));
        }
    }

    /// The keys that the field's own do not have.
    fn keys(&self) -> Vec<(Stroke, RunCommand)> {
        let key = |code, control, shift| Stroke { code, control, shift };
        let mut keys = vec![
            (key(KeyCode::ArrowDown, false, false), RunCommand::Step(true)),
            (key(KeyCode::ArrowUp, false, false), RunCommand::Step(false)),
            (key(KeyCode::Enter, false, false), RunCommand::Go(As::Itself)),
            (key(KeyCode::Enter, false, true), RunCommand::Go(As::InTerminal)),
        ];
        if self.desk.get().rules().administrator {
            keys.push((key(KeyCode::Enter, true, true), RunCommand::Go(As::Administrator)));
        }
        // With nothing to complete it goes on to the buttons.
        if self.field.completed().is_some() {
            keys.push((key(KeyCode::Tab, false, false), RunCommand::Complete));
        }
        if self.field.chosen().is_some() {
            let menu = [key(KeyCode::ContextMenu, false, false), key(KeyCode::F10, false, true)];
            keys.extend(menu.map(|key| (key, RunCommand::MenuKey)));
        }
        keys
    }

    /// The menu of `offer`.
    fn menu(&self, offer: &Offer) -> Menu<RunCommand> {
        let desk = self.desk.get();
        if let Offer::App { id, .. } = offer {
            let entries = menus::app(id, desk.apps(), desk.settings(), desk.rules());
            return lines::menu(&desk, entries, RunCommand::Act);
        }
        let line = offer.words();
        let folder = line.ends_with('/');
        let deeds = [
            (true, Deed::Run(As::Itself)),
            (!folder, Deed::Run(As::InTerminal)),
            (!folder && desk.rules().administrator, Deed::Run(As::Administrator)),
            (matches!(desk.addable(line), Some((_, _, false))) && !folder, Deed::Add),
        ];
        let kept = [Deed::Forget, Deed::Clear].map(|deed| (matches!(offer, Offer::Ran(_)), deed));
        Menu::untitled(|menu| {
            for (at, (there, deed)) in deeds.into_iter().chain(kept).enumerate() {
                if there && at == deeds.len() {
                    menu.push(separator());
                }
                if there {
                    menu.push(item(RunCommand::Do(deed, line.to_owned())));
                }
            }
        })
    }

    /// The row of `offer`, at `at` from 0.
    fn row(&self, at: usize, offer: &Offer) -> Element<RunCommand> {
        let desk = self.desk.get();
        let square = Length::Fixed(ICON);
        let app = match offer {
            Offer::App { id, .. } => Some(id.as_str()),
            Offer::Ran(_) | Offer::Line(_) => desk.runs().launcher_of(offer.words()),
        };
        let icon = match (offer, app) {
            (_, Some(app)) => app_icon(&desk, Some(app), Side::Bar, ICON),
            (Offer::Line(line), None) if line.ends_with('/') => {
                icon::decorative("folder").width(square).height(square)
            }
            _ => icon::decorative("utilities-terminal").width(square).height(square),
        };
        // A command reads from left to right in every language.
        let words = match offer {
            Offer::App { name, .. } => text(Text::data(name)),
            Offer::Ran(_) | Offer::Line(_) => {
                text(Text::data(&format!("\u{2066}{}\u{2069}", offer.words()))).mono()
            }
        };
        let when = match offer {
            Offer::Ran(ran) => Some(format::relative(from_seconds(ran.at), self.now)),
            Offer::App { .. } | Offer::Line(_) => None,
        };
        let name = match &when {
            Some(when) => t!("app-recent", app = Text::data(offer.words()), when = when.clone()),
            None => Text::data(offer.words()),
        };
        let inside = row![
            beside(4.0),
            icon,
            beside(8.0),
            words.single_line().into_element().width(Length::Fill),
            when.map(|when| row![beside(8.0), text(when).caption(), beside(4.0)].spacing(0.0)),
        ]
        .spacing(0.0)
        .align(Align::Center);
        plate(Face::Item, name, RunCommand::Pick(at, As::Itself))
            .item(self.field.chosen() == Some(at), (at + 1, self.field.offers().len()))
            .holds([inside])
            .width(Length::Fill)
            .height(Length::Fixed(ROW))
            .context_menu(self.menu(offer))
            .id(Part::Row(at))
    }

    /// "Add to Super menu", or that it was, with the way to change it. What
    /// is no command has neither.
    fn added(&self) -> Option<Element<RunCommand>> {
        let desk = self.desk.get();
        let line = self.field.line();
        let pressed = |label: Text, command| {
            plate(Face::Item, label.clone(), command).holds([row![
                beside(3.0),
                link(label),
                beside(3.0)
            ]
            .spacing(0.0)])
        };
        let (_, _, added) = desk.addable(line)?;
        if !added {
            return Some(pressed(t!("add-to-menu"), RunCommand::Add(line.to_owned())));
        }
        let change = desk.rules().settings.then(|| pressed(t!("change-it"), RunCommand::Change));
        Some(row![text(t!("added")).caption(), change].spacing(4.0).align(Align::Center))
    }

    /// The frame's strip: the picture of a terminal, what the box is called
    /// and what closes it.
    fn title(&self) -> Element<RunCommand> {
        let side = Length::Fixed(16.0);
        let picture = icon::decorative("utilities-terminal").width(side).height(side);
        let title = row![beside(4.0), picture, beside(7.0), words(t!("run")).halo()];
        let title = title.spacing(0.0).align(Align::Center);
        title_bar(&self.desk.get(), title, TITLE, RunCommand::Close)
    }

    /// The field, with the rows under it.
    fn body(&self) -> Element<RunCommand> {
        let field = text_field(self.field.line(), RunCommand::Typed)
            .placeholder(t!("run-hint"))
            .mono()
            .max_length(LINE_MOST)
            .error(self.field.wrong.clone())
            .initial_focus()
            .own_focus_ring()
            .id(Part::Field)
            .width(Length::Fill);
        let field = strokes(self.keys(), field).width(Length::Fill);
        let rows = (self.rows > 0).then(|| {
            let offers = self.field.offers().iter().enumerate();
            let rows = offers.map(|(at, offer)| self.row(at, offer).key(at));
            let rows = dukui::col(rows).spacing(0.0).width(Length::Fill);
            let room = Length::Fixed(self.rows as f64 * ROW);
            scroll(rows).into_element().width(Length::Fill).height(room)
        });
        let inside = col![field, rows].spacing(BETWEEN).width(Length::Fill);
        let (sides, ends) = (AROUND.0, AROUND.1);
        let across = row![beside(sides), inside, beside(sides)].spacing(0.0).width(Length::Fill);
        let end = || spacer().height(Length::Fixed(ends));
        col![end(), across, end()].spacing(0.0).width(Length::Fill)
    }
}

impl Component for Run {
    type Command = RunCommand;

    fn start(&self, cx: &mut Cx<Run>) {
        // A line that the box opened with is started.
        if self.held.is_some() {
            cx.run_next(RunCommand::Look);
        }
    }

    fn view(&self) -> Element<RunCommand> {
        let foot = row![
            self.added(),
            spacer().width(Length::Fill),
            button(RunCommand::Go(As::Itself)).primary(),
            button(RunCommand::Close),
        ]
        .spacing(7.0)
        .align(Align::Center)
        .padding(10.0)
        .width(Length::Fill);
        let sheet = col![self.body(), ground(Ground::Foot, foot).width(Length::Fill)];
        let sheet = ground(Ground::Sheet, sheet.spacing(0.0).width(Length::Fill));
        let frame = framed(self.title(), sheet.width(Length::Fill));
        let escape = Stroke { code: KeyCode::Escape, control: false, shift: false };
        strokes(vec![(escape, RunCommand::Close)], frame)
            .width(Length::Fill)
            .height(Length::Fill)
            .panel_place(place(&self.desk.get(), self.screen))
    }

    fn run(&mut self, command: RunCommand, cx: &mut Cx<Run>) {
        match command {
            RunCommand::Typed(line) => self.hold(&line, cx),
            RunCommand::Step(down) => {
                self.field.step(down);
                if let Some(at) = self.field.chosen() {
                    cx.scroll_into_sight(Part::Row(at));
                }
                let said = self.field.picked().map_or(self.field.line(), Offer::words);
                cx.announce(Text::data(said));
            }
            RunCommand::Complete => {
                if let Some(line) = self.field.completed() {
                    self.hold(&line, cx);
                    cx.announce(Text::data(&line));
                }
            }
            RunCommand::Go(how) => match self.field.picked().cloned() {
                Some(offer) => self.pick(&offer, how, cx),
                None => {
                    let line = self.field.line().to_owned();
                    self.start_line(&line, how, cx);
                }
            },
            RunCommand::Pick(at, how) => {
                if let Some(offer) = self.field.offers().get(at).cloned() {
                    self.pick(&offer, how, cx);
                }
            }
            RunCommand::MenuKey => {
                if let Some(at) = self.field.chosen() {
                    cx.show_menu(Part::Row(at));
                }
            }
            RunCommand::Do(deed, line) => match deed {
                Deed::Run(how) if line.ends_with('/') => self.pick(&Offer::Line(line), how, cx),
                Deed::Run(how) => self.start_line(&line, how, cx),
                Deed::Add => self.add(&line, cx),
                Deed::Forget => {
                    cx.send(&self.desk, DeskCommand::Own(OwnCommand::Forget(Some(line))));
                }
                Deed::Clear => {
                    cx.send(&self.desk, DeskCommand::Own(OwnCommand::Forget(None)));
                }
            },
            RunCommand::Act(line) => {
                if let Some(action) = line.action {
                    let starts = matches!(action, Action::Start { .. });
                    acts::act(action, self.screen, &self.desk, cx);
                    if starts {
                        cx.close_window();
                    }
                }
            }
            RunCommand::Add(line) => {
                self.add(&line, cx);
                cx.focus(Part::Field);
            }
            RunCommand::Change => {
                let row = {
                    let desk = self.desk.get();
                    let added = desk.addable(self.field.line());
                    added.and_then(|(command, ..)| {
                        desk.own()
                            .iter()
                            .find(|own| own.command == command)
                            .map(|own| format!("{OWN_PAGE}/{}", own.file))
                    })
                };
                let page = Action::Settings(row.unwrap_or_else(|| OWN_PAGE.to_owned()));
                acts::act(page, self.screen, &self.desk, cx);
                cx.close_window();
            }
            RunCommand::Paths(folder, lines) => {
                if self.folder.as_ref() == Some(&folder) {
                    self.paths = lines;
                    self.refresh();
                }
            }
            RunCommand::Look => {
                self.refresh();
                self.follow(cx);
            }
            RunCommand::Close => cx.close_window(),
        }
    }

    fn subscriptions(&self) -> Subscriptions<RunCommand> {
        subscriptions![changes(&self.desk, RunCommand::Look)]
    }
}
