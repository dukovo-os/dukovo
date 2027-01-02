//! The settings. DukUI keeps them in `prefs.toml` in the app's data folder,
//! and makes a command for each field.

use dukui::prelude::*;

#[derive(Stored, Settings, Clone)]
#[stored(name = "prefs")]
#[settings(prefix = "prefs")]
pub struct Prefs {
    /// The degrees Celsius from which a day is too warm.
    #[setting(range = 15..=45)]
    pub limit: u8,

    /// Whether the chart shows the limit.
    pub show_limit: bool,
}

/// What a person sees before they change anything.
impl Default for Prefs {
    fn default() -> Prefs {
        Prefs {
            limit: 30,
            show_limit: true,
        }
    }
}
