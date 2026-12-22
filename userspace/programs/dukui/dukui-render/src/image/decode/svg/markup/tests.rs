// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use super::ordinary;

/// `count` attributes, or declarations of a namespace, by `write`.
fn many(count: usize, write: impl Fn(usize) -> String) -> String {
    (0..count).map(write).collect::<Vec<_>>().join(" ")
}

#[test]
fn an_element_of_too_many_attributes_is_refused() {
    let with = |count| format!("<svg {}/>", many(count, |at| format!("a{at}='>'")));
    assert!(ordinary(with(128).as_bytes()));
    assert!(!ordinary(with(129).as_bytes()));
    let each = format!(
        "<svg>{}</svg>",
        format!("<g {}/>", many(100, |at| format!("a{at}=''"))).repeat(50)
    );
    assert!(ordinary(each.as_bytes()), "each element has attributes of its own");
}

#[test]
fn a_file_that_declares_too_many_namespaces_is_refused() {
    let nested = |count| {
        let open = many(count, |at| format!("<g xmlns:n{at} = 'urn:{at}'>"));
        format!("<svg>{open}{}</svg>", "</g>".repeat(count))
    };
    assert!(ordinary(nested(64).as_bytes()));
    assert!(!ordinary(nested(65).as_bytes()));
    let again = "<g xmlns='urn:a' xmlns:x='urn:x'/>".repeat(1000);
    assert!(ordinary(format!("<svg>{again}</svg>").as_bytes()), "the same two");
}

#[test]
fn elements_nested_too_deep_are_refused_whatever_stands_between_them() {
    let nested = |depth, between: &str| {
        format!("{}{}", format!("<x>{between}").repeat(depth), "</x>".repeat(depth))
    };
    assert!(ordinary(nested(256, "").as_bytes()));
    assert!(!ordinary(nested(257, "").as_bytes()));
    for between in ["<!-- </x> -->", "<![CDATA[</x>]]>", "<?a </x>?>", "<y a='</x>'/>"] {
        assert!(ordinary(nested(256, between).as_bytes()), "{between}");
        assert!(!ordinary(nested(257, between).as_bytes()), "{between}");
    }
}

#[test]
fn a_document_type_hides_no_markup() {
    let with = |entity: &str| format!("<!DOCTYPE svg [<!ENTITY a \"{entity}\">]><svg>&a;</svg>");
    assert!(ordinary(with("plain").as_bytes()));
    assert!(!ordinary(with("<g><g>").as_bytes()));
    let inside = format!("<!DOCTYPE svg [<!ENTITY a 'b'>]>{}", "<x>".repeat(257));
    assert!(!ordinary(inside.as_bytes()));
    // Declarations that the reader of the file passes over to the first `>`.
    for passed in ["<!ELEMENT a ' >", "<!ATTLIST a [ <!-- >", "<!NOTATION a \"<![CDATA[ >"] {
        let with = |depth| format!("<!DOCTYPE svg [{passed}]>{}-->", "<x>".repeat(depth));
        assert!(ordinary(with(256).as_bytes()), "{passed}");
        assert!(!ordinary(with(257).as_bytes()), "{passed}");
    }
}

#[test]
fn a_file_longer_than_any_drawing_is_refused() {
    assert!(!ordinary(" ".repeat((16 << 20) + 1).as_bytes()));
}
