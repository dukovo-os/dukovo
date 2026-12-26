//! The clock in the states a person sees it in, for `dukovo preview` and
//! `dukovo check`.

use super::*;

#[dukui::preview]
fn nothing_on_the_timer() -> Clock {
    Clock::default()
}

#[dukui::preview(page)]
fn a_minute_and_a_half_left() -> Clock {
    let ends = system::now().plus(Duration::from_secs(90));
    Clock {
        timer: Timer::Running { ends },
        rang: false,
    }
}

#[dukui::preview]
fn a_full_timer() -> Clock {
    Clock {
        timer: Timer::Stopped { left: MOST },
        rang: false,
    }
}

#[dukui::preview]
fn time_is_up() -> Clock {
    Clock {
        rang: true,
        ..Clock::default()
    }
}
