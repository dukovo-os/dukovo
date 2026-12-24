// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `dukovo mcp` as a client has it that starts it anywhere: the protocol,
//! the pages, and what is kept from it.

use serde_json::json;

use crate::client::Client;
use crate::computer::{Computer, SECRET};

#[test]
fn outside_an_app_s_folder_there_are_only_the_pages() {
    let computer = Computer::new();
    let mut client = Client::start(&computer, "elsewhere");
    assert_eq!(client.tools(), ["search_docs", "read_doc"]);
    for tool in ["check", "test", "list_previews", "picture_of_preview"] {
        let refused = client.ask("tools/call", &json!({ "name": tool, "arguments": {} }));
        assert!(refused.get("error").is_some(), "{refused}");
    }
}

#[test]
fn a_page_is_found_by_words_and_read_by_its_address() {
    let computer = Computer::new();
    let mut client = Client::start(&computer, "elsewhere");
    let (found, is_error) = client.text("search_docs", &json!({ "words": "button" }));
    assert!(!is_error && found.starts_with("Pages of SDK 1.1:\n"), "{found}");
    assert!(
        found.contains("- button (Function), `reference/button`: What button is about."),
        "{found}"
    );
    let read = client.text("read_doc", &json!({ "page": "reference/button" }));
    assert_eq!(read, ("# button\n\nWhat button is about. Then *more*.\n".into(), false));
    let (nothing, is_error) = client.text("search_docs", &json!({ "words": "buton" }));
    assert!(!is_error && nothing.starts_with("Nothing by that name."), "{nothing}");
    assert!(nothing.contains("`reference/button`"), "{nothing}");
}

#[test]
fn no_spelling_of_an_address_leads_out_of_the_pages_folder() {
    let computer = Computer::new();
    let mut client = Client::start(&computer, "elsewhere");
    let whole = computer.at("home/sdk/1.1/dev/secret");
    let whole = whole.to_str().unwrap();
    for address in [
        "../secret",
        "../secret.md",
        "..\\secret",
        "reference/../../secret",
        "reference/../button",
        "./../secret",
        "%2e%2e/secret",
        "..%2Fsecret",
        "index/../../secret",
        "index#/../../secret/..",
        "/etc/passwd",
        "C:\\Windows\\win.ini",
        "file:///etc/passwd",
        "\\\\?\\C:\\secret",
        "search-index.js",
        "CON",
        whole,
    ] {
        let (said, _) = client.text("read_doc", &json!({ "page": address }));
        assert!(!said.contains(SECRET), "{address} gives {said}");
        let is_index = address.starts_with("index#");
        assert_eq!(said.starts_with("# Write an app"), is_index, "{address}: {said}");
        assert_eq!(said.starts_with("there is no page"), !is_index, "{address}: {said}");
    }
}

/// An index that was tampered with, and a link where a page should be.
#[cfg(unix)]
#[test]
fn an_index_that_names_a_file_elsewhere_gives_nothing_of_it() {
    use dev_pages::{Index, Page};
    let computer = Computer::new();
    let docs = computer.at("home/sdk/1.1/dev/docs");
    let page = |path: &str| Page { title: path.into(), path: path.into(), ..Page::default() };
    let whole = computer.at("home/sdk/1.1/dev/secret");
    let whole = whole.to_str().unwrap();
    let pages = vec![page("../secret"), page(whole), page("link"), page("folder/secret")];
    std::fs::write(docs.join(dev_pages::FILE), Index { pages }.write()).unwrap();
    std::os::unix::fs::symlink("../secret.md", docs.join("link.md")).unwrap();
    std::os::unix::fs::symlink("..", docs.join("folder")).unwrap();
    let mut client = Client::start(&computer, "elsewhere");
    for address in ["../secret", whole, "link", "folder/secret"] {
        let (said, is_error) = client.text("read_doc", &json!({ "page": address }));
        assert!(is_error && !said.contains(SECRET), "{address} gives {said}");
    }
}

#[test]
fn what_is_wrong_with_a_message_is_answered_and_the_server_goes_on() {
    let computer = Computer::new();
    let mut client = Client::start(&computer, "elsewhere");
    client.send("this is no message");
    let refused = client.wait(|message| message.get("error").is_some());
    assert!(refused["error"]["code"].is_i64(), "{refused}");
    for arguments in [json!({}), json!({ "page": 1 }), json!({ "page": "a", "folder": "/" })] {
        let (why, is_error) = client.text("read_doc", &arguments);
        assert!(is_error && why.contains("what the tool takes"), "{why}");
    }
    assert!(client.ask("resources/list", &json!({})).get("error").is_some());
    assert_eq!(client.ask("ping", &json!({}))["result"], json!({}));
}

#[test]
fn it_ends_with_its_input_and_says_nothing_besides_the_protocol() {
    let computer = Computer::new();
    let mut client = Client::start(&computer, "elsewhere");
    // Its answers are not read before it is to end.
    for _ in 0..20 {
        client.begin_call("search_docs", &json!({ "words": "button" }));
    }
    let (status, said) = client.close();
    assert!(status.success(), "{status}");
    assert_eq!(said, "");
}

#[test]
fn without_the_pages_it_says_how_to_get_them() {
    let computer = Computer::new();
    std::fs::remove_dir_all(computer.at("home/sdk")).unwrap();
    let mut client = Client::start(&computer, "elsewhere");
    let (why, is_error) = client.text("search_docs", &json!({ "words": "button" }));
    assert!(is_error && why.contains("`dukovo sdk install`"), "{why}");
}
