// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The bridge: the commands that a web page asks the app for (section 22.9
//! of the design).
//!
//! A page reaches less than a client does: only commands marked
//! `#[command(bridge)]`, and only of the component that shows the page or of
//! a model that its view names there. From then on its call goes the way of
//! any command, in a chain whose origin is the page. `runtime/asking.rs`
//! holds it for the person's yes where its marks want one, each time anew,
//! and here it is watched until it is over and the page has its answer.
//!
//! The engine has checked the page's origin against the source's list. The
//! actions service checks it again, by what the app's signed manifest lists,
//! before it shows a card.

use std::sync::Arc;

use dukui_actions_protocol::End;
use serde_json::Value;

use super::awaited::Awaited;
use crate::chain::Chain;
use crate::element::Node;
use crate::ids::InstanceId;
use crate::runtime::Runtime;
use crate::runtime::takers::{Taker, Took};
use crate::web::{PageCall, PageCaller};
use crate::{Origin, log};

/// The most calls of the app's pages that run or wait at once.
const OPEN_MOST: usize = 64;

/// The calls of the app's pages that have no answer yet.
#[derive(Default)]
pub(crate) struct Bridge(Vec<Open>);

struct Open {
    caller: PageCaller,
    awaited: Awaited,
}

impl Runtime {
    /// Begins `call`, of the page that the element at `path` of `view`, the
    /// view of the window whose root is `root`, shows; or tells the page why
    /// not.
    pub(crate) fn page_called(&mut self, at: (InstanceId, &Node, &[usize]), call: PageCall) {
        let PageCall { caller, origin, command, arguments } = call;
        if self.bridge.0.len() >= OPEN_MOST {
            return caller.refuse("The app is busy with other calls.");
        }
        let taker = self.taking_beside(at, &command, &arguments);
        let (to, command) = match taker {
            Some(Taker { to, took: Took::Command(Ok(command)), .. })
                if command.attributes().bridge =>
            {
                (to, command)
            }
            // The page is not told which, for it may be a command that the
            // app keeps from pages. The log tells the developer.
            taker => {
                if let Some(Taker { took: Took::Command(Err(why)), .. }) = taker {
                    log::info(format_args!("a page calls {command} with other arguments: {why}"));
                }
                return caller.refuse("The app offers pages no such command.");
            }
        };
        if self.is_ready(to) != Some(true) {
            return caller.refuse("The app is not ready yet.");
        }
        let chain = Arc::new(Chain::bridged(Origin::page(&origin), &*command));
        let awaited = Awaited::of(&*command, Arc::clone(&chain));
        self.queue_call(to, command, &chain);
        self.bridge.0.push(Open { caller, awaited });
    }

    /// Answers the pages whose calls are over, and gives up those that no
    /// page waits for any more.
    pub(crate) fn answer_pages(&mut self) {
        for mut open in std::mem::take(&mut self.bridge.0) {
            if !open.caller.waits() {
                open.awaited.give_up(self);
            }
            let Some(end) = open.awaited.end(self) else {
                self.bridge.0.push(open);
                continue;
            };
            let chain = &open.awaited.chain;
            if let Origin::Page(site) = chain.origin() {
                self.name_step(chain, site.as_str());
            }
            self.end_call(chain);
            match reply(end) {
                Ok(value) => open.caller.answer(&value),
                Err(why) => open.caller.refuse(&why),
            }
        }
    }
}

/// What the page's promise gives at `end`: the reply of a command that
/// `returns` one, nothing for any other, or why there is none.
fn reply(end: End) -> Result<Value, String> {
    let why = match end {
        End::Value { value } => return Ok(value),
        End::Done { .. } => return Ok(Value::Null),
        End::Refused { why } | End::Managed { why, .. } | End::Failed { why } => why,
        End::Declined => "The person declined.".to_owned(),
        End::Stopped { why } => why.unwrap_or_else(|| "The app stopped it.".to_owned()),
        End::Ambiguous { .. } | End::NoTarget | End::Loading | End::TookTooLong | End::NotNow => {
            "The app can't do this now.".to_owned()
        }
    };
    Err(why)
}
