use dukui::access::Role;
use dukui::testing::{Answer, TestApp, json};

use super::*;

#[test]
fn each_page_opens_from_the_list_and_can_be_read_and_reached() {
    let mut app = TestApp::new(greenhouse(House::found(), Place::Days));
    for page in ["Days", "Beds", "Settings"] {
        app.click(Role::ListItem, page);
        app.expect(Role::Heading, page);
        app.check_accessibility();
    }
    app.press("F1");
    app.expect(Role::Heading, "Water the beds");
    app.press("Ctrl+,");
    app.expect(Role::Heading, "Settings");
}

#[test]
fn a_higher_limit_makes_fewer_days_too_warm() {
    let mut app = TestApp::new(greenhouse(House::found(), Place::Days));
    app.expect(Role::Label, "4 days were too warm.");
    app.run(PrefsCommand::Limit(45));
    app.expect(Role::Label, "No day was too warm.");
    assert_eq!(app.stored::<Prefs>().limit, 45);
}

#[test]
fn a_dry_bed_is_watered_and_undo_takes_it_back() {
    let mut app = TestApp::new(greenhouse(House::found(), Place::Beds));
    assert!(!app.find(Role::Button, "Water").is_enabled());
    app.click(Role::Row, "Cucumbers");
    app.click(Role::Button, "Water");
    app.expect(Role::Cell, "90%");
    app.press("Ctrl+Z");
    app.expect(Role::Cell, "18%, dry");
    app.press("Ctrl+Shift+Z");
    app.expect_none(Role::Cell, "18%, dry");
}

#[test]
fn a_bed_that_is_removed_comes_back_to_its_place() {
    let mut app = TestApp::new(greenhouse(House::found(), Place::Beds));
    app.click(Role::Row, "Cucumbers");
    app.press("Delete");
    app.expect_none(Role::Row, "Cucumbers");
    app.press("Ctrl+Z");
    let beds = Shared::<House>::of_app();
    assert_eq!(beds.get().beds[1].name, "Cucumbers");
}

#[test]
fn a_client_is_asked_about_as_each_command_s_class_says() {
    let mut app = TestApp::new(greenhouse(House::found(), Place::Days));
    let looks = app.mcp_call("greenhouse.show", json!({ "value": "beds" }));
    app.settle();
    assert!(looks.result().is_ok() && app.cards().is_empty());

    let changes = app.mcp_call("house.water", json!({ "beds": [2, 4] }));
    let card = app.card().expect("a change is asked about");
    assert_eq!(card.text, "Water Cucumbers and Peppers");
    assert!(card.relaxable);
    app.answer_card(Answer::Allow);
    app.settle();
    assert!(changes.result().is_ok());

    app.mcp_call("house.remove", json!({ "beds": [2] }));
    let card = app.card().expect("what a person would miss is asked about");
    assert!(!card.relaxable, "and each time");
}
