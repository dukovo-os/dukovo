// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Resources and resource templates: how the lists show them, and what a
//! read answers.

use serde_json::{Value, json};

use crate::content::{Icon, put_audience, put_icons, put_text};
use crate::prompt::Role;

/// A resource, as `resources/list` shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Resource {
    /// Its address.
    pub uri: String,
    /// The name a program reads.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// What it holds.
    pub description: Option<String>,
    /// Its media type.
    pub mime_type: Option<String>,
    /// Its size in bytes.
    pub size: Option<u64>,
    /// Its icons.
    pub icons: Vec<Icon>,
    /// Whom it is for; empty when that is not said.
    pub audience: Vec<Role>,
}

impl Resource {
    /// The resource as JSON.
    pub(crate) fn json(&self) -> Value {
        let mut object = json!({ "uri": self.uri, "name": self.name });
        put_text(&mut object, "title", self.title.as_deref());
        put_text(&mut object, "description", self.description.as_deref());
        put_text(&mut object, "mimeType", self.mime_type.as_deref());
        if let Some(size) = self.size {
            object["size"] = size.into();
        }
        put_icons(&mut object, &self.icons);
        put_audience(&mut object, &self.audience);
        object
    }
}

/// A resource whose address has variables, as `resources/templates/list`
/// shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceTemplate {
    /// Its address, with variables in braces (RFC 6570).
    pub uri_template: String,
    /// The name a program reads.
    pub name: String,
    /// The name a person reads.
    pub title: Option<String>,
    /// What it holds.
    pub description: Option<String>,
    /// The media type of what any such address holds.
    pub mime_type: Option<String>,
    /// Its icons.
    pub icons: Vec<Icon>,
    /// Whom it is for; empty when that is not said.
    pub audience: Vec<Role>,
}

impl ResourceTemplate {
    /// The template as JSON.
    pub(crate) fn json(&self) -> Value {
        let mut object = json!({ "uriTemplate": self.uri_template, "name": self.name });
        put_text(&mut object, "title", self.title.as_deref());
        put_text(&mut object, "description", self.description.as_deref());
        put_text(&mut object, "mimeType", self.mime_type.as_deref());
        put_icons(&mut object, &self.icons);
        put_audience(&mut object, &self.audience);
        object
    }
}

/// The content of one resource.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// Text.
    Text(String),
    /// Bytes, which go out in base64.
    Blob(Vec<u8>),
}

/// One item of what a read answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    /// The resource's address.
    pub uri: String,
    /// Its media type.
    pub mime_type: Option<String>,
    /// What it holds.
    pub body: Body,
}

impl Contents {
    /// The item as JSON.
    pub(crate) fn json(&self) -> Value {
        use base64::Engine as _;
        let mut object = json!({ "uri": self.uri });
        put_text(&mut object, "mimeType", self.mime_type.as_deref());
        match &self.body {
            Body::Text(text) => object["text"] = text.as_str().into(),
            Body::Blob(bytes) => {
                object["blob"] = base64::engine::general_purpose::STANDARD.encode(bytes).into();
            }
        }
        object
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resource_and_its_contents_have_only_the_members_they_are_given() {
        let resource = Resource { uri: "a:b".into(), name: "b".into(), ..Resource::default() };
        assert_eq!(resource.json(), json!({ "uri": "a:b", "name": "b" }));
        let blob = Contents { uri: "a:b".into(), mime_type: None, body: Body::Blob(vec![0, 255]) };
        assert_eq!(blob.json(), json!({ "uri": "a:b", "blob": "AP8=" }));
        let text = Contents {
            uri: "a:b".into(),
            mime_type: Some("text/plain".into()),
            body: Body::Text("hi".into()),
        };
        assert_eq!(text.json(), json!({ "uri": "a:b", "mimeType": "text/plain", "text": "hi" }));
    }

    #[test]
    fn a_resource_and_a_template_say_whom_they_are_for() {
        let audience = vec![Role::User, Role::Assistant];
        let resource = Resource {
            uri: "a:b".into(),
            name: "b".into(),
            audience: audience.clone(),
            ..Resource::default()
        };
        let annotations = json!({ "audience": ["user", "assistant"] });
        assert_eq!(
            resource.json(),
            json!({ "uri": "a:b", "name": "b", "annotations": annotations })
        );
        let template = ResourceTemplate {
            uri_template: "a:{b}".into(),
            name: "b".into(),
            audience,
            ..ResourceTemplate::default()
        };
        assert_eq!(
            template.json(),
            json!({ "uriTemplate": "a:{b}", "name": "b", "annotations": annotations })
        );
    }
}
