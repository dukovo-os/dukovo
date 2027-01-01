//! The greenhouse itself: what the pages show, and what a person, a script or
//! an AI client can do with it. Nothing here knows of a window.

use dukui::prelude::*;
use dukui::serde::{Deserialize, Serialize};

/// Below this many percent a bed is dry.
const DRY: u8 = 30;

/// How moist a bed is once it is watered.
const WATERED: u8 = 90;

/// The coldest and the warmest of a day, in degrees Celsius.
#[derive(Clone, Deserialize)]
#[serde(crate = "dukui::serde")]
pub struct Day {
    pub date: Date,
    pub coldest: f64,
    pub warmest: f64,
}

/// A bed's number, which no other bed gets. A card for the person says its
/// name instead (`Names`, below).
#[derive(CommandArg, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BedId(pub u32);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(crate = "dukui::serde")]
pub struct Bed {
    pub number: BedId,
    pub name: String,
    /// In percent.
    pub moisture: u8,
}

impl Bed {
    pub fn is_dry(&self) -> bool {
        self.moisture < DRY
    }
}

/// What can be done with the greenhouse. Each command has a class, which says
/// what happens when an AI client asks for it:
///
/// - Changes, the usual one: the person is asked, and may say "Don't ask again".
/// - Always asked: `destructive`, for what a person would miss.
/// - Never offered: `internal`, for what only the app's own code sends.
///
/// The two others are not here. A client may run what only looks, such as
/// going to a page, without a question: `view`, as in `main.rs`. What reads the
/// person's own things is a query: `beds`, below.
#[derive(Commands)]
#[commands(model = House, prefix = "house")]
pub enum HouseCommand {
    /// Waters beds. Undo takes it back.
    Water { beds: Keys<BedId> },
    /// Takes beds off the list. Undo puts them back.
    #[command(destructive, standard = Delete)]
    Remove { beds: Keys<BedId> },
    /// Puts beds back as they were.
    #[command(internal)]
    PutBack(Vec<Bed>),
}

pub struct House {
    pub days: Rows<Day>,
    pub beds: Vec<Bed>,
}

impl House {
    /// The greenhouse as the tool finds it.
    ///
    /// These rows are made up. Read yours here instead: a file, a sensor, a
    /// service. Where that takes a while, start with none, read in a task
    /// (`cx.spawn_blocking`) and let the command it sends bring the rows.
    /// The previews and the tests go on with the files.
    pub fn found() -> House {
        House {
            days: Rows::from(sample_rows!("previews/days.csv")),
            beds: sample_rows!("previews/beds.csv"),
        }
    }

    pub fn bed(&self, number: BedId) -> Option<&Bed> {
        self.beds.iter().find(|bed| bed.number == number)
    }

    /// How many days had `limit` or more.
    pub fn too_warm(&self, limit: u8) -> usize {
        let limit = f64::from(limit);
        self.days.iter().filter(|day| day.warmest >= limit).count()
    }

    /// The beds of `picked` as they are.
    fn picked(&self, picked: &Keys<BedId>) -> Vec<Bed> {
        let picked = |bed: &&Bed| picked.contains(&bed.number);
        self.beds.iter().filter(picked).cloned().collect()
    }
}

impl Model for House {
    type Command = HouseCommand;

    fn declare(d: &mut Declare<House>) {
        d.names::<BedId>().queries();
    }

    fn run(&mut self, command: HouseCommand, cx: &mut ModelCx<House>) {
        match command {
            HouseCommand::Water { beds } => {
                cx.undo(HouseCommand::PutBack(self.picked(&beds)));
                for bed in &mut self.beds {
                    if beds.contains(&bed.number) {
                        bed.moisture = bed.moisture.max(WATERED);
                    }
                }
            }
            HouseCommand::Remove { beds } => {
                cx.undo(HouseCommand::PutBack(self.picked(&beds)));
                self.beds.retain(|bed| !beds.contains(&bed.number));
            }
            HouseCommand::PutBack(beds) => {
                let numbers: Keys<BedId> = beds.iter().map(|bed| bed.number).collect();
                let were = self.picked(&numbers);
                // Redo waters the beds again, or takes them away again.
                self.beds.retain(|bed| !numbers.contains(&bed.number));
                self.beds.extend(beds);
                self.beds.sort_by_key(|bed| bed.number);
                cx.undo(if were.is_empty() {
                    HouseCommand::Remove { beds: numbers }
                } else {
                    HouseCommand::PutBack(were)
                });
            }
        }
    }

    /// Why a command cannot run now, which its button shows.
    fn command_state(&self, command: &HouseCommand) -> CommandState {
        match command {
            HouseCommand::Water { beds } | HouseCommand::Remove { beds }
                if self.picked(beds).is_empty() =>
            {
                CommandState::unavailable(t!("beds-nothing-picked"))
            }
            HouseCommand::Water { beds }
                if self.picked(beds).iter().all(|bed| bed.moisture >= WATERED) =>
            {
                CommandState::unavailable(t!("beds-nothing-dry"))
            }
            _ => CommandState::available(),
        }
    }
}

impl Names<BedId> for House {
    fn name(&self, bed: &BedId) -> Option<Text> {
        self.bed(*bed).map(|bed| Text::data(&bed.name))
    }
}

/// A bed as a client is told of it.
#[derive(QueryValue)]
pub struct ToldBed {
    pub number: BedId,
    /// The person wrote it, so it is told as their words and not the app's.
    pub name: Quoted,
    pub moisture: u8,
}

#[queries]
impl House {
    /// Each bed, with its name and how moist it is in percent.
    // It is the person's own, so they are asked first.
    #[query(sensitive)]
    fn beds(&self) -> Vec<ToldBed> {
        let told = |bed: &Bed| ToldBed {
            number: bed.number,
            name: Quoted::new(&bed.name),
            moisture: bed.moisture,
        };
        self.beds.iter().map(told).collect()
    }
}
