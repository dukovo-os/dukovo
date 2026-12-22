// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Lists in pages. A list is in a fixed order, and a page holds up to
//! [`PAGE_ITEMS`] items or [`PAGE_BYTES`] of JSON, then a cursor that
//! only the server can read ([`Sealer`]) says where the next one starts.
//! A server that seals no cursors answers every list in one page.

use serde_json::{Map, Value};

use crate::rpc::Error;
use crate::seal::Sealer;

/// The most items on a page.
pub const PAGE_ITEMS: usize = 1000;
/// The most bytes of JSON the items of a page come to. A single item
/// larger than this has a page of its own.
pub const PAGE_BYTES: usize = 2 * 1024 * 1024;

/// One page of a list.
#[derive(Debug)]
pub(crate) struct Page {
    /// Its items.
    pub items: Vec<Value>,
    /// Where the next page starts, when there is one.
    pub next: Option<String>,
}

/// The page of `items` that `params` ask for. `what` names the list, so a
/// cursor of one list does not open another, and `cursors` are what seals
/// one and the client it is sealed to.
///
/// # Errors
///
/// A cursor that is not the server's, or any cursor when the server seals
/// none.
pub(crate) fn page(
    items: impl ExactSizeIterator<Item = Value>,
    params: &Map<String, Value>,
    what: &str,
    cursors: Option<(&Sealer, &[u8])>,
    one_page: &str,
) -> Result<Page, Error> {
    let cursor = match params.get("cursor") {
        None | Some(Value::Null) => None,
        Some(cursor) => Some(cursor),
    };
    let Some((sealer, audience)) = cursors else {
        return match cursor {
            Some(_) => Err(Error::params(one_page)),
            None => Ok(Page { items: items.collect(), next: None }),
        };
    };
    let bad = || Error::params("the cursor is not one this server gave");
    let mut aad = audience.to_vec();
    aad.push(0);
    aad.extend_from_slice(what.as_bytes());
    let start = match cursor {
        None => 0,
        Some(cursor) => {
            let text = cursor.as_str().ok_or_else(bad)?;
            let plain = sealer.open(&aad, text).ok_or_else(bad)?;
            let plain: [u8; 8] = plain.try_into().map_err(|_| bad())?;
            usize::try_from(u64::from_le_bytes(plain)).map_err(|_| bad())?
        }
    };
    let total = items.len();
    let mut taken = Vec::new();
    let mut bytes = 0;
    for item in items.skip(start) {
        let size = item.to_string().len();
        if !taken.is_empty() && (taken.len() == PAGE_ITEMS || bytes + size > PAGE_BYTES) {
            break;
        }
        bytes += size;
        taken.push(item);
    }
    let end = start.saturating_add(taken.len());
    let next = if end < total {
        let sealed = sealer.seal(&aad, &(end as u64).to_le_bytes());
        Some(sealed.map_err(|_| Error::internal("no cursor can be made"))?)
    } else {
        None
    };
    Ok(Page { items: taken, next })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn asked(cursor: Option<&str>) -> Map<String, Value> {
        let mut params = Map::new();
        if let Some(cursor) = cursor {
            params.insert("cursor".into(), cursor.into());
        }
        params
    }

    fn numbers(count: usize) -> impl ExactSizeIterator<Item = Value> {
        (0..count).map(|n| json!(n))
    }

    #[test]
    fn a_long_list_comes_in_pages_of_a_thousand_in_its_order() {
        let sealer = Sealer::new().expect("random bytes");
        let read = |cursor: Option<&str>| {
            page(numbers(2500), &asked(cursor), "tools", Some((&sealer, b"c")), "one")
                .expect("a page")
        };
        let first = read(None);
        assert_eq!(first.items.len(), PAGE_ITEMS);
        let second = read(first.next.as_deref());
        assert_eq!(second.items[0], 1000);
        let last = read(second.next.as_deref());
        assert_eq!((last.items.len(), last.next), (500, None));
    }

    #[test]
    fn a_page_holds_two_megabytes_and_at_least_one_item() {
        let sealer = Sealer::new().expect("random bytes");
        let big = json!("x".repeat(PAGE_BYTES * 2 / 5));
        let list = vec![big.clone(), big.clone(), big.clone()];
        let first = page(list.into_iter(), &asked(None), "tools", Some((&sealer, b"c")), "one")
            .expect("a page");
        assert_eq!(first.items.len(), 2);
        assert!(first.next.is_some());
        let huge = vec![json!("x".repeat(PAGE_BYTES + 1))];
        let only = page(huge.into_iter(), &asked(None), "tools", Some((&sealer, b"c")), "one")
            .expect("a page");
        assert_eq!((only.items.len(), only.next), (1, None));
    }

    #[test]
    fn a_cursor_of_another_list_or_client_is_refused() {
        let sealer = Sealer::new().expect("random bytes");
        let first = page(numbers(1500), &asked(None), "tools", Some((&sealer, b"c")), "one")
            .expect("a page");
        let cursor = first.next.expect("more");
        for (what, audience) in [("prompts", &b"c"[..]), ("tools", b"d")] {
            let error =
                page(numbers(1500), &asked(Some(&cursor)), what, Some((&sealer, audience)), "one")
                    .expect_err("refused");
            assert_eq!(error.code, crate::rpc::PARAMS);
        }
        let error = page(numbers(1), &asked(Some("x")), "tools", None, "one page only")
            .expect_err("no cursors");
        assert_eq!(error.message, "one page only");
    }
}
