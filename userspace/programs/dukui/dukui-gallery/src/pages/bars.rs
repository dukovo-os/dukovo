// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Bars page.

use dukui::icon::decorative;
use dukui::menu;
use dukui::prelude::*;
use dukui::sheet;

use crate::code::LookCommand;

use super::{beside, shown};

#[derive(Default)]
pub struct Bars {
    popover: bool,
    asking: bool,
    /// The new name while the dialog asks for it.
    typed: Option<String>,
    /// The code of a sign-in while its sheet shows it.
    code: Option<Part<SignInCode>>,
    deleted: u32,
    hint: bool,
}

#[derive(Commands)]
#[commands(uses(LookCommand))]
pub enum BarsCommand {
    /// Opens or closes the popover.
    Popover(bool),
    /// Adds one to the count, from the command bar.
    #[command(icon = "folder-new")]
    Add,
    /// Shows an unavailable entry of the command bar.
    #[command(icon = "edit-delete")]
    Empty,
    /// Sets the count to none, from the info bar.
    #[command(icon = "drive-harddisk")]
    Free,
    /// Opens the dialog that asks before deleting.
    #[command(icon = "edit-delete")]
    Ask,
    /// Closes the dialog.
    #[command(internal)]
    Cancel,
    /// Asks for a new name.
    Rename,
    /// Types the new name.
    #[command(view)]
    Name(String),
    /// Takes the new name.
    Take,
    /// Shows the code of a sign-in.
    SignIn,
    /// Counts one deletion.
    Delete,
    /// Shows an unavailable command.
    Locked,
    /// Shows an unavailable popover.
    LockedPopover(bool),
    /// Shows a note at the window's foot.
    Copy,
    /// Deletes a note and offers to undo it.
    Discard,
    /// Brings the discarded note back.
    #[command(internal)]
    Restore,
    /// Shows the teaching tip.
    Hint,
    /// Answers the teaching tip.
    Good,
    /// Asks for no more teaching tips.
    NoMore,
}

impl Bars {
    fn question(&self) -> Option<Dialog<BarsCommand>> {
        self.asking.then(|| {
            task_dialog(t!("bars-question"))
                .picture(decorative("image-x-generic"))
                .content(t!("bars-question-says", item = t!("bars-item")))
                .filled_in_strong()
                .button(BarsCommand::Delete)
                .on_cancel(BarsCommand::Cancel)
        })
    }

    fn new_name(&self) -> Option<Dialog<BarsCommand>> {
        self.typed.as_ref().map(|typed| {
            dialog(form![text_field(typed, BarsCommand::Name)])
                .button(BarsCommand::Take)
                .primary()
                .on_cancel(BarsCommand::Cancel)
        })
    }
}

/// The code that a server would give, for a quarter of an hour.
fn code(now: DateTime) -> SignInCode {
    let page = Url::parse("https://example.org/device").expect("an address");
    SignInCode::new("WDJB-MJHT", &page, now + Duration::from_mins(15))
}

impl Component for Bars {
    type Command = BarsCommand;

    fn view(&self) -> Element<BarsCommand> {
        col![
            shown(
                t!("caption-menu-bar"),
                menu_bar![
                    menu![
                        t!("bars-file"),
                        menu::item(BarsCommand::Add),
                        menu::item(BarsCommand::Ask),
                        menu::item(BarsCommand::Locked)
                    ],
                    menu::window![],
                ]
            ),
            shown(
                t!("caption-command"),
                command_bar![menu::item(BarsCommand::Add), menu::item(BarsCommand::Empty)]
            ),
            shown(
                t!("caption-info"),
                col![
                    info_bar(InfoKind::Warning, t!("bars-info")).command(BarsCommand::Free),
                    info_bar(InfoKind::Warning, t!("bars-info")).command(BarsCommand::Locked),
                ]
            ),
            shown(
                t!("caption-status-bar"),
                status_bar![text(t!("bars-deleted", count = self.deleted))]
            ),
            beside(
                t!("caption-popover"),
                popover_button(self.popover, BarsCommand::Popover, || text(t!("bars-tip"))
                    .into_element())
                .content(text(t!("bars-details"))),
                popover_button(false, BarsCommand::LockedPopover, || text(t!("bars-tip"))
                    .into_element())
                .content(text(t!("bars-details"))),
            ),
            beside(
                t!("caption-dialog"),
                col![button(BarsCommand::Ask)].dialog(self.question()),
                button(BarsCommand::Locked)
            ),
            shown(
                t!("caption-asking-dialog"),
                col![button(BarsCommand::Rename)].dialog(self.new_name()),
            ),
            shown(
                t!("caption-code-sheet"),
                col![button(BarsCommand::SignIn)].dialog(
                    part!(self.code).map(|code| code_sheet(code).on_cancel(BarsCommand::Cancel))
                ),
            ),
            shown(
                t!("caption-sheet"),
                sheet(
                    t!("bars-hint-title"),
                    col![
                        text(t!("bars-hint-words")),
                        button_row![button(BarsCommand::Good).primary()],
                    ]
                    .padding(Space::Margin),
                )
            ),
            beside(t!("caption-toast"), button(BarsCommand::Copy), button(BarsCommand::Locked)),
            beside(t!("caption-undo"), button(BarsCommand::Discard), button(BarsCommand::Locked)),
            shown(
                t!("caption-teaching"),
                button(BarsCommand::Hint).teaching_tip(
                    self.hint,
                    teaching_tip(t!("bars-hint-title"), t!("bars-hint-words"))
                        .dismiss(BarsCommand::Good)
                        .no_more(BarsCommand::NoMore),
                )
            ),
        ]
    }

    fn run(&mut self, command: BarsCommand, cx: &mut Cx<Bars>) {
        match command {
            BarsCommand::Popover(open) => self.popover = open,
            BarsCommand::Hint => self.hint = true,
            BarsCommand::Good | BarsCommand::NoMore => self.hint = false,
            BarsCommand::Ask => self.asking = true,
            BarsCommand::Cancel => {
                (self.asking, self.typed, self.code) = (false, None, None);
            }
            BarsCommand::Rename => self.typed = Some(String::new()),
            BarsCommand::Name(name) => self.typed = Some(name),
            BarsCommand::Take => self.typed = None,
            BarsCommand::SignIn => self.code = Some(Part::new(code(cx.now()))),
            BarsCommand::Delete => {
                self.asking = false;
                self.deleted += 1;
            }
            BarsCommand::Add => self.deleted += 1,
            BarsCommand::Free => self.deleted = 0,
            BarsCommand::Copy => _ = cx.show_note(t!("bars-copied")),
            BarsCommand::Discard => {
                self.deleted += 1;
                cx.undo(BarsCommand::Restore);
                cx.offer_undo(t!("bars-discarded"));
            }
            BarsCommand::Restore => {
                self.deleted = self.deleted.saturating_sub(1);
                cx.undo(BarsCommand::Discard);
            }
            BarsCommand::Locked | BarsCommand::LockedPopover(_) | BarsCommand::Empty => {}
        }
    }

    fn command_state(&self, command: &BarsCommand) -> CommandState {
        match command {
            BarsCommand::Locked | BarsCommand::LockedPopover(_) | BarsCommand::Empty => {
                CommandState::unavailable(t!("unavailable-reason"))
            }
            _ => CommandState::available(),
        }
    }
}
