// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The last changes of the two settings that stand in no file of the
//! desktop's: the power mode, which sessiond(8) keeps, and do not disturb,
//! which notifyd(8) does. Each says who changed it last, for as long as that
//! holds, and "Changed lately" lists them among the others.
//!
//! That an AI client asked is what the program said that made the change, and
//! any program of the person's could say it ([`Asker`]). So its name stands
//! there as what was said, and not as who did it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dukui::{Text, t};
use notifications::{Asker, Change};
use settings_file::lately;

use super::{notifications as notes, power};
use crate::changed::{Line, Service, What};
use crate::computer::Computer;

/// The last change of each, the newest first, but for one that is older than
/// what is noted in a file is kept. It asks both services, so it is for a
/// thread that may wait. A service that does not answer has none.
pub(crate) fn lines(computer: &Computer) -> Vec<Line> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs();
    let mut lines: Vec<Line> =
        power_mode(computer).into_iter().chain(do_not_disturb(computer)).collect();
    lines.retain(|line| now.saturating_sub(line.at) <= lately::KEPT);
    lines.sort_by_key(|line| std::cmp::Reverse(line.at));
    lines
}

/// `lines` with those of the services `its` at their places, the newest first.
pub(crate) fn among(lines: Vec<Line>, its: &[Line]) -> Vec<Line> {
    let mut all: Vec<Line> = lines.into_iter().chain(its.iter().cloned()).collect();
    // The sort keeps the order of those of one second.
    all.sort_by_key(|line| std::cmp::Reverse(line.at));
    all
}

/// Has `service` put its setting back.
///
/// # Errors
///
/// Why it did not.
pub(crate) fn put_back(computer: &Computer, service: Service) -> Result<(), Text> {
    match service {
        Service::PowerMode(mode) => {
            power::mode_of(&computer.sessiond, &format!("power-mode {}", mode.name())).map(drop)
        }
        Service::DoNotDisturb => notes::make(&computer.notifyd, vec![Change::DoNotDisturbBack]),
    }
}

/// Who made a change that a program said `client` asked for.
fn said_to_be(client: &Asker) -> Text {
    t!("lately-said", name = Text::data(client.name()))
}

fn line(at: u64, client: Option<&Asker>, what: What, service: Service) -> Line {
    Line {
        number: 0,
        others: Vec::new(),
        at,
        who: client.map_or_else(|| t!("lately-person"), said_to_be),
        client: client.map(|client| client.key().to_owned()),
        icon: if client.is_some() { "starred" } else { "avatar-default" },
        what: vec![what],
        can_go_back: true,
        of_computer: true,
        service: Some(service),
    }
}

fn power_mode(computer: &Computer) -> Option<Line> {
    let now = power::mode_of(&computer.sessiond, "power-mode").ok()??;
    let changed = now.changed?;
    let [from, to] = [changed.from, changed.to].map(power::mode_name);
    let what = What {
        title: t!("power-mode"),
        page: Some(power::PAGE.id),
        words: t!("client-from-to", from = from, to = to),
    };
    let service = Service::PowerMode(changed.from);
    let line = line(changed.at, changed.client.as_ref(), what, service);
    Some(Line { can_go_back: now.may_change, ..line })
}

fn do_not_disturb(computer: &Computer) -> Option<Line> {
    let turned = notes::hear(&computer.notifyd).ok()?.do_not_disturb.turned?;
    let said = |on: bool| if on { t!("setting-on") } else { t!("setting-off") };
    let what = What {
        title: t!("do-not-disturb"),
        page: Some(notes::PAGE.id),
        words: t!("client-from-to", from = said(turned.was_on), to = said(!turned.was_on)),
    };
    let at = u64::try_from(turned.at).ok()?;
    Some(line(at, turned.client.as_ref(), what, Service::DoNotDisturb))
}
