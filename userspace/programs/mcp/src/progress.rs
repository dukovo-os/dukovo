// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Progress of an open request, which the client asked for with a
//! `progressToken`. MCP wants each notice to say more than the last, and
//! none after the answer; what is here sees to the first, and the
//! connection to the second.

use serde_json::{Value, json};

/// The step by which a notice passes the last one, when what is reported
/// is no higher: a wait that has nothing to count yet still moves.
const STEP: f64 = 0.001;

/// The progress of one request.
#[derive(Debug, Default)]
pub(crate) struct Progress {
    /// The client's token, when it gave one.
    token: Option<Value>,
    /// The highest value sent.
    last: Option<f64>,
}

impl Progress {
    /// The progress of a request whose parameters are `meta`'s.
    pub(crate) fn of(meta: Option<&Value>) -> Progress {
        let token = meta
            .and_then(|meta| meta.get("progressToken"))
            .filter(|token| token.is_string() || token.is_i64() || token.is_u64())
            .cloned();
        Progress { token, last: None }
    }

    /// The notice's parameters for `fraction` of the whole, or nothing
    /// when the client asked for none or `fraction` is no number.
    pub(crate) fn notice(&mut self, fraction: f64, message: Option<&str>) -> Option<Value> {
        let token = self.token.clone()?;
        if !fraction.is_finite() {
            return None;
        }
        let mut value = fraction.clamp(0.0, 1.0);
        if let Some(last) = self.last
            && value <= last
        {
            value = last + STEP;
        }
        self.last = Some(value);
        let mut params = json!({ "progressToken": token, "progress": value });
        if value <= 1.0 {
            params["total"] = json!(1.0);
        }
        if let Some(message) = message {
            params["message"] = message.into();
        }
        Some(params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_only_grows() {
        let mut progress = Progress::of(Some(&json!({ "progressToken": "t" })));
        let value = |params: Option<Value>| params.expect("a notice")["progress"].as_f64();
        assert_eq!(value(progress.notice(0.0, None)), Some(0.0));
        assert_eq!(value(progress.notice(0.0, None)), Some(STEP));
        assert_eq!(value(progress.notice(0.5, None)), Some(0.5));
        assert_eq!(value(progress.notice(0.2, None)), Some(0.5 + STEP));
        assert_eq!(value(progress.notice(7.0, None)), Some(1.0));
        let past = progress.notice(1.0, Some("done")).expect("a notice");
        assert!(past.get("total").is_none());
        assert_eq!(past["message"], "done");
        assert_eq!(progress.notice(f64::NAN, None), None);
    }

    #[test]
    fn no_token_means_no_notice() {
        for meta in [None, Some(json!({})), Some(json!({ "progressToken": 1.5 }))] {
            assert_eq!(Progress::of(meta.as_ref()).notice(0.5, None), None);
        }
    }
}
