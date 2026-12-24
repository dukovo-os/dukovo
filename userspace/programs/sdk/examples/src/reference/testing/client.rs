// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The app used by a client, and what it leaves behind.

use dukui::access::Role;
use dukui::testing::{
    Answer, CallResult, ChainMark, ChainRecord, DialogKind, ShownCard, SignOut, TestApp, TestCall,
    json,
};

use super::chores::{HouseworkCommand, Chores};

#[test]
fn a_client_s_clear_is_asked_about() {
    let mut app = TestApp::showing(Chores::default());
    // ANCHOR: TestCall
    let call: TestCall = app.mcp_call("housework.clear", json!({}));
    // ANCHOR_END: TestCall
    // ANCHOR: ShownCard
    // ANCHOR: Answer
    let card: Option<ShownCard> = app.card();
    assert_eq!(card.map(|card| card.command), Some("housework.clear".to_owned()));
    app.answer_card(Answer::Allow);
    // ANCHOR_END: Answer
    // ANCHOR_END: ShownCard
    // ANCHOR: CallResult
    let result: CallResult = call.result();
    assert!(result.is_ok(), "{}", result.text());
    // ANCHOR_END: CallResult
}

#[test]
fn a_client_s_chain_leaves_a_record_and_a_mark() {
    let mut app = TestApp::showing(Chores::default());
    app.mcp_call("housework.add", json!({}));
    app.answer_card(Answer::Allow);
    // ANCHOR: ChainRecord
    let chain: Option<ChainRecord> = app.last_chain();
    assert_eq!(chain.map(|chain| chain.commands), Some(vec!["housework.add"]));
    // ANCHOR_END: ChainRecord
    // ANCHOR: ChainMark
    let marks: Vec<ChainMark> = app.last_chain().map_or_else(Vec::new, |chain| chain.marks);
    assert!(marks.is_empty(), "nothing was sent on");
    // ANCHOR_END: ChainMark
}

#[test]
fn a_sign_in_is_one_of_the_person_s_dialogs() {
    let mut app = TestApp::showing(Chores::default());
    app.run(HouseworkCommand::SignIn);
    // ANCHOR: DialogKind
    assert_eq!(app.open_dialog(), Some(DialogKind::SignIn));
    // ANCHOR_END: DialogKind
}

#[test]
fn a_sign_out_is_not_held_back() {
    let mut app = TestApp::showing(Chores::default());
    app.click(Role::Button, "Add");
    // ANCHOR: SignOut
    let told: SignOut = app.sign_out();
    assert!(told.unsaved.is_empty());
    // ANCHOR_END: SignOut
}
