//! Greenhouse: a tool with a list of its pages at the left. `house.rs` holds
//! what it is about, `prefs.rs` the settings, and this file the window.

#![forbid(unsafe_code)]

mod house;
mod prefs;
#[cfg(test)]
mod previews;
#[cfg(test)]
mod tests;

use dukui::prelude::*;
use dukui::rich::RichText;

use house::{Bed, BedId, House, HouseCommand};
use prefs::{Prefs, PrefsCommand};

/// How high the chart is, and the table.
const CHART: f64 = 280.0;
const TABLE: f64 = 200.0;

/// The pages, in the order of the list.
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Days,
    Beds,
    Settings,
    Help,
}

impl Place {
    fn title(self) -> Text {
        match self {
            Place::Days => t!("place-days"),
            Place::Beds => t!("place-beds"),
            Place::Settings => t!("place-settings"),
            Place::Help => t!("place-help"),
        }
    }
}

/// What a person can do in the window, besides what changes the greenhouse
/// and the settings. All of it only looks, so an AI client may go to a page
/// without a question.
#[derive(Commands)]
#[commands(prefix = "greenhouse", uses(HouseCommand, PrefsCommand))]
enum GreenhouseCommand {
    /// Shows a page.
    #[command(view)]
    Show(Place),
    /// Shows the settings: Ctrl+Comma, as in every app.
    #[command(view, standard = Preferences)]
    ShowSettings,
    /// Shows the help: F1, as in every app.
    #[command(view, standard = Help)]
    ShowHelp,
    /// Reads a day of the chart.
    #[command(internal)]
    PickDay(Option<Date>),
    /// Picks beds.
    #[command(internal)]
    PickBeds(SelectionChange<BedId>),
}

struct Greenhouse {
    house: Shared<House>,
    prefs: Shared<Prefs>,
    place: Place,
    day: Option<Date>,
    beds: Selection<BedId>,
    help: RichText,
}

impl Greenhouse {
    fn at(place: Place) -> Greenhouse {
        Greenhouse {
            house: Shared::of_app(),
            prefs: Shared::of_app(),
            place,
            day: None,
            beds: Selection::default(),
            help: RichText::from_markdown(include_str!("../help/en-US.md")),
        }
    }

    fn days(&self) -> Element<GreenhouseCommand> {
        let (house, prefs) = (self.house.get(), self.prefs.get());
        let limit = rule_y(f64::from(prefs.limit)).label(t!("days-limit"));
        col![
            chart![
                line_mark(&house.days, |day| (day.date, day.warmest)).series(t!("days-warmest")),
                line_mark(&house.days, |day| (day.date, day.coldest)).series(t!("days-coldest")),
                prefs.show_limit.then_some(limit),
            ]
            // In the unit the setting has, wherever the person lives.
            .y_axis(Axis::y().format(|warmth| {
                format::measure(warmth, format::Unit::Celsius)
                    .exact()
                    .places(0)
                    .into()
            }))
            .selection(self.day, GreenhouseCommand::PickDay)
            // What the screen reader calls the chart.
            .describe(t!("days-chart"))
            .height(Length::Fixed(CHART)),
            text(t!("days-over", count = house.too_warm(prefs.limit))),
        ]
    }

    fn beds(&self) -> Element<GreenhouseCommand> {
        let picked = self.beds.keys().clone();
        let water = HouseCommand::Water {
            beds: picked.clone(),
        };
        let remove = HouseCommand::Remove { beds: picked };
        col![
            row![button(water), button(remove.clone())],
            table(
                Greenhouse::listed,
                [
                    table_column(t!("beds-name"), |window: &Greenhouse, bed: &BedId| {
                        text(window.bed(*bed, |bed| Text::data(&bed.name)))
                    }),
                    table_column(t!("beds-moisture"), |window: &Greenhouse, bed: &BedId| {
                        text(window.bed(*bed, |bed| {
                            let moisture = format::percent(f64::from(bed.moisture) / 100.0);
                            if bed.is_dry() {
                                t!("beds-dry", moisture = moisture)
                            } else {
                                moisture
                            }
                        }))
                    }),
                ],
            )
            .selection(&self.beds, GreenhouseCommand::PickBeds)
            .row_name(|window: &Greenhouse, bed: &BedId| {
                window.bed(*bed, |bed| Text::data(&bed.name))
            })
            .empty(text(t!("beds-none")).caption())
            .accessible_name(t!("place-beds"))
            // The Delete key removes what is picked.
            .offer(remove)
            .height(Length::Fixed(TABLE)),
        ]
    }

    /// The rows of the table.
    fn listed(&self) -> Keys<BedId> {
        self.house.get().beds.iter().map(|bed| bed.number).collect()
    }

    /// What `say` says of a bed.
    fn bed(&self, number: BedId, say: impl Fn(&Bed) -> Text) -> Text {
        let house = self.house.get();
        house.bed(number).map_or_else(|| Text::data(""), say)
    }

    fn settings(&self) -> Element<GreenhouseCommand> {
        let prefs = self.prefs.get();
        form![
            stepper(prefs.limit, PrefsCommand::Limit),
            toggle(prefs.show_limit, PrefsCommand::ShowLimit),
        ]
        .into_element()
    }
}

impl Component for Greenhouse {
    type Command = GreenhouseCommand;

    fn view(&self) -> Element<GreenhouseCommand> {
        let place = |icon, place: Place| nav_item(icon, place.title(), place);
        let page = match self.place {
            Place::Days => self.days(),
            Place::Beds => self.beds(),
            Place::Settings => self.settings(),
            Place::Help => rich_text(&self.help).into_element(),
        };
        let title = text(self.place.title()).title();
        nav_pane(
            &self.place,
            GreenhouseCommand::Show,
            [
                place("utilities-system-monitor", Place::Days),
                place("view-list-details", Place::Beds),
                place("preferences-system", Place::Settings),
                place("help-browser", Place::Help),
            ],
        )
        .beside(col![title, page].spacing(Space::Section))
        .height(Length::Fill)
    }

    fn run(&mut self, command: GreenhouseCommand, _cx: &mut Cx<Greenhouse>) {
        match command {
            GreenhouseCommand::Show(place) => self.place = place,
            GreenhouseCommand::ShowSettings => self.place = Place::Settings,
            GreenhouseCommand::ShowHelp => self.place = Place::Help,
            GreenhouseCommand::PickDay(day) => self.day = day,
            GreenhouseCommand::PickBeds(change) => self.beds.apply(change),
        }
    }
}

/// The tool with what `house` holds, open at `place`.
fn greenhouse(house: House, place: Place) -> App {
    App::new("org.example.greenhouse")
        .model(house)
        .stored::<Prefs>()
        .window(move || Greenhouse::at(place))
}

fn main() -> dukui::Result {
    greenhouse(House::found(), Place::Days).launch()
}
